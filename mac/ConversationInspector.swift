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

struct ConversationInspector<Content: View>: View {
    @ObservedObject var workspace: Workspace
    let files: StationInspectorState
    let onReference: (String) -> Void
    let onReferenceRange: (String, Int, Int) -> Void
    @ViewBuilder let content: () -> Content

    var body: some View {
        ConversationTabSplit(session: workspace.session, slot: workspace.selectedSlot, tabs: files.tabs(for: workspace),
                             referenceTarget: workspace.selectedSlot?.tool.title ?? "Codex",
                             onReference: onReference, onReferenceRange: onReferenceRange, content: content)
    }
}

private struct ConversationTabSplit<Content: View>: View {
    let session: Session
    let slot: WorkspaceSlot?
    @ObservedObject var tabs: ConversationTabs
    let referenceTarget: String
    let onReference: (String) -> Void
    let onReferenceRange: (String, Int, Int) -> Void
    @ViewBuilder let content: () -> Content
    @OneTypographyPreference private var typography
    @State private var preview: ConversationPreviewOverlay.ConversationPreview?

    var body: some View {
        ConversationSplit(isOpen: tabs.selectedID != nil) {
            ZStack {
                content()
                    .environment(\.openChildThread, { id, path in openChild(id, path) })
                if let preview {
                    ConversationPreviewOverlay(preview: preview, onClose: { self.preview = nil }, onOpenFile: { target in
                        self.preview = nil
                        tabs.openFile(target.link)
                    })
                    .environment(\.nativeTerminalType, typography)
                }
            }
        } trailing: {
            if tabs.selectedID != nil {
                inspector(tabs.project)
                    .id(ObjectIdentifier(tabs))
            }
        }
        .environment(\.openURL, fileLinks())
        .environment(\.conversationFilePreview, { target in preview = .file(target) })
        .environment(\.conversationActivityPreview, { message, source in preview = .activity(message, source ?? session) })
        .onChange(of: ObjectIdentifier(tabs)) { _ in preview = nil }
        .environment(\.conversationFileChangePreview, { change in openFileChange(change) })
        .environment(\.conversationFileChangeOpenDefault, { change in openFileChangeInDefaultApp(change) })
    }

    private func openFileChangeInDefaultApp(_ change: FileChangeReference) {
        let url: URL
        if change.path.hasPrefix("/") {
            url = URL(fileURLWithPath: change.path)
        } else if let project = tabs.project {
            url = project.appendingPathComponent(change.path)
        } else {
            return
        }
        NSWorkspace.shared.open(url)
    }

    private func openFileChange(_ change: FileChangeReference) {
        guard let project = tabs.project else {
            guard change.path.hasPrefix("/") else { return }
            let root = URL(fileURLWithPath: change.path).deletingLastPathComponent()
            preview = .file(FilePreviewTarget(path: change.path, project: root,
                                              startLine: change.startLine, endLine: change.endLine))
            return
        }
        preview = .file(FilePreviewTarget(path: change.path, project: project,
                                          startLine: change.startLine, endLine: change.endLine))
    }

    private func fileLinks(in browser: FileBrowserState? = nil, root: URL? = nil) -> OpenURLAction {
        OpenURLAction { url in
            guard let link = TranscriptFileLink(url: url, relativeToDocument: browser?.selection) else {
                switch url.scheme?.lowercased() {
                case "http", "https", "mailto": return .systemAction
                default: return .discarded
                }
            }
            if browser != nil {
                tabs.openFile(root.map { link.absolute(in: $0) } ?? link)
                return .handled
            }
            let root: URL?
            if let project = tabs.project { root = project }
            else if link.path.hasPrefix("/") { root = URL(fileURLWithPath: link.path).deletingLastPathComponent() }
            else { root = nil }
            guard let root else { return .discarded }
            preview = .file(FilePreviewTarget(link: link, project: root))
            return .handled
        }
    }

    private func inspector(_ project: URL?) -> some View {
        VStack(spacing: 0) {
            ConversationTabBar(tabs: tabs)
            Divider().overlay(NWInk.edge)
            ZStack {
                ForEach(tabs.items) { tab in
                    let active = tabs.selectedID == tab.id
                    Group {
                        switch tab.content {
                        case .sources:
                            if let slot, let root = slot.workingDirectory ?? project {
                                ConversationSourceList(prompts: slot.promptMessages, project: root, compact: false,
                                                       openFile: tabs.openFile)
                            }
                        case .thread(let id):
                            ChildTranscriptView(session: session, agentID: id, path: tab.path, isActive: active,
                                                follow: tab.followsOutput, onClose: { tabs.close(tab.id) })
                                .environment(\.openChildThread, { id, path in openChild(id, path, from: tab.id) })
                                .environment(\.nativeTerminalType, typography)
                        case .file(let browser, let changes):
                            if let root = tab.root ?? project {
                                let referencePath: (String) -> String = { path in
                                    root == project || path.hasPrefix("/") ? path : root.appendingPathComponent(path).path
                                }
                                OneFiles(project: root, changes: changes, browser: browser, referenceTarget: referenceTarget,
                                         showsTree: false, readOnly: tab.readOnly, isTabActive: active,
                                         onOpenFile: { tabs.openFile($0.absolute(in: root)) }, onClose: nil,
                                         onReference: { onReference(referencePath($0)) },
                                         onReferenceRange: { onReferenceRange(referencePath($0), $1, $2) })
                                    .environment(\.openURL, fileLinks(in: browser, root: root))
                            }
                        }
                    }
                    .opacity(active ? 1 : 0)
                    .disabled(!active).allowsHitTesting(active).accessibilityHidden(!active)
                    .zIndex(active ? 1 : 0)
                }
            }
        }
        .background(TerminalInk.panel)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("conversation-inspector")
    }

    private func openChild(_ id: String, _ path: String, from source: String? = nil) {
        guard tabs.project != nil else { return }
        let resolved = session.childThreadID(id, path: path) ?? id
        if !resolved.isEmpty, session.threadID == resolved {
            if let source { tabs.close(source) }
        } else {
            tabs.openThread(resolved, path: path, parentTabID: source)
        }
    }
}

private struct ConversationTabBar: View {
    @ObservedObject var tabs: ConversationTabs
    @AppStorage("oneTheme") private var savedTheme = "Phosphor"
    @ObservedObject private var themeAppearance = ThemeAppearance.shared
    private var theme: String { themeAppearance.previewTheme ?? savedTheme }
    @State private var discard: ConversationTabs.Tab?
    @State private var hovered: String?

    var body: some View {
        HStack(spacing: 4) {
            ScrollViewReader { scroll in
                ScrollView(.horizontal, showsIndicators: false) {
                    let names = Dictionary(grouping: tabs.items, by: \.title)
                    HStack(spacing: 3) {
                        ForEach(tabs.items) { tab in
                            tabButton(tab, label: names[tab.title]?.count == 1 ? tab.title : tab.path)
                                .id(tab.id)
                        }
                    }
                    .padding(.horizontal, 4)
                    .accessibilityElement(children: .contain)
                }
                .onAppear { if let id = tabs.selectedID { scroll.scrollTo(id) } }
                .onChange(of: tabs.selectedID) { id in
                    if let id { scroll.scrollTo(id) }
                }
            }
            if let tab = tabs.selected, case .thread = tab.content {
                Button { tabs.returnToParent(from: tab.id) } label: {
                    Image(systemName: "arrow.left").frame(width: 23, height: 26)
                }
                .buttonStyle(.plain).foregroundStyle(NWInk.muted)
                .help("返回父会话").accessibilityLabel("返回父会话")
                Text("只读").font(.caption2).foregroundStyle(NWInk.muted).fixedSize()
                Button { tabs.toggleFollow(tab.id) } label: {
                    Image(systemName: tab.followsOutput ? "arrow.down.to.line" : "pause")
                        .frame(width: 23, height: 26)
                }
                .buttonStyle(.plain).foregroundStyle(NWInk.muted)
                .help(tab.followsOutput ? "暂停跟随输出" : "跟随最新输出")
                .accessibilityLabel(tab.followsOutput ? "暂停跟随输出" : "跟随最新输出")
            }
        }
        .padding(.trailing, 4).frame(height: 37)
        .background(NWInk.panel)
        .alert("放弃未保存的修改？", isPresented: Binding(get: { discard != nil }, set: { if !$0 { discard = nil } }),
               presenting: discard) { tab in
            Button("继续编辑", role: .cancel) { discard = nil }
            Button("放弃并关闭", role: .destructive) { tabs.close(tab.id); discard = nil }
        } message: { tab in Text(verbatim: tab.path) }
    }

    private func tabButton(_ tab: ConversationTabs.Tab, label: String) -> some View {
        let selected = tabs.selectedID == tab.id
        return HStack(spacing: 1) {
            Button { tabs.select(tab.id) } label: {
                HStack(spacing: 6) {
                    switch tab.content {
                    case .sources:
                        Image(systemName: "link").font(.system(size: 11))
                    case .file:
                        FileTypeIcon(icon: .resolve(tab.path), palette: FileSyntaxPalette(theme), size: 14)
                    case .thread:
                        Image(systemName: "point.3.connected.trianglepath.dotted").font(.system(size: 11))
                    }
                    Text(verbatim: label).font(.system(size: 12, weight: selected ? .semibold : .regular))
                        .lineLimit(1).truncationMode(.middle)
                }
                .frame(maxWidth: 174).padding(.leading, 8).padding(.trailing, 3).frame(height: 28)
                .contentShape(Rectangle())
            }
            .help(tab.path).accessibilityLabel(label)
            .accessibilityIdentifier("inspector-tab-" + tab.id)
            .accessibilityAddTraits(selected ? .isSelected : [])
            Button {
                if case .file(let browser, _) = tab.content {
                    guard !browser.saving else { return }
                    if selected, let editor = NSApp.keyWindow?.firstResponder as? FileSelectionTextView,
                       editor.hasMarkedText() { editor.unmarkText() }
                    if browser.hasUnsavedChanges {
                        tabs.select(tab.id)
                        discard = tab
                        return
                    }
                }
                tabs.close(tab.id)
            } label: {
                Image(systemName: "xmark").font(.system(size: 8, weight: .semibold))
                    .frame(width: 20, height: 24).contentShape(Rectangle())
            }
            .help("关闭 " + label).accessibilityLabel("关闭 " + label)
            .accessibilityIdentifier("inspector-close-" + tab.id)
        }
        .buttonStyle(.plain)
        .foregroundStyle(selected ? NWInk.text : NWInk.muted)
        .background(selected ? NWInk.raised : (hovered == tab.id ? NWInk.raised.opacity(0.6) : .clear),
                    in: RoundedRectangle(cornerRadius: 6))
        .overlay(alignment: .bottom) {
            if selected { Capsule().fill(NWInk.cyan).frame(height: 2).padding(.horizontal, 7) }
        }
        .onHover { over in
            if over { hovered = tab.id } else if hovered == tab.id { hovered = nil }
        }
    }
}
