import Foundation
import SwiftUI

extension Notification.Name {
    static let collaborationPolicyChanged = Notification.Name("nullwave.collaboration.policyChanged")
}

@MainActor
final class CollaborationState: ObservableObject {
    private struct AgentRunKey: Hashable {
        let taskID: String
        let agentID: String
    }

    let client: CollaborationCoreClient
    private let agentAdapter = CollaborationAgentAdapter()
    @Published private(set) var snapshot = CollaborationSnapshot.empty
    @Published private(set) var taskAgentProfiles: [String: CollaborationAgentProfile] = [:]
    @Published private(set) var workspaceID: String?
    @Published private(set) var projectURL: URL?
    @Published var isLoading = false
    @Published var errorMessage: String?
    @Published var selectedTaskID: String?
    @Published private(set) var artifactDetails: [String: JSONValue] = [:]
    @Published private(set) var plugins: [JSONValue] = []
    @Published private(set) var hasMoreMessages = true
    @Published private(set) var hasMoreTasks = false

    private var requestGeneration = 0
    private var migrationObserver: NSObjectProtocol?
    private var policyObserver: NSObjectProtocol?
    private var activeRuns: [AgentRunKey: (runID: String, handle: CollaborationAgentRunHandle)] = [:]
    private var runOperations: [AgentRunKey: (id: UUID, task: Task<Void, Never>)] = [:]
    private weak var activeWorkspace: Workspace?
    private var coordinatorTask: Task<Void, Never>?
    private var reconciledWorkspaceIDs = Set<String>()

    init() {
        client = CollaborationCoreClient.shared
        migrationObserver = NotificationCenter.default.addObserver(forName: AppDataDirectory.willMigrateNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.client.shutdown() }
        }
        policyObserver = NotificationCenter.default.addObserver(forName: .collaborationPolicyChanged, object: nil, queue: .main) { [weak self] notification in
            guard let values = notification.object as? [String: Any] else { return }
            MainActor.assumeIsolated { self?.saveGlobalPolicy(values: values) }
        }
    }

    deinit {
        if let migrationObserver { NotificationCenter.default.removeObserver(migrationObserver) }
        if let policyObserver { NotificationCenter.default.removeObserver(policyObserver) }
    }

    func activate(projectURL: URL, workspace: Workspace? = nil) {
        let project = projectURL.standardizedFileURL.resolvingSymlinksInPath()
        if let workspace { activeWorkspace = workspace }
        if self.projectURL == project {
            startCoordinatorIfNeeded()
            Task { await refresh() }
            return
        }
        coordinatorTask?.cancel()
        coordinatorTask = nil
        self.projectURL = project
        workspaceID = nil
        selectedTaskID = nil
        snapshot = .empty
        taskAgentProfiles = [:]
        artifactDetails = [:]
        plugins = []
        hasMoreMessages = true
        hasMoreTasks = false
        requestGeneration += 1
        let generation = requestGeneration
        let database = AppDataDirectory.collaborationDatabaseURL
        client.configure(storeURL: database)
        Task { [weak self] in
            guard let self else { return }
            self.isLoading = true
            do {
                try self.client.start(storeURL: database)
                let result = try await self.client.request(operation: "workspace.ensure", projectPath: project.path)
                guard generation == self.requestGeneration, self.projectURL == project,
                      let id = result.objectValue?["workspaceId"]?.stringValue else { return }
                self.workspaceID = id
                if self.reconciledWorkspaceIDs.insert(id).inserted {
                    do { _ = try await self.client.request(operation: "run.reconcile", workspaceID: id) }
                    catch { self.errorMessage = error.localizedDescription }
                }
                self.saveGlobalPolicy(values: Self.globalPolicyValues())
                await self.refresh(generation: generation)
                self.isLoading = false
                self.startCoordinatorIfNeeded()
            } catch {
                guard generation == self.requestGeneration else { return }
                self.errorMessage = error.localizedDescription
                self.isLoading = false
            }
        }
    }

    func refresh() async {
        await refresh(generation: requestGeneration)
    }

    private func refresh(generation: Int) async {
        guard let workspaceID else { return }
        do {
            let previousTaskID = selectedTaskID
            var snapshotPayload: [String: Any] = ["limit": 1000, "messageLimit": 0, "eventLimit": 500]
            if let selectedTaskID { snapshotPayload["taskId"] = selectedTaskID }
            let value = try await client.request(operation: "collaboration.snapshot", workspaceID: workspaceID,
                                                 payload: snapshotPayload)
            guard generation == requestGeneration, selectedTaskID == previousTaskID else { return }
            var updated = try decodeSnapshot(value)
            if let selectedTaskID,
               !updated.tasks.contains(where: { $0.id == selectedTaskID }) {
                self.selectedTaskID = nil
            }
            if selectedTaskID == nil, previousTaskID == nil, snapshot.tasks.isEmpty {
                self.selectedTaskID = updated.tasks.last?.id
            }
            if previousTaskID == selectedTaskID {
                taskAgentProfiles = Dictionary(updated.taskAgentProfiles.map { ($0.agentID, $0) },
                                               uniquingKeysWith: { _, newest in newest })
            } else if let taskID = selectedTaskID {
                updated.agents = []
                if let agents = await loadTaskAgents(taskID: taskID, generation: generation) {
                    updated.agents = agents
                }
                await loadTaskAgentProfiles(taskID: taskID, generation: generation)
            }
            hasMoreTasks = updated.tasks.count == 1000
            if snapshot.tasks.count > updated.tasks.count {
                let merged = Dictionary(
                    (snapshot.tasks + updated.tasks).map { ($0.id, $0) },
                    uniquingKeysWith: { _, new in new }
                ).values.sorted {
                    if $0.createdAt != $1.createdAt { return $0.createdAt < $1.createdAt }
                    return $0.id < $1.id
                }
                updated.tasks = merged
            }
            var freshMessages: [JSONValue] = []
            if let taskID = selectedTaskID {
                let page = try await client.request(operation: "message.list", workspaceID: workspaceID,
                                                    payload: ["taskId": taskID, "limit": 50])
                guard generation == requestGeneration, selectedTaskID == taskID,
                      let messages = page.arrayValue else { return }
                freshMessages = messages
                hasMoreMessages = messages.count == 50
            } else {
                hasMoreMessages = false
            }
            if previousTaskID == selectedTaskID, snapshot.messages.count > freshMessages.count {
                let merged = Dictionary(
                    (snapshot.messages + freshMessages).compactMap { message -> (String, JSONValue)? in
                        guard let id = message.objectValue?["id"]?.stringValue else { return nil }
                        return (id, message)
                    },
                    uniquingKeysWith: { old, new in new }
                ).values.sorted {
                    let leftDate = $0.objectValue?["createdAt"]?.stringValue ?? ""
                    let rightDate = $1.objectValue?["createdAt"]?.stringValue ?? ""
                    if leftDate != rightDate { return leftDate > rightDate }
                    let leftSequence = $0.objectValue?["sequence"]?.intValue ?? 0
                    let rightSequence = $1.objectValue?["sequence"]?.intValue ?? 0
                    if leftSequence != rightSequence { return leftSequence > rightSequence }
                    return ($0.objectValue?["id"]?.stringValue ?? "") > ($1.objectValue?["id"]?.stringValue ?? "")
                }
                updated.messages = Array(merged)
            } else {
                updated.messages = freshMessages
            }
            snapshot = updated
            let pluginTaskID = selectedTaskID
            var pluginPayload: [String: Any] = [:]
            if let pluginTaskID { pluginPayload["taskId"] = pluginTaskID }
            if let pluginValue = try? await client.request(operation: "plugin.list", workspaceID: workspaceID,
                                                           payload: pluginPayload),
               generation == requestGeneration, selectedTaskID == pluginTaskID,
               let pluginItems = pluginValue.arrayValue {
                plugins = pluginItems
            }
            errorMessage = nil
        } catch {
            guard generation == requestGeneration else { return }
            errorMessage = error.localizedDescription
        }
    }

    func selectTask(_ taskID: String?) {
        guard selectedTaskID != taskID else { return }
        selectedTaskID = taskID
        taskAgentProfiles = [:]
        snapshot.messages = []
        snapshot.agents = []
        snapshot.relations = []
        snapshot.artifacts = []
        snapshot.runs = []
        hasMoreMessages = taskID != nil
        guard workspaceID != nil else { return }
        let generation = requestGeneration
        Task { [weak self] in
            guard let self else { return }
            await refresh(generation: generation)
        }
    }

    private func loadTaskAgentProfiles(taskID: String, generation: Int) async {
        guard let workspaceID else { return }
        do {
            let value = try await client.request(operation: "task.agent.profile.list", workspaceID: workspaceID,
                                                 payload: ["taskId": taskID])
            guard generation == requestGeneration, selectedTaskID == taskID,
                  let values = value.arrayValue else { return }
            let profiles = try JSONDecoder().decode([CollaborationAgentProfile].self,
                                                    from: JSONEncoder().encode(values))
            taskAgentProfiles = Dictionary(profiles.map { ($0.agentID, $0) },
                                           uniquingKeysWith: { _, newest in newest })
        } catch {
            guard generation == requestGeneration else { return }
            errorMessage = error.localizedDescription
        }
    }

    private func loadTaskAgents(taskID: String, generation: Int) async -> [CollaborationAgent]? {
        guard let workspaceID else { return nil }
        do {
            let value = try await client.request(operation: "agent.list", workspaceID: workspaceID,
                                                 payload: ["taskId": taskID])
            guard generation == requestGeneration, selectedTaskID == taskID,
                  let values = value.arrayValue else { return nil }
            return try JSONDecoder().decode([CollaborationAgent].self,
                                            from: JSONEncoder().encode(values))
        } catch {
            guard generation == requestGeneration else { return nil }
            errorMessage = error.localizedDescription
            return nil
        }
    }

    func loadMoreTasks() {
        guard hasMoreTasks, let workspaceID else { return }
        let generation = requestGeneration
        let offset = snapshot.tasks.count
        Task { [weak self] in
            guard let self else { return }
            do {
                let value = try await client.request(operation: "task.list", workspaceID: workspaceID,
                                                     payload: ["limit": 1000, "offset": offset])
                guard generation == requestGeneration else { return }
                let page = try JSONDecoder().decode([CollaborationTask].self,
                                                    from: JSONEncoder().encode(value))
                let knownIDs = Set(snapshot.tasks.map(\.id))
                snapshot.tasks.append(contentsOf: page.filter { !knownIDs.contains($0.id) })
                hasMoreTasks = page.count == 1000
            } catch {
                guard generation == requestGeneration else { return }
                errorMessage = error.localizedDescription
            }
        }
    }

    func loadMoreMessages() {
        guard hasMoreMessages, let workspaceID,
              let taskID = selectedTaskID,
              let oldest = snapshot.messages.last?.objectValue,
              let beforeCreatedAt = oldest["createdAt"]?.stringValue,
              let beforeID = oldest["id"]?.stringValue else { return }
        let generation = requestGeneration
        Task { [weak self] in
            guard let self else { return }
            do {
                let value = try await client.request(operation: "message.list", workspaceID: workspaceID,
                                                     payload: ["taskId": taskID,
                                                               "limit": 50,
                                                               "beforeCreatedAt": beforeCreatedAt,
                                                               "beforeId": beforeID])
                guard generation == requestGeneration, selectedTaskID == taskID,
                      let page = value.arrayValue else { return }
                hasMoreMessages = page.count == 50
                let existingIDs = Set(snapshot.messages.compactMap { $0.objectValue?["id"]?.stringValue })
                snapshot.messages.append(contentsOf: page.filter {
                    guard let id = $0.objectValue?["id"]?.stringValue else { return true }
                    return !existingIDs.contains(id)
                })
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func sendChatMessage(taskID: String, content: String, replyToID: String?, mentionedAgentIDs: [String]) {
        guard let workspaceID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                var payload: [String: Any] = [
                    "taskId": taskID,
                    "senderId": "user",
                    "messageType": "progress",
                    "content": content,
                    "priority": "normal",
                    "mentionedAgentIds": mentionedAgentIDs,
                    "actorId": "user"
                ]
                if let replyToID { payload["replyToId"] = replyToID }
                _ = try await client.request(operation: "message.create", workspaceID: workspaceID,
                                             payload: payload)
                if selectedTaskID == taskID { await refresh() }
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func loadArtifact(id: String) {
        guard artifactDetails[id] == nil, let workspaceID else { return }
        let generation = requestGeneration
        Task { [weak self] in
            guard let self else { return }
            do {
                let detail = try await client.request(operation: "artifact.get", workspaceID: workspaceID,
                                                      payload: ["artifactId": id])
                guard generation == requestGeneration else { return }
                artifactDetails[id] = detail
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func createTask(title: String, objective: String, kind: CollaborationTaskKind,
                    successConditions: [String], requiredArtifacts: [String], riskLevel: String,
                    autoCompleteAllowed: Bool, workspaceMode: String = "shared_write",
                    worktreeEnabled: Bool = false) {
        guard let workspaceID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                let created = try await client.request(operation: "task.create", workspaceID: workspaceID, payload: [
                    "title": title, "objective": objective, "kind": kind.rawValue,
                    "successConditions": successConditions, "requiredArtifacts": requiredArtifacts,
                    "riskLevel": riskLevel, "autoCompleteAllowed": autoCompleteAllowed,
                    "workspaceMode": workspaceMode, "worktreeEnabled": worktreeEnabled,
                    "actorId": "user"
                ])
                if let taskID = created.objectValue?["id"]?.stringValue { selectedTaskID = taskID }
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func inviteAgent(role: String, name: String, capability: String,
                     taskID: String? = nil, templateID: String? = nil) {
        guard let workspaceID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                var payload: [String: Any] = [
                    "role": role, "name": name, "capability": capability, "actorId": "user"
                ]
                if let taskID { payload["taskId"] = taskID }
                if let templateID { payload["templateId"] = templateID }
                _ = try await client.request(operation: "agent.invite", workspaceID: workspaceID, payload: payload)
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func inviteAgent(template: CollaborationAgentTemplate, taskID: String?) {
        guard let workspaceID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                var payload: [String: Any] = [
                    "templateId": template.id,
                    "role": template.role,
                    "name": template.name,
                    "capability": template.capability,
                    "actorId": "user"
                ]
                if let taskID { payload["taskId"] = taskID }
                _ = try await client.request(operation: "agent.invite", workspaceID: workspaceID, payload: payload)
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func saveAgentTemplate(id: String?, role: String, name: String, capability: String) {
        guard let workspaceID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                var payload: [String: Any] = ["role": role, "name": name, "capability": capability, "actorId": "user"]
                if let id { payload["templateId"] = id }
                _ = try await client.request(operation: "agent.template.save", workspaceID: workspaceID, payload: payload)
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func saveTaskAgentProfile(taskID: String, agentID: String, role: String, name: String, capability: String, templateID: String?) {
        guard let workspaceID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                var payload: [String: Any] = [
                    "taskId": taskID, "agentId": agentID, "role": role, "name": name,
                    "capability": capability, "actorId": "user"
                ]
                if let templateID { payload["templateId"] = templateID }
                _ = try await client.request(operation: "task.agent.profile.save", workspaceID: workspaceID, payload: payload)
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func resetTaskAgentProfile(taskID: String, agentID: String) {
        guard let workspaceID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                _ = try await client.request(operation: "task.agent.profile.reset", workspaceID: workspaceID,
                                             payload: ["taskId": taskID, "agentId": agentID, "actorId": "user"])
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    private func startCoordinatorIfNeeded() {
        guard coordinatorTask == nil || coordinatorTask?.isCancelled == true,
              workspaceID != nil, activeWorkspace != nil else { return }
        let generation = requestGeneration
        coordinatorTask = Task { [weak self] in
            while !Task.isCancelled {
                guard let self, generation == self.requestGeneration else { return }
                await self.refresh(generation: generation)
                self.reconcileActiveRuns()
                await self.coordinateReadyTasks(generation: generation)
                do { try await Task.sleep(nanoseconds: 3_000_000_000) }
                catch { return }
            }
        }
    }

    private func reconcileActiveRuns() {
        for (key, active) in Array(activeRuns) {
            let taskStatus = snapshot.tasks.first(where: { $0.id == key.taskID })?.status
            let runStatus = snapshot.runs.first(where: { $0.objectValue?["id"]?.stringValue == active.runID })?
                .objectValue?["status"]?.stringValue
            if [.paused, .cancelled, .failed].contains(taskStatus ?? .planning)
                || ["cancelled", "failed", "interrupted"].contains(runStatus ?? "") {
                active.handle.cancel()
                activeRuns[key] = nil
                runOperations[key]?.task.cancel()
            }
        }
    }

    private func isRunExecuting(taskID: String) -> Bool {
        activeRuns.keys.contains(where: { $0.taskID == taskID })
            || runOperations.keys.contains(where: { $0.taskID == taskID })
    }

    private func isRunExecuting(taskID: String, agentID: String) -> Bool {
        let key = AgentRunKey(taskID: taskID, agentID: agentID)
        return activeRuns[key] != nil || runOperations[key] != nil
    }

    private func finishRunOperation(key: AgentRunKey, id: UUID) {
        guard runOperations[key]?.id == id else { return }
        runOperations[key] = nil
    }

    private func coordinateReadyTasks(generation: Int) async {
        guard generation == requestGeneration, let workspaceID,
              let workspace = activeWorkspace, workspace.projectURL == projectURL else { return }
        await coordinateBudgetAuthorizations(generation: generation,
                                             workspaceID: workspaceID,
                                             workspace: workspace)
        do {
            var cursor: (createdAt: String, taskID: String)?
            while true {
                guard !Task.isCancelled, generation == requestGeneration else { return }
                var payload: [String: Any] = ["limit": 500]
                if let cursor {
                    payload["afterCreatedAt"] = cursor.createdAt
                    payload["afterTaskId"] = cursor.taskID
                }
                let value = try await client.request(operation: "task.ready.page", workspaceID: workspaceID,
                                                     payload: payload)
                guard let object = value.objectValue,
                      let encodedTasks = object["tasks"],
                      let hasMore = object["hasMore"]?.boolValue else {
                    throw CollaborationJSONError.invalidValue
                }
                let ready = try JSONDecoder().decode([CollaborationTask].self,
                                                     from: JSONEncoder().encode(encodedTasks))
                for task in ready where task.parentID != nil && !isRunExecuting(taskID: task.id) {
                    guard !Task.isCancelled, generation == requestGeneration else { return }
                    if isShadowReview(task), !shadowReviewCanStart(task) { continue }
                    let latestRun = snapshot.runs.last(where: {
                        $0.objectValue?["taskId"]?.stringValue == task.id
                    })
                    if task.status == .collaborating,
                       latestRun?.objectValue?["status"]?.stringValue == "interrupted",
                       let runID = latestRun?.objectValue?["id"]?.stringValue {
                        retryRun(id: runID)
                        continue
                    }
                    guard task.status == .planning else { continue }
                    do {
                        guard let agent = try await recommendAgent(taskID: task.id,
                                                                   workspaceID: workspaceID) else { continue }
                        startTask(task, using: agent, in: workspace)
                    } catch {
                        errorMessage = error.localizedDescription
                        continue
                    }
                }
                guard hasMore, let last = ready.last else { break }
                cursor = (last.createdAt, last.id)
            }
        } catch {
            errorMessage = error.localizedDescription
            return
        }

        await coordinatePendingMessages(generation: generation, workspaceID: workspaceID, workspace: workspace)

        for task in snapshot.tasks where task.parentID == nil && task.status == .collaborating
            && !isRunExecuting(taskID: task.id) {
            guard let lastRun = snapshot.runs.last(where: {
                $0.objectValue?["taskId"]?.stringValue == task.id
            }), lastRun.objectValue?["status"]?.stringValue == "interrupted",
                  let runID = lastRun.objectValue?["id"]?.stringValue else { continue }
            retryRun(id: runID)
        }

        var completionCursor: (createdAt: String, taskID: String)?
        while true {
            guard !Task.isCancelled, generation == requestGeneration else { return }
            var payload: [String: Any] = ["limit": 500]
            if let completionCursor {
                payload["afterCreatedAt"] = completionCursor.createdAt
                payload["afterTaskId"] = completionCursor.taskID
            }
            let candidates: [CollaborationTask]
            do {
                let value = try await client.request(operation: "task.completion.candidates",
                                                     workspaceID: workspaceID, payload: payload)
                candidates = try JSONDecoder().decode([CollaborationTask].self,
                                                       from: JSONEncoder().encode(value))
            } catch {
                errorMessage = error.localizedDescription
                return
            }
            guard !candidates.isEmpty else { break }
            for task in candidates {
                completionCursor = (task.createdAt, task.id)
                guard !Task.isCancelled, generation == requestGeneration else { return }
                guard !isRunExecuting(taskID: task.id) else { continue }
                do {
                    let check = try await client.request(operation: "task.complete.check",
                                                         workspaceID: workspaceID,
                                                         payload: ["taskId": task.id])
                    guard check.objectValue?["canConverge"]?.boolValue == true else { continue }
                    var convergingTask = task
                    if task.status == .collaborating {
                        let value = try await client.request(operation: "task.transition",
                                                             workspaceID: workspaceID, payload: [
                            "taskId": task.id, "status": "converging",
                            "expectedRevision": task.revision,
                            "actorId": "agent-coordinator", "reason": "运行已完成，正在核对产物和子任务"
                        ])
                        convergingTask = try JSONDecoder().decode(
                            CollaborationTask.self, from: JSONEncoder().encode(value))
                    }
                    guard convergingTask.status == .converging else { continue }
                    _ = try await client.request(operation: "task.transition", workspaceID: workspaceID, payload: [
                        "taskId": task.id, "status": "completed",
                        "expectedRevision": convergingTask.revision,
                        "actorId": "agent-coordinator", "reason": "产物和子任务均已收敛"
                    ])
                } catch {
                    errorMessage = error.localizedDescription
                }
            }
            if candidates.count < 500 { break }
        }
    }

    private func coordinateBudgetAuthorizations(generation: Int, workspaceID: String,
                                                workspace: Workspace) async {
        do {
            let grants = try await client.request(operation: "budget.authorization.list",
                                                  workspaceID: workspaceID)
            for value in grants.arrayValue ?? [] {
                guard !Task.isCancelled, generation == requestGeneration,
                      let object = value.objectValue,
                      let metric = object["metric"]?.stringValue,
                      metric != "tool_calls",
                      let taskID = object["taskId"]?.stringValue,
                      let agentID = object["agentId"]?.stringValue,
                      !isRunExecuting(taskID: taskID, agentID: agentID) else { continue }
                let agent: CollaborationAgent
                do {
                    agent = try await resolveAgent(agentID: agentID, taskID: taskID, workspaceID: workspaceID)
                } catch {
                    errorMessage = error.localizedDescription
                    continue
                }
                if let runID = object["runId"]?.stringValue,
                   let run = snapshot.runs.first(where: { $0.objectValue?["id"]?.stringValue == runID }),
                   ["failed", "interrupted"].contains(run.objectValue?["status"]?.stringValue ?? "") {
                    retryRun(id: runID)
                    continue
                }
                guard let task = snapshot.tasks.first(where: { $0.id == taskID }),
                      task.status == .planning || task.status == .collaborating else { continue }
                startTask(task, using: agent, in: workspace, workspaceID: workspaceID)
            }
        } catch {
            if generation == requestGeneration { errorMessage = error.localizedDescription }
        }
    }

    private func coordinatePendingMessages(generation: Int, workspaceID: String, workspace: Workspace) async {
        var cursor: (createdAt: String, messageID: String)?
        while true {
            guard !Task.isCancelled, generation == requestGeneration else { return }
            var payload: [String: Any] = ["limit": 500]
            if let cursor {
                payload["afterCreatedAt"] = cursor.createdAt
                payload["afterMessageId"] = cursor.messageID
            }
            let messages: [CollaborationMessage]
            do {
                let value = try await client.request(operation: "message.pending",
                                                     workspaceID: workspaceID, payload: payload)
                messages = try JSONDecoder().decode([CollaborationMessage].self,
                                                     from: JSONEncoder().encode(value))
            } catch {
                errorMessage = error.localizedDescription
                return
            }
            guard !messages.isEmpty else { return }
            for message in messages {
                cursor = (message.createdAt, message.id)
                guard !Task.isCancelled, generation == requestGeneration else { return }
                let recipientIDs = Set(([message.recipientID].compactMap { $0 }) + (message.mentionedAgentIDs ?? []))
                for recipientID in recipientIDs {
                    guard !isRunExecuting(taskID: message.taskID, agentID: recipientID) else { continue }
                    do {
                        let agent = try await resolveAgent(agentID: recipientID, taskID: message.taskID,
                                                           workspaceID: workspaceID)
                        let taskValue = try await client.request(operation: "task.get", workspaceID: workspaceID,
                                                                 payload: ["taskId": message.taskID])
                        let task = try JSONDecoder().decode(CollaborationTask.self,
                                                            from: JSONEncoder().encode(taskValue))
                        guard task.status == .planning || task.status == .collaborating else { continue }
                        startTask(task, using: agent, in: workspace, workspaceID: workspaceID,
                                  incomingMessage: message)
                    } catch {
                        errorMessage = error.localizedDescription
                    }
                }
            }
            if messages.count < 500 { return }
        }
    }

    private func resolveAgent(agentID: String, taskID: String,
                              workspaceID: String) async throws -> CollaborationAgent {
        let value = try await client.request(operation: "task.agent.resolve", workspaceID: workspaceID,
                                             payload: ["taskId": taskID, "agentId": agentID, "actorId": "user"])
        return try JSONDecoder().decode(CollaborationAgent.self, from: JSONEncoder().encode(value))
    }

    private func recommendAgent(taskID: String, workspaceID: String) async throws -> CollaborationAgent? {
        let value = try await client.request(operation: "task.agent.recommend", workspaceID: workspaceID,
                                             payload: ["taskId": taskID, "actorId": "system"])
        guard let object = value.objectValue else { return nil }
        return try JSONDecoder().decode(CollaborationAgent.self,
                                        from: JSONEncoder().encode(JSONValue.object(object)))
    }

    private func isShadowReview(_ task: CollaborationTask) -> Bool {
        guard let ownerID = task.ownerAgentID,
              let agent = snapshot.agents.first(where: { $0.id == ownerID }) else { return false }
        return agent.role.localizedLowercase.contains("审查")
    }

    private func shadowReviewCanStart(_ task: CollaborationTask) -> Bool {
        guard let parentID = task.parentID,
              snapshot.artifacts.contains(where: { $0.objectValue?["taskId"]?.stringValue == parentID }),
              snapshot.runs.contains(where: {
                  $0.objectValue?["taskId"]?.stringValue == parentID
                      && $0.objectValue?["status"]?.stringValue == "completed"
              }) else { return false }
        let implementationTasks = snapshot.tasks.filter { child in
            guard child.parentID == parentID, child.id != task.id else { return false }
            return !isShadowReview(child)
        }
        return implementationTasks.allSatisfy { $0.status == .completed }
    }

    func transition(task: CollaborationTask, to status: CollaborationTaskStatus) {
        guard let workspaceID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                _ = try await client.request(operation: "task.transition", workspaceID: workspaceID, payload: [
                    "taskId": task.id, "status": status.rawValue, "expectedRevision": task.revision,
                    "actorId": "user", "reason": "用户在协作室调整状态"
                ])
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func startTask(_ task: CollaborationTask, in workspace: Workspace?) {
        guard workspaceID != nil, let workspace else {
            transition(task: task, to: .collaborating)
            return
        }
        guard let workspaceID else { return }
        let generation = requestGeneration
        Task { [weak self] in
            guard let self else { return }
            do {
                guard let agent = try await recommendAgent(taskID: task.id, workspaceID: workspaceID) else {
                    errorMessage = "请先邀请至少一个 Agent。"
                    return
                }
                guard generation == requestGeneration else { return }
                startTask(task, using: agent, in: workspace)
            } catch {
                guard generation == requestGeneration else { return }
                errorMessage = error.localizedDescription
            }
        }
    }

    func startTask(_ task: CollaborationTask, using agent: CollaborationAgent, in workspace: Workspace) {
        guard let workspaceID else { return }
        startTask(task, using: agent, in: workspace, workspaceID: workspaceID)
    }

    private func startTask(_ task: CollaborationTask, using agent: CollaborationAgent,
                           in workspace: Workspace, workspaceID: String,
                           incomingMessage: CollaborationMessage? = nil) {
        let runKey = AgentRunKey(taskID: task.id, agentID: agent.id)
        guard !isRunExecuting(taskID: task.id, agentID: agent.id) else { return }
        let operationID = UUID()
        let generation = requestGeneration
        let operation = Task { [weak self] in
            guard let self else { return }
            var runID: String?
            defer {
                finishRunOperation(key: runKey, id: operationID)
                if let incomingMessage, let runID {
                    Task { @MainActor [weak self] in
                        guard let self else { return }
                        _ = try? await self.client.request(
                            operation: "message.release", workspaceID: workspaceID,
                            payload: ["messageId": incomingMessage.id,
                                      "taskId": task.id,
                                      "agentId": agent.id,
                                      "runId": runID,
                                      "pluginId": "internal.collaboration",
                                      "capability": "message.release",
                                      "actorId": agent.id,
                                      "reason": "Agent 运行结束时消息仍未回复，重新开放"])
                    }
                }
            }
            do {
                try Task.checkCancellation()
                var taskForRun = task
                if taskForRun.worktreeEnabled && taskForRun.worktreePath == nil {
                    let root = AppDataDirectory.activeDirectory
                        .appendingPathComponent("collaboration-worktrees", isDirectory: true)
                        .appendingPathComponent(taskForRun.id, isDirectory: true)
                    try FileManager.default.createDirectory(at: root.deletingLastPathComponent(),
                                                            withIntermediateDirectories: true)
                    let value = try await client.request(operation: "task.worktree.create",
                                                         workspaceID: workspaceID, payload: [
                        "taskId": taskForRun.id, "path": root.path,
                        "expectedRevision": taskForRun.revision,
                        "actorId": "user"
                    ])
                    guard let bound = value.objectValue?["task"] else { throw CollaborationJSONError.invalidValue }
                    taskForRun = try JSONDecoder().decode(CollaborationTask.self,
                                                          from: JSONEncoder().encode(bound))
                }
                try Task.checkCancellation()
                let effectiveAgentValue = try await client.request(operation: "task.agent.resolve",
                                                                    workspaceID: workspaceID,
                                                                    payload: ["taskId": taskForRun.id,
                                                                              "agentId": agent.id,
                                                                              "actorId": "user"])
                let effectiveAgent = try JSONDecoder().decode(CollaborationAgent.self,
                                                              from: JSONEncoder().encode(effectiveAgentValue))
                let queued = try await client.request(operation: "run.start", workspaceID: workspaceID, payload: [
                    "taskId": taskForRun.id, "agentId": agent.id, "actorId": "user",
                    "input": ["objective": taskForRun.objective, "role": effectiveAgent.role,
                              "incomingMessageId": incomingMessage?.id as Any? ?? NSNull()]
                ])
                runID = queued.objectValue?["id"]?.stringValue
                if runID == nil {
                    if queued.objectValue?["blocked"]?.boolValue == true {
                        if generation == requestGeneration {
                            errorMessage = queued.objectValue?["reason"]?.stringValue ?? "预算策略阻止了新的运行。"
                            await refresh(generation: generation)
                        }
                        return
                    }
                    throw CollaborationJSONError.invalidValue
                }
                if taskForRun.status == .planning {
                    let transitioned = try await client.request(operation: "task.transition", workspaceID: workspaceID, payload: [
                        "taskId": taskForRun.id, "status": "collaborating", "expectedRevision": taskForRun.revision,
                        "actorId": "user", "reason": "已启动 Agent 会话"
                    ])
                    taskForRun = try JSONDecoder().decode(CollaborationTask.self,
                                                          from: JSONEncoder().encode(transitioned))
                }
                try Task.checkCancellation()
                let attempt = queued.objectValue?["attempt"]?.intValue ?? 0
                if let incomingMessage, let runID {
                    _ = try await client.request(operation: "message.claim", workspaceID: workspaceID,
                                                 payload: ["messageId": incomingMessage.id,
                                                           "taskId": taskForRun.id,
                                                           "agentId": agent.id,
                                                           "runId": runID,
                                                           "pluginId": "internal.collaboration",
                                                           "capability": "message.claim",
                                                           "actorId": agent.id])
                }
                try await executeRun(task: taskForRun, agent: effectiveAgent, workspaceID: workspaceID,
                                     runID: runID!, attempt: attempt, incomingMessage: incomingMessage,
                                     in: workspace)
                if generation == requestGeneration { await refresh(generation: generation) }
            } catch {
                if let runID {
                    _ = try? await client.request(operation: "run.transition", workspaceID: workspaceID, payload: [
                        "runId": runID, "status": Task.isCancelled ? "cancelled" : "failed", "actorId": agent.id,
                        "reason": error.localizedDescription
                    ])
                }
                if let active = activeRuns[runKey] { active.handle.cancel() }
                activeRuns[runKey] = nil
                guard !Task.isCancelled, generation == requestGeneration else { return }
                errorMessage = error.localizedDescription
                await refresh(generation: generation)
            }
        }
        runOperations[runKey] = (id: operationID, task: operation)
    }

    private func executeRun(task: CollaborationTask, agent: CollaborationAgent, workspaceID: String,
                            runID: String, attempt: Int, incomingMessage: CollaborationMessage? = nil,
                            resumeThreadID: String? = nil,
                            in workspace: Workspace) async throws {
        if task.worktreePath != nil {
            let verification = try await client.request(operation: "task.worktree.verify",
                                                        workspaceID: workspaceID,
                                                        payload: ["taskId": task.id])
            guard verification.objectValue?["verified"]?.boolValue == true else {
                throw CollaborationJSONError.invalidValue
            }
        }
        let effectivePolicy = try await client.request(operation: "policy.effective", workspaceID: workspaceID,
                                                       payload: ["taskId": task.id, "agentId": agent.id])
        let fileWriteMode = effectivePolicy.objectValue?["approvals"]?.objectValue?["file_write"]?.stringValue
            ?? "allow"
        try Task.checkCancellation()
        let runtimeStartedAt = Date()
        _ = try await client.request(operation: "run.transition", workspaceID: workspaceID, payload: [
            "runId": runID, "status": "running", "actorId": agent.id,
            "reason": "已开始启动原生 Agent 会话"
        ])
        try Task.checkCancellation()
        let handle = try await agentAdapter.start(task: task, agent: agent,
                                                  workspaceID: workspaceID, runID: runID,
                                                  fileWriteMode: fileWriteMode,
                                                  incomingMessage: incomingMessage,
                                                  resumeThreadID: resumeThreadID, in: workspace)
        guard !Task.isCancelled else {
            handle.cancel()
            throw CancellationError()
        }
        let runKey = AgentRunKey(taskID: task.id, agentID: agent.id)
        activeRuns[runKey] = (runID: runID, handle: handle)
        var runDidFinish = false
        defer {
            if !runDidFinish { handle.cancel() }
            activeRuns[runKey] = nil
        }
        _ = try await client.request(operation: "run.attach_session", workspaceID: workspaceID, payload: [
            "runId": runID, "threadId": handle.threadID, "actorId": handle.agentID
        ])
        let budgetMonitor = Task { [weak self] in
            await self?.monitorRunBudget(task: task, handle: handle, workspaceID: workspaceID,
                                         runID: runID, startedAt: runtimeStartedAt, workspace: workspace)
        }
        let finishedStatus = await agentAdapter.waitForCompletion(handle, in: workspace)
        budgetMonitor.cancel()
        let output = agentAdapter.finalOutput(for: handle, in: workspace) ?? ""
        let boundedOutput = String(decoding: output.utf8.prefix(180_000), as: UTF8.self)
        if let cost = agentAdapter.estimatedModelCost(for: handle, in: workspace) {
            _ = try await client.request(operation: "budget.record", workspaceID: workspaceID, payload: [
                "taskId": task.id, "runId": runID,
                "metric": "model_cost", "amount": cost, "unit": "USD",
                "source": "model_token_pricing_estimate_attempt_\(attempt)", "exact": false,
                "idempotencyKey": "model-cost-\(runID)-\(attempt)", "actorId": handle.agentID
            ])
        }
        if finishedStatus == "completed" {
            if task.kind == .formal {
                let artifactTypeValue = try await client.request(operation: "task.agent.artifact_type",
                                                                workspaceID: workspaceID,
                                                                payload: ["taskId": task.id,
                                                                          "agentId": handle.agentID,
                                                                          "actorId": "system"])
                guard let type = artifactTypeValue.stringValue else {
                    throw CollaborationJSONError.invalidValue
                }
                let artifacts = try await client.request(operation: "artifact.list", workspaceID: workspaceID,
                                                         payload: ["taskId": task.id])
                if !agentAdapter.hasArtifact(ofType: type, in: artifacts.arrayValue ?? []) {
                    guard !boundedOutput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                        throw NSError(domain: "Nullwave.Collaboration", code: 7,
                                      userInfo: [NSLocalizedDescriptionKey: "正式任务已结束，但 Agent 没有返回可提交的产物内容。"])
                    }
                    _ = try await client.request(operation: "artifact.submit", workspaceID: workspaceID, payload: [
                        "taskId": task.id,
                        "producerId": handle.agentID,
                        "artifactType": type,
                        "title": handle.role + "交付",
                        "content": boundedOutput,
                        "required": task.requiredArtifacts.contains(type),
                        "pluginId": "internal.collaboration",
                        "capability": "artifact.submit",
                        "actorId": handle.agentID
                    ])
                }
            }
        }
        let currentRuns = try await client.request(operation: "run.list", workspaceID: workspaceID,
                                                   payload: ["taskId": task.id, "limit": 5000])
        if let currentStatus = currentRuns.arrayValue?.first(where: {
            $0.objectValue?["id"]?.stringValue == runID
        })?.objectValue?["status"]?.stringValue,
           ["completed", "failed", "cancelled"].contains(currentStatus) {
            runDidFinish = true
            return
        }
        _ = try await client.request(operation: "run.transition", workspaceID: workspaceID, payload: [
            "runId": runID, "status": finishedStatus, "actorId": handle.agentID,
            "output": ["summary": boundedOutput],
            "reason": finishedStatus == "completed" ? "Agent 会话完成" : "Agent 会话结束"
        ])
        runDidFinish = true
    }

    private func monitorRunBudget(task: CollaborationTask, handle: CollaborationAgentRunHandle,
                                  workspaceID: String, runID: String, startedAt: Date,
                                  workspace: Workspace) async {
        var recordedRuntime = 0.0
        var recordedCost = 0.0
        while !Task.isCancelled {
            do { try await Task.sleep(nanoseconds: 1_000_000_000) }
            catch { return }
            guard !Task.isCancelled else { return }
            let elapsed = max(0, Date().timeIntervalSince(startedAt))
            let runtimeDelta = elapsed - recordedRuntime
            if runtimeDelta > 0.05 {
                let allowed = await authorizeLiveBudget(metric: "runtime_seconds", amount: runtimeDelta,
                                                        task: task, handle: handle,
                                                        workspaceID: workspaceID, runID: runID)
                guard allowed else { handle.cancel(); return }
                recordedRuntime = elapsed
            }
            guard let totalCost = agentAdapter.estimatedModelCost(for: handle,
                                                                 in: workspace) else {
                continue
            }
            let costDelta = totalCost - recordedCost
            if costDelta > 0.000_001 {
                let allowed = await authorizeLiveBudget(metric: "model_cost", amount: costDelta,
                                                        task: task, handle: handle,
                                                        workspaceID: workspaceID, runID: runID)
                guard allowed else { handle.cancel(); return }
                recordedCost = totalCost
            }
        }
    }

    private func authorizeLiveBudget(metric: String, amount: Double, task: CollaborationTask,
                                     handle: CollaborationAgentRunHandle, workspaceID: String,
                                     runID: String) async -> Bool {
        do {
            let response = try await client.request(operation: "budget.authorize", workspaceID: workspaceID,
                                                    payload: liveBudgetPayload(metric: metric, amount: amount,
                                                                               task: task, handle: handle,
                                                                               runID: runID))
            let decision = response.objectValue?["decision"]?.stringValue
            if decision == "needs_approval" {
                errorMessage = "\(metric)预算已到上限，当前运行已停止。批准后可从运行记录重试。"
                return false
            }
            guard decision == "allow" else {
                errorMessage = response.objectValue?["reason"]?.stringValue ?? "预算策略已停止当前运行。"
                return false
            }
            return true
        } catch {
            if !Task.isCancelled { errorMessage = error.localizedDescription }
            return false
        }
    }

    private func liveBudgetPayload(metric: String, amount: Double, task: CollaborationTask,
                                   handle: CollaborationAgentRunHandle, runID: String) -> [String: Any] {
        ["taskId": task.id, "runId": runID, "agentId": handle.agentID,
         "metric": metric, "amount": amount, "waitForApproval": false, "actorId": handle.agentID]
    }

    func cancelTask(_ task: CollaborationTask) {
        guard let workspaceID else { return }
        let operations = runOperations.filter { $0.key.taskID == task.id }
        for operation in operations.values { operation.task.cancel() }
        let active = activeRuns.filter { $0.key.taskID == task.id }
        for run in active.values { run.handle.cancel() }
        Task { [weak self] in
            guard let self else { return }
            do {
                for run in active.values {
                    _ = try await client.request(operation: "run.cancel", workspaceID: workspaceID, payload: [
                        "runId": run.runID, "actorId": "user", "reason": "用户取消运行"
                    ])
                }
                _ = try await client.request(operation: "task.cancel", workspaceID: workspaceID, payload: [
                    "taskId": task.id, "actorId": "user", "reason": "用户取消任务"
                ])
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func pauseTask(_ task: CollaborationTask) {
        guard let workspaceID else { return }
        let operations = runOperations.filter { $0.key.taskID == task.id }
        for operation in operations.values { operation.task.cancel() }
        let active = activeRuns.filter { $0.key.taskID == task.id }
        for run in active.values { run.handle.cancel() }
        Task { [weak self] in
            guard let self else { return }
            do {
                for run in active.values {
                    _ = try await client.request(operation: "run.cancel", workspaceID: workspaceID, payload: [
                        "runId": run.runID, "actorId": "user", "reason": "任务暂停"
                    ])
                }
                _ = try await client.request(operation: "task.pause", workspaceID: workspaceID, payload: [
                    "taskId": task.id, "actorId": "user", "reason": "用户暂停任务"
                ])
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func resumeTask(_ task: CollaborationTask) {
        guard let workspaceID, let workspace = activeWorkspace else { return }
        let generation = requestGeneration
        Task { [weak self] in
            guard let self else { return }
            do {
                guard let agent = try await recommendAgent(taskID: task.id, workspaceID: workspaceID) else {
                    errorMessage = "请先邀请至少一个 Agent。"
                    return
                }
                let value = try await client.request(operation: "task.resume", workspaceID: workspaceID, payload: [
                    "taskId": task.id, "actorId": "user", "reason": "用户恢复任务"
                ])
                let resumed = try JSONDecoder().decode(CollaborationTask.self,
                                                       from: JSONEncoder().encode(value))
                startTask(resumed, using: agent, in: workspace, workspaceID: workspaceID)
                if generation == requestGeneration { await refresh(generation: generation) }
            } catch {
                if generation == requestGeneration { errorMessage = error.localizedDescription }
            }
        }
    }

    func retryRun(id: String) {
        guard let workspaceID, let workspace = activeWorkspace,
              let run = snapshot.runs.first(where: { $0.objectValue?["id"]?.stringValue == id }),
              let taskID = run.objectValue?["taskId"]?.stringValue,
              snapshot.tasks.contains(where: { $0.id == taskID }),
              let agentID = run.objectValue?["agentId"]?.stringValue else {
            errorMessage = "当前任务或运行记录不可用，无法重试。"
            return
        }
        let runKey = AgentRunKey(taskID: taskID, agentID: agentID)
        guard !isRunExecuting(taskID: taskID, agentID: agentID) else { return }
        let operationID = UUID()
        let generation = requestGeneration
        let operation = Task { [weak self] in
            guard let self else { return }
            var runID: String?
            defer { finishRunOperation(key: runKey, id: operationID) }
            do {
                try Task.checkCancellation()
                let retried = try await client.request(operation: "run.retry", workspaceID: workspaceID, payload: [
                    "runId": id, "actorId": "user", "reason": "用户请求重试"
                ])
                if retried.objectValue?["blocked"]?.boolValue == true {
                    if generation == requestGeneration {
                        errorMessage = retried.objectValue?["reason"]?.stringValue ?? "预算策略阻止了重试。"
                        await refresh(generation: generation)
                    }
                    return
                }
                guard retried.objectValue?["status"]?.stringValue == "queued" else {
                    throw CollaborationJSONError.invalidValue
                }
                runID = retried.objectValue?["id"]?.stringValue
                guard let queuedRunID = runID else { throw CollaborationJSONError.invalidValue }
                try Task.checkCancellation()
                let latestValue = try await client.request(operation: "task.get", workspaceID: workspaceID,
                                                           payload: ["taskId": taskID])
                var taskForRun = try JSONDecoder().decode(CollaborationTask.self,
                                                          from: JSONEncoder().encode(latestValue))
                if taskForRun.status != .collaborating {
                    let resumed = try await client.request(operation: "task.transition", workspaceID: workspaceID, payload: [
                        "taskId": taskID, "status": "collaborating", "expectedRevision": taskForRun.revision,
                        "actorId": "user", "reason": "用户重新启动失败的 Agent 运行"
                    ])
                    taskForRun = try JSONDecoder().decode(CollaborationTask.self,
                                                          from: JSONEncoder().encode(resumed))
                }
                try Task.checkCancellation()
                let resumeThreadID = run.objectValue?[
                    "input"
                ]?.objectValue?["sessionThreadId"]?.stringValue
                let agent = try await resolveAgent(agentID: agentID, taskID: taskID, workspaceID: workspaceID)
                try await executeRun(task: taskForRun, agent: agent, workspaceID: workspaceID, runID: queuedRunID,
                                     attempt: retried.objectValue?["attempt"]?.intValue ?? 0,
                                     resumeThreadID: resumeThreadID,
                                     in: workspace)
                if generation == requestGeneration { await refresh(generation: generation) }
            } catch {
                if let runID {
                    _ = try? await client.request(operation: "run.transition", workspaceID: workspaceID, payload: [
                        "runId": runID, "status": Task.isCancelled ? "cancelled" : "failed",
                        "actorId": agentID, "reason": error.localizedDescription
                    ])
                }
                if let active = activeRuns[runKey] { active.handle.cancel() }
                activeRuns[runKey] = nil
                if !Task.isCancelled, generation == requestGeneration {
                    errorMessage = error.localizedDescription
                    await refresh(generation: generation)
                }
            }
        }
        runOperations[runKey] = (id: operationID, task: operation)
    }

    func resolveApproval(id: String, status: String, response: String? = nil) {
        guard let workspaceID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                var payload: [String: Any] = ["approvalId": id, "status": status, "actorId": "user"]
                if let response { payload["response"] = response }
                _ = try await client.request(operation: "approval.resolve", workspaceID: workspaceID, payload: payload)
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func reviewArtifact(id: String, version: Int, result: String, comment: String = "") {
        guard let workspaceID,
              let artifact = snapshot.artifacts.first(where: { $0.objectValue?["id"]?.stringValue == id })?.objectValue,
              let taskID = artifact["taskId"]?.stringValue else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                _ = try await client.request(operation: "artifact.review", workspaceID: workspaceID, payload: [
                    "artifactId": id, "version": version, "result": result,
                    "reviewerId": "user", "actorId": "user", "comment": comment
                ])
                if result == "changes_requested" || result == "rejected" {
                    let task = snapshot.tasks.first(where: { $0.id == taskID })
                    let producerID = artifact["producerId"]?.stringValue
                    let recipientID = producerID.flatMap { producer in
                        self.snapshot.agents.contains(where: { $0.id == producer }) ? producer : nil
                    } ?? task?.ownerAgentID
                    if let recipientID, self.snapshot.agents.contains(where: { $0.id == recipientID }) {
                        let title = artifact["title"]?.stringValue ?? "未命名产物"
                        let reviewLabel = result == "rejected" ? "拒绝" : "要求修改"
                        let feedback = comment.trimmingCharacters(in: .whitespacesAndNewlines)
                        _ = try await client.request(operation: "message.create", workspaceID: workspaceID, payload: [
                            "taskId": taskID,
                            "senderId": "user",
                            "recipientId": recipientID,
                            "messageType": "review",
                            "content": "产物「\(title)」v\(version)评审结果：\(reviewLabel)。\n\(feedback)",
                            "expectedAction": "请根据评审意见修订同一产物，并使用 revise_collaboration_artifact 创建新版本。",
                            "priority": "high",
                            "evidence": ["artifactId": id, "version": version, "result": result],
                            "actorId": "user"
                        ])
                    }
                }
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func resolveMemory(id: String, status: String) {
        guard let workspaceID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                _ = try await client.request(operation: "memory.resolve", workspaceID: workspaceID, payload: [
                    "proposalId": id, "status": status, "actorId": "user"
                ])
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func revokeMemory(id: String) {
        guard let workspaceID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                _ = try await client.request(operation: "memory.revoke", workspaceID: workspaceID, payload: [
                    "memoryId": id, "actorId": "user"
                ])
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func upsertPlugin(id: String, name: String, version: String, capabilities: [String]) {
        guard let workspaceID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                let manifest: [String: Any] = [
                    "id": id, "name": name, "version": version,
                    "minProtocolVersion": 1, "maxProtocolVersion": 1,
                    "capabilities": capabilities, "dependencies": []
                ]
                _ = try await client.request(operation: "plugin.upsert", workspaceID: workspaceID,
                                             payload: ["manifest": manifest, "enabled": false, "actorId": "user"])
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func setPluginEnabled(id: String, enabled: Bool) {
        guard let workspaceID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                _ = try await client.request(operation: "plugin.set_enabled", workspaceID: workspaceID,
                                             payload: ["pluginId": id, "enabled": enabled, "actorId": "user"])
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func rollbackPlugin(id: String, version: String? = nil) {
        guard let workspaceID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                var payload: [String: Any] = ["pluginId": id, "actorId": "user"]
                if let version { payload["version"] = version }
                _ = try await client.request(operation: "plugin.rollback", workspaceID: workspaceID, payload: payload)
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func configureTaskPlugin(id: String, enabled: Bool, capabilities: [String]) {
        guard let workspaceID, let taskID = selectedTaskID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                _ = try await client.request(operation: "plugin.task.configure", workspaceID: workspaceID,
                                             payload: ["taskId": taskID, "pluginId": id,
                                                       "enabled": enabled, "capabilities": capabilities,
                                                       "actorId": "user"])
                guard taskID == selectedTaskID else { return }
                await refresh()
            } catch {
                guard taskID == selectedTaskID else { return }
                errorMessage = error.localizedDescription
                if let pluginValue = try? await client.request(operation: "plugin.list", workspaceID: workspaceID,
                                                               payload: ["taskId": taskID]),
                   selectedTaskID == taskID,
                   let pluginItems = pluginValue.arrayValue {
                    plugins = pluginItems
                }
            }
        }
    }

    func saveGlobalPolicy(values: [String: Any]) {
        guard let workspaceID else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                _ = try await client.request(operation: "policy.set", workspaceID: workspaceID,
                                             payload: ["values": values, "actorId": "user"])
                await refresh()
            } catch { errorMessage = error.localizedDescription }
        }
    }

    func externalSnapshot(for projectURL: URL) async throws -> (workspaceID: String, snapshot: JSONValue) {
        let workspaceID = try await ensureExternalWorkspace(projectURL)
        let snapshot = try await client.request(operation: "collaboration.snapshot", workspaceID: workspaceID,
                                                payload: ["limit": 500, "eventLimit": 100, "approvalStatus": "pending"])
        return (workspaceID, snapshot)
    }

    func resolveExternalApproval(projectURL: URL, approvalID: String, action: String,
                                 subject: String, nonce: String, content: String = "") async throws -> JSONValue {
        let (workspaceID, snapshot) = try await externalSnapshot(for: projectURL)
        guard let approvals = snapshot.objectValue?["approvals"]?.arrayValue,
              let approval = approvals.first(where: { $0.objectValue?["id"]?.stringValue == approvalID }),
              let taskID = approval.objectValue?["taskId"]?.stringValue else {
            throw NSError(domain: "Nullwave.Collaboration", code: 404,
                          userInfo: [NSLocalizedDescriptionKey: "找不到待处理的协作审批，或审批已被处理。"])
        }
        let now = Int64(Date().timeIntervalSince1970)
        let authorization = try CollaborationCoreClient.externalAuthorization(
            source: "wechat", subject: subject, scopes: ["approval"], issuedAt: now,
            expiresAt: now + 300, nonce: nonce, action: action, workspaceID: workspaceID,
            taskID: taskID, runID: approval.objectValue?["runId"]?.stringValue,
            approvalID: approvalID, content: content)
        var payload: [String: Any] = [
            "source": "wechat", "nonce": nonce, "action": action,
            "taskId": taskID, "approvalId": approvalID, "content": content,
            "authorization": authorization
        ]
        if let runID = approval.objectValue?["runId"]?.stringValue { payload["runId"] = runID }
        return try await client.request(operation: "external.event", workspaceID: workspaceID, payload: payload)
    }

    private func ensureExternalWorkspace(_ projectURL: URL) async throws -> String {
        let project = projectURL.standardizedFileURL.resolvingSymlinksInPath()
        let database = AppDataDirectory.collaborationDatabaseURL
        client.configure(storeURL: database)
        try client.start(storeURL: database)
        let result = try await client.request(operation: "workspace.ensure", projectPath: project.path)
        guard let id = result.objectValue?["workspaceId"]?.stringValue else {
            throw CollaborationJSONError.invalidValue
        }
        return id
    }

    private static func globalPolicyValues() -> [String: Any] {
        let defaults = UserDefaults.standard
        func mode(_ key: String, fallback: String) -> String {
            defaults.string(forKey: "nullwave.collaboration.approval.\(key)") ?? fallback
        }
        func limit(_ key: String) -> Any {
            guard let text = defaults.string(forKey: "nullwave.collaboration.budget.\(key)"),
                  !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                  let value = Double(text), value.isFinite, value >= 0 else { return NSNull() }
            return value
        }
        return [
            "completion": [
                "userConfirmation": defaults.object(forKey: "nullwave.collaboration.finalConfirmation") as? Bool ?? true,
                "lowRiskAutoComplete": defaults.object(forKey: "nullwave.collaboration.autoComplete") as? Bool ?? false
            ],
            "approvals": [
                "file_write": mode("file_write", fallback: "allow"),
                "command": mode("command", fallback: "approval"),
                "network": mode("network", fallback: "approval"),
                "credential": mode("credential", fallback: "approval"),
                "external_channel": mode("external_channel", fallback: "approval"),
                "publish": mode("publish", fallback: "approval"),
                "delete": mode("delete", fallback: "approval"),
                "budget": mode("budget", fallback: "approval"),
                "conflict": mode("conflict", fallback: "approval"),
                "final_confirmation": (defaults.object(forKey: "nullwave.collaboration.finalConfirmation") as? Bool ?? true) ? "approval" : "allow"
            ],
            "shadowReview": [
                "security": defaults.object(forKey: "nullwave.collaboration.shadowReview") as? Bool ?? true,
                "release": defaults.object(forKey: "nullwave.collaboration.shadowReview") as? Bool ?? true
            ],
            "budget": [
                "modelCost": limit("modelCost"),
                "requestCount": limit("requestCount"),
                "runtimeSeconds": limit("runtimeSeconds"),
                "concurrency": limit("concurrency"),
                "toolCalls": limit("toolCalls"),
                "onLimit": defaults.string(forKey: "nullwave.collaboration.budget.onLimit") ?? "approval"
            ]
        ]
    }

    private func decodeSnapshot(_ value: JSONValue) throws -> CollaborationSnapshot {
        guard let object = value.objectValue else { throw CollaborationJSONError.invalidValue }
        let decoder = JSONDecoder()
        func decode<T: Decodable>(_ key: String, as type: T.Type) throws -> T {
            guard let value = object[key] else { throw CollaborationJSONError.invalidValue }
            return try decoder.decode(T.self, from: JSONEncoder().encode(value))
        }
        var result = CollaborationSnapshot()
        if let workspace = object["workspace"] { result.workspace = try decoder.decode(CollaborationWorkspace.self, from: JSONEncoder().encode(workspace)) }
        result.tasks = (try? decode("tasks", as: [CollaborationTask].self)) ?? []
        result.agents = (try? decode("agents", as: [CollaborationAgent].self)) ?? []
        result.agentTemplates = (try? decode("agentTemplates", as: [CollaborationAgentTemplate].self)) ?? []
        result.taskAgentProfiles = (try? decode("taskAgentProfiles", as: [CollaborationAgentProfile].self)) ?? []
        result.relations = object["relations"]?.arrayValue ?? []
        result.messages = object["messages"]?.arrayValue ?? []
        result.artifacts = object["artifacts"]?.arrayValue ?? []
        result.approvals = object["approvals"]?.arrayValue ?? []
        result.runs = object["runs"]?.arrayValue ?? []
        result.memories = object["memories"]?.arrayValue ?? []
        result.longTermMemories = object["longTermMemories"]?.arrayValue ?? []
        result.events = object["events"]?.arrayValue ?? []
        result.usage = object["usage"]?.arrayValue ?? []
        return result
    }
}
