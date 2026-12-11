import SwiftUI

private struct OpenChildThreadKey: EnvironmentKey {
    static let defaultValue: ((String, String) -> Void)? = nil
}

extension EnvironmentValues {
    var openChildThread: ((String, String) -> Void)? {
        get { self[OpenChildThreadKey.self] }
        set { self[OpenChildThreadKey.self] = newValue }
    }
}

/// Both panes share the project browser and the parent's existing Codex connection.
struct ConversationInspector<Content: View>: View {
    let workspace: Workspace
    let changes: GitChanges
    let files: StationInspectorState
    let onReference: (String) -> Void
    let onReferenceRange: (String, Int, Int) -> Void
    @ViewBuilder let content: () -> Content

    private enum Destination: Hashable {
        case thread(id: String, path: String)
        case file
    }

    @State private var trail: [Destination] = []
    @OneTypographyPreference private var typography

    var body: some View {
        GeometryReader { bounds in
            HSplitView {
                content()
                    .environment(\.openChildThread, { id, path in openChild(id, path, fromChild: false) })
                    .environment(\.openURL, fileLinks(fromChild: false))
                    .frame(minWidth: min(320, bounds.size.width * 0.47), maxWidth: .infinity, maxHeight: .infinity)
                if let destination = trail.last, let project = workspace.projectURL {
                    Group {
                        switch destination {
                        case .thread(let id, let path):
                            ChildTranscriptView(session: workspace.session, agentID: id, path: path, onClose: back)
                                .id(destination)
                                .environment(\.openChildThread, { id, path in openChild(id, path, fromChild: true) })
                                .environment(\.openURL, fileLinks(fromChild: true))
                                .environment(\.nativeTerminalType, typography)
                        case .file:
                            OneFiles(project: project, changes: changes, browser: files.files(for: project),
                                     referenceTarget: workspace.selectedSlot?.tool.title ?? "Codex", showsTree: false,
                                     onClose: back, onReference: onReference, onReferenceRange: onReferenceRange)
                        }
                    }
                    .frame(minWidth: min(270, bounds.size.width * 0.43), idealWidth: bounds.size.width * 0.42,
                           maxWidth: .infinity, maxHeight: .infinity)
                    .accessibilityIdentifier("conversation-inspector")
                }
            }
        }
        .onReceive(workspace.$selectedID.removeDuplicates().dropFirst()) { _ in
            if !trail.isEmpty { trail.removeAll() }
        }
        .onChange(of: workspace.projectURL) { _ in trail.removeAll() }
    }

    private func openChild(_ id: String, _ path: String, fromChild: Bool) {
        guard workspace.projectURL != nil else { return }
        if !id.isEmpty, workspace.session.threadID == id {
            trail.removeAll()
        } else if fromChild, let index = trail.firstIndex(where: {
            if case .thread(let threadID, let name) = $0 { return id.isEmpty ? name == path : threadID == id }
            return false
        }) {
            trail = Array(trail.prefix(through: index))
        } else {
            show(.thread(id: id, path: path), fromChild: fromChild)
        }
    }

    private func fileLinks(fromChild: Bool) -> OpenURLAction {
        OpenURLAction { url in
            guard let link = TranscriptFileLink(url: url) else {
                switch url.scheme?.lowercased() {
                case "http", "https", "mailto": return .systemAction
                default: return .discarded
                }
            }
            guard let project = workspace.projectURL else { return .discarded }
            files.files(for: project).requestOpen(link)
            show(.file, fromChild: fromChild)
            return .handled
        }
    }

    private func show(_ destination: Destination, fromChild: Bool) {
        if fromChild { trail.append(destination) }
        else { trail = [destination] }
    }

    private func back() {
        if !trail.isEmpty { trail.removeLast() }
    }
}
