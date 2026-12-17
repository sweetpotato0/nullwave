import SwiftUI
import AppKit

struct FilePreviewTarget: Identifiable, Equatable {
    let link: TranscriptFileLink
    let project: URL

    var id: String {
        project.standardizedFileURL.path + "|" + link.path + "#"
            + (link.location.map { "\($0.line)-\($0.endLine)" } ?? "")
    }

    var displayName: String {
        (link.path as NSString).lastPathComponent
    }

    init(link: TranscriptFileLink, project: URL) {
        self.link = link.absolute(in: project)
        self.project = project
    }

    init(path: String, project: URL, startLine: Int? = nil, endLine: Int? = nil) {
        let candidate = path.hasPrefix("/") ? URL(fileURLWithPath: path) : project.appendingPathComponent(path)
        let location = startLine.flatMap { first -> TranscriptFileLink.Location? in
            guard first > 0 else { return nil }
            return .init(line: first, column: nil, endLine: max(first, endLine ?? first))
        }
        self.init(link: TranscriptFileLink(fileURL: candidate, location: location), project: project)
    }

    var resolvedURL: URL { URL(fileURLWithPath: link.path) }

    var relativePath: (root: URL, path: String) {
        if let relative = try? link.relativePath(in: project) {
            return (project, relative)
        }
        let file = resolvedURL
        return (file.deletingLastPathComponent(), file.lastPathComponent)
    }
}

private struct ConversationFilePreviewKey: EnvironmentKey {
    static let defaultValue: ((FilePreviewTarget) -> Void)? = nil
}

private struct ConversationActivityPreviewKey: EnvironmentKey {
    static let defaultValue: ((SessionMessage, Session?) -> Void)? = nil
}

private struct TranscriptSessionKey: EnvironmentKey {
    static let defaultValue: Session? = nil
}

private struct ConversationFileChangePreviewKey: EnvironmentKey {
    static let defaultValue: ((FileChangeReference) -> Void)? = nil
}

private struct ConversationFileChangeOpenDefaultKey: EnvironmentKey {
    static let defaultValue: ((FileChangeReference) -> Void)? = nil
}

extension EnvironmentValues {
    var conversationFilePreview: ((FilePreviewTarget) -> Void)? {
        get { self[ConversationFilePreviewKey.self] }
        set { self[ConversationFilePreviewKey.self] = newValue }
    }

    var conversationActivityPreview: ((SessionMessage, Session?) -> Void)? {
        get { self[ConversationActivityPreviewKey.self] }
        set { self[ConversationActivityPreviewKey.self] = newValue }
    }

    var transcriptSession: Session? {
        get { self[TranscriptSessionKey.self] }
        set { self[TranscriptSessionKey.self] = newValue }
    }

    var conversationFileChangePreview: ((FileChangeReference) -> Void)? {
        get { self[ConversationFileChangePreviewKey.self] }
        set { self[ConversationFileChangePreviewKey.self] = newValue }
    }

    var conversationFileChangeOpenDefault: ((FileChangeReference) -> Void)? {
        get { self[ConversationFileChangeOpenDefaultKey.self] }
        set { self[ConversationFileChangeOpenDefaultKey.self] = newValue }
    }
}

struct ConversationPreviewOverlay: View {
    let preview: ConversationPreview
    let onClose: () -> Void
    let onOpenFile: (FilePreviewTarget) -> Void

    enum ConversationPreview: Identifiable {
        case file(FilePreviewTarget)
        case activity(SessionMessage, Session)

        var id: String {
            switch self {
            case .file(let target): return "file:" + target.id
            case .activity(let message, _): return "activity:" + message.id
            }
        }
    }

    var body: some View {
        GeometryReader { bounds in
            ZStack(alignment: .top) {
                Color.black.opacity(0.16)
                    .contentShape(Rectangle())
                    .onTapGesture(perform: onClose)

                Group {
                    switch preview {
                    case .file(let target):
                        FilePreviewPanel(target: target, onClose: onClose, onOpenFull: { onOpenFile(target) })
                    case .activity(let message, let source):
                        ActivityPreviewPanel(initial: message, source: source, onClose: onClose)
                    }
                }
                .id(preview.id)
                .frame(width: max(1, bounds.size.width),
                       height: min(420, max(1, bounds.size.height - 28), max(260, bounds.size.height * 0.58)))
                .padding(.top, 14)
            }
        }
        .transition(.opacity)
        .zIndex(20)
    }
}

struct FilePreviewPanel: View {
    let target: FilePreviewTarget
    let onClose: () -> Void
    let onOpenFull: () -> Void
    @Environment(\.nativeTerminalType) private var typography
    @AppStorage("oneTheme") private var savedTheme = "Phosphor"
    @ObservedObject private var themeAppearance = ThemeAppearance.shared
    private var theme: String { themeAppearance.previewTheme ?? savedTheme }
    @AppStorage("nullwave.editorTabSize") private var tabSize = 4
    @AppStorage("nullwave.filePreviewZoom") private var zoom = 100
    @State private var reading = true
    @State private var error: String?
    @State private var text = ""
    @State private var code: [FileCodeLine] = []
    @State private var image: CGImage?
    @State private var loadedPath = ""
    @State private var linkRequest: TranscriptFileRequest?

    private var size: CGFloat { typography.pointSize * CGFloat(zoom) / 100 }
    private var rangeLabel: String? {
        guard let location = target.link.location else { return nil }
        return location.line == location.endLine ? "L\(location.line)" : "L\(location.line)-L\(location.endLine)"
    }

    var body: some View {
        VStack(spacing: 0) {
            header
            Divider().overlay(TerminalInk.line)
            content
            Divider().overlay(TerminalInk.line)
            footer
        }
        .background(TerminalInk.panel, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(TerminalInk.line))
        .shadow(color: .black.opacity(0.36), radius: 18, y: 8)
        .task(id: target.id) { await load() }
    }

    private var header: some View {
        HStack(spacing: 8) {
            Image(systemName: "doc.text.magnifyingglass").foregroundStyle(TerminalInk.green)
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 7) {
                    Text(verbatim: target.displayName).font(NWInk.mono(11, .semibold)).lineLimit(1).truncationMode(.middle)
                    if let rangeLabel { Text(verbatim: rangeLabel).font(NWInk.mono(9)).foregroundStyle(TerminalInk.cyan) }
                }
                Text(verbatim: target.resolvedURL.path).font(NWInk.mono(9)).foregroundStyle(TerminalInk.subtle)
                    .lineLimit(1).truncationMode(.middle)
            }
            Spacer(minLength: 0)
            Button(action: onClose) { Image(systemName: "xmark") }
                .buttonStyle(.plain).foregroundStyle(TerminalInk.subtle).help("关闭预览")
        }
        .padding(.horizontal, 12).frame(height: 47)
    }

    @ViewBuilder private var content: some View {
        if reading {
            ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if let error {
            Text(verbatim: error).foregroundStyle(TerminalInk.amber).textSelection(.enabled)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).padding(14)
        } else if let image {
            Image(image, scale: 1, orientation: .up, label: Text(verbatim: target.displayName))
                .resizable().interpolation(.high).scaledToFit().padding(12)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            FileDocumentView(text: text, path: loadedPath, mode: .source, lines: code,
                             typography: typography, size: size, wrap: false, tabSize: tabSize,
                             theme: theme, editable: false,
                             linkFocus: linkRequest,
                             onEdit: { _ in }, onReference: { _ in })
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private var footer: some View {
        HStack(spacing: 8) {
            if let rangeLabel, !reading, error == nil, image == nil {
                Label(rangeLabel, systemImage: "scope")
                    .font(NWInk.mono(10)).foregroundStyle(TerminalInk.cyan).lineLimit(1)
            }
            Spacer(minLength: 0)
            Button("在默认应用中打开") { NSWorkspace.shared.open(target.resolvedURL) }
                .buttonStyle(.bordered).controlSize(.small)
            Button("在文件视图中打开") { onOpenFull() }
                .buttonStyle(.borderedProminent).tint(TerminalInk.green).controlSize(.small)
        }
        .padding(.horizontal, 11).frame(height: 47)
    }

    @MainActor private func load() async {
        reading = true
        error = nil
        linkRequest = target.link.location.map { _ in TranscriptFileRequest(link: target.link) }
        text = ""
        code = []
        image = nil
        let location = target.relativePath
        let result = await Task.detached(priority: .userInitiated) {
            Result { try FileBrowserIO.preview(location.root, location.path) }
        }.value
        guard !Task.isCancelled else { return }
        reading = false
        loadedPath = location.path
        switch result {
        case .success(.text(let item)):
            text = item.source
            code = item.lines
        case .success(.image(let image, _)):
            self.image = image
        case .failure(let problem):
            error = problem.localizedDescription
        }
    }
}

private struct ActivityPreviewPanel: View {
    let initial: SessionMessage
    @ObservedObject var source: Session
    let onClose: () -> Void
    @Environment(\.nativeTerminalType) private var typography
    @Environment(\.conversationFileChangeOpenDefault) private var openDefault

    var body: some View {
        // The activity may still be streaming when the panel opens.
        let message = source.transcriptMessage(id: initial.id) ?? initial
        let activity = message.activity
        let isCommand = activity?.command != nil
        let fileChanges = activity?.fileChanges ?? []
        let isFileChange = !fileChanges.isEmpty
        let input = activity?.context ?? ""
        let output = activity?.output ?? ""
        let size = typography.pointSize * 0.86
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Image(systemName: isCommand ? "terminal" : (isFileChange ? "doc.text.magnifyingglass" : "wrench.and.screwdriver"))
                    .foregroundStyle(isFileChange ? TerminalInk.green : TerminalInk.cyan)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: message.text).font(NWInk.mono(11, .semibold)).lineLimit(1).truncationMode(.middle)
                    Text(verbatim: activity?.toolTitle ?? (isCommand ? "命令与输出" : (isFileChange ? "文件变更详情" : "参数与输出")))
                        .font(NWInk.mono(10)).foregroundStyle(TerminalInk.subtle).lineLimit(1)
                }
                Spacer(minLength: 0)
                Button(action: onClose) { Image(systemName: "xmark") }
                    .buttonStyle(.plain).foregroundStyle(TerminalInk.subtle).accessibilityLabel("关闭预览")
            }
            .padding(.horizontal, 12).frame(height: 47)
            Divider().overlay(TerminalInk.line)
            ScrollView {
                VStack(alignment: .leading, spacing: 11) {
                    if isFileChange {
                        ForEach(FileChangeGroup.group(fileChanges)) { group in
                            FileChangePreviewGroup(group: group, openDefault: openDefault)
                        }
                    } else {
                        if !input.isEmpty {
                            Text(verbatim: input).foregroundStyle(TerminalInk.cyan).textSelection(.enabled)
                        }
                        if !output.isEmpty {
                            Text(verbatim: output).foregroundStyle(TerminalInk.text).textSelection(.enabled)
                        }
                        if !message.images.isEmpty { TranscriptImageGallery(images: message.images) }
                        if input.isEmpty && output.isEmpty && message.images.isEmpty {
                            Text(activity?.status == "inProgress" ? "等待输出…" : "无输出").foregroundStyle(TerminalInk.subtle)
                        }
                    }
                }
                .font(typography.font(size: size))
                .lineSpacing(typography.lineSpacing(size: size))
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(12)
            }.frame(maxWidth: .infinity, maxHeight: .infinity)
            Divider().overlay(TerminalInk.line)
            HStack {
                if let code = activity?.exitCode {
                    Text("退出码 \(code)").foregroundStyle(code == 0 ? TerminalInk.green : TerminalInk.pink)
                } else if activity?.commandFailed == true {
                    Text("调用失败").foregroundStyle(TerminalInk.pink)
                } else if activity?.status == "inProgress" {
                    Text("执行中…").foregroundStyle(TerminalInk.cyan)
                } else if activity?.status == "interrupted" {
                    Text("已中断").foregroundStyle(TerminalInk.amber)
                }
                if let startedAt = activity?.startedAt {
                    ActivityTiming(startedAt: startedAt, completedAt: activity?.completedAt,
                                   running: activity?.status == "inProgress")
                        .font(typography.font(size: typography.pointSize * 0.78))
                        .foregroundStyle(TerminalInk.subtle)
                }
                Spacer()
                Button("关闭", action: onClose).buttonStyle(.bordered).controlSize(.small)
            }
            .padding(.horizontal, 11).frame(height: 42)
        }
        .background(TerminalInk.panel, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(TerminalInk.line))
        .shadow(color: .black.opacity(0.36), radius: 18, y: 8)
    }
}

private struct FileChangePreviewGroup: View {
    let group: FileChangeGroup
    let openDefault: ((FileChangeReference) -> Void)?
    @Environment(\.nativeTerminalType) private var typography

    private var tint: Color {
        switch group.operation {
        case .added: TerminalInk.green
        case .modified, .mixed: TerminalInk.cyan
        case .deleted: TerminalInk.pink
        case .renamed: TerminalInk.amber
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 7) {
                Image(systemName: group.operation.icon).frame(width: typography.pointSize * 0.9)
                Text(group.operation.label)
                Text(verbatim: group.path).lineLimit(1).truncationMode(.middle)
                    .foregroundStyle(TerminalInk.text)
                Spacer(minLength: 4)
                FileChangeStats(additions: group.additions, deletions: group.deletions, typography: typography)
            }
            .font(typography.font(size: typography.pointSize))
            .foregroundStyle(tint)
            .contextMenu {
                Button("在默认应用中打开") {
                    if let change = group.changes.first { openDefault?(change) }
                }
                .disabled(openDefault == nil)
            }

            ForEach(Array(group.changes.enumerated()), id: \.offset) { _, change in
                if change.diffText.isEmpty {
                    Text("没有可显示的差异内容")
                        .font(typography.font(size: typography.pointSize * 0.82))
                        .foregroundStyle(TerminalInk.subtle)
                        .padding(.leading, typography.pointSize * 1.2)
                } else {
                    ChangeSnippet(change: change)
                        .padding(.leading, typography.pointSize * 1.2)
                }
            }
        }
        .padding(.bottom, 7)
    }
}

private struct ActivityTiming: View {
    let startedAt: Date
    let completedAt: Date?
    let running: Bool

    var body: some View {
        if running {
            TimelineView(.periodic(from: .now, by: 1)) { timeline in
                label(at: timeline.date)
            }
        } else {
            label(at: completedAt)
        }
    }

    private func label(at end: Date?) -> some View {
        HStack(spacing: 4) {
            Text("开始 \(startedAt.formatted(date: .abbreviated, time: .shortened))")
            if let end {
                Text("· 耗时 \(Self.duration(end.timeIntervalSince(startedAt)))")
            }
        }.lineLimit(1)
    }

    private static func duration(_ interval: TimeInterval) -> String {
        let seconds = max(0, Int(interval.rounded()))
        if seconds < 60 { return "\(seconds) 秒" }
        if seconds < 3_600 { return "\(seconds / 60) 分 \(seconds % 60) 秒" }
        return "\(seconds / 3_600) 小时 \((seconds % 3_600) / 60) 分"
    }
}
