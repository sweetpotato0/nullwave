import QuickLook
import SwiftUI

enum ConversationSummaryAction {
    case changes(URL)
    case sources
    case file(TranscriptFileLink)
    case add
}

struct ConversationSummaryButton: View {
    let slot: WorkspaceSlot
    let project: URL
    let onAction: (ConversationSummaryAction) -> Void
    @State private var presented = false

    var body: some View {
        Button { presented.toggle() } label: {
            Image(systemName: "list.bullet")
                .font(.system(size: 14, weight: .medium))
                .foregroundStyle(presented ? NWInk.green : NWInk.text)
                .frame(width: 29, height: 29)
                .background(presented ? NWInk.raised : .clear, in: Circle())
                .contentShape(Circle())
        }
        .buttonStyle(StationInteraction(radius: 15))
        .help("摘要").accessibilityLabel("摘要").accessibilityIdentifier("conversation-summary")
        .popover(isPresented: $presented, arrowEdge: .top) {
            ConversationSummary(slot: slot, project: project) { action in
                presented = false
                onAction(action)
            }
        }
    }
}

struct ConversationSummary: View {
    let slot: WorkspaceSlot
    let project: URL
    let onAction: (ConversationSummaryAction) -> Void
    @State private var branch: String?
    @State private var summary: GitChangeSummary?
    @State private var problem: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button { onAction(.changes(project)) } label: {
                VStack(alignment: .leading, spacing: 7) {
                    HStack {
                        Text("变更")
                        Spacer()
                        if let summary {
                            Text("\(summary.count) 个文件").monospacedDigit()
                        } else if problem != nil {
                            Text("Git 不可用")
                        } else {
                            ProgressView().controlSize(.mini)
                        }
                    }
                    .foregroundStyle(NWInk.muted).font(.system(size: 12))
                    HStack(spacing: 7) {
                        Image(systemName: "arrow.triangle.branch").frame(width: 18)
                        Text(verbatim: project.lastPathComponent + (branch.map { " · " + $0 } ?? ""))
                            .lineLimit(1).truncationMode(.middle)
                        Spacer(minLength: 2)
                        if let summary {
                            HStack(spacing: 5) {
                                Text("+\(summary.additions)").foregroundStyle(NWInk.green)
                                Text("-\(summary.deletions)").foregroundStyle(TerminalInk.pink)
                            }.monospacedDigit().fixedSize()
                        }
                    }.frame(height: 26)
                }
                .padding(7).contentShape(Rectangle())
            }
            .buttonStyle(StationInteraction(radius: 7))
            .accessibilityIdentifier("summary-changes")
            .help(problem ?? "在文件中查看 Git 改动")
            Divider().overlay(NWInk.edge).padding(.horizontal, 7)
            HStack {
                Text("来源").font(.system(size: 12))
                Spacer()
                if slot.terminal == nil && slot.claude == nil && !slot.session.isReadOnly {
                    Button { onAction(.add) } label: {
                        Image(systemName: "plus").frame(width: 24, height: 24).contentShape(Rectangle())
                    }
                    .buttonStyle(StationInteraction(radius: 6))
                    .help("将文件或图片添加到草稿").accessibilityLabel("添加文件或图片")
                }
            }
            .foregroundStyle(NWInk.muted).padding(.leading, 7).frame(height: 24).padding(.top, 5)
            ConversationSourceList(prompts: slot.promptMessages, project: project, compact: true, openFile: { onAction(.file($0)) })
            Button { onAction(.sources) } label: {
                HStack(spacing: 9) {
                    Image(systemName: "link").frame(width: 18)
                    Text("查看全部")
                    Spacer()
                    Image(systemName: "chevron.right").font(.caption)
                }
                .foregroundStyle(NWInk.muted)
                .padding(.horizontal, 7).frame(height: 28).contentShape(Rectangle())
            }
            .buttonStyle(StationInteraction(radius: 6)).accessibilityIdentifier("summary-sources")
        }
        .font(.system(size: 13)).foregroundStyle(NWInk.text)
        .padding(12).frame(width: 308).background(NWInk.panel)
        .task(id: project) {
            summary = nil
            problem = nil
            branch = nil
            async let current = branchName(at: project)
            do {
                let value = try await GitChanges.summary(in: project)
                if !Task.isCancelled { summary = value }
            } catch {
                if !Task.isCancelled { problem = error.localizedDescription }
            }
            let name = await current
            if !Task.isCancelled { branch = name }
        }
    }
}

struct ConversationSourceList: View {
    let prompts: [SessionMessage]
    let project: URL
    let compact: Bool
    let openFile: (TranscriptFileLink) -> Void
    @State private var sources: [ConversationSource]?

    var body: some View {
        Group {
            if let sources, !sources.isEmpty {
                if compact {
                    VStack(spacing: 1) {
                        ForEach(sources) { row($0) }
                    }
                } else {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 0) {
                            ForEach(sources) { source in
                                row(source)
                                Divider().overlay(NWInk.edge).padding(.horizontal, 7)
                            }
                        }.padding(7)
                    }
                }
            } else {
                Text(sources == nil ? "正在读取来源…" : "暂无来源")
                    .font(.system(size: 12)).foregroundStyle(NWInk.muted)
                    .padding(7).frame(maxWidth: .infinity, maxHeight: compact ? 30 : .infinity,
                                      alignment: compact ? .leading : .center)
            }
        }
        .task(id: prompts) {
            let result = await ConversationSource.load(prompts, project: project, limit: compact ? 3 : nil)
            if !Task.isCancelled { sources = result }
        }
        .id(project)
    }

    private func row(_ source: ConversationSource) -> some View {
        ConversationSourceRow(source: source, compact: compact, openFile: openFile)
    }
}

private struct ConversationSourceRow: View {
    let source: ConversationSource
    let compact: Bool
    let openFile: (TranscriptFileLink) -> Void
    @AppStorage("oneTheme") private var savedTheme = "Phosphor"
    @ObservedObject private var themeAppearance = ThemeAppearance.shared
    private var theme: String { themeAppearance.previewTheme ?? savedTheme }
    @State private var loaded: LoadedTranscriptImage?
    @State private var preview: URL?
    @State private var failed = false
    @State private var attempt = 0

    var body: some View {
        Button(action: open) {
            VStack(alignment: .leading, spacing: 11) {
                HStack(spacing: 9) {
                    icon.frame(width: 18, height: 18)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(verbatim: source.title).font(.system(size: 13, weight: compact ? .regular : .medium))
                            .foregroundStyle(NWInk.text).truncationMode(.middle)
                        if !compact && !source.detail.isEmpty {
                            Text(verbatim: source.detail).font(.system(size: 12))
                                .foregroundStyle(NWInk.muted).truncationMode(.middle)
                        }
                    }
                    Spacer(minLength: 0)
                    if failed { Image(systemName: "arrow.clockwise").foregroundStyle(NWInk.amber) }
                }
                if !compact {
                    Text(failed ? "图片载入失败，点击重试" : "已附加到对话")
                        .font(.system(size: 12)).foregroundStyle(NWInk.muted).padding(.leading, 27)
                }
            }
            .lineLimit(1).padding(.horizontal, 7).padding(.vertical, compact ? 5 : 14)
            .contentShape(Rectangle())
        }
        .buttonStyle(StationInteraction(radius: 6))
        .help(source.detail.isEmpty ? source.title : source.detail)
        .contextMenu {
            if !source.detail.isEmpty {
                Button("复制地址") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(source.detail, forType: .string)
                }
            }
            if case .file(let link) = source.target {
                let url = URL(fileURLWithPath: link.path)
                Button("在默认应用程序中打开") { NSWorkspace.shared.open(url) }
                Button("在访达中显示") { NSWorkspace.shared.activateFileViewerSelecting([url]) }
            }
        }
        .quickLookPreview($preview)
        .task(id: attempt) {
            guard case .image(let image) = source.target, !image.remote || attempt > 0 else { return }
            do {
                let full = try await TranscriptImageLoader.shared.load(image)
                guard !Task.isCancelled else { return }
                loaded = full
                failed = false
                if attempt > 0 { preview = full.url }
            } catch {
                if !Task.isCancelled { failed = true }
            }
        }
    }

    @ViewBuilder private var icon: some View {
        switch source.target {
        case .image:
            if let loaded {
                Image(decorative: loaded.thumbnail, scale: 1).resizable().scaledToFill()
                    .frame(width: 18, height: 18).clipShape(RoundedRectangle(cornerRadius: 3))
                    .overlay(RoundedRectangle(cornerRadius: 3).strokeBorder(NWInk.muted.opacity(0.3)))
            } else { Image(systemName: "photo").foregroundStyle(NWInk.muted) }
        case .web: Image(systemName: "globe").foregroundStyle(NWInk.cyan)
        case .file(let link):
            FileTypeIcon(icon: .resolve(link.path), palette: FileSyntaxPalette(theme), size: 16)
        }
    }

    private func open() {
        switch source.target {
        case .image:
            if let loaded { preview = loaded.url } else { attempt += 1 }
        case .file(let link): openFile(link)
        case .web(let url): NSWorkspace.shared.open(url)
        }
    }
}
