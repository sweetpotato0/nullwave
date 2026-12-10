import SwiftUI

/// Keep the selected file and its unsaved draft with the project while moving
/// between workspaces, widening the column, or temporarily hiding the inspector.
@MainActor
final class StationInspectorState: ObservableObject {
    private var documents: [URL: FileBrowserState] = [:]

    func files(for project: URL) -> FileBrowserState {
        if let existing = documents[project] { return existing }
        let browser = FileBrowserState(selectFirst: false)
        documents[project] = browser
        return browser
    }
}

struct StationInspector: View {
    @ObservedObject var workspace: Workspace
    @ObservedObject var changes: GitChanges
    let state: StationInspectorState
    let expanded: Bool
    let onExpand: () -> Void
    let onReference: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let project = workspace.projectURL {
                OneFiles(project: project, changes: changes, browser: state.files(for: project),
                         expanded: expanded, onClose: onExpand, onReference: onReference)
                    .id(project)
            } else {
                VStack(alignment: .leading, spacing: 14) {
                    Label("项目文件", systemImage: "folder")
                        .font(.system(size: 13, weight: .bold)).foregroundStyle(NWInk.text)
                    Divider()
                    Text("打开项目即可浏览文件和 Git 改动。")
                        .font(.system(size: 12)).foregroundStyle(NWInk.muted)
                }.padding(12)
                Spacer()
            }
        }
        .foregroundStyle(NWInk.text).background(NWInk.panel)
        .overlay(alignment: .leading) { NWInk.edge.frame(width: 1) }
        .accessibilityElement(children: .contain)
    }
}
