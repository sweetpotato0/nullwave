import AppKit
import Combine
import Foundation
import UserNotifications

@MainActor
final class ScheduledTaskStore: ObservableObject {
    @Published private(set) var tasks: [ScheduledTask] = []
    @Published private(set) var runs: [ScheduledTaskRun] = []
    @Published private(set) var problem: String?

    private final class Execution {
        let runID: UUID
        let task: ScheduledTask
        var slot: WorkspaceSlot?
        var observer: AnyCancellable?
        var configuring = false
        var sent = false
        var stopping = false
        var notifiedWaiting = false
        var messageOffset = 0
        var connectedAt = Date()
        init(runID: UUID, task: ScheduledTask) { self.runID = runID; self.task = task }
    }

    private let shelf: ProjectShelf
    private let persistence: ScheduledTaskPersistence
    private var executions: [UUID: Execution] = [:]
    private var timer: Timer?
    private var observers: [NSObjectProtocol] = []
    private var lastCheckedAt: Date
    private var lastSavedAt: Date
    private var storageAvailable = true
    private var started = false
    private var shuttingDown = false
    private let maximumConcurrentRuns = 2

    init(shelf: ProjectShelf, persistence: ScheduledTaskPersistence? = nil, now: Date = Date()) {
        self.shelf = shelf
        self.persistence = persistence ?? .applicationData
        lastCheckedAt = now
        lastSavedAt = now
        do {
            let snapshot = try self.persistence.load()
            tasks = snapshot.tasks
            runs = snapshot.runs
            lastCheckedAt = snapshot.lastCheckedAt ?? now
            var recoveredRun = false
            for index in runs.indices where runs[index].status == .running {
                runs[index].status = .failed
                runs[index].finishedAt = now
                runs[index].error = "上次执行因应用退出而中断，请查看会话后重试。"
                recoveredRun = true
            }
            if recoveredRun { _ = persist() }
        } catch {
            storageAvailable = false
            problem = "无法读取定时任务，原有数据已保留。" + error.localizedDescription
        }
    }

    func start() {
        guard !started, storageAvailable else { return }
        started = true
        check(at: Date(), interrupted: true)
        timer = Timer.scheduledTimer(withTimeInterval: 2, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.check(at: Date()) }
        }
        if let timer { RunLoop.main.add(timer, forMode: .common) }
        observers.append(NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didWakeNotification, object: nil, queue: .main
        ) { [weak self] _ in Task { @MainActor in self?.check(at: Date(), interrupted: true) } })
        observers.append(NotificationCenter.default.addObserver(
            forName: NSApplication.willTerminateNotification, object: nil, queue: .main
        ) { [weak self] _ in MainActor.assumeIsolated { self?.shutdown() } })
    }

    @discardableResult
    func save(_ proposed: ScheduledTask) -> Bool {
        guard storageAvailable else { return false }
        var task = proposed
        task.name = task.name.trimmingCharacters(in: .whitespacesAndNewlines)
        task.prompt = task.prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        if let error = task.validationError() { problem = error; return false }
        let directory = URL(fileURLWithPath: task.projectPath, isDirectory: true).standardizedFileURL.resolvingSymlinksInPath()
        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: directory.path, isDirectory: &isDirectory), isDirectory.boolValue else {
            problem = "项目目录不存在，请重新选择项目。"
            return false
        }
        guard !isRunning(task.id) else { problem = "请等待执行结束或停止后再编辑任务。"; return false }
        let previous = tasks
        let previousTask = tasks.first(where: { $0.id == task.id })
        task.projectPath = directory.path
        task.updatedAt = Date()
        if let index = tasks.firstIndex(where: { $0.id == task.id }) {
            let old = tasks[index]
            if old.projectPath != task.projectPath || old.agent != task.agent { task.conversationID = nil }
            task.createdAt = old.createdAt
            task.lastScheduledAt = Date()
            task.completedAt = nil
            tasks[index] = task
        } else {
            guard tasks.count < 100 else { problem = "最多可保存 100 个定时任务。"; return false }
            task.createdAt = Date()
            task.lastScheduledAt = task.createdAt
            tasks.append(task)
        }
        guard persist() else { tasks = previous; return false }
        if let previousTask, task.requiresSessionRetirement(comparedTo: previousTask) {
            shelf.projects.first(where: { $0.projectURL?.path == previousTask.projectPath })?
                .retireScheduledTaskSlot(for: task.id)
        }
        requestNotificationAccess(for: task)
        return true
    }

    func togglePause(_ id: UUID) {
        guard let index = tasks.firstIndex(where: { $0.id == id }), tasks[index].completedAt == nil else { return }
        let previous = tasks[index]
        tasks[index].isPaused.toggle()
        tasks[index].lastScheduledAt = Date()
        tasks[index].updatedAt = Date()
        if !persist() { tasks[index] = previous }
    }

    @discardableResult
    func duplicate(_ id: UUID) -> UUID? {
        guard var copy = tasks.first(where: { $0.id == id }) else { return nil }
        copy.id = UUID()
        copy.name = String(copy.name.prefix(115)) + " 副本"
        copy.conversationID = nil
        copy.isPaused = true
        copy.completedAt = nil
        if copy.schedule.frequency == .once, (copy.schedule.onceDate ?? .distantPast) <= Date() {
            copy.schedule.onceDate = Date().addingTimeInterval(3600)
        }
        return save(copy) ? copy.id : nil
    }

    func delete(_ id: UUID) {
        guard !isRunning(id) else { problem = "请先停止正在执行的任务。"; return }
        let task = tasks.first(where: { $0.id == id })
        let previous = tasks
        tasks.removeAll { $0.id == id }
        guard persist() else { tasks = previous; return }
        if let task {
            shelf.projects.first(where: { $0.projectURL?.path == task.projectPath })?
                .retireScheduledTaskSlot(for: id)
        }
    }

    func isRunning(_ id: UUID) -> Bool { executions[id] != nil }
    var hasActiveExecutions: Bool { !executions.isEmpty }

    func runNow(_ id: UUID) {
        guard storageAvailable, !shuttingDown, let task = tasks.first(where: { $0.id == id }), !isRunning(id) else { return }
        enqueue(task, trigger: .manual, scheduledAt: nil)
        startQueuedRuns()
    }

    func stop(_ id: UUID) {
        guard let execution = executions[id], !execution.stopping else { return }
        execution.stopping = true
        guard let slot = execution.slot, execution.sent else {
            execution.slot?.session.close(force: true)
            execution.slot?.claude?.close()
            finish(id, status: .cancelled)
            return
        }
        if let claude = slot.claude { claude.stop() } else { slot.session.stop() }
        evaluate(id)
    }

    func check(at now: Date, interrupted: Bool = false) {
        guard storageAvailable, !shuttingDown else { return }
        let previous = lastCheckedAt
        lastCheckedAt = now
        let gap = interrupted || now.timeIntervalSince(previous) > 30
        for task in tasks {
            guard let due = task.dueOccurrence(after: previous, through: now, interrupted: gap),
                  let index = tasks.firstIndex(where: { $0.id == task.id }) else { continue }
            tasks[index].lastScheduledAt = due.date
            if !due.shouldRun || isRunning(task.id) {
                let summary = isRunning(task.id) ? "上次执行尚未结束，已跳过本次。" : "应用未运行或 Mac 处于休眠，已按设置跳过。"
                var run = ScheduledTaskRun(taskID: task.id, projectPath: task.projectPath, taskName: task.name,
                                           agent: task.agent, trigger: due.trigger, status: .skipped, scheduledAt: due.date)
                run.startedAt = now
                run.finishedAt = now
                run.summary = summary
                runs.insert(run, at: 0)
                if task.schedule.frequency == .once { tasks[index].completedAt = now }
                _ = persist()
            } else {
                enqueue(tasks[index], trigger: due.trigger, scheduledAt: due.date)
            }
        }
        if now.timeIntervalSince(lastSavedAt) >= 60 { _ = persist() }
        for id in Array(executions.keys) { evaluate(id) }
        startQueuedRuns()
    }

    private func enqueue(_ task: ScheduledTask, trigger: ScheduledTaskRunTrigger, scheduledAt: Date?) {
        let run = ScheduledTaskRun(taskID: task.id, projectPath: task.projectPath, taskName: task.name,
                                   agent: task.agent, trigger: trigger, scheduledAt: scheduledAt,
                                   summary: "等待执行")
        runs.insert(run, at: 0)
        // Save the occurrence before starting an agent so restart cannot repeat it.
        guard persist() else { runs.removeAll { $0.id == run.id }; return }
        executions[task.id] = Execution(runID: run.id, task: task)
        objectWillChange.send()
    }

    private func startQueuedRuns() {
        guard !shuttingDown else { return }
        let pending = executions.values.filter { $0.slot == nil }.sorted { lhs, rhs in
            let leftDate = runs.first { $0.id == lhs.runID }?.startedAt ?? .distantPast
            let rightDate = runs.first { $0.id == rhs.runID }?.startedAt ?? .distantPast
            return leftDate < rightDate
        }
        for execution in pending {
            guard executions.values.filter({ $0.slot != nil }).count < maximumConcurrentRuns else { break }
            let task = execution.task
            let url = URL(fileURLWithPath: task.projectPath, isDirectory: true)
            shelf.open(url, select: false)
            guard let owner = shelf.projects.first(where: { $0.projectURL?.path == task.projectPath }),
                  let slot = owner.scheduledTaskSlot(for: task) else {
                finish(task.id, status: .failed, error: "项目目录不可用，无法开始执行。")
                continue
            }
            execution.slot = slot
            execution.connectedAt = Date()
            if slot.phase == SessionPhase.running || slot.phase == SessionPhase.waiting {
                finish(task.id, status: .skipped, error: "关联会话正在被使用，本次执行已跳过。")
                continue
            }
            let publisher: AnyPublisher<Void, Never> = slot.claude?.objectWillChange.eraseToAnyPublisher()
                ?? slot.session.objectWillChange.eraseToAnyPublisher()
            execution.observer = publisher.sink { [weak self] _ in
                DispatchQueue.main.async { self?.evaluate(task.id) }
            }
            updateRun(execution.runID) { $0.summary = "正在连接 " + task.agent.title }
            evaluate(task.id)
        }
    }

    private func evaluate(_ id: UUID) {
        guard let execution = executions[id], let slot = execution.slot else { return }
        let phase = slot.phase
        let conversationID = slot.conversationID
        if let conversationID, let index = tasks.firstIndex(where: { $0.id == id }), tasks[index].conversationID != conversationID {
            tasks[index].conversationID = conversationID
            updateRun(execution.runID) { $0.conversationID = conversationID }
            _ = persist()
        }
        if !execution.sent {
            if phase == .failed || phase == .readOnly {
                finish(id, status: .failed, error: slot.claude?.messages.last?.text ?? slot.session.errorMessage ?? "会话无法取得写入连接。")
            } else if (slot.claude?.canSend ?? slot.session.canSend) && !execution.configuring {
                execution.configuring = true
                if slot.claude != nil { send(execution) }
                else {
                    var settings: [String: Any] = [:]
                    if let model = execution.task.model, !model.isEmpty { settings["model"] = model }
                    if let effort = execution.task.effort, !effort.isEmpty { settings["effort"] = effort }
                    if settings.isEmpty { send(execution) }
                    else {
                        slot.session.updateComposerSettings(settings) { [weak self, weak execution] error in
                            guard let self, let execution, self.executions[id] === execution else { return }
                            if let error { self.finish(id, status: .failed, error: error) }
                            else { self.send(execution) }
                        }
                    }
                }
            } else if Date().timeIntervalSince(execution.connectedAt) > 90 {
                slot.session.close(force: true)
                slot.claude?.close()
                finish(id, status: .failed, error: "连接超时，请检查 Agent 登录与项目配置。")
            }
            return
        }
        if phase == .failed || phase == .idle || phase == .readOnly {
            finish(id, status: execution.stopping ? .cancelled : .failed,
                   error: slot.claude?.messages.last(where: { $0.role == "system" })?.text ?? slot.session.errorMessage ?? "执行连接已结束。")
        } else if phase == .ready {
            let messages = Array(slot.messages.dropFirst(execution.messageOffset))
            let cancelled = execution.stopping || messages.contains { $0.role == "interrupted" }
            finish(id, status: cancelled ? .cancelled : .succeeded,
                   summary: messages.last(where: { $0.role == "assistant" })?.text ?? "执行已完成，请打开会话查看详情。")
        } else if phase == .waiting {
            updateRun(execution.runID) { $0.summary = "等待授权或补充信息，请打开会话处理。" }
            if !execution.notifiedWaiting {
                execution.notifiedWaiting = true
                notify(execution.task, body: "等待授权或补充信息，请打开定时任务的关联会话。")
            }
        } else {
            updateRun(execution.runID) { $0.summary = execution.stopping ? "正在停止执行…" : (slot.session.currentOperation ?? "正在执行指令") }
        }
    }

    private func send(_ execution: Execution) {
        guard executions[execution.task.id] === execution, let slot = execution.slot else { return }
        execution.messageOffset = slot.messages.count
        execution.sent = true
        if let claude = slot.claude { claude.send(execution.task.prompt, model: execution.task.model, effort: execution.task.effort) }
        else {
            slot.session.send(execution.task.prompt, completion: { [weak self, weak execution] error in
                guard let self, let execution, self.executions[execution.task.id] === execution else { return }
                if let error { self.finish(execution.task.id, status: .failed, error: error) }
            })
        }
        evaluate(execution.task.id)
    }

    private func finish(_ id: UUID, status: ScheduledTaskRunStatus, error: String? = nil, summary: String? = nil) {
        guard let execution = executions.removeValue(forKey: id) else { return }
        execution.observer = nil
        let completedSlot = execution.slot
        updateRun(execution.runID) {
            $0.status = status
            $0.finishedAt = Date()
            $0.conversationID = execution.slot?.conversationID ?? $0.conversationID
            $0.error = error.map { String($0.prefix(4000)) }
            $0.summary = String((summary ?? error ?? status.title).prefix(6000))
        }
        if let index = tasks.firstIndex(where: { $0.id == id }),
           tasks[index].schedule.frequency == .once,
           runs.first(where: { $0.id == execution.runID })?.trigger != .manual {
            tasks[index].completedAt = Date()
        }
        _ = persist()
        if status == .failed || execution.task.notification == .always {
            notify(execution.task, body: error ?? String((summary ?? status.title).prefix(180)))
        }
        if let completedSlot,
           let owner = shelf.projects.first(where: { $0.projectURL?.path == execution.task.projectPath }) {
            owner.releaseScheduledTaskSlot(completedSlot.id)
        }
        objectWillChange.send()
    }

    private func updateRun(_ id: UUID, _ update: (inout ScheduledTaskRun) -> Void) {
        guard let index = runs.firstIndex(where: { $0.id == id }) else { return }
        var run = runs[index]
        update(&run)
        if runs[index] != run { runs[index] = run }
    }

    @discardableResult
    private func persist() -> Bool {
        guard storageAvailable else { return false }
        if runs.count > ScheduledTaskPersistence.maximumRuns {
            runs = Array(runs.prefix(ScheduledTaskPersistence.maximumRuns))
        }
        do {
            try persistence.save(ScheduledTaskSnapshot(tasks: tasks, runs: runs, lastCheckedAt: lastCheckedAt))
            problem = nil
            lastSavedAt = Date()
            return true
        } catch { problem = "定时任务保存失败。" + error.localizedDescription; return false }
    }

    private func requestNotificationAccess(for task: ScheduledTask) {
        guard task.notification != .never, Bundle.main.bundleIdentifier != nil else { return }
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { _, _ in }
    }

    private func notify(_ task: ScheduledTask, body: String) {
        guard task.notification != .never, Bundle.main.bundleIdentifier != nil else { return }
        let content = UNMutableNotificationContent()
        content.title = task.name
        content.subtitle = task.projectName
        content.body = body
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil))
    }

    func shutdown() {
        guard !shuttingDown else { return }
        shuttingDown = true
        timer?.invalidate()
        timer = nil
        for execution in executions.values {
            execution.observer = nil
            execution.slot?.session.close(force: true)
            execution.slot?.claude?.close()
            updateRun(execution.runID) {
                $0.status = .cancelled
                $0.finishedAt = Date()
                $0.summary = "应用退出，执行已停止。"
            }
        }
        executions.removeAll()
        _ = persist()
        for observer in observers {
            NotificationCenter.default.removeObserver(observer)
            NSWorkspace.shared.notificationCenter.removeObserver(observer)
        }
        observers.removeAll()
    }
}
