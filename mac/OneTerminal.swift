import AppKit
import SwiftUI

enum TerminalInk {
    static var text: Color { NWInk.text }
    static var subtle: Color { NWInk.muted }
    static var blue: Color { NWInk.cyan }
    static var cyan: Color { NWInk.cyan }
    static var green: Color { NWInk.green }
    static var pink: Color { NWInk.pink }
    static var amber: Color { NWInk.amber }
    static var line: Color { NWInk.edge }
    static var prompt: Color { OneStyle.promptSurface(ThemeAppearance.shared.effectiveTheme) }
    static var input: Color { NWInk.panel }
    static var panel: Color { NWInk.panel }
    static var raised: Color { NWInk.raised }
}

private struct NativeTerminalType: EnvironmentKey {
    static let defaultValue = TerminalTypography()
}

extension EnvironmentValues {
    var nativeTerminalType: TerminalTypography {
        get { self[NativeTerminalType.self] }
        set { self[NativeTerminalType.self] = newValue }
    }
}

private extension SessionPhase {
    var terminalLabel: String {
        switch self {
        case .idle: return "Offline"
        case .connecting: return "Connecting"
        case .ready: return "Ready"
        case .readOnly: return "只读"
        case .running: return "Running"
        case .waiting: return "Waiting"
        case .failed: return "Error"
        }
    }

    var terminalTint: Color {
        switch self {
        case .idle: return TerminalInk.subtle
        case .connecting, .running: return TerminalInk.blue
        case .ready: return TerminalInk.green
        case .waiting, .readOnly: return TerminalInk.amber
        case .failed: return TerminalInk.pink
        }
    }
}

private func displayPath(_ url: URL) -> String {
    (url.path as NSString).abbreviatingWithTildeInPath
}

struct OneTerminal: View {
    @ObservedObject var workspace: Workspace
    @Binding var draft: String
    @OneTypographyPreference private var typography
    let onNew: () -> Void
    let onOpen: () -> Void
    let onLaunchTool: ((WorkbenchTool) -> Void)?
    let onStartPrompt: ((String) -> Void)?
    let onOpenRecent: ((URL) -> Void)?
    let onStartDraft: ((String) -> Void)?
    private var session: Session { workspace.session }

    init(workspace: Workspace, draft: Binding<String>, onNew: @escaping () -> Void, onOpen: @escaping () -> Void, onLaunchTool: ((WorkbenchTool) -> Void)? = nil,
         onStartPrompt: ((String) -> Void)? = nil, onOpenRecent: ((URL) -> Void)? = nil,
         onStartDraft: ((String) -> Void)? = nil) {
        self.workspace = workspace
        _draft = draft
        self.onNew = onNew
        self.onOpen = onOpen
        self.onLaunchTool = onLaunchTool
        self.onStartPrompt = onStartPrompt
        self.onOpenRecent = onOpenRecent
        self.onStartDraft = onStartDraft
    }

    var body: some View {
        Group {
            if workspace.selectedID == nil {
                projectLauncher
            } else if let claude = workspace.selectedSlot?.claude {
                ClaudeSessionView(session: claude, draft: $draft).id(workspace.selectedID)
            } else if let terminal = workspace.selectedSlot?.terminal {
                ToolTerminalView(terminal: terminal)
                    .id(workspace.selectedID)
            } else {
                LiveTerminal(session: session, draft: $draft, onNew: onNew, canOpenThread: workspace.canOpenThread)
                    .id(workspace.selectedID)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .foregroundStyle(TerminalInk.text)
        .environment(\.nativeTerminalType, typography)
        .environment(\.transcriptImageDirectory, workspace.projectURL)
        .lineSpacing(typography.lineSpacing(size: pointSize))
        .tracking(typography.tracking)
        .overlay(alignment: .topTrailing) {
            if workspace.shouldShowCodexTUISwitchControl {
                CodexTUISwitchControl(workspace: workspace)
                    .padding(.top, 8)
                    .padding(.trailing, 16)
            }
        }
    }

    private var pointSize: CGFloat { typography.pointSize }

    @State private var launchDrafts: [URL: String] = [:]
    @State private var executablePaths: [WorkbenchTool: URL] = [:]
    @StateObject private var launchCompletion = TerminalSkillCompletion()
    @FocusState private var focusOpen: Bool
    @Environment(\.isEnabled) private var enabled
    @AppStorage("oneComposerCommandReturn") private var commandReturn = false

    private var projectLauncher: some View {
        GeometryReader { geometry in
            let narrow = geometry.size.width < 510
            let gutter: CGFloat = narrow ? 15 : 22
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    let ratio = workspace.projectURL == nil ? 0.48 : 0.36
                    hero(narrow: narrow)
                        .frame(height: min(narrow ? 205 : 280, max(148, geometry.size.height * ratio)))
                    Rectangle().fill(TerminalInk.line).frame(height: 1)
                    VStack(alignment: .leading, spacing: 22) {
                        if let project = workspace.projectURL {
                            firstMessage(in: project)
                        } else if let onOpenRecent {
                            let recents = NSDocumentController.shared.recentDocumentURLs.filter { $0.hasDirectoryPath }
                            if !recents.isEmpty {
                                VStack(alignment: .leading, spacing: 5) {
                                    sectionHeading("最近项目", symbol: "folder.badge.clock")
                                    ForEach(recents.prefix(4), id: \.self) { url in
                                        Button { onOpenRecent(url) } label: {
                                            HStack {
                                                Text(url.lastPathComponent).font(.system(size: 13, weight: .medium))
                                                Spacer()
                                                Text(displayPath(url)).font(NWInk.mono(10)).foregroundStyle(TerminalInk.subtle)
                                                    .lineLimit(1).truncationMode(.middle)
                                            }.frame(height: 29).contentShape(Rectangle())
                                        }.buttonStyle(SignalControlStyle())
                                    }
                                }
                            }
                        }
                        if let error = session.errorMessage {
                            TerminalError(message: error)
                            if let project = workspace.projectURL, session.phase == .failed {
                                Button("重新连接 Codex") { workspace.openProject(project) }
                            }
                        }
                        if !workspace.history.isEmpty {
                            VStack(alignment: .leading, spacing: 0) {
                                sectionHeading("最近会话", symbol: "clock.arrow.circlepath")
                                ForEach(workspace.history.prefix(5)) { thread in
                                    Button { workspace.resumeThread(thread.id) } label: {
                                        HStack(spacing: 10) {
                                            Image(systemName: "text.bubble").foregroundStyle(TerminalInk.green)
                                            Text(workspace.displayTitle(for: thread)).lineLimit(1)
                                            Spacer(minLength: 3)
                                            if let date = thread.updatedAt {
                                                RelativeMinuteText(date: date).font(NWInk.mono(10)).foregroundStyle(TerminalInk.subtle)
                                            }
                                            Image(systemName: "chevron.right").font(.caption2).foregroundStyle(TerminalInk.subtle)
                                        }.font(.system(size: 13)).frame(height: 37).contentShape(Rectangle())
                                    }.buttonStyle(SignalControlStyle()).disabled(!workspace.canOpenThread)
                                    Rectangle().fill(TerminalInk.line).frame(height: 1)
                                }
                            }
                        } else {
                            VStack(alignment: .leading, spacing: 6) {
                                sectionHeading("本机命令行工具", symbol: "terminal")
                                ForEach([WorkbenchTool.codex, .claude, .shell]) { tool in
                                    let url = executablePaths[tool]
                                    let cliMode: CodexPresentation? = tool == .codex ? .cli : nil
                                    let toolLabel = cliMode?.label ?? tool.title
                                    Button {
                                        if let onLaunchTool { onLaunchTool(tool) }
                                        else if workspace.projectURL != nil { _ = workspace.openTerminal(tool) }
                                        else { onOpen() }
                                    } label: {
                                        HStack(spacing: 8) {
                                            OneToolGlyph(tool: tool, size: 15, tint: cliMode?.tint)
                                            Text(toolLabel).font(.system(size: 12, weight: .medium))
                                                .frame(minWidth: 68, alignment: .leading)
                                            if let url {
                                                Text(verbatim: displayPath(url)).font(NWInk.mono(10)).lineLimit(1)
                                                    .truncationMode(.middle).foregroundStyle(TerminalInk.subtle).help(url.path)
                                            } else {
                                                Text(pathsLoaded ? "未找到" : "查找中…").font(.caption).foregroundStyle(TerminalInk.subtle)
                                            }
                                            Spacer(minLength: 0)
                                            StationKeycap(text: action(for: tool).shortcut)
                                        }.frame(height: 25).contentShape(Rectangle())
                                    }.buttonStyle(SignalControlStyle(accent: cliMode?.tint ?? (tool == .claude ? NWInk.amber : TerminalInk.blue)))
                                        .help("打开 " + toolLabel)
                                }
                            }
                        }
                    }.padding(.horizontal, gutter).padding(.top, 18).padding(.bottom, 18)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .task {
            let paths = await Task.detached(priority: .utility) {
                [WorkbenchTool.codex, .claude, .shell].reduce(into: [WorkbenchTool: URL]()) { $0[$1] = $1.executableURL }
            }.value
            if !Task.isCancelled { executablePaths = paths; pathsLoaded = true }
        }
        .onReceive(NotificationCenter.default.publisher(for: .init("nullwave.focusConsole"))) { _ in
            if enabled && workspace.projectURL == nil { focusOpen = true }
        }
    }

    @State private var pathsLoaded = false

    private func action(for tool: WorkbenchTool) -> Action {
        switch tool {
        case .shell: return .newShell
        case .claude: return .newClaude
        default: return .codexCLI
        }
    }

    private func hero(narrow: Bool) -> some View {
        GeometryReader { geometry in
            ZStack(alignment: .leading) {
                LinearGradient(colors: [NWInk.panel, OneStyle.ink(0x0e1d1b), OneStyle.ink(0x10201e)],
                               startPoint: .leading, endPoint: .trailing)
                SignalDisplay().frame(width: geometry.size.width * (narrow ? 0.50 : 0.55))
                    .frame(maxWidth: .infinity, alignment: .trailing)
                VStack(alignment: .leading, spacing: 7) {
                    HStack(spacing: 6) {
                        Circle().fill(workspace.projectURL == nil ? TerminalInk.subtle : session.phase.terminalTint)
                            .frame(width: 5, height: 5)
                        Text(workspace.projectURL == nil ? "本地工作区" : "当前项目")
                        if workspace.projectURL != nil {
                            Text("／").foregroundStyle(TerminalInk.subtle.opacity(0.52))
                            Text(session.phase.terminalLabel)
                        }
                    }.font(NWInk.mono(10, .medium)).foregroundStyle(TerminalInk.subtle)
                    Text(workspace.projectURL?.lastPathComponent ?? "工作空间")
                        .font(.system(size: narrow ? 31 : 43, weight: .bold)).tracking(-1.2)
                        .lineLimit(2).minimumScaleFactor(0.76)
                    if let project = workspace.projectURL {
                        Text(verbatim: displayPath(project)).font(NWInk.mono(10))
                            .foregroundStyle(TerminalInk.subtle).lineLimit(1).truncationMode(.middle)
                            .help(project.path)
                    } else {
                        Button(action: onOpen) {
                            HStack(spacing: 7) {
                                Image(systemName: "folder")
                                Text("打开项目").font(.system(size: 12, weight: .semibold))
                                StationKeycap(text: Action.open.shortcut, onAccent: true)
                            }.foregroundStyle(NWInk.base).padding(.horizontal, 10)
                                .frame(height: 32).background(NWInk.green, in: RoundedRectangle(cornerRadius: 4))
                        }.buttonStyle(SignalControlStyle()).focused($focusOpen).padding(.top, 6)
                    }
                }
                .frame(width: geometry.size.width * (narrow ? 0.5 : 0.465), alignment: .leading)
                .padding(.leading, narrow ? 15 : 22)
            }
        }.clipped()
    }

    private func sectionHeading(_ title: String, symbol: String) -> some View {
        HStack(spacing: 7) {
            Image(systemName: symbol).font(.system(size: 13, weight: .medium)).foregroundStyle(TerminalInk.blue)
            Text(title).font(.system(size: 14, weight: .semibold))
        }.padding(.bottom, 3)
    }

    private func firstMessage(in project: URL) -> some View {
        let text = Binding(get: { launchDrafts[project] ?? "" }, set: { launchDrafts[project] = $0 })
        let send = {
            let prompt = text.wrappedValue.trimmingCharacters(in: .whitespacesAndNewlines)
            let media = workspace.browser.imageDraft
            let images = media.images
            guard workspace.projectURL == project, workspace.canOpenThread, media.preparing == 0,
                  !prompt.isEmpty || !images.isEmpty else { return }
            if !images.isEmpty {
                workspace.newCodexSession { session in
                    session.send(prompt, images: images)
                    media.remove(Set(images.map(\.id)))
                }
            } else if let onStartPrompt { onStartPrompt(prompt) }
            else { workspace.newCodexSession { $0.send(prompt) } }
            launchDrafts[project] = nil
        }
        return VStack(alignment: .leading, spacing: 2) {
            HStack {
                Label(CodexPresentation.workbench.label, systemImage: CodexPresentation.workbench.symbol)
                    .font(.system(size: 14, weight: .semibold)).foregroundStyle(CodexPresentation.workbench.tint)
                Spacer()
                StationKeycap(text: Action.terminal.shortcut).help("聚焦输入框")
            }.padding(.horizontal, 12).padding(.top, 10)
            ComposerImageArea(draft: workspace.browser.imageDraft) {
                HStack(spacing: 9) {
                    ComposerImageMenu(draft: workspace.browser.imageDraft)
                    ZStack(alignment: .leading) {
                        if text.wrappedValue.isEmpty {
                            Text("输入第一条消息…").font(typography.font(size: pointSize))
                                .foregroundStyle(TerminalInk.subtle).allowsHitTesting(false)
                        }
                        TerminalEditor(text: text, enabled: enabled,
                                       completion: launchCompletion, session: workspace.browser,
                                       enableSuggestions: false, submit: send)
                    }
                    Button(action: send) {
                        Image(systemName: "arrow.up").font(.system(size: 14, weight: .bold))
                            .foregroundStyle(NWInk.base).frame(width: 29, height: 29)
                            .background(NWInk.green, in: RoundedRectangle(cornerRadius: 4))
                    }.buttonStyle(SignalControlStyle()).accessibilityLabel("发送首条消息")
                        .help(commandReturn ? "⌘↵ 发送" : "↵ 发送")
                        .disabled(!workspace.canOpenThread || workspace.browser.imageDraft.preparing > 0 ||
                                  (text.wrappedValue.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && workspace.browser.imageDraft.images.isEmpty))
                }.padding(.horizontal, 13)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .background(NWInk.panel, in: RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(TerminalInk.blue.opacity(0.32)))
        .onChange(of: text.wrappedValue) { value in
            guard let onStartDraft, workspace.canOpenThread, enabled, workspace.browser.imageDraft.images.isEmpty, workspace.browser.imageDraft.preparing == 0,
                  ComposerToken.atCaret(value, NSRange(location: (value as NSString).length, length: 0)) != nil else { return }
            launchDrafts[project] = nil
            onStartDraft(value)
        }
    }
}

private struct SignalLaunchStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(TerminalInk.text)
            .background(TerminalInk.green.opacity(configuration.isPressed ? 0.12 : 0.025), in: RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(TerminalInk.line))
            .contentShape(Rectangle())
    }
}


private struct CodexTUISwitchControl: View {
    @ObservedObject var workspace: Workspace

    var body: some View {
        Group {
            switch workspace.codexTUISwitchState {
            case .idle:
                Button("在 CLI 中打开") { workspace.enterCodexTUI() }
                    .accessibilityIdentifier("codex-tui-open")
            case .waitingForTurn:
                Button("取消切换") { workspace.leaveCodexTUI() }
                    .accessibilityIdentifier("codex-tui-cancel")
            case .handingOff, .returning, .restoringWorkbench:
                HStack(spacing: 7) {
                    ProgressView().controlSize(.small)
                    Text(workspace.codexTUISwitchMessage ?? "正在切换")
                }
            case .active:
                Button("返回工作台") { workspace.leaveCodexTUI() }
                    .accessibilityIdentifier("codex-tui-return")
            case .failed(let message):
                HStack(spacing: 8) {
                    Text(message).lineLimit(2).frame(maxWidth: 260, alignment: .leading)
                    Button("重试") { workspace.enterCodexTUI() }
                        .accessibilityIdentifier("codex-tui-retry")
                }
            }
        }
        .font(.caption)
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(TerminalInk.panel.opacity(0.95), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(TerminalInk.line))
        .foregroundStyle(TerminalInk.text)
    }
}

private struct TranscriptTail: Equatable {
    let id: String
    let length: Int
    let webPreviews: [URL]

    init(_ message: SessionMessage) {
        id = message.id
        length = message.text.utf8.count
        webPreviews = message.webPreviews
    }
}

struct TranscriptViewport<Rows: RandomAccessCollection, Placeholder: View>: View where Rows.Element == TranscriptRow {
    let rows: Rows
    let reconnect: CodexReconnectStatus?
    let error: String?
    @Binding var follow: Bool
    var horizontalInset: CGFloat = 20
    var topInset: CGFloat = 18
    @ViewBuilder var placeholder: () -> Placeholder
    @State private var expandedGroups = Set<String>()
    @Environment(\.nativeTerminalType) private var typography
    private var pointSize: CGFloat { typography.pointSize }

    private var last: SessionMessage? {
        switch rows.last {
        case .message(let message): return message
        case .work(let messages): return messages.last
        case nil: return nil
        }
    }

    var body: some View {
        ScrollViewReader { reader in
            ZStack(alignment: .bottom) {
                transcript
                    .transcriptAnchor(follow: follow) {
                        if !rows.isEmpty { scrollToEnd(reader) }
                    }
                    .onChange(of: last.map(TranscriptTail.init)) { _ in
                        if follow { scrollToEnd(reader) }
                    }
                    .onChange(of: reconnect?.id) { id in
                        guard id != nil, follow else { return }
                        scrollToEnd(reader)
                    }
                    .onChange(of: typography) { _ in
                        if follow { scrollToEnd(reader) }
                    }
                    .onChange(of: follow) { enabled in
                        if enabled { scrollToEnd(reader, animated: true) }
                    }
                if !follow && !rows.isEmpty {
                    Button {
                        follow = true
                    } label: {
                        Label("回到最新", systemImage: "arrow.down")
                            .font(typography.font(size: pointSize * 0.78, weight: .semibold))
                            .padding(.horizontal, 14).padding(.vertical, 8)
                            .background(TerminalInk.raised, in: Capsule())
                            .overlay(Capsule().strokeBorder(TerminalInk.line))
                    }
                    .buttonStyle(.plain).foregroundStyle(TerminalInk.text)
                    .shadow(color: .black.opacity(0.28), radius: 10, y: 3)
                    .padding(.bottom, 14).transition(.move(edge: .bottom).combined(with: .opacity))
                    .accessibilityIdentifier("transcript-return-to-latest")
                }
            }
        }
    }

    private var transcript: some View {
        let gap = max(8, pointSize * 0.60 + typography.lineSpacing(size: pointSize))
        // Lay out the latest row and the end marker outside the estimated history.
        // A command or prompt may immediately follow a very tall Markdown reply.
        let tailCount = last?.role == "assistant" ? 1 : 2
        return ScrollView {
            VStack(alignment: .leading, spacing: gap) {
                if rows.isEmpty { placeholder() }
                if rows.count > tailCount {
                    LazyVStack(alignment: .leading, spacing: gap) {
                        ForEach(rows.dropLast(tailCount), content: rowView)
                    }
                }
                ForEach(rows.suffix(tailCount), content: rowView)
                if let reconnect {
                    CodexReconnectRow(status: reconnect)
                        .id(reconnect.id)
                        .padding(.horizontal, 10)
                } else if let error {
                    TerminalError(message: error).padding(.horizontal, 10)
                }
                Color.clear.frame(height: 18).id("output-end")
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, horizontalInset).padding(.top, topInset)
            .background {
                TranscriptScrollObserver(follow: follow) { latest in
                    if follow != latest { follow = latest }
                }.frame(width: 0, height: 0)
            }
        }
    }

    // A group can move from the live tail into lazy history as new replies arrive.
    private func rowView(_ row: TranscriptRow) -> TranscriptRowView {
        let id = row.id
        return TranscriptRowView(row: row, expanded: Binding(
            get: { expandedGroups.contains(id) },
            set: { if $0 { expandedGroups.insert(id) } else { expandedGroups.remove(id) } }
        ))
    }

    private func scrollToEnd(_ reader: ScrollViewProxy, animated: Bool = false) {
        if animated { withAnimation(.easeOut(duration: 0.22)) { reader.scrollTo("output-end", anchor: .bottom) } }
        else { reader.scrollTo("output-end", anchor: .bottom) }
    }
}

private extension View {
    @ViewBuilder
    func transcriptAnchor(follow: Bool, onAppear: @escaping () -> Void) -> some View {
        if #available(macOS 15.0, *) {
            defaultScrollAnchor(.bottom, for: .initialOffset)
                .defaultScrollAnchor(follow ? .bottom : nil, for: .sizeChanges)
        } else {
            self.onAppear(perform: onAppear)
        }
    }
}

private struct LiveTerminal: View {
    @Environment(\.nativeTerminalType) private var typography
    private var pointSize: CGFloat { typography.pointSize }
    @ObservedObject var session: Session
    @Binding var draft: String
    let onNew: () -> Void
    let canOpenThread: Bool
    @State private var follow = true
    @State private var showPrompts = false
    @State private var showWarnings = false
    @State private var warningIndex = 0
    @State private var pendingSubmit: String?
    @State private var submitInFlight = false
    @StateObject private var skillCompletion = TerminalSkillCompletion()
    @Environment(\.isEnabled) private var enabled

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            TranscriptViewport(rows: session.transcriptRows, reconnect: session.reconnectStatus,
                               error: session.errorMessage, follow: $follow) {
                if session.messages.isEmpty && session.errorMessage == nil && session.isResumingHistory {
                    HistoryLoadingRow(projectName: session.projectURL?.lastPathComponent)
                        .accessibilityIdentifier("history-loading-placeholder")
                } else if session.messages.isEmpty && session.errorMessage == nil && !session.isReadOnly {
                    VStack(alignment: .leading, spacing: 12) {
                        HStack(spacing: 12) {
                            SignalDisplay(animate: false).frame(width: 100, height: 61)
                            VStack(alignment: .leading, spacing: 4) {
                                Text("新建对话").font(.system(size: 22, weight: .semibold))
                                Text(session.projectURL?.lastPathComponent ?? "Codex").lineLimit(1)
                                    .font(NWInk.mono(11)).foregroundStyle(TerminalInk.subtle)
                            }
                        }
                        ViewThatFits(in: .horizontal) {
                            HStack(spacing: 8) { composerHints }
                            VStack(alignment: .leading, spacing: 6) { composerHints }
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading).padding(.bottom, 9)
                }
            }
            if session.phase == .running, let started = session.runningSince, session.reconnectStatus == nil {
                OneWorkingLine(started: started, pointSize: pointSize, operation: session.currentOperation)
            }
            if let approval = session.approval {
                VStack(alignment: .leading, spacing: 6) {
                    Label(approval.title, systemImage: "hand.raised").foregroundStyle(TerminalInk.amber)
                    ScrollView {
                        Text(verbatim: approval.detail).font(typography.font(size: pointSize * 0.8))
                            .lineSpacing(typography.lineSpacing(size: pointSize * 0.8))
                            .frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
                    }.frame(maxHeight: 96)
                    HStack {
                        Button("拒绝") { session.respondToApproval(allow: false, for: approval.id) }
                        Button("允许本次") { session.respondToApproval(allow: true, for: approval.id) }
                    }
                }
                .padding(10).background(TerminalInk.amber.opacity(0.08), in: RoundedRectangle(cornerRadius: 10))
            }
            if let prompt = session.userInputPrompt {
                VStack(alignment: .leading, spacing: 9) {
                    Label("Codex 正在等待回答", systemImage: "bubble.left.and.bubble.right")
                        .foregroundStyle(TerminalInk.cyan).fontWeight(.semibold)
                    VStack(alignment: .leading, spacing: 11) {
                            ForEach(prompt.questions) { question in
                                VStack(alignment: .leading, spacing: 5) {
                                    if !question.header.isEmpty {
                                        Text(verbatim: question.header.uppercased())
                                            .font(typography.font(size: max(9, pointSize * 0.68), weight: .semibold))
                                            .foregroundStyle(TerminalInk.subtle)
                                    }
                                    Text(verbatim: question.question)
                                        .font(typography.font(size: pointSize * 0.82, weight: .medium))
                                        .fixedSize(horizontal: false, vertical: true)
                                    ForEach(Array(question.options.enumerated()), id: \.element.id) { index, option in
                                        let selected = session.userInputAnswers[question.id]?.selectedOptions.contains(option.label) == true
                                        Button { session.toggleUserInputOption(questionID: question.id, option: option.label) } label: {
                                            HStack(alignment: .top, spacing: 7) {
                                                Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                                                    .foregroundStyle(selected ? TerminalInk.green : TerminalInk.subtle)
                                                VStack(alignment: .leading, spacing: 2) {
                                                    Text(verbatim: option.label).foregroundStyle(TerminalInk.text)
                                                    if !option.description.isEmpty {
                                                        Text(verbatim: option.description).font(.caption).foregroundStyle(TerminalInk.subtle)
                                                    }
                                                }
                                                Spacer(minLength: 0)
                                            }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                                        }
                                        .buttonStyle(.plain)
                                        .accessibilityLabel(option.label)
                                        .accessibilityValue(selected ? "已选择" : "未选择")
                                        .accessibilityIdentifier("codex-user-input-option-\(question.id)-\(index)")
                                    }
                                    if question.options.isEmpty || question.isOther {
                                        let binding = Binding(
                                            get: { session.userInputAnswers[question.id]?.text ?? "" },
                                            set: { session.setUserInputText(questionID: question.id, value: $0) }
                                        )
                                        Group {
                                            if question.isSecret {
                                                SecureField("输入回答", text: binding)
                                            } else {
                                                TextField("输入回答", text: binding)
                                            }
                                        }
                                        .textFieldStyle(.roundedBorder)
                                        .accessibilityIdentifier("codex-user-input-text-\(question.id)")
                                    }
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                            }
                    }.frame(maxHeight: 210, alignment: .top)
                    HStack {
                        Spacer()
                        Button("提交回答") { session.submitUserInput() }
                            .keyboardShortcut(.defaultAction)
                            .disabled(!session.canSubmitUserInput)
                            .accessibilityIdentifier("codex-user-input-submit")
                    }
                }
                .font(typography.font(size: pointSize * 0.78))
                .padding(10)
                .background(TerminalInk.cyan.opacity(0.08), in: RoundedRectangle(cornerRadius: 10))
                .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(TerminalInk.cyan.opacity(0.22)))
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("codex-user-input-prompt")
            }
            if session.isReadOnly {
                VStack(alignment: .leading, spacing: 8) {
                    Label("其他 Codex 客户端正在使用此会话，正在跟随已保存的记录。", systemImage: "lock")
                        .foregroundStyle(TerminalInk.amber)
                    HStack {
                        Button("重试写入连接") { session.retryWriting() }
                            .disabled(!session.canNavigate)
                        Button(action: onNew) {
                            HStack(spacing: 6) { OneToolGlyph(tool: .codex, size: 15); Text("新建 Codex 会话") }
                        }.disabled(!canOpenThread)
                    }.controlSize(.small)
                }
                .frame(maxWidth: .infinity, alignment: .leading).padding(12)
                .background(TerminalInk.input, in: RoundedRectangle(cornerRadius: 10))
            } else {
                if !session.pendingSteers.isEmpty {
                    pendingSteerTray
                }
                if !session.queuedSubmissions.isEmpty {
                    queuedPromptTray
                }
                if skillCompletion.mention != nil && enabled {
                    TerminalSkillPicker(completion: skillCompletion, pointSize: pointSize) { skill in
                        skillCompletion.choose(skill, session: session)
                    }
                }
                if let notice = skillCompletion.notice {
                    Text(verbatim: notice).font(typography.font(size: pointSize * 0.78)).foregroundStyle(TerminalInk.subtle).padding(.horizontal, 8)
                }
                composer
            }

            HStack(spacing: 8) {
                SessionStatusMark(phase: session.phase, tint: session.phase.terminalTint, dotSize: 5)
                Text(session.activityStatusText).foregroundStyle(session.phase.terminalTint)
                if !session.isReadOnly {
                    if UserDefaults.standard.bool(forKey: "oneComposerVim") { Text(skillCompletion.vimNormal ? "NORMAL" : "INSERT").foregroundStyle(TerminalInk.green) }
                    Text(session.canSteer
                         ? (UserDefaults.standard.bool(forKey: "oneComposerCommandReturn")
                            ? "⌘↵ 补充 · Tab 排队 · Esc 中断 · ↵ 换行"
                            : "↵ 补充 · Tab 排队 · Esc 中断 · ⇧↵ 换行") :
                         (UserDefaults.standard.bool(forKey: "oneComposerCommandReturn") ? "⌘↵ 发送 · ↵ 换行" : "↵ 发送 · ⇧↵ 换行"))
                        .lineLimit(1)
                }
                Spacer()
                if let id = session.threadID, let url = CodexDesktopThread.url(for: id) {
                    Button {
                        session.openInCodex { NSWorkspace.shared.open(url) }
                    } label: {
                        Image(systemName: "arrow.up.forward.app")
                    }
                    .disabled(!session.canNavigate || session.messages.isEmpty)
                    .accessibilityLabel("在 Codex 中打开此会话")
                    .help(session.canNavigate ? "在 Codex 官方客户端继续此会话" : "当前操作结束后可在 Codex 中继续")
                }
                StationKeycap(text: Action.terminal.shortcut).help("聚焦输入框")
                Button { follow.toggle() } label: {
                    Image(systemName: follow ? "arrow.down.to.line" : "pause")
                }.help(follow ? "暂停跟随输出" : "跟随最新输出")
                    .accessibilityLabel(follow ? "暂停跟随输出" : "跟随最新输出")
                Button { showPrompts.toggle() } label: { Image(systemName: "clock.arrow.circlepath") }
                    .accessibilityLabel("提示词足迹").help("提示词足迹")
                    .popover(isPresented: $showPrompts, arrowEdge: .top) {
                        TerminalPromptHistory(messages: session.messages, actionLabel: session.isReadOnly ? "复制提示词" : "填入输入框") { prompt in
                            if session.isReadOnly {
                                NSPasteboard.general.clearContents()
                                NSPasteboard.general.setString(prompt, forType: .string)
                            } else {
                                draft = prompt
                            }
                            showPrompts = false
                        }
                    }
                if !session.warnings.isEmpty {
                    Button { showWarnings = true; warningIndex = max(0, session.warnings.count - 1) } label: {
                        Label("\(session.warnings.count) 条告警", systemImage: "exclamationmark.triangle.fill")
                            .foregroundStyle(TerminalInk.amber)
                    }
                    .help("查看告警  F2")
                    .popover(isPresented: $showWarnings, arrowEdge: .bottom) {
                        WarningReviewPanel(warnings: session.warnings, index: $warningIndex)
                    }
                }
            }
            .buttonStyle(.plain).font(typography.font(size: max(10, pointSize * 0.65)))
            .foregroundStyle(TerminalInk.subtle).padding(.horizontal, 20).frame(minHeight: 30)
        }
        .overlay(alignment: .bottom) {
            if let prompt = session.mcpElicitationPrompt {
                CodexMCPElicitationView(session: session, prompt: prompt, pointSize: pointSize)
                    .frame(maxWidth: 700)
                    .padding(.horizontal, 14)
                    .padding(.bottom, 68)
                    .zIndex(3)
            }
        }
        .background {
            TerminalFunctionKeyHandler(enabled: !session.warnings.isEmpty) {
                warningIndex = max(0, session.warnings.count - 1)
                showWarnings = true
            }.frame(width: 0, height: 0)
        }
        .sheet(isPresented: $skillCompletion.feedbackOpen) {
            ComposerFeedbackView(session: session) { skillCompletion.feedbackOpen = false }
        }
        .environment(\.transcriptSession, session)
        .environment(\.addConversationImage, session.isReadOnly ? nil : { url in
            session.imageDraft.addFiles([url])
        })
        .background { BackdropWindowObserver { session.setTranscriptVisible($0) } }
        .onDisappear { session.setTranscriptVisible(false); skillCompletion.invalidate() }
        .onChange(of: enabled) { active in if !active { skillCompletion.dismiss() } }
        .onChange(of: draft) { edited in
            if edited != pendingSubmit { pendingSubmit = nil }
        }
        .onChange(of: session.canSend) { ready in
            guard ready, let submitted = pendingSubmit else { return }
            pendingSubmit = nil
            if draft == submitted { send() }
        }
    }

    @ViewBuilder private var composerHints: some View {
        composerHint("/", label: "查看命令")
        composerHint("@", label: "引用文件")
        composerHint("$", label: "选择技能")
    }

    private func composerHint(_ token: String, label: String) -> some View {
        Button {
            let space = draft.isEmpty || draft.last?.isWhitespace == true ? "" : " "
            draft += space + token
            DispatchQueue.main.async { NotificationCenter.default.post(name: .init("nullwave.focusConsole"), object: nil) }
        } label: {
            HStack(spacing: 6) {
                Text(verbatim: token).font(NWInk.mono(12, .bold)).foregroundStyle(TerminalInk.blue)
                Text(label).font(.system(size: 11))
            }.padding(.horizontal, 8).frame(height: 25)
                .background(TerminalInk.input, in: RoundedRectangle(cornerRadius: 4))
                .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(TerminalInk.line))
        }.buttonStyle(SignalControlStyle(accent: TerminalInk.blue)).disabled(!session.canSubmit)
    }

    private var queuedPromptTray: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack {
                Label("等待队列 · \(session.queuedSubmissions.count)", systemImage: "text.line.first.and.arrowtriangle.forward")
                    .font(typography.font(size: max(10, pointSize * 0.72), weight: .semibold))
                    .foregroundStyle(TerminalInk.amber)
                Spacer()
                if session.canSend {
                    Button("运行下一条") { session.startQueuedSubmission() }
                        .font(typography.font(size: max(9, pointSize * 0.68)))
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("codex-queue-start-next")
                }
            }
            Text(session.readyStatusText == "已中断" && session.canSend
                 ? "已暂停，点击运行下一条继续" : "当前回合结束后，按顺序自动发送")
                .font(typography.font(size: max(9, pointSize * 0.68)))
                .foregroundStyle(TerminalInk.subtle)
                .accessibilityIdentifier("codex-queue-timing")
            ForEach(session.queuedSubmissions) { queued in
                let index = session.queuedSubmissions.firstIndex(where: { $0.id == queued.id }) ?? 0
                HStack(spacing: 7) {
                    Text("\(index + 1)").font(NWInk.mono(9)).foregroundStyle(TerminalInk.subtle)
                    Text(verbatim: queued.preview).font(typography.font(size: max(9, pointSize * 0.68)))
                        .lineLimit(1).truncationMode(.tail).foregroundStyle(TerminalInk.text)
                    if queued.imageCount > 0 {
                        Text("+\(queued.imageCount) 图").font(typography.font(size: max(8, pointSize * 0.62)))
                            .foregroundStyle(TerminalInk.subtle)
                    }
                    Spacer(minLength: 2)
                    Button { session.moveQueuedSubmission(queued.id, by: -1) } label: {
                        Image(systemName: "arrow.up").frame(width: 20, height: 18)
                    }.disabled(index == 0).help("提前")
                    Button { session.moveQueuedSubmission(queued.id, by: 1) } label: {
                        Image(systemName: "arrow.down").frame(width: 20, height: 18)
                    }.disabled(index == session.queuedSubmissions.count - 1).help("延后")
                    Button { session.deleteQueuedSubmission(queued.id) } label: {
                        Image(systemName: "xmark").frame(width: 20, height: 18)
                    }.help("移出队列").accessibilityIdentifier("codex-queue-delete-\(queued.id)")
                }
                .buttonStyle(.plain)
            }
        }
        .padding(.horizontal, 10).padding(.vertical, 7)
        .background(TerminalInk.input.opacity(0.84), in: RoundedRectangle(cornerRadius: 9))
        .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(TerminalInk.amber.opacity(0.25)))
        .padding(.horizontal, 14).padding(.bottom, 5)
        .accessibilityIdentifier("codex-queue-tray")
    }

    private var pendingSteerTray: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack {
                Label("下次工具调用后提交 · \(session.pendingSteers.count)", systemImage: "arrow.turn.down.right")
                    .font(typography.font(size: max(10, pointSize * 0.72), weight: .semibold))
                    .foregroundStyle(TerminalInk.cyan)
                Spacer()
                if session.canSend {
                    Button("立即提交") { session.retryPendingSteers() }
                        .font(typography.font(size: max(9, pointSize * 0.68)))
                        .buttonStyle(.plain)
                }
            }
            Text(session.canSteer ? "按 Esc 中断当前回合并立即提交" : "等待 Codex 确认消息")
                .font(typography.font(size: max(9, pointSize * 0.68)))
                .foregroundStyle(TerminalInk.subtle)
            ForEach(session.pendingSteers) { pending in
                HStack(spacing: 7) {
                    Text(verbatim: pending.preview).font(typography.font(size: max(9, pointSize * 0.68)))
                        .lineLimit(2).foregroundStyle(TerminalInk.text)
                    if pending.imageCount > 0 {
                        Text("+\(pending.imageCount) 图").font(typography.font(size: max(8, pointSize * 0.62)))
                            .foregroundStyle(TerminalInk.subtle)
                    }
                    Spacer(minLength: 0)
                }
            }
        }
        .padding(.horizontal, 10).padding(.vertical, 7)
        .background(TerminalInk.input.opacity(0.84), in: RoundedRectangle(cornerRadius: 9))
        .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(TerminalInk.cyan.opacity(0.25)))
        .padding(.horizontal, 14).padding(.bottom, 5)
        .accessibilityIdentifier("codex-pending-steer-tray")
    }

    private var composer: some View {
        ComposerImageArea(draft: session.imageDraft) {
            HStack(alignment: .center, spacing: 3) {
                ComposerImageMenu(draft: session.imageDraft)
                Text("❯").font(typography.font(size: pointSize, weight: .bold))
                    .foregroundStyle(TerminalInk.green)
                ZStack(alignment: .leading) {
                    if draft.isEmpty {
                        Text("输入消息，@ 引用文件，/ 选择命令").foregroundStyle(TerminalInk.subtle)
                            .font(typography.font(size: pointSize)).padding(.leading, 2)
                            .allowsHitTesting(false)
                    }
                    TerminalEditor(text: $draft, enabled: enabled && !session.isReadOnly,
                                   completion: skillCompletion, session: session, submit: send, enqueue: enqueue)
                }
                if session.phase == .running || session.phase == .waiting {
                    Button { session.stop() } label: { Label("停止", systemImage: "stop.fill") }
                        .help("中断当前回复").controlSize(.small)
                }
                if !draft.isEmpty || !session.imageDraft.images.isEmpty {
                    Button(action: send) {
                        Image(systemName: "arrow.turn.down.left")
                    }
                    .accessibilityLabel(session.canSteer ? "补充到当前回合" : "发送消息")
                    .help(session.canSteer ? "补充到当前回合 · Tab 排队" : "发送消息")
                    .disabled(submitInFlight || !session.canSubmit || session.imageDraft.preparing > 0 || (draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && session.imageDraft.images.isEmpty))
                    if session.canQueue {
                        Button(action: enqueue) { Image(systemName: "text.badge.plus") }
                            .accessibilityLabel("排到后续回合")
                            .help("排到当前回合结束后发送 · Tab")
                            .disabled(submitInFlight || session.imageDraft.preparing > 0 || (draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && session.imageDraft.images.isEmpty))
                    }
                }
            }
        }
        .padding(.horizontal, 16).padding(.vertical, 3)
        .fixedSize(horizontal: false, vertical: true)
        .background(TerminalInk.input, in: RoundedRectangle(cornerRadius: 11, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 11, style: .continuous).strokeBorder(TerminalInk.line))
        .padding(.horizontal, 14)
    }

    private func send() {
        guard !submitInFlight else { return }
        let prompt = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        let images = session.imageDraft.images
        guard session.imageDraft.preparing == 0, !prompt.isEmpty || !images.isEmpty else { return }
        if images.isEmpty, skillCompletion.submitCommand(prompt, session: session) { return }
        if !session.canSend && !session.canSteer {
            if session.threadID == nil && (session.phase == .idle || session.phase == .connecting) {
                pendingSubmit = draft
            }
            return
        }
        submitInFlight = true
        let originalDraft = draft
        let skills = SkillMention.referencedSkills(in: prompt, chosen: session.draftSkillSelections)
        let mentions = ComposerFileReference.mentions(in: prompt, selected: session.draftAppSelections)
        let selectedSkills = skills
        let selectedMentions = mentions
        clearComposerDraft(prompt: originalDraft, skills: selectedSkills, mentions: selectedMentions, images: images)
        let completion: (String?) -> Void = { problem in
            submitInFlight = false
            guard let problem else { return }
            if draft.isEmpty { draft = originalDraft }
            else { draft = originalDraft + "\n" + draft }
            session.imageDraft.restore(images)
            for skill in selectedSkills where session.draftSkillSelections[skill.name] == nil {
                session.draftSkillSelections[skill.name] = skill
            }
            for mention in selectedMentions where session.draftAppSelections[ComposerFileReference.text(mention.name)] == nil {
                session.draftAppSelections[ComposerFileReference.text(mention.name)] = mention
            }
            skillCompletion.notice = problem
        }
        if session.canSteer {
            session.steer(prompt, skills: skills, mentions: mentions, images: images, completion: completion)
        } else {
            session.send(prompt, skills: skills, mentions: mentions, images: images, completion: completion)
        }
    }

    private func enqueue() {
        guard !submitInFlight else { return }
        guard session.canQueue else { send(); return }
        let prompt = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        let images = session.imageDraft.images
        guard session.imageDraft.preparing == 0, !prompt.isEmpty || !images.isEmpty else { return }
        submitInFlight = true
        let originalDraft = draft
        let skills = SkillMention.referencedSkills(in: prompt, chosen: session.draftSkillSelections)
        let mentions = ComposerFileReference.mentions(in: prompt, selected: session.draftAppSelections)
        clearComposerDraft(prompt: originalDraft, skills: skills, mentions: mentions, images: images)
        session.queue(prompt, skills: skills, mentions: mentions, images: images) { problem in
            submitInFlight = false
            guard let problem else { return }
            if draft.isEmpty { draft = originalDraft }
            else { draft = originalDraft + "\n" + draft }
            session.imageDraft.restore(images)
            for skill in skills where session.draftSkillSelections[skill.name] == nil {
                session.draftSkillSelections[skill.name] = skill
            }
            for mention in mentions where session.draftAppSelections[ComposerFileReference.text(mention.name)] == nil {
                session.draftAppSelections[ComposerFileReference.text(mention.name)] = mention
            }
            skillCompletion.notice = problem
        }
    }

    private func clearComposerDraft(prompt: String, skills: [InlineSkill], mentions: [InlineSkill], images: [ComposerImage]) {
        session.imageDraft.remove(Set(images.map(\.id)))
        for skill in skills where session.draftSkillSelections[skill.name] == skill {
            session.draftSkillSelections[skill.name] = nil
        }
        for mention in mentions where session.draftAppSelections[ComposerFileReference.text(mention.name)] == mention {
            session.draftAppSelections[ComposerFileReference.text(mention.name)] = nil
        }
        if draft == prompt { draft = "" }
        skillCompletion.notice = nil
        skillCompletion.dismiss()
    }
}

private struct TerminalPromptHistory: View {
    let messages: [SessionMessage]
    let actionLabel: String
    let select: (String) -> Void
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("提示词足迹").font(.headline)
            let prompts = messages.filter { $0.role == "user" }
            if prompts.isEmpty {
                Text("当前会话还没有提示词").foregroundStyle(.secondary)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 8) {
                        ForEach(prompts.reversed()) { prompt in
                            Button { select(prompt.text) } label: {
                                Text(verbatim: prompt.text).multilineTextAlignment(.leading).lineLimit(4)
                                    .padding(8).frame(maxWidth: .infinity, alignment: .leading)
                                    .background(TerminalInk.prompt, in: RoundedRectangle(cornerRadius: 5))
                            }.buttonStyle(.plain).help(actionLabel)
                        }
                    }
                }.frame(maxHeight: 300)
            }
        }.padding(14).frame(width: 310, alignment: .leading)
    }
}

private struct TerminalError: View {
    @Environment(\.nativeTerminalType) private var typography
    private var pointSize: CGFloat { typography.pointSize }
    let message: String
    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Text("!").fontWeight(.bold)
            Text(verbatim: message).textSelection(.enabled)
        }
        .font(typography.font(size: pointSize * 0.84)).foregroundStyle(TerminalInk.pink)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct WarningReviewPanel: View {
    let warnings: [CodexTUIEvent]
    @Binding var index: Int
    private var currentIndex: Int { min(max(index, 0), max(0, warnings.count - 1)) }
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Warnings · \(currentIndex + 1) of \(warnings.count)")
                    .font(.system(size: 14, weight: .semibold)).foregroundStyle(TerminalInk.amber)
                Spacer()
                Button { index = max(0, currentIndex - 1) } label: { Image(systemName: "chevron.left") }
                    .disabled(currentIndex == 0).accessibilityLabel("上一条告警")
                Button { index = min(warnings.count - 1, currentIndex + 1) } label: { Image(systemName: "chevron.right") }
                    .disabled(currentIndex >= warnings.count - 1).accessibilityLabel("下一条告警")
            }
            if warnings.indices.contains(currentIndex) {
                let lines = warnings[currentIndex].text.split(separator: "\n", omittingEmptySubsequences: false)
                VStack(alignment: .leading, spacing: 7) {
                    if let title = lines.first { Text(String(title)).fontWeight(.semibold).foregroundStyle(TerminalInk.text) }
                    Text(lines.dropFirst().joined(separator: "\n"))
                        .foregroundStyle(TerminalInk.text.opacity(0.9))
                        .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                }
            }
        }
        .padding(14).frame(width: 390, alignment: .leading).background(TerminalInk.panel)
    }
}

private struct TranscriptScrollObserver: NSViewRepresentable {
    let follow: Bool
    let changed: (Bool) -> Void

    final class ObserverView: NSView {
        var changed: ((Bool) -> Void)?
        private weak var observedScrollView: NSScrollView?
        private var tokens: [NSObjectProtocol] = []
        var following = true
        private var userScrolling = false
        private var updateScheduled = false

        override func viewDidMoveToWindow() { super.viewDidMoveToWindow(); attach() }
        override func viewDidMoveToSuperview() { super.viewDidMoveToSuperview(); attach() }

        func attach() {
            guard window != nil else { return }
            var candidate: NSView? = superview
            while let view = candidate, !(view is NSScrollView) { candidate = view.superview }
            guard let scrollView = candidate as? NSScrollView else { return }
            guard observedScrollView !== scrollView else { updatePosition(); return }
            detach()
            observedScrollView = scrollView
            for name in [NSScrollView.willStartLiveScrollNotification, NSScrollView.didEndLiveScrollNotification] {
                tokens.append(NotificationCenter.default.addObserver(forName: name, object: scrollView, queue: .main) { [weak self] notification in
                    guard let self else { return }
                    self.userScrolling = notification.name == NSScrollView.willStartLiveScrollNotification
                    self.updatePosition(userInitiated: true)
                })
            }
            scrollView.contentView.postsBoundsChangedNotifications = true
            tokens.append(NotificationCenter.default.addObserver(forName: NSView.boundsDidChangeNotification,
                                                                  object: scrollView.contentView, queue: .main) { [weak self] _ in
                self?.updatePosition()
            })
            if let document = scrollView.documentView {
                document.postsFrameChangedNotifications = true
                tokens.append(NotificationCenter.default.addObserver(forName: NSView.frameDidChangeNotification,
                                                                      object: document, queue: .main) { [weak self] _ in
                    self?.updatePosition()
                })
            }
            DispatchQueue.main.async { [weak self] in self?.updatePosition() }
        }

        func updatePosition(userInitiated: Bool = false) {
            guard let scrollView = observedScrollView,
                  let document = scrollView.documentView else { return }
            let visible = document.visibleRect
            let bottomGap = document.isFlipped
                ? document.bounds.maxY - visible.maxY
                : visible.minY - document.bounds.minY
            if userInitiated || userScrolling {
                let latest = bottomGap <= 28
                if following != latest {
                    following = latest
                    changed?(latest)
                }
            }
            // Layout growth is not a request to leave the latest message. Wait for
            // the current layout pass before moving the clip view to its new end.
            guard following, !userScrolling, bottomGap > 1, !updateScheduled else { return }
            updateScheduled = true
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                self.updateScheduled = false
                guard self.following, !self.userScrolling,
                      let scrollView = self.observedScrollView,
                      let document = scrollView.documentView else { return }
                let clip = scrollView.contentView
                let y = document.isFlipped
                    ? max(document.bounds.minY, document.bounds.maxY - clip.bounds.height)
                    : document.bounds.minY
                clip.scroll(to: NSPoint(x: clip.bounds.minX, y: y))
                scrollView.reflectScrolledClipView(clip)
            }
        }

        func detach() {
            tokens.forEach { NotificationCenter.default.removeObserver($0) }
            tokens.removeAll()
            observedScrollView = nil
        }

        override func removeFromSuperview() { detach(); super.removeFromSuperview() }
        deinit { detach() }
    }

    func makeNSView(context: Context) -> ObserverView {
        let view = ObserverView()
        view.following = follow
        view.changed = changed
        return view
    }
    func updateNSView(_ view: ObserverView, context: Context) {
        view.following = follow
        view.changed = changed
        view.attach()
    }
}

private struct TerminalFunctionKeyHandler: NSViewRepresentable {
    let enabled: Bool
    let action: () -> Void
    final class Monitor: NSView {
        var enabled = false
        var action: (() -> Void)?
        private var token: Any?
        override func viewDidMoveToWindow() { super.viewDidMoveToWindow(); restart() }
        func restart() {
            if let token { NSEvent.removeMonitor(token); self.token = nil }
            guard enabled, window != nil else { return }
            token = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                guard let self, self.enabled, event.keyCode == 120,
                      event.modifierFlags.intersection([.command, .control, .option]).isEmpty,
                      event.window == nil || event.window === self.window else { return event }
                self.action?(); return nil
            }
        }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        deinit { if let token { NSEvent.removeMonitor(token) } }
    }
    func makeNSView(context: Context) -> Monitor {
        let view = Monitor(); view.enabled = enabled; view.action = action; return view
    }
    func updateNSView(_ view: Monitor, context: Context) {
        view.action = action
        if view.enabled != enabled { view.enabled = enabled; view.restart() }
    }
}

private struct HistoryLoadingRow: View {
    @Environment(\.nativeTerminalType) private var typography
    let projectName: String?

    var body: some View {
        HStack(spacing: 11) {
            ProgressView()
                .controlSize(.small)
                .tint(TerminalInk.cyan)
            VStack(alignment: .leading, spacing: 3) {
                Text("正在恢复会话")
                    .font(typography.font(size: typography.pointSize, weight: .semibold))
                    .foregroundStyle(TerminalInk.text)
                    .accessibilityIdentifier("history-loading-title")
                if let projectName {
                    Text(verbatim: projectName)
                        .font(typography.font(size: typography.pointSize * 0.78))
                        .foregroundStyle(TerminalInk.subtle)
                        .lineLimit(1)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(TerminalInk.input, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(TerminalInk.line.opacity(0.8), lineWidth: 1)
        }
    }
}

struct FileChangeRow: View {
    let message: SessionMessage
    var compact = false
    @Environment(\.conversationActivityPreview) private var activityPreview
    @Environment(\.transcriptSession) private var source
    @Environment(\.nativeTerminalType) private var typography

    private var size: CGFloat { typography.pointSize * (compact ? 0.9 : 1) }
    private var changes: [FileChangeReference] { message.activity?.fileChanges ?? [] }
    private var changeGroups: [FileChangeGroup] { FileChangeGroup.group(changes) }
    private var operation: FileChangeOperation {
        FileChangeOperation.combined(changes)
    }
    private var summaryTitle: String {
        let count = changeGroups.count
        guard count > 0 else { return message.text }
        return operation.summary(fileCount: count, status: message.activity?.status ?? "")
    }
    private var inlineSummary: Text {
        guard !changeGroups.isEmpty else { return Text(verbatim: summaryTitle) }
        return changeGroups.reduce(Text(verbatim: summaryTitle)) { result, group in
            let name = (group.path as NSString).lastPathComponent
            var file = Text(verbatim: " · " + name)
            if group.additions > 0 {
                file = file + Text(verbatim: " +\(group.additions)").foregroundColor(TerminalInk.green)
            }
            if group.deletions > 0 {
                if group.additions > 0 { file = file + Text(verbatim: ", ").foregroundColor(TerminalInk.subtle) }
                else { file = file + Text(verbatim: " ") }
                file = file + Text(verbatim: "-\(group.deletions)").foregroundColor(TerminalInk.pink)
            }
            return result + file
        }
    }
    private var tint: Color {
        switch message.activity?.status {
        case "inProgress": TerminalInk.cyan
        case "failed", "declined": TerminalInk.pink
        case "interrupted": TerminalInk.amber
        default: TerminalInk.subtle
        }
    }

    var body: some View {
        Button {
            activityPreview?(message, source)
        } label: {
            HStack(spacing: 8) {
                Image(systemName: operation.icon).frame(width: size)
                inlineSummary.lineLimit(1).truncationMode(.middle)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .font(typography.font(size: size))
        .foregroundStyle(tint)
        .disabled(activityPreview == nil)
        .accessibilityHint("打开文件变更详情")
    }
}

struct FileChangeGroup: Identifiable {
    let path: String
    var changes: [FileChangeReference]

    var id: String { path }
    var operation: FileChangeOperation { FileChangeOperation.combined(changes) }
    var additions: Int { changes.reduce(0) { $0 + $1.additions } }
    var deletions: Int { changes.reduce(0) { $0 + $1.deletions } }
    static func group(_ changes: [FileChangeReference]) -> [FileChangeGroup] {
        var groups = [FileChangeGroup]()
        var indices = [String: Int]()
        for change in changes {
            if let index = indices[change.path] {
                groups[index].changes.append(change)
            } else {
                indices[change.path] = groups.count
                groups.append(FileChangeGroup(path: change.path, changes: [change]))
            }
        }
        return groups
    }
}

struct FileChangeStats: View {
    let additions: Int
    let deletions: Int
    let typography: TerminalTypography
    var size: CGFloat? = nil

    var body: some View {
        HStack(spacing: 0) {
            if additions > 0 {
                Text("+\(additions)").foregroundStyle(TerminalInk.green)
            }
            if additions > 0 && deletions > 0 {
                Text(", ").foregroundStyle(TerminalInk.subtle)
            }
            if deletions > 0 {
                Text("-\(deletions)").foregroundStyle(TerminalInk.pink)
            }
        }
        .font(typography.font(size: (size ?? typography.pointSize) * 0.88))
        .fixedSize()
        .accessibilityElement(children: .combine)
    }
}

struct ChangeSnippet: View {
    let change: FileChangeReference
    @Environment(\.nativeTerminalType) private var typography
    private var rows: [(kind: Character, number: String, text: String)] {
        let result: [(Character, String, String)] = change.diffLines.map {
            ($0.kind, $0.kind == "-" ? "" : String($0.lineNumber), $0.text)
        }
        let changed = result.indices.filter { result[$0].0 != " " }
        guard let first = changed.first else { return Array(result.prefix(8)) }
        let lower = max(0, first - 1)
        let upper = min(result.count, (changed.last ?? first) + 2)
        return Array(result[lower..<upper])
    }
    var body: some View {
        ScrollView(.horizontal, showsIndicators: true) {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                    HStack(spacing: 6) {
                        Text(row.number).frame(width: 34, alignment: .trailing).foregroundStyle(TerminalInk.subtle)
                        Text(String(row.kind)).frame(width: 10).foregroundStyle(row.kind == "+" ? TerminalInk.green : row.kind == "-" ? TerminalInk.pink : TerminalInk.subtle)
                        Text(row.text).fixedSize(horizontal: true, vertical: false)
                            .foregroundStyle(row.kind == "+" ? TerminalInk.green : row.kind == "-" ? TerminalInk.pink : TerminalInk.text)
                    }
                    .font(typography.font(size: typography.pointSize * 0.88))
                }
            }
            .padding(6)
        }
        .background(TerminalInk.input.opacity(0.7), in: RoundedRectangle(cornerRadius: 5))
    }
}

struct TerminalItem: View {
    @Environment(\.nativeTerminalType) private var typography
    private var pointSize: CGFloat { typography.pointSize }
    let message: SessionMessage
    var body: some View {
        if message.role == "warning" || message.role == "notice" {
            let lines = message.text.split(separator: "\n", omittingEmptySubsequences: false)
            let tint = message.role == "warning" ? TerminalInk.amber : TerminalInk.cyan
            HStack(alignment: .top, spacing: 8) {
                Image(systemName: message.role == "warning" ? "exclamationmark.triangle.fill" : "info.circle.fill")
                    .font(.system(size: pointSize * 0.82, weight: .semibold))
                    .foregroundStyle(tint)
                    .padding(.top, 2)
                VStack(alignment: .leading, spacing: 3) {
                    if let title = lines.first {
                        Text(verbatim: String(title)).fontWeight(.semibold).foregroundStyle(tint)
                    }
                    let detail = lines.dropFirst().joined(separator: "\n")
                    if !detail.isEmpty {
                        Text(verbatim: detail).foregroundStyle(TerminalInk.text.opacity(0.92))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .textSelection(.enabled)
            }
            .font(typography.font(size: pointSize))
            .lineSpacing(typography.lineSpacing(size: pointSize))
            .padding(.horizontal, 10).padding(.vertical, 8)
            .background(tint.opacity(0.08), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(tint.opacity(0.18)))
        } else if message.role == "user" {
            HStack(alignment: message.text.isEmpty ? .center : .firstTextBaseline, spacing: 8) {
                Image(systemName: "chevron.right").font(.system(size: pointSize * 0.69, weight: .semibold)).foregroundStyle(TerminalInk.blue)
                VStack(alignment: .leading, spacing: 6) {
                    if !message.images.isEmpty { TranscriptImageGallery(images: message.images) }
                    if !message.text.isEmpty { TerminalAnswer(source: message.text) }
                }.frame(maxWidth: .infinity, alignment: .leading)
                Spacer(minLength: 0)
            }
            .font(typography.font(size: pointSize))
            .padding(.horizontal, 13).padding(.vertical, pointSize * 0.62)
            .background(TerminalInk.prompt, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(TerminalInk.blue.opacity(0.30)))
        } else if let targets = message.activity?.agentTargets, !targets.isEmpty {
            AgentActivityRow(title: message.text, targets: targets)
                .padding(.leading, 3)
        } else if let changes = message.activity?.fileChanges, !changes.isEmpty {
            FileChangeRow(message: message)
        } else if message.role == "tool", message.activity != nil {
            ActivityDetailRow(message: message).padding(.horizontal, 3)
        } else if message.role == "tool" {
            VStack(alignment: .leading, spacing: 3) {
                Text(verbatim: message.text).foregroundStyle(TerminalInk.subtle).lineLimit(2)
                if !message.images.isEmpty { TranscriptImageGallery(images: message.images) }
            }.font(typography.font(size: pointSize)).padding(.horizontal, 3)
        } else if message.role == "interrupted" {
            HStack(alignment: .firstTextBaseline, spacing: 7) {
                Text("■").foregroundStyle(TerminalInk.amber)
                Text(verbatim: message.text).foregroundStyle(TerminalInk.amber.opacity(0.92)).textSelection(.enabled)
            }.font(typography.font(size: pointSize))
                .padding(.leading, 3)
        } else {
            HStack(alignment: .firstTextBaseline, spacing: 7) {
                Text("•").foregroundStyle(message.role == "assistant" ? TerminalInk.green : TerminalInk.subtle)
                if message.role == "assistant" {
                    TerminalAnswer(source: message.text).frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    Text(verbatim: message.text).foregroundStyle(TerminalInk.subtle)
                        .frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
                }
            }
            .font(typography.font(size: pointSize))
            .padding(.leading, 2).padding(.trailing, 9)
        }
    }
}

private struct AgentActivityRow: View {
    let title: String
    let targets: [AgentThreadTarget]
    @Environment(\.openChildThread) private var openChild
    @Environment(\.nativeTerminalType) private var typography
    @ObservedObject private var themeAppearance = ThemeAppearance.shared
    private var theme: String { themeAppearance.effectiveTheme }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(targets, id: \.id) { target in
                Button { openChild?(target.id, target.path) } label: {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text("•").foregroundStyle(TerminalInk.cyan)
                        Text(verbatim: title).foregroundStyle(TerminalInk.text)
                        Text(verbatim: target.path).underline().foregroundStyle(OneStyle.fileSwatches(theme)[1])
                    }
                }
                .accessibilityLabel(title + " " + target.path + "，查看子代理会话")
                .help("在右侧查看 " + target.path)
            }
        }
        .font(typography.font(size: typography.pointSize))
        .buttonStyle(.plain)
        .disabled(openChild == nil)
    }
}

/// Measures visual lines at the proposed width, including soft wraps and the blank line after Return.
/// AppKit keeps the insertion point and marked text on the same layout as committed text.
class NativeComposerInput: NSTextView {
    private static let verticalPadding: CGFloat = 5

    override var textContainerOrigin: NSPoint {
        var origin = super.textContainerOrigin
        guard let layoutManager, let textContainer, let viewport = enclosingScrollView?.contentSize else {
            return origin
        }
        // TextKit includes spacing between lines, but no trailing gap below a single line.
        // Shift the drawing and caret origin together without growing the scrollable document.
        let height = layoutManager.usedRect(for: textContainer).height
        origin.y = max(origin.y, ceil((viewport.height - height) / 2))
        return origin
    }

    var needsInitialFocus = false { didSet { requestInitialFocus() } }
    private var offeredInitialFocus = false

    private func requestInitialFocus() {
        guard needsInitialFocus, !offeredInitialFocus, let window else { return }
        offeredInitialFocus = true
        DispatchQueue.main.async { [weak self, weak window] in
            guard let self, let window, self.window === window, self.isEditable,
                  !self.isHiddenOrHasHiddenAncestor else { return }
            window.makeFirstResponder(self)
        }
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        requestInitialFocus()
        let center = NotificationCenter.default, name = Notification.Name("nullwave.focusConsole")
        center.removeObserver(self, name: name, object: nil)
        if window != nil { center.addObserver(self, selector: #selector(focusFromWorkspace), name: name, object: nil) }
    }

    @objc private func focusFromWorkspace() {
        guard isEditable, !isHiddenOrHasHiddenAncestor, let window, window.isKeyWindow else { return }
        window.makeFirstResponder(self)
    }

    private var applied: TerminalTypography?
    private var measuredText = ""
    private var measuredWidth: CGFloat = -1
    private var measuredHeight: CGFloat = 0

    func sync(_ value: String, typography: TerminalTypography) {
        guard !hasMarkedText() else { return }
        if applied == nil {
            textContainerInset = NSSize(width: 0, height: Self.verticalPadding)
        }
        let contentReplaced = string != value
        if contentReplaced {
            string = value
            setSelectedRange(NSRange(location: (value as NSString).length, length: 0))
        }
        if applied != typography || contentReplaced {
            let font = typography.nsFont(size: typography.pointSize)
            let style = typography.paragraphStyle(size: typography.pointSize)
            self.font = font
            defaultParagraphStyle = style
            let attributes: [NSAttributedString.Key: Any] = [.font: font, .paragraphStyle: style]
            if let store = textStorage, store.length > 0 {
                store.addAttributes(attributes, range: NSRange(location: 0, length: store.length))
            }
            typingAttributes.merge(attributes) { _, new in new }
            measuredWidth = -1
            applied = typography
            invalidateIntrinsicContentSize()
        }
    }

    // Use the actual token text: file-picker and selected-line references are
    // inserted directly, without an entry in draftAppSelections.
    private static let referencePattern = try! NSRegularExpression(pattern: ##"""
    (?x)(?<![^\s(\[{（【，,;；:：、])
    (?: (\$[\p{L}\p{N}_][\p{L}\p{N}_.:\-]*)
      | @ (?: "(?:\\.|[^"\\\r\n])+" (?:\#L\d+(?:-L?\d+)?)? | [^\s"，。？！、；：,;）】\]}]+ )
    )
    """##)
    private var styledText: String?
    private var styledTypography: TerminalTypography?
    private var styledTheme: String?

    func styleReferences(_ value: String, typography: TerminalTypography) {
        guard !hasMarkedText(), let storage = textStorage, storage.string == value,
              styledText != value || styledTypography != typography || styledTheme != ThemeAppearance.shared.effectiveTheme else { return }
        styledText = value
        styledTypography = typography
        styledTheme = ThemeAppearance.shared.effectiveTheme
        let full = NSRange(location: 0, length: storage.length)
        let font = typography.nsFont(size: typography.pointSize)
        let base: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor(TerminalInk.text),
                                                  .paragraphStyle: typography.paragraphStyle(size: typography.pointSize)]
        storage.beginEditing()
        storage.setAttributes(base, range: full)
        for match in Self.referencePattern.matches(in: value, range: full) {
            let skill = match.range(at: 1).location != NSNotFound
            let color = skill ? OneStyle.ink(0xd7c0f4) : TerminalInk.green
            let fill = OneStyle.ink(skill ? 0x3a2d4e : 0x204334)
            storage.addAttributes([.foregroundColor: NSColor(color), .backgroundColor: NSColor(fill),
                                   .font: NSFontManager.shared.convert(font, toHaveTrait: .boldFontMask)], range: match.range)
        }
        storage.endEditing()
        typingAttributes = base
    }

    func proposedSize(_ proposal: ProposedViewSize) -> CGSize? {
        guard let width = proposal.width, width > 0, width.isFinite, let type = applied else { return nil }
        let text = string, contentWidth = max(1, width - 2 * (textContainer?.lineFragmentPadding ?? 0))
        let minimum = max(44, ceil(type.pointSize * 3.83))
        if measuredWidth != contentWidth || measuredText != text {
            let font = type.nsFont(size: type.pointSize), style = type.paragraphStyle(size: type.pointSize)
            // The end marker gives trailing newlines a real glyph and is neutral for line wrapping.
            let source: String
            if text.isEmpty || text.last?.isNewline == true { source = text + "\u{200B}" } else { source = text }
            let storage = NSTextStorage(string: source, attributes: [.font: font, .paragraphStyle: style])
            let layout = NSLayoutManager()
            let container = NSTextContainer(containerSize: NSSize(width: contentWidth, height: .greatestFiniteMagnitude))
            container.lineFragmentPadding = 0
            storage.addLayoutManager(layout)
            layout.addTextContainer(container)
            let visible = layout.glyphRange(forBoundingRect: NSRect(x: 0, y: 0, width: contentWidth, height: 180), in: container)
            let lines = layout.boundingRect(forGlyphRange: visible, in: container)
            measuredHeight = ceil(lines.maxY)
            measuredWidth = contentWidth
            measuredText = text
        }
        let expectedHeight = min(165, max(minimum, measuredHeight + 2 * Self.verticalPadding))
        return CGSize(width: width, height: expectedHeight)
    }
}

@MainActor
protocol CodexComposerInputBehavior: AnyObject {
    var send: (() -> Void)? { get set }
    var enqueue: (() -> Void)? { get set }
    var steerActive: Bool { get set }
    var commandKey: ((UInt16) -> Bool)? { get set }
}

private struct TerminalEditor: NSViewRepresentable {
    @Environment(\.nativeTerminalType) private var typography
    @ObservedObject private var themeAppearance = ThemeAppearance.shared
    private var pointSize: CGFloat { typography.pointSize }
    @Binding var text: String
    let enabled: Bool
    let completion: TerminalSkillCompletion
    let session: Session
    var initialFocus = true
    var enableSuggestions = true
    let submit: () -> Void
    var enqueue: (() -> Void)? = nil

    final class Input: NativeComposerInput, CodexComposerInputBehavior {
        var send: (() -> Void)?
        var enqueue: (() -> Void)?
        var steerActive = false
        weak var imageDraft: ComposerImageDraft?

        override func paste(_ sender: Any?) {
            if isEditable, imageDraft?.paste(from: .general) == true { return }
            super.paste(sender)
        }

        override func validateUserInterfaceItem(_ item: NSValidatedUserInterfaceItem) -> Bool {
            if item.action == #selector(paste(_:)), isEditable, imageDraft != nil, ComposerImageDraft.accepts(.general) { return true }
            return super.validateUserInterfaceItem(item)
        }

        var commandKey: ((UInt16) -> Bool)?
        var modalKey: ((NSEvent, Input) -> Bool)?
        override func keyDown(with event: NSEvent) {
            // Let the input method consume selection, conversion and cancellation before terminal shortcuts.
            guard isEditable, !hasMarkedText() else { super.keyDown(with: event); return }
            let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
            let isReturn = event.keyCode == 36 || event.keyCode == 76
                || event.characters == "\r" || event.characters == "\n"
            let isEscape = event.keyCode == 53 && flags.isEmpty
            if isEscape {
                if modalKey?(event, self) == true { return }
                if commandKey?(event.keyCode) == true { return }
            }
            if !isEscape, flags.intersection([.command, .option, .control, .shift]).isEmpty,
               commandKey?(event.keyCode) == true { return }
            if !isReturn, !isEscape, flags.intersection([.command, .option, .control]).isEmpty,
               modalKey?(event, self) == true { return }
            if event.keyCode == 48, flags.isEmpty {
                (enqueue ?? send)?()
                return
            }
            if isReturn {
                if !flags.contains(.shift) && !flags.contains(.option) && !flags.contains(.control) {
                    if UserDefaults.standard.bool(forKey: "oneComposerCommandReturn")
                        && !flags.contains(.command) && !steerActive { insertNewline(nil) }
                    else { send?() }
                    return
                }
                if flags.contains(.shift) || flags.contains(.option) {
                    insertComposerNewline()
                    return
                }
            }
            super.keyDown(with: event)
        }

        private func insertComposerNewline() {
            let continuation = numberedListContinuation()
            insertText(continuation ?? "\n", replacementRange: selectedRange())
        }

        private func numberedListContinuation() -> String? {
            let selection = selectedRange()
            guard selection.length == 0 else { return nil }
            let before = (string as NSString).substring(to: selection.location)
            let lineStart = before.lastIndex(of: "\n").map { before.index(after: $0) } ?? before.startIndex
            let line = String(before[lineStart...])
            let indentation = line.prefix { $0 == " " || $0 == "\t" }
            let body = line.dropFirst(indentation.count)
            guard let dot = body.firstIndex(of: "."), dot > body.startIndex else { return nil }
            let digits = body[..<dot]
            guard digits.allSatisfy(\.isNumber), let number = Int(digits), number < Int.max else { return nil }
            let afterDot = body.index(after: dot)..<body.endIndex
            guard let first = body[afterDot].first, first == " " || first == "\t" else { return nil }
            return "\n" + String(indentation) + "\(number + 1). "
        }
    }

    final class Coordinator: NSObject, NSTextViewDelegate {
        var owner: TerminalEditor
        init(_ owner: TerminalEditor) { self.owner = owner }
        func textDidChange(_ notification: Notification) {
            guard let input = notification.object as? NSTextView else { return }
            if !input.hasMarkedText() { owner.text = input.string }
            if owner.enableSuggestions { owner.completion.update(editor: input, session: owner.session) }
        }
        func textViewDidChangeSelection(_ notification: Notification) {
            guard owner.enableSuggestions, let input = notification.object as? NSTextView else { return }
            // NSTextView can notify its delegate while SwiftUI applies a restored draft.
            DispatchQueue.main.async { [weak self, weak input] in
                guard let self, let input, input.window != nil else { return }
                self.owner.completion.update(editor: input, session: self.owner.session)
            }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context) -> CGSize? {
        (nsView.documentView as? NativeComposerInput)?.proposedSize(proposal)
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        let input = Input()
        input.delegate = context.coordinator
        input.isRichText = false
        input.allowsUndo = true
        input.isAutomaticQuoteSubstitutionEnabled = false
        input.isAutomaticDashSubstitutionEnabled = false
        input.isAutomaticTextReplacementEnabled = false
        input.isAutomaticSpellingCorrectionEnabled = false
        input.isContinuousSpellCheckingEnabled = false
        input.drawsBackground = false
        input.textColor = NSColor(TerminalInk.text)
        input.insertionPointColor = NSColor(TerminalInk.green)
        input.textContainer?.lineFragmentPadding = 2
        input.isHorizontallyResizable = false
        input.isVerticallyResizable = true
        input.autoresizingMask = [.width]
        input.textContainer?.widthTracksTextView = true
        input.setAccessibilityLabel("消息输入框")
        scroll.documentView = input
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let input = scroll.documentView as? Input else { return }
        context.coordinator.owner = self
        input.send = submit
        input.enqueue = enqueue
        input.steerActive = session.canSteer
        input.imageDraft = session.imageDraft
        input.commandKey = { code in
            guard enabled else { return false }
            if enableSuggestions && completion.key(code, session: session) { return true }
            if code == 53, input.window?.firstResponder === input,
               (session.phase == .running || session.phase == .waiting) {
                session.stop()
                return true
            }
            return false
        }
        input.modalKey = { event, input in
            guard enabled, UserDefaults.standard.bool(forKey: "oneComposerVim") else { return false }
            if event.keyCode == 53 { completion.vimNormal = true; return true }
            guard completion.vimNormal else { return false }
            switch event.characters {
            case "i": completion.vimNormal = false
            case "a": input.moveRight(nil); completion.vimNormal = false
            case "h": input.moveLeft(nil)
            case "j": input.moveDown(nil)
            case "k": input.moveUp(nil)
            case "l": input.moveRight(nil)
            case "w": input.moveWordForward(nil)
            case "b": input.moveWordBackward(nil)
            case "0": input.moveToBeginningOfLine(nil)
            case "$": input.moveToEndOfLine(nil)
            case "x": input.deleteForward(nil)
            case "u": input.undoManager?.undo()
            default: break
            }
            return true
        }
        let refreshHints = enabled && enableSuggestions && (!input.isEditable || input.string != text)
        input.isEditable = enabled
        input.sync(text, typography: typography)
        input.styleReferences(text, typography: typography)
        if refreshHints {
            DispatchQueue.main.async { [weak input] in
                guard let input, input.window != nil, input.isEditable else { return }
                completion.update(editor: input, session: session)
            }
        }
        input.needsInitialFocus = enabled && initialFocus
    }
}

struct MatrixProject: Identifiable {
    let owner: Workspace
    let slots: [WorkspaceSlot]
    let history: [SessionThread]

    var id: ObjectIdentifier { ObjectIdentifier(owner) }
    var count: Int { slots.count + history.count }

    @MainActor init?(_ owner: Workspace) {
        self.owner = owner
        // Keep live cards first, even while the initial history index is loading.
        slots = owner.slots
        history = (owner.sidebarEntries ?? []).compactMap { entry in
            guard case .saved(let thread) = entry else { return nil }
            return thread
        }
        guard count > 0 else { return nil }
    }

    @MainActor init(owner: Workspace, slots: [WorkspaceSlot], history: [SessionThread]) {
        self.owner = owner
        self.slots = slots
        self.history = history
    }
}

enum MatrixStatusFilter: String, CaseIterable, Identifiable {
    case all
    case running
    case waiting
    case done

    var id: String { rawValue }

    var title: String {
        switch self {
        case .all: return "全部"
        case .running: return "运行中"
        case .waiting: return "待处理"
        case .done: return "已完成"
        }
    }

    func includes(isRunning: Bool, isWaiting: Bool, isCompleted: Bool) -> Bool {
        switch self {
        case .all: return true
        case .running: return isRunning
        case .waiting: return isWaiting
        case .done: return isCompleted
        }
    }
}

struct OneMatrix: View {
    @ObservedObject var shelf: ProjectShelf
    @ObservedObject var workspace: Workspace
    let onSelect: (Workspace, SidebarEntry) -> Void
    let onNew: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var statusFilter = MatrixStatusFilter.all

    var body: some View {
        let allGroups = shelf.projects.compactMap(MatrixProject.init)
        let groups = allGroups.compactMap(filteredGroup)
        let count = allGroups.reduce(0) { $0 + $1.count }
        let slots = allGroups.flatMap(\.slots)
        let runningCount = slots.filter { $0.phase == .running }.count
        let approvalCount = slots.filter { $0.attention == .approval }.count
        let responseCount = slots.filter { $0.attention == .response || ($0.phase == .waiting && $0.attention == nil) }.count
        let waitingCount = approvalCount + responseCount
        let doneCount = allGroups.reduce(0) { total, group in
            total + group.history.count + group.slots.filter(\.isCompleted).count
        }
        GeometryReader { viewport in
            let columnCount = min(4, max(1, Int(viewport.size.width / 420)))
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    header(count: count, runningCount: runningCount, waitingCount: waitingCount,
                           approvalCount: approvalCount, responseCount: responseCount, doneCount: doneCount)
                    if groups.isEmpty {
                        SignalDisplay(animate: false).frame(height: 120)
                        Text(statusFilter == .all ? "暂无已打开的会话" : "当前状态下没有会话")
                            .font(.system(size: 14)).foregroundStyle(TerminalInk.subtle)
                    }
                    ForEach(groups) { group in
                        let owner = group.owner
                        VStack(alignment: .leading, spacing: 0) {
                            HStack(spacing: 7) {
                                Image(systemName: "folder")
                                Text(owner.projectURL?.lastPathComponent ?? "本地项目")
                                if let branch = shelf.branch(for: owner) {
                                    Text(branch).font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(TerminalInk.subtle)
                                }
                            }.font(.system(size: 13, weight: .semibold)).padding(.bottom, 9)
                            Rectangle().fill(TerminalInk.line).frame(height: 1)
                            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 16), count: columnCount), spacing: 18) {
                                ForEach(group.slots) { slot in
                                    MatrixChannel(slot: slot, ownerID: group.id, selected: owner === workspace && slot.id == workspace.selectedID) {
                                        onSelect(owner, .live(slot))
                                    }.equatable()
                                }
                                ForEach(group.history) { thread in
                                    MatrixHistoryChannel(thread: thread, title: thread.title, ownerID: group.id) {
                                        onSelect(owner, .saved(thread))
                                    }.equatable()
                                }
                            }.padding(.top, 16)
                        }
                    }
                    Button(action: onNew) {
                        HStack(spacing: 7) {
                            OneToolGlyph(tool: .codex, size: 16)
                            Text("新建 Codex 会话").font(.system(size: 13, weight: .semibold))
                        }
                            .padding(.horizontal, 12).frame(height: 35)
                    }
                    .buttonStyle(SignalLaunchStyle())
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 22).padding(.vertical, 20)
            }.foregroundStyle(TerminalInk.text)
        }
    }

    @ViewBuilder
    private func header(count: Int, runningCount: Int, waitingCount: Int,
                        approvalCount: Int, responseCount: Int, doneCount: Int) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            title(count: count)
            filters(totalCount: count, runningCount: runningCount, waitingCount: waitingCount,
                    approvalCount: approvalCount, responseCount: responseCount, doneCount: doneCount)
        }
    }

    private func title(count: Int) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 9) {
            Text("会话总览").font(.system(size: 28, weight: .bold)).tracking(-1.1)
            Text(String(count)).font(.system(size: 17, weight: .medium, design: .monospaced))
                .foregroundStyle(NWInk.cyan).monospacedDigit()
        }
    }

    private func filters(totalCount: Int, runningCount: Int, waitingCount: Int, approvalCount: Int,
                         responseCount: Int, doneCount: Int) -> some View {
        ViewThatFits(in: .horizontal) {
            filterCards(totalCount: totalCount, runningCount: runningCount, waitingCount: waitingCount,
                        approvalCount: approvalCount, responseCount: responseCount, doneCount: doneCount)
            ScrollView(.horizontal) {
                filterCards(totalCount: totalCount, runningCount: runningCount, waitingCount: waitingCount,
                            approvalCount: approvalCount, responseCount: responseCount, doneCount: doneCount)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("按状态筛选会话")
    }

    private func filterCards(totalCount: Int, runningCount: Int, waitingCount: Int, approvalCount: Int,
                             responseCount: Int, doneCount: Int) -> some View {
        HStack(spacing: 10) {
            filterCard(.all, count: totalCount,
                       detail: "全部会话与历史", symbol: "square.grid.2x2", tint: NWInk.cyan)
            filterCard(.running, count: runningCount, detail: "实时执行中",
                       symbol: "waveform.path", tint: NWInk.emerald)
            filterCard(.waiting, count: waitingCount,
                       detail: "待确认 \(approvalCount)  ·  待回答 \(responseCount)",
                       symbol: "hand.raised", tint: NWInk.amber)
            filterCard(.done, count: doneCount, detail: "已完成与历史会话",
                       symbol: "checkmark.circle", tint: NWInk.muted)
        }
    }

    private func filterCard(_ filter: MatrixStatusFilter, count: Int, detail: String,
                            symbol: String, tint: Color) -> some View {
        let selected = filter == statusFilter
        let shape = UnevenRoundedRectangle(
            cornerRadii: RectangleCornerRadii(topLeading: 15, bottomLeading: 10,
                                              bottomTrailing: 17, topTrailing: 12),
            style: .continuous
        )
        return Button {
            withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.16)) {
                statusFilter = filter
            }
        } label: {
            VStack(alignment: .leading, spacing: 9) {
                HStack(spacing: 7) {
                    Image(systemName: symbol).font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(tint)
                    Text(filter.title).font(.system(size: 11, weight: .medium))
                        .foregroundStyle(NWInk.muted)
                    Spacer(minLength: 2)
                    Text(String(count)).font(.system(size: 18, weight: .semibold, design: .rounded))
                        .monospacedDigit().foregroundStyle(selected ? tint : NWInk.text)
                }
                Text(detail).font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(selected ? NWInk.text.opacity(0.82) : NWInk.muted)
                    .lineLimit(1).minimumScaleFactor(0.84)
            }
            .padding(.horizontal, 11).padding(.top, 10).padding(.bottom, 12)
            .frame(maxWidth: .infinity, minHeight: 62, alignment: .leading)
            .background(selected ? tint.opacity(0.09) : NWInk.panel.opacity(0.76),
                        in: shape)
            .overlay(shape.strokeBorder(selected ? tint.opacity(0.48) : NWInk.edge.opacity(0.8),
                                        lineWidth: selected ? 1 : 0.75))
            .overlay(alignment: .bottomLeading) {
                Capsule().fill(tint.opacity(selected ? 0.9 : 0.42))
                    .frame(width: selected ? 24 : 12, height: 2)
                    .padding(.leading, 11).padding(.bottom, 5)
            }
            .contentShape(shape)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: selected)
        }
        .buttonStyle(StationInteraction(tint: tint, radius: 15))
        .accessibilityLabel("\(filter.title)，\(count) 个。\(detail)")
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("overview-filter-\(filter.rawValue)")
        .frame(minWidth: 132)
    }

    private func filteredGroup(_ group: MatrixProject) -> MatrixProject? {
        let slots = group.slots.filter { slot in
            statusFilter.includes(isRunning: slot.phase == .running,
                                  isWaiting: slot.attention != nil || slot.phase == .waiting,
                                  isCompleted: slot.isCompleted)
        }
        let history = statusFilter == .all || statusFilter == .done ? group.history : []
        guard !slots.isEmpty || !history.isEmpty else { return nil }
        return MatrixProject(owner: group.owner, slots: slots, history: history)
    }
}

private struct MatrixModeLabel: View {
    let presentation: CodexPresentation

    var body: some View {
        Label(presentation.label, systemImage: presentation.symbol)
            .labelStyle(.titleAndIcon)
            .font(NWInk.mono(10, .semibold))
            .foregroundStyle(presentation.tint)
            .fixedSize()
    }
}

private struct MatrixHistoryChannel: View, Equatable {
    let thread: SessionThread
    let title: String
    let ownerID: ObjectIdentifier
    let open: () -> Void
    @State private var hovered = false
    @State private var isVisible = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.thread.id == rhs.thread.id
            && lhs.title == rhs.title
            && lhs.ownerID == rhs.ownerID
            && lhs.thread.updatedAt == rhs.thread.updatedAt
            && lhs.thread.model == rhs.thread.model
    }

    var body: some View {
        Button(action: open) {
            VStack(alignment: .leading, spacing: 13) {
                HStack(spacing: 9) {
                    Image(systemName: "clock.arrow.circlepath")
                        .font(.system(size: 16, weight: .medium))
                        .foregroundStyle(TerminalInk.subtle)
                    Text(title).font(.system(size: 14, weight: .semibold)).lineLimit(1)
                    Spacer(minLength: 4)
                    MatrixModeLabel(presentation: .workbench)
                    Image(systemName: "arrow.up.right").font(.system(size: 10)).foregroundStyle(TerminalInk.subtle)
                }
                MatrixTranscriptPreview(history: thread, title: title, tint: TerminalInk.subtle)
                Spacer(minLength: 3)
                HStack {
                    Text("历史会话").font(.system(size: 10, weight: .medium)).foregroundStyle(TerminalInk.subtle)
                    Spacer()
                    if let date = thread.updatedAt {
                        RelativeMinuteText(date: date)
                            .font(.system(size: 10, design: .monospaced))
                            .foregroundStyle(TerminalInk.subtle)
                    }
                }
            }
            .padding(16)
            .frame(minHeight: 284, alignment: .topLeading)
            .background(TerminalInk.panel, in: UnevenRoundedRectangle(
                cornerRadii: RectangleCornerRadii(topLeading: 19, bottomLeading: 13,
                                                  bottomTrailing: 22, topTrailing: 16),
                style: .continuous))
            .overlay {
                if hovered {
                    MatrixOrbit(tint: TerminalInk.subtle, phase: 0.8, isVisible: isVisible)
                        .padding(-5).allowsHitTesting(false)
                }
            }
            .overlay(UnevenRoundedRectangle(cornerRadii: RectangleCornerRadii(topLeading: 19, bottomLeading: 13,
                                                                               bottomTrailing: 22, topTrailing: 16),
                                            style: .continuous)
                .strokeBorder(hovered ? TerminalInk.text.opacity(0.62) : TerminalInk.line, lineWidth: hovered ? 1.0 : 0.85))
            .overlay(UnevenRoundedRectangle(cornerRadii: RectangleCornerRadii(topLeading: 18, bottomLeading: 12,
                                                                               bottomTrailing: 21, topTrailing: 15),
                                            style: .continuous)
                .inset(by: 0.9).strokeBorder(NWInk.specular, lineWidth: 0.6).allowsHitTesting(false))
            .shadow(color: hovered ? TerminalInk.subtle.opacity(0.18) : .black.opacity(0.18), radius: hovered ? 14 : 6, y: 5)
            .scaleEffect(hovered && !reduceMotion ? 1.014 : 1)
            .offset(y: hovered && !reduceMotion ? -1.2 : 0)
            .animation(reduceMotion ? nil : .spring(response: 0.24, dampingFraction: 0.8), value: hovered)
            .contentShape(Rectangle())
        }
        .buttonStyle(StationInteraction(tint: TerminalInk.subtle, radius: 14))
        .accessibilityLabel("打开 " + CodexPresentation.workbench.label + " 历史会话 " + title)
        .onHover { hovered = $0 }
        .onAppear { isVisible = true }
        .onDisappear { isVisible = false }
    }
}

private struct MatrixChannel: View, Equatable {
    let slot: WorkspaceSlot
    let ownerID: ObjectIdentifier
    let selected: Bool
    let open: () -> Void
    private let renderKey: MatrixChannelKey
    @State private var hovered = false
    @State private var isVisible = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @MainActor init(slot: WorkspaceSlot, ownerID: ObjectIdentifier, selected: Bool, open: @escaping () -> Void) {
        self.slot = slot
        self.ownerID = ownerID
        self.selected = selected
        self.open = open
        renderKey = MatrixChannelKey(slot: slot, ownerID: ownerID, selected: selected)
    }

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.renderKey == rhs.renderKey
    }

    private var state: String {
        renderKey.state
    }

    private var tint: Color {
        renderKey.phase.terminalTint
    }

    var body: some View {
        let presentation = CodexPresentation(slot: slot)
        Button(action: open) {
            VStack(alignment: .leading, spacing: 13) {
                HStack(spacing: 9) {
                    OneToolGlyph(tool: slot.tool, size: 22, tint: presentation?.tint)
                    Text(renderKey.title).font(.system(size: 14, weight: .semibold)).lineLimit(1)
                    Spacer(minLength: 4)
                    if let presentation {
                        MatrixModeLabel(presentation: presentation)
                    }
                    Image(systemName: "arrow.up.right").font(.system(size: 10)).foregroundStyle(TerminalInk.subtle)
                }
                MatrixTranscriptPreview(slot: slot, messages: renderKey.messages, terminalOutput: renderKey.terminalPreview, tint: tint)
                Spacer(minLength: 3)
                HStack(spacing: 7) {
                    SessionStatusMark(phase: renderKey.phase, tint: tint, dotSize: 5)
                    Text(state).font(.system(size: 10, weight: .medium, design: .monospaced)).foregroundStyle(tint)
                    Spacer()
                    if let model = renderKey.model {
                        Text(model).font(.system(size: 10, design: .monospaced)).foregroundStyle(TerminalInk.subtle).lineLimit(1)
                    }
                }
            }
            .padding(16)
            .frame(minHeight: 284, alignment: .topLeading)
            .background(TerminalInk.panel, in: UnevenRoundedRectangle(
                cornerRadii: RectangleCornerRadii(topLeading: 19, bottomLeading: 13,
                                                  bottomTrailing: 22, topTrailing: 16),
                style: .continuous))
            .overlay {
                if renderKey.phase == .running || selected || hovered {
                    MatrixOrbit(tint: tint, phase: selected ? 1 : hovered ? 0.72 : 0.45, isVisible: isVisible)
                        .padding(-5).allowsHitTesting(false)
                }
            }
            .overlay(UnevenRoundedRectangle(cornerRadii: RectangleCornerRadii(topLeading: 19, bottomLeading: 13,
                                                                               bottomTrailing: 22, topTrailing: 16),
                                            style: .continuous)
                .strokeBorder(selected ? tint.opacity(0.9) : hovered ? tint.opacity(0.62) : TerminalInk.line,
                              lineWidth: selected || hovered ? 1.15 : 0.85))
            .overlay(UnevenRoundedRectangle(cornerRadii: RectangleCornerRadii(topLeading: 18, bottomLeading: 12,
                                                                               bottomTrailing: 21, topTrailing: 15),
                                            style: .continuous)
                .inset(by: 0.9).strokeBorder(NWInk.specular, lineWidth: 0.6).allowsHitTesting(false))
            .shadow(color: tint.opacity(hovered ? 0.2 : selected ? 0.12 : 0.04), radius: hovered ? 14 : 7, y: 5)
            .scaleEffect(hovered && !reduceMotion ? 1.014 : 1)
            .offset(y: hovered && !reduceMotion ? -1.2 : 0)
            .animation(reduceMotion ? nil : .spring(response: 0.24, dampingFraction: 0.8), value: hovered)
            .contentShape(Rectangle())
        }
        .buttonStyle(StationInteraction(tint: tint, radius: 14))
        .accessibilityLabel((presentation.map { "打开 " + $0.label + " 会话 " } ?? "打开会话 ") + slot.title)
        .accessibilityIdentifier("overview-session-" + slot.id.uuidString)
        .accessibilityValue(state)
        .onHover { hovered = $0 }
        .onAppear { isVisible = true }
        .onDisappear { isVisible = false }
    }

}

private struct MatrixChannelKey: Equatable {
    let id: UUID
    let ownerID: ObjectIdentifier
    let title: String
    let tool: WorkbenchTool
    let state: String
    let phase: SessionPhase
    let messages: [SessionMessage]
    private let messageKeys: [MatrixPreviewMessageKey]
    let terminalPreview: String?
    let model: String?
    let selected: Bool

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.id == rhs.id
            && lhs.ownerID == rhs.ownerID
            && lhs.title == rhs.title
            && lhs.tool == rhs.tool
            && lhs.state == rhs.state
            && lhs.phase == rhs.phase
            && lhs.messageKeys == rhs.messageKeys
            && lhs.terminalPreview == rhs.terminalPreview
            && lhs.model == rhs.model
            && lhs.selected == rhs.selected
    }

    @MainActor init(slot: WorkspaceSlot, ownerID: ObjectIdentifier, selected: Bool) {
        id = slot.id
        self.ownerID = ownerID
        title = String(slot.title.prefix(256))
        tool = slot.tool
        state = slot.activityStatusText
        phase = slot.phase
        let sourceMessages = Array(slot.messages.suffix(5))
        messages = Self.previewMessages(sourceMessages)
        messageKeys = sourceMessages.map(MatrixPreviewMessageKey.init)
        terminalPreview = slot.terminal.map { String($0.preview.suffix(3000)) }
        model = (slot.claude?.model ?? slot.session.model).map { String($0.prefix(128)) }
        self.selected = selected
    }

    private static func previewMessages(_ source: [SessionMessage]) -> [SessionMessage] {
        source.map { sourceMessage in
            var message = MatrixPreviewImage.excerpt(sourceMessage)
            message.text = String(message.text.prefix(1400))
            message.images = Array(message.images.prefix(4))
            if var activity = message.activity {
                activity.context = activity.context.isEmpty ? "" : "…"
                activity.output = String(activity.output.suffix(512))
                activity.agentTargets = Array(activity.agentTargets.prefix(4)).map {
                    AgentThreadTarget(id: MatrixPreviewMessageKey.bounded($0.id, limit: 128),
                                      path: MatrixPreviewMessageKey.bounded($0.path, limit: 256))
                }
                if let command = activity.command {
                    activity.command = MatrixPreviewMessageKey.previewCommand(command)
                }
                message.activity = activity
            }
            return message
        }
    }
}

private struct MatrixPreviewMessageKey: Equatable {
    let id: String
    let role: String
    let text: String
    let imageCount: Int
    let imageHashes: [Int]
    let activityStatus: String?
    let activityContextPresent: Bool
    let activityOutput: String?
    let activityExitCode: Int?
    let commandSamples: [String]?
    let commandExploresFiles: Bool?
    let commandUserInitiated: Bool?
    let agentTargetPaths: [String]

    init(_ message: SessionMessage) {
        id = Self.bounded(message.id, limit: 128)
        role = Self.bounded(message.role, limit: 64)
        text = String(MatrixPreviewImage.excerpt(message).text.prefix(1400))
        imageCount = message.images.count
        imageHashes = Array(message.images.prefix(4)).map(\.hashValue)
        activityStatus = message.activity?.status
        activityContextPresent = message.activity?.context.isEmpty == false
        activityOutput = message.activity.map { String($0.output.suffix(512)) }
        activityExitCode = message.activity?.exitCode
        commandSamples = message.activity?.command.map {
            [Self.bounded($0.raw, limit: 256), Self.bounded($0.display, limit: 256)]
        }
        commandExploresFiles = message.activity?.command?.exploresFiles
        commandUserInitiated = message.activity?.command?.userInitiated
        agentTargetPaths = Array(message.activity?.agentTargets.prefix(4).map {
            Self.bounded($0.path, limit: 256)
        } ?? [])
    }

    static func bounded(_ value: String, limit: Int) -> String {
        let leading = String(value.prefix(limit + 1))
        guard leading.count > limit else { return leading }
        let headLength = limit / 2
        let tailLength = limit - headLength - 1
        return String(leading.prefix(headLength)) + "…" + String(value.suffix(tailLength))
    }

    static func previewCommand(_ command: CommandExecutionInfo) -> CommandExecutionInfo {
        let raw = bounded(command.raw, limit: 256)
        let display = bounded(command.display, limit: 256)
        let differs = raw != display
        let storedRaw = differs ? "/bin/sh -c 'preview'" : display
        let actionType = command.exploresFiles ? "read" : "execute"
        let action: [String: Any] = ["type": actionType, "command": display]
        let item: [String: Any] = [
            "command": storedRaw,
            "source": command.userInitiated ? "userShell" : "agent",
            "commandActions": [action]
        ]
        return CommandExecutionInfo(item: item, turn: String(command.turn.prefix(128)), previous: nil)
    }
}

/// A compact transcript that uses the same message renderer as the active
/// session. The overview only limits the number of visible rows and the font
/// size, so user, assistant, tool and error colors remain identical.
private struct MatrixTranscriptPreview: View {
    let slot: WorkspaceSlot?
    let transcriptMessages: [SessionMessage]
    let terminalOutput: String?
    let history: SessionThread?
    let title: String?
    let tint: Color
    @OneTypographyPreference private var typography

    init(slot: WorkspaceSlot, messages: [SessionMessage], terminalOutput: String?, tint: Color) {
        self.slot = slot
        self.transcriptMessages = messages
        self.terminalOutput = terminalOutput
        self.history = nil
        self.title = nil
        self.tint = tint
    }

    init(history: SessionThread, title: String, tint: Color) {
        self.slot = nil
        self.transcriptMessages = []
        self.terminalOutput = nil
        self.history = history
        self.title = title
        self.tint = tint
    }

    private var previewTypography: TerminalTypography {
        let size = min(12, max(10, typography.pointSize * 0.64))
        return TerminalTypography(family: typography.family, size: size, lineHeight: typography.heightMultiplier,
                                  weight: typography.fontWeight, tracking: typography.tracking * size / typography.pointSize)
    }

    private var terminalLines: [String] {
        guard let preview = terminalOutput else { return [] }
        return preview.suffix(3000).split(whereSeparator: \.isNewline)
            .suffix(8)
            .map { String($0).trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack(spacing: 5) {
                Circle().fill(TerminalInk.pink.opacity(0.8)).frame(width: 6, height: 6)
                Circle().fill(TerminalInk.amber.opacity(0.8)).frame(width: 6, height: 6)
                Circle().fill(tint.opacity(0.95)).frame(width: 6, height: 6)
                Text("SESSION PREVIEW")
                    .font(.system(size: 8, weight: .semibold, design: .monospaced))
                    .foregroundStyle(TerminalInk.subtle.opacity(0.8))
                Spacer()
            }
            if !transcriptMessages.isEmpty {
                GeometryReader { box in
                    MatrixPreviewImage(messages: transcriptMessages.map(MatrixPreviewImage.excerpt), width: box.size.width,
                                       height: 168, typography: previewTypography, directory: slot?.claude?.projectURL ?? slot?.session.projectURL)
                }.frame(height: 168)
            } else {
                VStack(alignment: .leading, spacing: 4) {
                    if !terminalLines.isEmpty {
                        ForEach(Array(terminalLines.enumerated()), id: \.offset) { index, line in
                            Text(verbatim: line)
                                .font(previewTypography.font(size: previewTypography.pointSize))
                                .foregroundStyle(index == terminalLines.count - 1 ? tint : TerminalInk.text.opacity(0.82))
                                .lineLimit(1)
                                .truncationMode(.tail)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    } else if let history {
                        Text(verbatim: title ?? history.title)
                            .font(previewTypography.font(size: previewTypography.pointSize, weight: .semibold))
                            .foregroundStyle(TerminalInk.text)
                            .lineLimit(2)
                        Text(verbatim: history.model ?? "Codex")
                            .font(previewTypography.font(size: previewTypography.pointSize))
                            .foregroundStyle(tint)
                        Text("历史会话 · 点击打开完整记录")
                            .font(previewTypography.font(size: previewTypography.pointSize * 0.88))
                            .foregroundStyle(TerminalInk.subtle)
                    } else {
                        Text(verbatim: slot?.tool.title ?? "Codex")
                            .font(previewTypography.font(size: previewTypography.pointSize, weight: .semibold))
                            .foregroundStyle(tint)
                        Text("等待第一条消息…")
                            .font(previewTypography.font(size: previewTypography.pointSize))
                            .foregroundStyle(TerminalInk.subtle)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .frame(height: 168, alignment: .topLeading)
                .clipped()
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(TerminalInk.input.opacity(0.42), in: RoundedRectangle(cornerRadius: 11, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 11, style: .continuous).strokeBorder(TerminalInk.line.opacity(0.82)))
        .allowsHitTesting(false)
    }
}
