import Foundation
import Combine

/// Tabs belong to one parent conversation. The file browser and its draft live as long as the tab.
@MainActor
final class ConversationTabs: ObservableObject {
    struct Tab: Identifiable {
        enum Content {
            case thread(String)
            case file(FileBrowserState, GitChanges)
        }

        let id: String
        let path: String
        let content: Content
        var root: URL? = nil
        var followsOutput = true

        var title: String { path.split(separator: "/").last.map(String.init) ?? path }
    }

    let project: URL?
    @Published private(set) var items: [Tab] = []
    @Published private(set) var selectedID: String?
    private var recentlyViewed: [String] = []

    init(project: URL?) { self.project = project }

    var selected: Tab? { items.first { $0.id == selectedID } }

    func openThread(_ id: String, path: String) {
        let pathKey = "thread-path:" + path
        let key = id.isEmpty ? pathKey : "thread:" + id
        if !items.contains(where: { $0.id == key }) {
            let tab = Tab(id: key, path: path.isEmpty ? id : path, content: .thread(id))
            if !id.isEmpty, let index = items.firstIndex(where: { $0.id == pathKey }) {
                // A later activity can supply the native ID missing from the first link.
                items[index] = tab
                recentlyViewed.removeAll { $0 == pathKey }
            } else {
                items.append(tab)
            }
        }
        select(key)
    }

    func openFile(_ link: TranscriptFileLink) {
        guard let project else { return }
        if let relative = try? link.relativePath(in: project) {
            openFile(link, root: project, relative: relative)
            return
        }

        Task { [weak self] in
            let root = await Task.detached(priority: .userInitiated) {
                let candidate = URL(fileURLWithPath: link.path, relativeTo: project)
                    .standardizedFileURL.resolvingSymlinksInPath()
                return (try? WorktreeDevelopment.worktreeRoots(in: project))?
                    .first { WorktreeDevelopment.isWithin(candidate, root: $0) }
            }.value
            guard let self else { return }
            guard let root, let relative = try? link.relativePath(in: root) else {
                self.openFile(link, root: project, relative: nil)
                return
            }
            self.openFile(link, root: root, relative: relative)
        }
    }

    private func openFile(_ link: TranscriptFileLink, root: URL, relative: String?) {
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
            items.append(Tab(id: key, path: path, content: .file(browser, GitChanges()), root: root))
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
