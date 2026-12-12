import SwiftUI

@MainActor
func projectFileOpenURLAction(relativeToDocument: @escaping () -> String?,
                             onOpenFile: @escaping (TranscriptFileLink) -> Void) -> OpenURLAction {
    OpenURLAction { url in
        if let link = TranscriptFileLink(url: url, relativeToDocument: relativeToDocument()) {
            onOpenFile(link)
            return .handled
        }
        return .systemAction
    }
}

/// Selected documents and unsaved edits survive closing the file workspace or switching projects.
@MainActor
final class StationInspectorState: ObservableObject {
    private var documents: [String: FileBrowserState] = [:]

    // Keep tab state while its parent session is alive, including while the file workspace is open.
    private let conversations = NSMapTable<Session, ConversationTabs>(
        keyOptions: [.weakMemory, .objectPointerPersonality], valueOptions: .strongMemory
    )

    func tabs(for workspace: Workspace) -> ConversationTabs {
        let session = workspace.session
        if let tabs = conversations.object(forKey: session), tabs.project == workspace.projectURL { return tabs }
        let tabs = ConversationTabs(project: workspace.projectURL)
        conversations.setObject(tabs, forKey: session)
        return tabs
    }

    func files(for project: URL, readOnly: Bool = false) -> FileBrowserState {
        let key = project.path + (readOnly ? "\nread-only" : "\neditable")
        if let existing = documents[key] { return existing }
        let browser = FileBrowserState()
        documents[key] = browser
        return browser
    }
}

struct StationInspector: View {
    @ObservedObject var workspace: Workspace
    @ObservedObject var changes: GitChanges
    let state: StationInspectorState
    let projectOverride: URL?
    let onClose: () -> Void
    let onReference: (String) -> Void
    let onReferenceRange: (String, Int, Int) -> Void

    var body: some View {
        if let project = projectOverride ?? workspace.projectURL {
            let readOnly = projectOverride != nil
            let browser = state.files(for: project, readOnly: readOnly)
            OneFiles(project: project, changes: changes, browser: browser,
                     referenceTarget: workspace.selectedSlot?.tool.title ?? "Codex",
                     readOnly: readOnly,
                     onClose: onClose,
                     onReference: { onReference(referencePath($0, root: project)) },
                     onReferenceRange: { path, start, end in
                         onReferenceRange(referencePath(path, root: project), start, end)
                     })
                .environment(\.openURL, projectFileOpenURLAction(relativeToDocument: { browser.selection }) {
                    browser.requestOpen($0)
                })
                .id(project)
        }
    }

    private func referencePath(_ path: String, root: URL) -> String {
        guard projectOverride != nil else { return path }
        return path.hasPrefix("/") ? path : root.appendingPathComponent(path).path
    }
}
