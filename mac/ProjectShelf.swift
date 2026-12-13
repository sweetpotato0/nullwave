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
}

struct SavedShelf: Codable, Equatable {
    var projects: [SavedProject]
    var selectedProject: String?
    var archivedProjects: [SavedProject]? = nil
}

/// Owns the workspaces for one window. Activating a project only changes the
/// visible selection; its sessions and transports belong to the workspace.
@MainActor
final class ProjectShelf: ObservableObject {
    @Published private(set) var projects: [Workspace] = []
    @Published private(set) var archivedProjects: [SavedProject] = []
    @Published private var selected: Workspace?
    @Published private var branches: [ObjectIdentifier: String] = [:]
    private let empty = Workspace()
    private var observers: [ObjectIdentifier: AnyCancellable] = [:]
    private var pendingBranches: [ObjectIdentifier: Task<Void, Never>] = [:]

    var current: Workspace { selected ?? empty }

    private static let saveKey = "oneWorkspace.v1"
    private static let archiveSaveKey = "oneArchivedProjects.v1"

    var snapshot: SavedShelf {
        SavedShelf(projects: projects.compactMap(\.savedProject), selectedProject: selected?.projectURL?.path,
                   archivedProjects: archivedProjects.isEmpty ? nil : archivedProjects)
    }

    func save(enabled: Bool, defaults: UserDefaults = .standard) {
        if let archiveData = try? JSONEncoder().encode(archivedProjects) {
            defaults.set(archiveData, forKey: Self.archiveSaveKey)
        }
        guard enabled, let data = try? JSONEncoder().encode(snapshot) else { return }
        defaults.set(data, forKey: Self.saveKey)
    }

    func launch(explicitDirectory: URL?, restoreEnabled: Bool, defaults: UserDefaults = .standard) {
        var storedShelf = defaults.data(forKey: Self.saveKey)
            .flatMap { try? JSONDecoder().decode(SavedShelf.self, from: $0) }
        let savedArchives = defaults.data(forKey: Self.archiveSaveKey)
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

    func open(_ url: URL) {
        let directory = url.standardizedFileURL.resolvingSymlinksInPath()
        var isDirectory: ObjCBool = false
        guard directory.isFileURL, FileManager.default.fileExists(atPath: directory.path, isDirectory: &isDirectory),
              isDirectory.boolValue else { return }
        if let existing = projects.first(where: { $0.projectURL?.path == directory.path }) {
            activate(existing)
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
        observers[id] = workspace.objectWillChange.sink { [weak self] _ in
            self?.objectWillChange.send()
        }
        projects.append(workspace)
        activate(workspace)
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

    deinit { pendingBranches.values.forEach { $0.cancel() } }
}
