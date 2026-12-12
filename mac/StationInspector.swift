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
    private var documents: [URL: FileBrowserState] = [:]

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

    func files(for project: URL) -> FileBrowserState {
        if let existing = documents[project] { return existing }
        let browser = FileBrowserState()
        documents[project] = browser
        return browser
    }
}

struct StationInspector: View {
    @ObservedObject var workspace: Workspace
    @ObservedObject var changes: GitChanges
    let state: StationInspectorState
    let onClose: () -> Void
    let onReference: (String) -> Void
    let onReferenceRange: (String, Int, Int) -> Void

    var body: some View {
        if let project = workspace.projectURL {
            let browser = state.files(for: project)
            OneFiles(project: project, changes: changes, browser: browser,
                     referenceTarget: workspace.selectedSlot?.tool.title ?? "Codex",
                     onClose: onClose, onReference: onReference, onReferenceRange: onReferenceRange)
                .environment(\.openURL, projectFileOpenURLAction(relativeToDocument: { browser.selection }) {
                    browser.requestOpen($0)
                })
                .id(project)
        }
    }
}
