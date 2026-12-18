import Foundation
import Combine

/// Tabs belong to one parent conversation. The file browser and its draft live as long as the tab.
@MainActor
final class ConversationTabs: ObservableObject {
    struct Tab: Identifiable {
        enum Content {
            case thread(String)
            case file(FileBrowserState, GitChanges)
            case sources
        }

        let id: String
        let path: String
        let content: Content
        var root: URL? = nil
        var followsOutput = true
        var readOnly = false
        var parentTabID: String? = nil

        var title: String { path.split(separator: "/").last.map(String.init) ?? path }
    }

    let project: URL?
    @Published private(set) var items: [Tab] = []
    @Published private(set) var selectedID: String?
    private var recentlyViewed: [String] = []

    init(project: URL?) { self.project = project }

    var selected: Tab? { items.first { $0.id == selectedID } }

    func openSources() {
        if !items.contains(where: { $0.id == "sources" }) {
            items.append(Tab(id: "sources", path: "来源", content: .sources))
        }
        select("sources")
    }

    func openThread(_ id: String, path: String, parentTabID: String? = nil) {
        let pathKey = "thread-path:" + path
        let key = id.isEmpty ? pathKey : "thread:" + id
        if let index = items.firstIndex(where: { $0.id == key }) {
            if let parentTabID { items[index].parentTabID = parentTabID }
        } else {
            let tab = Tab(id: key, path: path.isEmpty ? id : path, content: .thread(id), parentTabID: parentTabID)
            if !id.isEmpty, let index = items.firstIndex(where: { $0.id == pathKey }) {
                // A later activity can supply the native ID missing from the first link.
                var resolved = tab
                resolved.parentTabID = parentTabID ?? items[index].parentTabID
                items[index] = resolved
                recentlyViewed.removeAll { $0 == pathKey }
            } else {
                items.append(tab)
            }
        }
        select(key)
    }

    func returnToParent(from id: String) {
        guard selectedID == id, let tab = items.first(where: { $0.id == id }) else { return }
        if let parentTabID = tab.parentTabID, items.contains(where: { $0.id == parentTabID }) {
            recentlyViewed.removeAll { $0 == id }
            select(parentTabID)
        } else {
            recentlyViewed.removeAll { $0 == id }
            selectedID = nil
        }
    }

    func openFile(_ link: TranscriptFileLink) {
        if let project, let relative = try? link.relativePath(in: project) {
            openFile(link, root: project, relative: relative, readOnly: false)
            return
        }
        guard project != nil || link.path.hasPrefix("/") else { return }
        let absolute = project.map { link.absolute(in: $0) } ?? link
        let candidate = URL(fileURLWithPath: absolute.path)
        let project = self.project
        Task { [weak self] in
            let worktree = await Task.detached(priority: .userInitiated) {
                guard let project else { return nil as URL? }
                return (try? WorktreeDevelopment.worktreeRoots(in: project))?
                    .first { WorktreeDevelopment.isWithin(candidate, root: $0) }
            }.value
            guard let self else { return }
            if let worktree, let relative = try? absolute.relativePath(in: worktree) {
                self.openFile(absolute, root: worktree, relative: relative, readOnly: false)
            } else {
                self.openFile(absolute, root: candidate.deletingLastPathComponent(),
                              relative: candidate.lastPathComponent, readOnly: true)
            }
        }
    }

    private func openFile(_ link: TranscriptFileLink, root: URL, relative: String?, readOnly: Bool) {
        let key: String
        if let relative {
            key = root == project ? "file:" + relative : "file-root:" + root.path + ":" + relative
        } else {
            key = "unavailable:" + link.path
        }
        let browser: FileBrowserState
        if let tab = items.first(where: { $0.id == key }), case .file(let existing, _) = tab.content {
            browser = existing
        } else {
            browser = FileBrowserState()
            let path = relative == "" ? root.lastPathComponent : (relative ?? link.path)
            var tab = Tab(id: key, path: path, content: .file(browser, GitChanges()), root: root)
            tab.readOnly = readOnly
            items.append(tab)
        }
        select(key)
        browser.requestOpen(link)
    }

    func select(_ id: String) {
        guard selectedID != id, items.contains(where: { $0.id == id }) else { return }
        recentlyViewed.removeAll { $0 == id }
        recentlyViewed.append(id)
        selectedID = id
    }

    func close(_ id: String) {
        guard let index = items.firstIndex(where: { $0.id == id }) else { return }
        items.remove(at: index)
        recentlyViewed.removeAll { $0 == id }
        if selectedID == id { selectedID = recentlyViewed.last }
    }

    func toggleFollow(_ id: String) {
        guard let index = items.firstIndex(where: { $0.id == id }) else { return }
        items[index].followsOutput.toggle()
    }
}
