import Foundation
import Combine

struct SavedProject: Codable, Equatable {
    var path: String
    var threads: [String]
    var selectedThread: String?
    var terminals: [SavedTerminal]?
    var selectedTerminal: UUID?
    var tabOrder: [String]?
    var sidebarOrder: [String]?
    // Only complete, project-filtered thread/list results belong in this snapshot.
    var historyIndex: [SessionThread]?
    var historyHome: String?
    var historyStamp: CodexHistoryStamp?
    var assignedThreads: [SessionThread]?
    var movedThreadIDs: [String]?
    var dismissedThreads: [String]?
    var archivedThreads: [String]?
    var archivedSessionEntries: [SessionThread]?
    var archivedTerminals: [SavedTerminal]?
}

struct SavedTerminal: Codable, Equatable {
    enum Presentation: String, Codable { case console, transcript }

    let id: UUID
    let tool: WorkbenchTool
    let name: String?
    var sessionID: String? = nil
    var presentation: Presentation? = nil
    var codexSessionID: String? = nil
    var antigravitySessionID: String? = nil
    var kimiSessionID: String? = nil
}

struct SavedShelf: Codable, Equatable {
    var projects: [SavedProject]
    var selectedProject: String?
    var archivedProjects: [SavedProject]? = nil
}

struct SessionStatusCounts: Equatable {
    var total = 0
    var running = 0
    var needsAttention = 0
    var failed = 0
    var unreadCompleted = 0

    var actionable: Int { needsAttention + failed + unreadCompleted }

    var accessibilityText: String {
        "\(total) 个会话，\(running) 个执行中，\(needsAttention) 个待处理，\(failed) 个出错，\(unreadCompleted) 个新完成"
    }
}

private struct SessionStatusSnapshot {
    let phase: SessionPhase
}

/// Owns the workspaces for one window. Activating a project only changes the
/// visible selection; its sessions and transports belong to the workspace.
@MainActor
final class ProjectShelf: ObservableObject {
    @Published private(set) var projects: [Workspace] = []
    @Published private(set) var archivedProjects: [SavedProject] = []
    @Published private(set) var unreadCompletedSessionIDs = Set<String>()
    @Published private var selected: Workspace?
    @Published private var branches: [ObjectIdentifier: String] = [:]
    private let empty = Workspace()
    private var observers: [ObjectIdentifier: AnyCancellable] = [:]
    private var pendingBranches: [ObjectIdentifier: Task<Void, Never>] = [:]
    private var sessionStatusSnapshots: [String: SessionStatusSnapshot] = [:]

    var current: Workspace { selected ?? empty }

    var sessionStatusCounts: SessionStatusCounts {
        let slots = projects.flatMap(\.slots)
        return SessionStatusCounts(total: slots.count,
                                   running: slots.filter { $0.phase == .running }.count,
                                   needsAttention: slots.filter { $0.attention != nil }.count,
                                   failed: slots.filter { $0.phase == .failed }.count,
                                   unreadCompleted: unreadCompletedSessionIDs.count)
    }

    func markCompletionSeen(_ slot: WorkspaceSlot, in workspace: Workspace) {
        var unread = unreadCompletedSessionIDs
        guard unread.remove(Self.sessionStatusKey(slot, in: workspace)) != nil else { return }
        unreadCompletedSessionIDs = unread
    }

    func isCompletionUnread(_ slot: WorkspaceSlot, in workspace: Workspace) -> Bool {
        unreadCompletedSessionIDs.contains(Self.sessionStatusKey(slot, in: workspace))
    }

    private static func sessionStatusKey(_ slot: WorkspaceSlot, in workspace: Workspace) -> String {
        (workspace.projectURL?.path ?? "") + "\n" + slot.sidebarID
    }

    private func refreshSessionStatus(for workspace: Workspace, detectCompletions: Bool = true) {
        let prefix = (workspace.projectURL?.path ?? "") + "\n"
        let slots = workspace.slots
        let currentKeys = Set(slots.map { Self.sessionStatusKey($0, in: workspace) })
        sessionStatusSnapshots = sessionStatusSnapshots.filter { !($0.key.hasPrefix(prefix) && !currentKeys.contains($0.key)) }
        var unread = unreadCompletedSessionIDs.filter { !$0.hasPrefix(prefix) || currentKeys.contains($0) }

        for slot in slots {
            let key = Self.sessionStatusKey(slot, in: workspace)
            let snapshot = SessionStatusSnapshot(phase: slot.phase)
            if detectCompletions, let previous = sessionStatusSnapshots[key],
               previous.phase == .running, slot.isCompleted,
               current !== workspace || workspace.selectedID != slot.id {
                unread.insert(key)
            }
            if slot.phase == .running || slot.phase == .failed || slot.attention != nil {
                unread.remove(key)
            }
            sessionStatusSnapshots[key] = snapshot
        }
        if unread != unreadCompletedSessionIDs { unreadCompletedSessionIDs = unread }
    }

    private static let saveKey = "oneWorkspace.v1"
    private static let archiveSaveKey = "oneArchivedProjects.v1"

    var snapshot: SavedShelf {
        SavedShelf(projects: projects.compactMap(\.savedProject), selectedProject: selected?.projectURL?.path,
                   archivedProjects: archivedProjects.isEmpty ? nil : archivedProjects)
    }

    func save(enabled: Bool, defaults: UserDefaults = .standard) {
        if let archiveData = try? JSONEncoder().encode(archivedProjects) {
            saveData(archiveData, fileName: "archived-projects.json", key: Self.archiveSaveKey, defaults: defaults)
        }
        guard enabled, let data = try? JSONEncoder().encode(snapshot) else { return }
        saveData(data, fileName: "workspaces.json", key: Self.saveKey, defaults: defaults)
    }

    func launch(explicitDirectory: URL?, restoreEnabled: Bool, defaults: UserDefaults = .standard) {
        var storedShelf = loadData(fileName: "workspaces.json", key: Self.saveKey, defaults: defaults)
            .flatMap { try? JSONDecoder().decode(SavedShelf.self, from: $0) }
        let savedArchives = loadData(fileName: "archived-projects.json", key: Self.archiveSaveKey, defaults: defaults)
            .flatMap { try? JSONDecoder().decode([SavedProject].self, from: $0) }
        var previous: SavedShelf?
        if restoreEnabled {
            if let storedShelf {
                previous = storedShelf
            } else if defaults === UserDefaults.standard, Bundle.main.bundleIdentifier == "local.nullwave.desktop",
                      let old = defaults.persistentDomain(forName: "local.codexworkbench.desktop"),
                      let data = old[Self.saveKey] as? Data,
                      let migrated = try? JSONDecoder().decode(SavedShelf.self, from: data) {
                previous = migrated
                storedShelf = migrated
                defaults.set(data, forKey: Self.saveKey)
            } else if let path = defaults.string(forKey: "lastProjectPath"), !path.isEmpty {
                let thread = defaults.string(forKey: "lastThreadID").flatMap { $0.isEmpty ? nil : $0 }
                let legacy = SavedProject(path: path, threads: thread.map { [$0] } ?? [], selectedThread: thread)
                previous = SavedShelf(projects: [legacy], selectedProject: path)
            }
        }
        if let savedArchives {
            archivedProjects = savedArchives
        } else {
            archivedProjects = previous?.archivedProjects ?? storedShelf?.archivedProjects ?? []
        }
        func normalized(_ path: String) -> URL {
            URL(fileURLWithPath: path, isDirectory: true).standardizedFileURL.resolvingSymlinksInPath()
        }
        // Inspect once, before launching any project's app-server can change the store.
        let stamp = previous == nil ? nil : CodexHistoryStamp.current()
        if let url = explicitDirectory {
            open(url)
            if restoreEnabled,
               let workspace = selected,
               let saved = previous?.projects.first(where: { normalized($0.path) == workspace.projectURL }) {
                workspace.prepareRestoration(saved, stamp: stamp)
            }
            return
        }
        guard restoreEnabled, let previous else { return }
        for saved in previous.projects {
            let url = normalized(saved.path)
            guard !projects.contains(where: { $0.projectURL == url }) else { continue }
            open(url)
            if current.projectURL == url { current.prepareRestoration(saved, stamp: stamp) }
        }
        if let path = previous.selectedProject,
           let target = projects.first(where: { $0.projectURL == normalized(path) }) {
            activate(target)
        }
    }

    private func loadData(fileName: String, key: String, defaults: UserDefaults) -> Data? {
        guard defaults === UserDefaults.standard else { return defaults.data(forKey: key) }
        return try? AppDataDirectory.readData(fileName: fileName, legacyKey: key, defaults: defaults)
    }

    private func saveData(_ data: Data, fileName: String, key: String, defaults: UserDefaults) {
        guard defaults === UserDefaults.standard else {
            defaults.set(data, forKey: key)
            return
        }
        do {
            try AppDataDirectory.writeData(data, fileName: fileName, legacyKey: key, defaults: defaults)
        } catch {
            NSLog("Could not save Nullwave data %@: %@", fileName, error.localizedDescription)
        }
    }

    func open(_ url: URL, select: Bool = true) {
        let directory = url.standardizedFileURL.resolvingSymlinksInPath()
        var isDirectory: ObjCBool = false
        guard directory.isFileURL, FileManager.default.fileExists(atPath: directory.path, isDirectory: &isDirectory),
              isDirectory.boolValue else { return }
        if let existing = projects.first(where: { $0.projectURL?.path == directory.path }) {
            if select { activate(existing) }
            if !existing.canOpenThread && existing.canChangeProject {
                existing.openProject(directory)
            } else {
                existing.refreshHistory()
            }
            return
        }
        let workspace = Workspace()
        workspace.openProject(directory)
        let id = ObjectIdentifier(workspace)
        observers[id] = workspace.objectWillChange.sink { [weak self, weak workspace] _ in
            if let workspace { self?.refreshSessionStatus(for: workspace) }
            self?.objectWillChange.send()
        }
        projects.append(workspace)
        refreshSessionStatus(for: workspace, detectCompletions: false)
        if select { activate(workspace) }
    }

    func activate(_ workspace: Workspace) {
        guard projects.contains(where: { $0 === workspace }) else { return }
        if selected !== workspace {
            selected?.setCurrentProject(false)
            selected = workspace
            workspace.setCurrentProject(true)
            refreshBranch(for: workspace)
        }
    }

    @discardableResult
    func moveSavedThread(_ id: String, fromProjectPath: String, to destination: Workspace,
                         relativeTo targetID: String? = nil, before: Bool = false) -> Bool {
        guard let source = projects.first(where: { $0.projectURL?.path == fromProjectPath }),
              source !== destination,
              projects.contains(where: { $0 === destination }) else { return false }
        let entries = destination.sidebarEntries
        if let targetID, entries?.contains(where: { $0.id == targetID }) != true { return false }
        guard entries?.contains(where: { $0.id == id }) != true,
              source.sidebarEntries?.contains(where: { entry in
                  guard entry.id == id else { return false }
                  if case .saved = entry { return true }
                  return false
              }) == true,
              let row = source.removeSavedThreadForMove(id) else { return false }
        destination.acceptMovedThread(row, relativeTo: targetID, before: before)
        objectWillChange.send()
        return true
    }

    func branch(for workspace: Workspace) -> String? { branches[ObjectIdentifier(workspace)] }

    func refreshBranches() {
        for workspace in projects { refreshBranch(for: workspace) }
    }

    func refreshBranch(for workspace: Workspace) {
        guard let directory = workspace.projectURL, projects.contains(where: { $0 === workspace }) else { return }
        let id = ObjectIdentifier(workspace)
        pendingBranches[id]?.cancel()
        pendingBranches[id] = Task { [weak self, weak workspace] in
            let name = await branchName(at: directory)
            guard !Task.isCancelled, let self, workspace?.projectURL == directory else { return }
            if self.branches[id] != name { self.branches[id] = name }
            self.pendingBranches[id] = nil
        }
    }

    func archive(_ workspace: Workspace) {
        guard let saved = workspace.savedProject else { return }
        if let index = archivedProjects.firstIndex(where: { $0.path == saved.path }) {
            archivedProjects[index] = saved
        } else {
            archivedProjects.append(saved)
        }
        let wasSelected = selected === workspace
        workspace.closeForArchiving()
        let prefix = (workspace.projectURL?.path ?? "") + "\n"
        unreadCompletedSessionIDs = unreadCompletedSessionIDs.filter { !$0.hasPrefix(prefix) }
        sessionStatusSnapshots = sessionStatusSnapshots.filter { !$0.key.hasPrefix(prefix) }
        projects.removeAll { $0 === workspace }
        observers[ObjectIdentifier(workspace)] = nil
        branches[ObjectIdentifier(workspace)] = nil
        pendingBranches[ObjectIdentifier(workspace)]?.cancel()
        pendingBranches[ObjectIdentifier(workspace)] = nil
        if wasSelected {
            selected?.setCurrentProject(false)
            selected = projects.first
            selected?.setCurrentProject(true)
        }
        objectWillChange.send()
    }

    func restoreArchivedProject(_ saved: SavedProject) {
        let url = URL(fileURLWithPath: saved.path, isDirectory: true).standardizedFileURL.resolvingSymlinksInPath()
        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory), isDirectory.boolValue else { return }
        archivedProjects.removeAll { $0.path == saved.path }
        open(url)
        if let workspace = selected { workspace.prepareRestoration(saved, stamp: CodexHistoryStamp.current()) }
    }

    /// Permanently removes an archived project record from the workbench.
    /// The project directory and its source files remain on disk.
    func permanentlyDeleteArchivedProject(_ saved: SavedProject) {
        let before = archivedProjects.count
        archivedProjects.removeAll { $0.path == saved.path }
        guard archivedProjects.count != before else { return }
        objectWillChange.send()
    }

    /// Removes one archived session from a project that is itself already archived.
    /// The local archive row disappears immediately. A short lived native Codex
    /// connection then attempts to remove the server-side thread as well.
    func permanentlyDeleteArchivedThread(_ thread: SessionThread, from saved: SavedProject,
                                         completion: @escaping (String?) -> Void = { _ in }) {
        if let owner = projects.first(where: { $0.projectURL?.path == saved.path }) {
            owner.permanentlyDeleteArchivedThread(thread.id) { [weak self] problem in
                if problem == nil { self?.objectWillChange.send() }
                completion(problem)
            }
            return
        }
        guard let index = archivedProjects.firstIndex(where: { $0.path == saved.path }) else {
            completion("归档项目不存在")
            return
        }
        let url = URL(fileURLWithPath: saved.path, isDirectory: true).standardizedFileURL.resolvingSymlinksInPath()
        var isDirectory: ObjCBool = false
        purgeArchivedThread(thread, at: index)
        guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory), isDirectory.boolValue else {
            completion(nil)
            return
        }

        let client = Session()
        client.openProject(url)
        let deadline = ProcessInfo.processInfo.systemUptime + 5
        func finishRemote(_ problem: String?) {
            client.close(force: true)
            if let problem {
                completion("已移除归档记录，但 Codex 原始会话未能同步删除：" + problem)
            } else {
                completion(nil)
            }
        }
        Task { @MainActor in
            while !Task.isCancelled {
                if client.canReadHistory {
                    client.deleteThreadFromHistory(thread.id, completion: finishRemote)
                    return
                }
                if client.phase == .failed || ProcessInfo.processInfo.systemUptime >= deadline {
                    finishRemote(client.errorMessage ?? "Codex 连接不可用")
                    return
                }
                try? await Task.sleep(nanoseconds: 80_000_000)
            }
        }
    }

    private func purgeArchivedThread(_ thread: SessionThread, at index: Int) {
        guard archivedProjects.indices.contains(index) else { return }
        var project = archivedProjects[index]
        project.archivedThreads?.removeAll { $0 == thread.id }
        project.archivedSessionEntries?.removeAll { $0.id == thread.id }
        var dismissed = Set(project.dismissedThreads ?? [])
        dismissed.insert(thread.id)
        project.dismissedThreads = dismissed.sorted()
        project.threads.removeAll { $0 == thread.id }
        project.historyIndex?.removeAll { $0.id == thread.id }
        project.sidebarOrder?.removeAll { $0 == thread.id }
        if project.selectedThread == thread.id { project.selectedThread = nil }
        archivedProjects[index] = project
        objectWillChange.send()
    }

    /// Removes one archived terminal from a project archive or an open workspace.
    func permanentlyDeleteArchivedTerminal(_ terminal: SavedTerminal, from saved: SavedProject) {
        if let owner = projects.first(where: { $0.projectURL?.path == saved.path }) {
            owner.permanentlyDeleteArchivedTerminal(terminal)
            objectWillChange.send()
            return
        }
        guard let index = archivedProjects.firstIndex(where: { $0.path == saved.path }) else { return }
        var project = archivedProjects[index]
        project.archivedTerminals?.removeAll { $0 == terminal }
        project.terminals?.removeAll { $0 == terminal }
        if project.selectedTerminal == terminal.id { project.selectedTerminal = nil }
        archivedProjects[index] = project
        objectWillChange.send()
    }

    deinit { pendingBranches.values.forEach { $0.cancel() } }
}
