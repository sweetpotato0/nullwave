import SwiftUI

@MainActor
struct ScheduledTasksPanel: View {
    @ObservedObject var store: ScheduledTaskStore
    let projects: [URL]
    var projectPath: String?
    var defaultProjectPath: String?
    let onOpenConversation: (ScheduledTaskRun) -> Void
    let onClose: () -> Void

    @State private var scope = ""
    @State private var search = ""
    @State private var tab = 0
    @State private var filter = "all"
    @State private var selectedTaskID: UUID?
    @State private var selectedRunID: UUID?
    @State private var editor: ScheduledTask?
    @State private var creating = false
    @State private var deleting: ScheduledTask?

    private var projectPaths: [String] {
        Array(Set(projects.map(\.path) + store.tasks.map(\.projectPath))).sorted {
            $0.localizedStandardCompare($1) == .orderedAscending
        }
    }

    private var visibleTasks: [ScheduledTask] {
        store.tasks.filter { task in
            (scope.isEmpty || task.projectPath == scope)
                && (search.isEmpty || task.name.localizedStandardContains(search)
                    || task.prompt.localizedStandardContains(search) || task.projectName.localizedStandardContains(search))
                && (filter == "all" || (filter == "enabled" && task.isEnabled)
                    || (filter == "paused" && task.isPaused) || (filter == "running" && store.isRunning(task.id)))
        }.sorted { $0.createdAt > $1.createdAt }
    }

    private var visibleRuns: [ScheduledTaskRun] {
        store.runs.filter { run in
            (scope.isEmpty || run.projectPath == scope)
                && (search.isEmpty || run.taskName.localizedStandardContains(search)
                    || run.summary.localizedStandardContains(search))
        }.sorted { $0.startedAt > $1.startedAt }
    }

    private var selectedTask: ScheduledTask? {
        visibleTasks.first { $0.id == selectedTaskID } ?? visibleTasks.first
    }

    private var selectedRun: ScheduledTaskRun? {
        visibleRuns.first { $0.id == selectedRunID } ?? visibleRuns.first
    }

    var body: some View {
        VStack(spacing: 0) {
            header
            if let problem = store.problem {
                Label(problem, systemImage: "exclamationmark.triangle")
                    .font(.system(size: 11)).foregroundStyle(NWInk.amber)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(12)
                    .background(NWInk.amber.opacity(0.08))
            }
            HStack(spacing: 0) {
                taskList.frame(minWidth: 230, idealWidth: 290, maxWidth: 340)
                Rectangle().fill(NWInk.edge).frame(width: 1)
                ScrollView {
                    VStack(alignment: .leading, spacing: 20) {
                        if tab == 0, let task = selectedTask { taskDetail(task) }
                        else if tab == 1, let run = selectedRun { runDetail(run) }
                        else { emptyDetail }
                    }.frame(maxWidth: .infinity, alignment: .leading).padding(24)
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            HStack(spacing: 6) {
                Image(systemName: "desktopcomputer")
                Text("在这台 Mac 上执行，需要保持 Nullwave 运行和 Mac 唤醒 · 保留最近 500 条记录")
                Spacer(minLength: 0)
            }.font(.system(size: 10)).foregroundStyle(NWInk.muted)
                .padding(.horizontal, 20).padding(.vertical, 11)
                .background(NWInk.base)
        }
        .foregroundStyle(NWInk.text).background(NWInk.panel)
        .onAppear { scope = projectPath ?? "" }
        .onChange(of: projectPath) { scope = $0 ?? "" }
        .sheet(item: $editor) { task in
            ScheduledTaskEditor(task: task, projects: projectPaths, creating: creating, problem: store.problem) { edited in
                if store.save(edited) {
                    selectedTaskID = edited.id
                    tab = 0
                    editor = nil
                    return true
                }
                return false
            } close: { editor = nil }
        }
        .alert(item: $deleting) { task in
            Alert(title: Text("删除“\(task.name)”？"), message: Text("删除后将停止后续计划，已有执行记录会保留。"),
                  primaryButton: .destructive(Text("删除任务")) { store.delete(task.id) },
                  secondaryButton: .cancel(Text("取消")))
        }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 18) {
            HStack(spacing: 11) {
                Image(systemName: "clock.badge.checkmark").font(.system(size: 23)).foregroundStyle(NWInk.green)
                VStack(alignment: .leading, spacing: 4) {
                    Text("定时任务").font(.system(size: 22, weight: .semibold))
                    Text("把重复的项目工作交给计划。")
                        .font(.system(size: 11)).foregroundStyle(NWInk.muted)
                }
                Spacer(minLength: 8)
                Button(action: createTask) { Label("新建任务", systemImage: "plus") }
                    .buttonStyle(.borderedProminent).tint(NWInk.green).foregroundStyle(NWInk.base)
                    .disabled(projectPaths.isEmpty).help(projectPaths.isEmpty ? "请先打开一个项目" : "新建定时任务")
                ChromeButton(symbol: "xmark", label: "关闭定时任务", action: onClose)
            }
            HStack(spacing: 18) {
                Picker("任务视图", selection: $tab) {
                    Text("任务 \(store.tasks.filter { scope.isEmpty || $0.projectPath == scope }.count)").tag(0)
                    Text("执行记录").tag(1)
                }.pickerStyle(.segmented).frame(width: 210)
                Spacer(minLength: 0)
                Picker("项目", selection: $scope) {
                    Text("全部项目").tag("")
                    ForEach(projectPaths, id: \.self) { path in
                        Text(URL(fileURLWithPath: path).lastPathComponent).tag(path)
                    }
                }.labelsHidden().frame(maxWidth: 210).help(scope.isEmpty ? "全部项目" : scope)
            }
        }.padding(22)
        .overlay(alignment: .bottom) { Rectangle().fill(NWInk.edge).frame(height: 1) }
    }

    private var taskList: some View {
        VStack(spacing: 0) {
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass")
                TextField("搜索任务", text: $search).textFieldStyle(.plain).accessibilityLabel("搜索定时任务")
                if !search.isEmpty {
                    Button { search = "" } label: { Image(systemName: "xmark.circle.fill") }.buttonStyle(.plain)
                }
            }.font(.system(size: 12)).foregroundStyle(NWInk.muted).padding(10)
                .background(NWInk.base, in: RoundedRectangle(cornerRadius: 7)).padding(12)
            if tab == 0 {
                Picker("任务状态", selection: $filter) {
                    Text("全部").tag("all")
                    Text("已启用").tag("enabled")
                    Text("运行中").tag("running")
                    Text("已暂停").tag("paused")
                }.labelsHidden().padding(.horizontal, 12).padding(.bottom, 8)
            }
            ScrollView {
                LazyVStack(spacing: 5) {
                    if tab == 0 {
                        ForEach(visibleTasks) { task in taskRow(task) }
                        if visibleTasks.isEmpty { listEmpty(search.isEmpty ? "暂无定时任务" : "没有匹配的任务") }
                    } else {
                        ForEach(visibleRuns) { run in runRow(run) }
                        if visibleRuns.isEmpty { listEmpty("暂无执行记录") }
                    }
                }.padding(8)
            }
        }.background(NWInk.base.opacity(0.45))
    }

    private func taskRow(_ task: ScheduledTask) -> some View {
        Button { selectedTaskID = task.id } label: {
            VStack(alignment: .leading, spacing: 9) {
                HStack(alignment: .top, spacing: 8) {
                    Text(task.name).font(.system(size: 13, weight: .semibold)).lineLimit(2)
                    Spacer(minLength: 0)
                    Circle().fill(taskColor(task)).frame(width: 6, height: 6).padding(.top, 5)
                }
                Text(task.prompt).font(.system(size: 11)).foregroundStyle(NWInk.muted).lineLimit(2)
                HStack(spacing: 5) {
                    Text(scheduleText(task.schedule)).lineLimit(1)
                    Spacer(minLength: 0)
                    Text(taskStatus(task))
                }.font(.system(size: 10)).foregroundStyle(taskColor(task))
                if scope.isEmpty {
                    Label(task.projectName, systemImage: "folder").font(.system(size: 10)).foregroundStyle(NWInk.muted)
                }
            }.padding(13).frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                .background(selectedTask?.id == task.id ? NWInk.raised : NWInk.panel, in: RoundedRectangle(cornerRadius: 9))
                .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(selectedTask?.id == task.id ? NWInk.green.opacity(0.6) : NWInk.edge.opacity(0.6)))
        }.buttonStyle(.plain).accessibilityAddTraits(selectedTask?.id == task.id ? .isSelected : [])
    }

    private func runRow(_ run: ScheduledTaskRun) -> some View {
        Button { selectedRunID = run.id } label: {
            VStack(alignment: .leading, spacing: 8) {
                Text(run.taskName).font(.system(size: 13, weight: .semibold)).lineLimit(2)
                HStack {
                    Text(run.startedAt, style: .date)
                    Text(run.startedAt, style: .time)
                    Spacer(minLength: 0)
                }.font(.system(size: 10)).foregroundStyle(NWInk.muted)
                Label(run.status.title, systemImage: runIcon(run.status))
                    .font(.system(size: 10)).foregroundStyle(runColor(run.status))
            }.padding(13).frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                .background(selectedRun?.id == run.id ? NWInk.raised : NWInk.panel, in: RoundedRectangle(cornerRadius: 9))
                .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(selectedRun?.id == run.id ? NWInk.green.opacity(0.6) : NWInk.edge.opacity(0.6)))
        }.buttonStyle(.plain).accessibilityAddTraits(selectedRun?.id == run.id ? .isSelected : [])
    }

    private func taskDetail(_ task: ScheduledTask) -> some View {
        VStack(alignment: .leading, spacing: 22) {
            HStack(alignment: .top) {
                VStack(alignment: .leading, spacing: 8) {
                    Text(task.name).font(.system(size: 21, weight: .semibold)).textSelection(.enabled)
                    Label(taskStatus(task), systemImage: store.isRunning(task.id) ? "arrow.triangle.2.circlepath" : "clock")
                        .font(.system(size: 11)).foregroundStyle(taskColor(task))
                }
                Spacer(minLength: 8)
                Menu {
                    Button("编辑任务") { editTask(task) }.disabled(store.isRunning(task.id))
                    Button("复制任务") { selectedTaskID = store.duplicate(task.id) }
                    Divider()
                    Button("删除任务", role: .destructive) { deleting = task }.disabled(store.isRunning(task.id))
                } label: { Image(systemName: "ellipsis").frame(width: 26, height: 24) }
                .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().accessibilityLabel("任务操作")
            }
            HStack(spacing: 9) {
                if store.isRunning(task.id) {
                    Button { store.stop(task.id) } label: { Label("停止运行", systemImage: "stop.fill") }
                        .tint(NWInk.amber)
                } else {
                    Button { store.runNow(task.id) } label: { Label("立即运行", systemImage: "play.fill") }
                        .buttonStyle(.borderedProminent).tint(NWInk.green).foregroundStyle(NWInk.base)
                }
                if task.completedAt == nil {
                    Button { store.togglePause(task.id) } label: {
                        Label(task.isPaused ? "恢复计划" : "暂停计划", systemImage: task.isPaused ? "play" : "pause")
                    }
                }
                Button("编辑") { editTask(task) }.disabled(store.isRunning(task.id))
            }.controlSize(.small)
            section("执行指令") {
                Text(task.prompt).font(.system(size: 13)).lineSpacing(5).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            section("执行计划") {
                VStack(alignment: .leading, spacing: 12) {
                    detailValue("重复", scheduleText(task.schedule))
                    detailValue("时区", task.schedule.timeZoneIdentifier)
                    if task.isEnabled {
                        let dates = task.schedule.nextOccurrences(after: Date())
                        if !dates.isEmpty {
                            Divider().overlay(NWInk.edge)
                            Text("接下来运行").font(.system(size: 10)).foregroundStyle(NWInk.muted)
                            ForEach(dates, id: \.self) { date in
                                Text(scheduleDate(date, zone: task.schedule.timeZone)).font(NWInk.mono(11)).foregroundStyle(NWInk.green)
                            }
                        }
                    }
                }
            }
            section("执行设置") {
                VStack(spacing: 12) {
                    detailValue("项目", task.projectName)
                    detailValue("Agent", task.agent.title)
                    detailValue("模型", task.model ?? "跟随项目设置")
                    if task.agent == .codex { detailValue("推理强度", effortText(task.effort)) }
                    detailValue("会话", task.newConversation ? "每次开启新会话" : "复用任务专属会话")
                    detailValue("通知", task.notification.title)
                    detailValue("错过计划", task.missedRunBehavior.title)
                }
            }
            let recent = Array(store.runs.filter { $0.taskID == task.id }.sorted { $0.startedAt > $1.startedAt }.prefix(5))
            if !recent.isEmpty {
                section("最近执行") {
                    VStack(spacing: 0) {
                        ForEach(recent) { run in
                            Button { tab = 1; selectedRunID = run.id } label: {
                                HStack(spacing: 8) {
                                    Image(systemName: runIcon(run.status)).foregroundStyle(runColor(run.status))
                                    Text(run.startedAt, style: .date)
                                    Text(run.startedAt, style: .time)
                                    Spacer()
                                    Text(run.status.title).foregroundStyle(NWInk.muted)
                                    Image(systemName: "chevron.right").font(.system(size: 9)).foregroundStyle(NWInk.muted)
                                }.font(.system(size: 11)).padding(.vertical, 9).contentShape(Rectangle())
                            }.buttonStyle(.plain)
                        }
                    }
                }
            }
        }
    }

    private func runDetail(_ run: ScheduledTaskRun) -> some View {
        VStack(alignment: .leading, spacing: 22) {
            Text(run.taskName).font(.system(size: 21, weight: .semibold))
            HStack(spacing: 8) {
                Label(run.status.title, systemImage: runIcon(run.status)).foregroundStyle(runColor(run.status))
                Text(triggerText(run.trigger)).foregroundStyle(NWInk.muted)
            }.font(.system(size: 11))
            if run.status == .running {
                Button { store.stop(run.taskID) } label: { Label("停止运行", systemImage: "stop.fill") }.tint(NWInk.amber)
            }
            section(run.status == .running ? "当前进度" : "执行结果") {
                Text(run.summary.isEmpty ? (run.status == .running ? "正在执行任务，结果将在这里更新。" : "本次执行暂无摘要。") : run.summary)
                    .font(.system(size: 13)).lineSpacing(5).textSelection(.enabled)
            }
            if let error = run.error, !error.isEmpty {
                section("失败原因") {
                    Text(error).font(.system(size: 12)).foregroundStyle(NWInk.amber).textSelection(.enabled)
                }
            }
            section("运行信息") {
                VStack(spacing: 12) {
                    detailValue("项目", URL(fileURLWithPath: run.projectPath).lastPathComponent)
                    detailValue("Agent", run.agent.title)
                    detailValue("触发方式", triggerText(run.trigger))
                    detailValue("开始", scheduleDate(run.startedAt, zone: .current))
                    if let finished = run.finishedAt {
                        detailValue("结束", scheduleDate(finished, zone: .current))
                        detailValue("耗时", durationText(finished.timeIntervalSince(run.startedAt)))
                    }
                    detailValue("显示时区", TimeZone.current.identifier)
                }
            }
            if run.conversationID != nil {
                Button { onOpenConversation(run) } label: { Label("打开执行会话", systemImage: "bubble.left.and.bubble.right") }
                    .buttonStyle(.bordered).tint(NWInk.green)
            }
        }
    }

    private var emptyDetail: some View {
        VStack(spacing: 14) {
            Image(systemName: "clock.badge.checkmark").font(.system(size: 36)).foregroundStyle(NWInk.green)
            Text(tab == 0 ? "安排下一项项目工作" : "任务执行后，在这里查看结果")
                .font(.system(size: 16, weight: .semibold))
            if tab == 0 {
                Text("定期检查代码、汇总项目进展或整理待办。")
                    .font(.system(size: 12)).foregroundStyle(NWInk.muted)
                Button("新建任务", action: createTask).disabled(projectPaths.isEmpty)
                if projectPaths.isEmpty { Text("请先打开一个项目。" ).font(.caption).foregroundStyle(NWInk.muted) }
            }
        }.frame(maxWidth: .infinity).padding(.vertical, 75)
    }

    private func listEmpty(_ text: String) -> some View {
        Text(text).font(.system(size: 12)).foregroundStyle(NWInk.muted)
            .frame(maxWidth: .infinity).padding(.vertical, 35)
    }

    private func section<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 13) {
            Text(title).font(.system(size: 11, weight: .semibold)).foregroundStyle(NWInk.muted)
            content()
        }.padding(16).frame(maxWidth: .infinity, alignment: .leading)
            .background(NWInk.base.opacity(0.5), in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(NWInk.edge.opacity(0.7)))
    }

    private func detailValue(_ label: String, _ value: String) -> some View {
        HStack(alignment: .top, spacing: 16) {
            Text(label).foregroundStyle(NWInk.muted).frame(width: 64, alignment: .leading)
            Text(value).frame(maxWidth: .infinity, alignment: .trailing).textSelection(.enabled)
        }.font(.system(size: 11))
    }

    private func createTask() {
        guard let path = scope.isEmpty ? (defaultProjectPath ?? projects.first?.path ?? projectPaths.first) : scope else { return }
        creating = true
        editor = ScheduledTask(projectPath: path, name: "", prompt: "")
    }

    private func editTask(_ task: ScheduledTask) { creating = false; editor = task }
    private func taskStatus(_ task: ScheduledTask) -> String {
        if store.isRunning(task.id) { return "运行中" }
        if task.completedAt != nil { return "已结束" }
        return task.isPaused ? "已暂停" : "已启用"
    }
    private func taskColor(_ task: ScheduledTask) -> Color {
        task.isEnabled || store.isRunning(task.id) ? NWInk.green : NWInk.muted
    }
}

private func scheduleText(_ schedule: ScheduledTaskSchedule) -> String {
    let time = String(format: "%02d:%02d", schedule.hour, schedule.minute)
    if schedule.frequency == .once, let date = schedule.onceDate { return scheduleDate(date, zone: schedule.timeZone) }
    if schedule.frequency == .weekly {
        let names = [2: "一", 3: "二", 4: "三", 5: "四", 6: "五", 7: "六", 1: "日"]
        let days = [2, 3, 4, 5, 6, 7, 1].filter { schedule.weekdays.contains($0) }.compactMap { names[$0] }.joined(separator: "、")
        return "周\(days) · \(time)"
    }
    return schedule.frequency.title + " · " + time
}

private func scheduleDate(_ date: Date, zone: TimeZone?) -> String {
    let formatter = DateFormatter()
    formatter.locale = Locale(identifier: "zh_CN")
    formatter.timeZone = zone ?? .current
    formatter.dateFormat = "M月d日 EEE HH:mm"
    return formatter.string(from: date)
}

private func effortText(_ effort: String?) -> String {
    switch effort {
    case "low": return "低"
    case "medium": return "中"
    case "high": return "高"
    case "xhigh": return "极高"
    default: return "跟随项目设置"
    }
}

private func runIcon(_ status: ScheduledTaskRunStatus) -> String {
    switch status {
    case .running: return "arrow.triangle.2.circlepath"
    case .succeeded: return "checkmark.circle"
    case .failed: return "exclamationmark.triangle"
    case .cancelled: return "stop.circle"
    case .skipped: return "arrow.uturn.forward.circle"
    }
}

private func runColor(_ status: ScheduledTaskRunStatus) -> Color {
    switch status {
    case .running, .succeeded: return NWInk.green
    case .failed: return NWInk.amber
    case .cancelled, .skipped: return NWInk.muted
    }
}

private func triggerText(_ trigger: ScheduledTaskRunTrigger) -> String {
    switch trigger {
    case .scheduled: return "定时执行"
    case .manual: return "手动运行"
    case .catchUp: return "补执行"
    }
}

private func durationText(_ interval: TimeInterval) -> String {
    let seconds = max(0, Int(interval))
    return seconds >= 60 ? "\(seconds / 60)分\(seconds % 60)秒" : "\(seconds)秒"
}

@MainActor
private struct ScheduledTaskEditor: View {
    @State var task: ScheduledTask
    let projects: [String]
    let creating: Bool
    let problem: String?
    let save: (ScheduledTask) -> Bool
    let close: () -> Void
    @State private var settingsOpen = false
    @State private var selectedDate: Date
    @State private var attemptedSave = false
    @State private var saveProblem: String?

    init(task: ScheduledTask, projects: [String], creating: Bool, problem: String?,
         save: @escaping (ScheduledTask) -> Bool, close: @escaping () -> Void) {
        _task = State(initialValue: task)
        self.projects = projects
        self.creating = creating
        self.problem = problem
        self.save = save
        self.close = close
        _selectedDate = State(initialValue: task.schedule.onceDate ?? Date().addingTimeInterval(86_400))
    }

    private var calendar: Calendar {
        var value = Calendar(identifier: .gregorian)
        value.timeZone = task.schedule.timeZone ?? .current
        return value
    }

    private var draft: ScheduledTask {
        var value = task
        if value.schedule.frequency == .once {
            value.schedule.onceDate = calendar.date(bySettingHour: value.schedule.hour, minute: value.schedule.minute,
                                                     second: 0, of: selectedDate, matchingPolicy: .nextTime,
                                                     repeatedTimePolicy: .first, direction: .forward)
        }
        return value
    }

    private var time: Binding<Date> {
        Binding(get: {
            calendar.date(from: DateComponents(year: 2026, month: 1, day: 15, hour: task.schedule.hour, minute: task.schedule.minute)) ?? Date()
        }, set: { value in
            task.schedule.hour = calendar.component(.hour, from: value)
            task.schedule.minute = calendar.component(.minute, from: value)
        })
    }

    private var zone: Binding<String> {
        Binding(get: { task.schedule.timeZoneIdentifier }, set: { value in
            let day = calendar.dateComponents([.year, .month, .day], from: selectedDate)
            task.schedule.timeZoneIdentifier = value
            selectedDate = calendar.date(from: day) ?? selectedDate
        })
    }

    private var model: Binding<String> {
        Binding(get: { task.model ?? "" }, set: { task.model = $0.isEmpty ? nil : $0 })
    }

    private var effort: Binding<String> {
        Binding(get: { task.effort ?? "" }, set: { task.effort = $0.isEmpty ? nil : $0 })
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text(creating ? "新建定时任务" : "编辑定时任务").font(.system(size: 18, weight: .semibold))
                Spacer()
                ChromeButton(symbol: "xmark", label: "关闭任务编辑器", action: close)
            }.padding(22)
            Divider().overlay(NWInk.edge)
            HStack(alignment: .top, spacing: 0) {
                ScrollView {
                    VStack(alignment: .leading, spacing: 20) {
                        field("项目") {
                            Picker("项目", selection: $task.projectPath) {
                                ForEach(Array(Set(projects + [task.projectPath])).sorted(), id: \.self) { path in
                                    Text(URL(fileURLWithPath: path).lastPathComponent).tag(path)
                                }
                            }.labelsHidden()
                        }
                        field("任务名称") {
                            TextField("例如，每日代码检查", text: $task.name).textFieldStyle(.roundedBorder)
                                .accessibilityLabel("任务名称")
                        }
                        field("执行指令") {
                            TextEditor(text: $task.prompt).font(.system(size: 13)).scrollContentBackground(.hidden)
                                .padding(7).frame(minHeight: 110)
                                .background(NWInk.base, in: RoundedRectangle(cornerRadius: 7))
                                .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(NWInk.edge))
                                .accessibilityLabel("执行指令")
                            Text("描述需要完成的工作、检查范围和期望输出。")
                                .font(.system(size: 10)).foregroundStyle(NWInk.muted)
                        }
                        field("重复频率") {
                            Picker("重复频率", selection: $task.schedule.frequency) {
                                ForEach(ScheduledTaskFrequency.allCases) { frequency in Text(frequency.title).tag(frequency) }
                            }.pickerStyle(.segmented).labelsHidden()
                        }
                        if task.schedule.frequency == .weekly { weekdays }
                        HStack(alignment: .top, spacing: 18) {
                            if task.schedule.frequency == .once {
                                field("执行日期") {
                                    DatePicker("执行日期", selection: $selectedDate, displayedComponents: .date)
                                        .labelsHidden().environment(\.timeZone, calendar.timeZone).environment(\.calendar, calendar)
                                }
                            }
                            field("执行时间") {
                                DatePicker("执行时间", selection: time, displayedComponents: .hourAndMinute)
                                    .labelsHidden().environment(\.timeZone, calendar.timeZone).environment(\.calendar, calendar)
                            }
                        }
                        field("时区") {
                            Picker("时区", selection: zone) {
                                ForEach(TimeZone.knownTimeZoneIdentifiers, id: \.self) { value in Text(value).tag(value) }
                            }.labelsHidden()
                        }
                        Divider().overlay(NWInk.edge)
                        DisclosureGroup("执行设置", isExpanded: $settingsOpen) {
                            executionSettings.padding(.top, 15)
                        }.font(.system(size: 12, weight: .medium))
                        if attemptedSave, let error = draft.validationError() ?? saveProblem ?? problem {
                            Label(error, systemImage: "exclamationmark.triangle").font(.system(size: 11)).foregroundStyle(NWInk.amber)
                        }
                    }.padding(22)
                }.frame(maxWidth: .infinity)
                preview.frame(width: 205).frame(maxHeight: .infinity, alignment: .top)
                    .background(NWInk.base.opacity(0.55))
                    .overlay(alignment: .leading) { Rectangle().fill(NWInk.edge).frame(width: 1) }
            }.frame(minHeight: 360, maxHeight: 520)
            Divider().overlay(NWInk.edge)
            HStack {
                Text("同一任务运行期间，跳过新的计划执行。")
                    .font(.system(size: 10)).foregroundStyle(NWInk.muted)
                Spacer()
                Button("取消", action: close).keyboardShortcut(.cancelAction)
                Button(creating ? "创建任务" : "保存修改") {
                    attemptedSave = true
                    guard draft.validationError() == nil else { return }
                    if !save(draft) { saveProblem = "保存失败，请检查任务存储状态后重试。" }
                }.buttonStyle(.borderedProminent).tint(NWInk.green).foregroundStyle(NWInk.base)
                    .keyboardShortcut(.defaultAction)
            }.padding(18)
        }.frame(width: 735).foregroundStyle(NWInk.text).background(NWInk.panel)
    }

    private var weekdays: some View {
        field("执行日") {
            HStack(spacing: 5) {
                ForEach([2, 3, 4, 5, 6, 7, 1], id: \.self) { day in
                    let selected = task.schedule.weekdays.contains(day)
                    Button {
                        if selected { task.schedule.weekdays.remove(day) }
                        else { task.schedule.weekdays.insert(day) }
                    } label: {
                        Text([1: "日", 2: "一", 3: "二", 4: "三", 5: "四", 6: "五", 7: "六"][day] ?? "")
                            .font(.system(size: 12, weight: .medium)).frame(maxWidth: .infinity).frame(height: 29)
                            .foregroundStyle(selected ? NWInk.base : NWInk.text)
                            .background(selected ? NWInk.green : NWInk.raised, in: RoundedRectangle(cornerRadius: 6))
                    }.buttonStyle(.plain).accessibilityLabel("星期" + ([1: "日", 2: "一", 3: "二", 4: "三", 5: "四", 6: "五", 7: "六"][day] ?? ""))
                        .accessibilityAddTraits(selected ? .isSelected : [])
                }
            }
        }
    }

    private var executionSettings: some View {
        VStack(alignment: .leading, spacing: 18) {
            field("Agent") {
                Picker("Agent", selection: $task.agent) {
                    ForEach(ScheduledTaskAgent.allCases) { agent in Text(agent.title).tag(agent) }
                }.labelsHidden()
            }
            field("模型") {
                TextField("留空以跟随项目设置", text: model).textFieldStyle(.roundedBorder).accessibilityLabel("模型")
            }
            if task.agent == .codex {
                field("推理强度") {
                    Picker("推理强度", selection: effort) {
                        Text("跟随项目设置").tag("")
                        Text("低").tag("low")
                        Text("中").tag("medium")
                        Text("高").tag("high")
                        Text("极高").tag("xhigh")
                    }.labelsHidden()
                }
            }
            Toggle("每次运行开启新会话", isOn: $task.newConversation).toggleStyle(.switch).font(.system(size: 12))
            field("通知") {
                Picker("通知", selection: $task.notification) {
                    ForEach(ScheduledTaskNotification.allCases) { value in Text(value.title).tag(value) }
                }.labelsHidden()
            }
            field("错过执行时间时") {
                Picker("错过执行时间时", selection: $task.missedRunBehavior) {
                    ForEach(ScheduledTaskMissedRunBehavior.allCases) { value in Text(value.title).tag(value) }
                }.labelsHidden()
            }
        }
    }

    private var preview: some View {
        VStack(alignment: .leading, spacing: 18) {
            Label("接下来运行", systemImage: "calendar").font(.system(size: 12, weight: .medium)).foregroundStyle(NWInk.muted)
            let dates = draft.schedule.nextOccurrences(after: Date())
            if let error = draft.schedule.validationError {
                Text(error).font(.system(size: 11)).foregroundStyle(NWInk.amber)
            } else if dates.isEmpty {
                Text("请选择未来的执行时间").font(.system(size: 11)).foregroundStyle(NWInk.amber)
            } else {
                ForEach(dates, id: \.self) { date in
                    Text(scheduleDate(date, zone: draft.schedule.timeZone)).font(NWInk.mono(12)).foregroundStyle(NWInk.green)
                }
            }
            Text(task.schedule.timeZoneIdentifier).font(.system(size: 10)).foregroundStyle(NWInk.muted)
                .fixedSize(horizontal: false, vertical: true)
            Divider().overlay(NWInk.edge)
            Label("在这台 Mac 上执行", systemImage: "desktopcomputer").font(.system(size: 11, weight: .medium))
            Text("需要保持 Nullwave 运行和 Mac 唤醒，计划按所选时区执行。")
                .font(.system(size: 11)).foregroundStyle(NWInk.muted).lineSpacing(4)
            Text(task.missedRunBehavior == .skip ? "错过时间后跳过本次，等待下次计划。" : "恢复运行后，补执行最近一次错过的计划。")
                .font(.system(size: 11)).foregroundStyle(NWInk.muted).lineSpacing(4)
            Spacer(minLength: 0)
        }.padding(20)
    }

    private func field<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.system(size: 11, weight: .medium)).foregroundStyle(NWInk.muted)
            content().frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}
