import AppKit
import SwiftUI

private enum TerminalInk {
    static let text = NWInk.text
    static let subtle = NWInk.muted
    static let blue = OneStyle.ink(0x9de6c8)
    static let cyan = NWInk.cyan
    static let green = NWInk.green
    static let pink = OneStyle.ink(0xff9686)
    static let amber = NWInk.amber
    static let line = NWInk.edge
    static let prompt = OneStyle.ink(0x18221a)
    static let input = NWInk.panel
    static let panel = NWInk.panel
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
                ToolTerminalView(terminal: terminal).id(workspace.selectedID)
            } else {
                LiveTerminal(session: session, draft: $draft, title: workspace.selectedSlot?.title ?? "Codex",
                             onNew: onNew, canOpenThread: workspace.canOpenThread)
                    .id(workspace.selectedID)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .foregroundStyle(TerminalInk.text)
        .environment(\.nativeTerminalType, typography)
        .lineSpacing(typography.lineSpacing(size: pointSize))
        .tracking(typography.tracking)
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
                                                Text(date, style: .relative).font(NWInk.mono(10)).foregroundStyle(TerminalInk.subtle)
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
                                    Button {
                                        if let onLaunchTool { onLaunchTool(tool) }
                                        else if workspace.projectURL != nil { _ = workspace.openTerminal(tool) }
                                        else { onOpen() }
                                    } label: {
                                        HStack(spacing: 8) {
                                            OneToolGlyph(tool: tool, size: 15)
                                            Text(tool == .codex ? "Codex CLI" : tool.title).font(.system(size: 12, weight: .medium))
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
                                    }.buttonStyle(SignalControlStyle(accent: tool == .claude ? NWInk.amber : TerminalInk.blue)).help("打开 " + (tool == .codex ? "Codex CLI" : tool.title))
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
            guard workspace.projectURL == project, workspace.canOpenThread, !prompt.isEmpty else { return }
            if let onStartPrompt { onStartPrompt(prompt) }
            else { workspace.newCodexSession { $0.send(prompt) } }
            launchDrafts[project] = nil
        }
        return VStack(alignment: .leading, spacing: 2) {
            HStack {
                sectionHeading("开始 Codex 对话", symbol: "text.bubble")
                Spacer()
                StationKeycap(text: Action.terminal.shortcut).help("聚焦输入框")
            }.padding(.horizontal, 12).padding(.top, 10)
            HStack(spacing: 9) {
                ZStack(alignment: .leading) {
                    if text.wrappedValue.isEmpty {
                        Text("输入第一条消息…").font(typography.font(size: pointSize))
                            .foregroundStyle(TerminalInk.subtle).allowsHitTesting(false)
                    }
                    TerminalEditor(text: text, enabled: enabled && workspace.canOpenThread,
                                   completion: launchCompletion, session: workspace.browser,
                                   initialFocus: false, enableSuggestions: false, submit: send)
                }
                Button(action: send) {
                    Image(systemName: "arrow.up").font(.system(size: 14, weight: .bold))
                        .foregroundStyle(NWInk.base).frame(width: 29, height: 29)
                        .background(NWInk.green, in: RoundedRectangle(cornerRadius: 4))
                }.buttonStyle(SignalControlStyle()).accessibilityLabel("发送首条消息")
                    .help(commandReturn ? "⌘↵ 发送" : "↵ 发送")
                    .disabled(!workspace.canOpenThread || text.wrappedValue.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }.padding(.horizontal, 13)
        }
        .fixedSize(horizontal: false, vertical: true)
        .background(NWInk.panel, in: RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(TerminalInk.blue.opacity(0.32)))
        .onChange(of: text.wrappedValue) { value in
            guard let onStartDraft, workspace.canOpenThread, enabled,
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

private struct LiveTerminal: View {
    @Environment(\.nativeTerminalType) private var typography
    private var pointSize: CGFloat { typography.pointSize }
    @ObservedObject var session: Session
    @Binding var draft: String
    let title: String
    let onNew: () -> Void
    let canOpenThread: Bool
    @State private var follow = true
    @State private var showPrompts = false
    @StateObject private var skillCompletion = TerminalSkillCompletion()
    @Environment(\.isEnabled) private var enabled

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SignalHeading(tool: .codex, title: title, subtitle: session.projectURL.map(displayPath)) {
                Text(verbatim: session.cliVersion.map { "Codex / " + $0 } ?? "Codex")
                    .lineLimit(1).foregroundStyle(TerminalInk.subtle)
                StationKeycap(text: Action.terminal.shortcut).help("聚焦输入框")
            }
            ScrollViewReader { reader in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: max(8, pointSize * 0.60 + typography.lineSpacing(size: pointSize))) {
                        if session.messages.isEmpty && session.errorMessage == nil && !session.isReadOnly {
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
                        ForEach(TranscriptRow.project(session.messages)) { row in
                            switch row {
                            case .message(let message): TerminalItem(message: message, session: session)
                            case .commands(let commands): CommandSummaryRow(messages: commands)
                            }
                        }
                        if let error = session.errorMessage {
                            TerminalError(message: error).padding(.horizontal, 10)
                        }
                        Color.clear.frame(height: 1).id("output-end")
                    }.frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 20).padding(.vertical, 18)
                }
                .onAppear { if !session.messages.isEmpty { reader.scrollTo("output-end", anchor: .bottom) } }
                .onChange(of: session.messages.last?.id) { _ in
                    if follow { reader.scrollTo("output-end", anchor: .bottom) }
                }
                .onChange(of: session.messages.last?.text.utf8.count) { _ in
                    if follow { reader.scrollTo("output-end", anchor: .bottom) }
                }
                .onChange(of: session.messages.last?.activity?.output.utf8.count) { _ in
                    if follow { reader.scrollTo("output-end", anchor: .bottom) }
                }
                .onChange(of: typography) { _ in
                    if follow { DispatchQueue.main.async { reader.scrollTo("output-end", anchor: .bottom) } }
                }
                .onChange(of: follow) { enabled in
                    if enabled { reader.scrollTo("output-end", anchor: .bottom) }
                }
            }
            if session.phase == .running, let started = session.runningSince {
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
                Circle().fill(session.phase.terminalTint).frame(width: 5, height: 5)
                Text(session.phase.terminalLabel).foregroundStyle(session.phase.terminalTint)
                if !session.isReadOnly {
                    if UserDefaults.standard.bool(forKey: "oneComposerVim") { Text(skillCompletion.vimNormal ? "NORMAL" : "INSERT").foregroundStyle(TerminalInk.green) }
                    Text(UserDefaults.standard.bool(forKey: "oneComposerCommandReturn") ? "⌘↵ 发送 · ↵ 换行" : "↵ 发送 · ⇧↵ 换行").lineLimit(1)
                }
                Spacer()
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
            }
            .buttonStyle(.plain).font(typography.font(size: max(10, pointSize * 0.65)))
            .foregroundStyle(TerminalInk.subtle).padding(.horizontal, 20).frame(minHeight: 30)
        }
        .sheet(isPresented: $skillCompletion.feedbackOpen) {
            ComposerFeedbackView(session: session) { skillCompletion.feedbackOpen = false }
        }
        .onAppear { session.setTranscriptVisible(true) }
        .onDisappear { session.setTranscriptVisible(false); skillCompletion.invalidate() }
        .onChange(of: enabled) { active in if !active { skillCompletion.dismiss() } }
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
        }.buttonStyle(SignalControlStyle(accent: TerminalInk.blue)).disabled(!session.canSend)
    }

    private var composer: some View {
        HStack(alignment: .center, spacing: 3) {
            Text("❯").font(typography.font(size: pointSize, weight: .bold))
                .foregroundStyle(TerminalInk.green)
            ZStack(alignment: .leading) {
                if draft.isEmpty {
                    Text("输入消息，@ 引用文件，/ 选择命令").foregroundStyle(TerminalInk.subtle)
                        .font(typography.font(size: pointSize)).padding(.leading, 2)
                        .allowsHitTesting(false)
                }
                TerminalEditor(text: $draft, enabled: enabled && session.threadID != nil,
                               completion: skillCompletion, session: session, submit: send)
            }
            if session.phase == .running || session.phase == .waiting {
                Button { session.stop() } label: { Label("停止", systemImage: "stop.fill") }
                    .help("中断当前回复").controlSize(.small)
            } else if !draft.isEmpty {
                Button(action: send) { Image(systemName: "arrow.turn.down.left") }
                    .accessibilityLabel("发送消息").help("发送消息")
                    .disabled(!session.canSend || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(.horizontal, 16).padding(.vertical, 3)
        .fixedSize(horizontal: false, vertical: true)
        .background(TerminalInk.input, in: RoundedRectangle(cornerRadius: 11, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 11, style: .continuous).strokeBorder(TerminalInk.line))
        .padding(.horizontal, 14)
    }

    private func send() {
        let prompt = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard session.canSend, !prompt.isEmpty else { return }
        if skillCompletion.submitCommand(prompt, session: session) { return }
        session.send(prompt, skills: SkillMention.referencedSkills(in: prompt, chosen: session.draftSkillSelections),
                     mentions: ComposerFileReference.mentions(in: prompt, selected: session.draftAppSelections))
        session.draftAppSelections.removeAll()
        skillCompletion.notice = nil
        session.draftSkillSelections.removeAll()
        skillCompletion.dismiss()
        draft = ""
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

struct TerminalItem: View {
    @Environment(\.nativeTerminalType) private var typography
    private var pointSize: CGFloat { typography.pointSize }
    let message: SessionMessage
    var session: Session? = nil
    @AppStorage("oneTheme") private var theme = "Phosphor"
    @State private var expanded = false

    init(message: SessionMessage, session: Session? = nil) {
        self.message = message
        self.session = session
    }

    var body: some View {
        if message.role == "user" {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Image(systemName: "chevron.right").font(.system(size: pointSize * 0.69, weight: .semibold)).foregroundStyle(TerminalInk.blue)
                TerminalAnswer(source: message.text, blockMarkdown: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Spacer(minLength: 0)
            }
            .font(typography.font(size: pointSize))
            .padding(.horizontal, 13).padding(.vertical, pointSize * 0.62)
            .background(TerminalInk.prompt, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(TerminalInk.blue.opacity(0.30)))
        } else if let activity = message.activity, let path = activity.agentPath {
            AgentActivityRow(message: message, path: path, session: session)
                .padding(.leading, 3)
        } else if message.role == "tool" {
            let pieces = message.text.split(separator: "\n", maxSplits: 1, omittingEmptySubsequences: false)
            let heading = pieces.first.map(String.init) ?? message.text
            let detail = message.activity?.detail ?? pieces.dropFirst().joined(separator: "\n")
            VStack(alignment: .leading, spacing: 3) {
                Button { if !detail.isEmpty { expanded.toggle() } } label: {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text(detail.isEmpty ? "•" : (expanded ? "▾" : "▸"))
                            .foregroundStyle(activityTint)
                        Text(verbatim: heading).fontWeight(.medium).lineLimit(2)
                            .foregroundStyle(activityTint)
                    }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }.buttonStyle(.plain).accessibilityLabel(heading)
                    .accessibilityValue(detail.isEmpty ? "" : (expanded ? "已展开" : "已折叠"))
                if expanded, let activity = message.activity, !detail.isEmpty {
                    VStack(alignment: .leading, spacing: 3) {
                        if !activity.context.isEmpty {
                            Text(verbatim: activity.context).foregroundStyle(TerminalInk.blue.opacity(0.92))
                        }
                        if !activity.output.isEmpty {
                            Text(verbatim: activity.output).foregroundStyle(TerminalInk.green.opacity(0.92))
                        }
                        if let exitCode = activity.exitCode {
                            Text("Exit code \(exitCode)")
                                .foregroundStyle(exitCode == 0 ? TerminalInk.green : TerminalInk.pink)
                        }
                    }
                    .textSelection(.enabled)
                    .padding(.leading, pointSize * 1.25)
                } else if let activity = message.activity, activity.status == "inProgress",
                          let line = activity.output.split(whereSeparator: \.isNewline).last {
                    Text(verbatim: String(line.prefix(300))).lineLimit(1).foregroundStyle(TerminalInk.cyan)
                        .padding(.leading, pointSize * 1.25)
                }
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

    private var activityTint: Color {
        guard let activity = message.activity else { return TerminalInk.subtle }
        if activity.commandFailed { return TerminalInk.pink }
        if activity.status == "inProgress" { return TerminalInk.cyan }
        if activity.command != nil { return TerminalInk.green }
        return OneStyle.fileSwatches(theme)[1]
    }
}

private struct AgentActivityRow: View {
    let message: SessionMessage
    let path: String
    let session: Session?
    @Environment(\.nativeTerminalType) private var typography
    private var pointSize: CGFloat { typography.pointSize }
    @AppStorage("oneTheme") private var theme = "Phosphor"
    @State private var shown = true
    @State private var requested = false
    @State private var commands: [SessionMessage] = []
    @State private var unavailable = false
    @State private var pending: UUID?

    private var live: Bool {
        guard let session else { return false }
        return session.isCurrentTurn(messageID: message.id)
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button {
                if commands.isEmpty && !requested { requested = true; shown = true }
                else { shown.toggle() }
            } label: {
                HStack(spacing: 8) {
                    Text("•").foregroundStyle(TerminalInk.cyan)
                    Text(verbatim: message.text).foregroundStyle(TerminalInk.text)
                    Text(verbatim: "`" + path + "`").underline().foregroundStyle(OneStyle.fileSwatches(theme)[1])
                }
            }.buttonStyle(.plain).accessibilityLabel(message.text + " " + path + "，查看执行详情")
            if shown {
                ForEach(commands) { command in TerminalItem(message: command).padding(.leading, pointSize * 2) }
                if requested && commands.isEmpty && !live {
                    Text(unavailable ? "当前无法读取子任务记录" : "暂无命令记录").font(typography.font(size: max(10, pointSize * 0.72))).foregroundStyle(.secondary)
                        .padding(.leading, pointSize * 2)
                }
            }
        }.font(typography.font(size: pointSize))
            .task(id: Query(message: message.id, live: live, shown: shown, requested: requested)) {
                guard let session, shown, live || requested || !commands.isEmpty else { return }
                let token = UUID()
                pending = nil
                repeat {
                    if pending == nil {
                        pending = token
                        session.childCommands(for: message.id) { records in
                            guard pending == token else { return }
                            pending = nil
                            if let records { commands = records }
                            unavailable = records == nil
                        }
                    }
                    if live { try? await Task.sleep(nanoseconds: 1_500_000_000) }
                } while live && !Task.isCancelled
            }
    }

    private struct Query: Equatable {
        let message: String
        let live, shown, requested: Bool
    }
}

// A token burst is shown immediately as plain text, then styled when it pauses.
// Full block Markdown can normalize list spacing, so keep the CLI's source line breaks.
private struct TerminalAnswer: View {
    let source: String
    var blockMarkdown = false
    @State private var rendered: AttributedString?
    @State private var renderedSource = ""

    var body: some View {
        Group {
            if let rendered, renderedSource == source { Text(rendered) }
            else { Text(verbatim: source) }
        }
        .textSelection(.enabled)
        .task(id: source) {
            try? await Task.sleep(nanoseconds: 100_000_000)
            guard !Task.isCancelled, source.utf8.count <= 128 * 1024 else { return }
            rendered = Self.style(source, blockMarkdown: blockMarkdown)
            renderedSource = source
        }
    }

    static func style(_ source: String, blockMarkdown: Bool = false) -> AttributedString {
        var output = AttributedString()
        var prose = ""
        var fence: (marker: Character, length: Int)?
        let syntax: AttributedString.MarkdownParsingOptions.InterpretedSyntax =
            blockMarkdown ? .full : .inlineOnlyPreservingWhitespace
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: syntax)
        func flushProse() {
            guard !prose.isEmpty else { return }
            var parsed = (try? AttributedString(markdown: prose, options: options)) ?? AttributedString(prose)
            for run in Array(parsed.runs) {
                let intent = run.inlinePresentationIntent
                parsed[run.range].foregroundColor = TerminalInk.text.opacity(0.95)
                if run.link != nil { parsed[run.range].foregroundColor = TerminalInk.blue }
                else if intent?.contains(.stronglyEmphasized) == true { parsed[run.range].foregroundColor = TerminalInk.green }
                else if intent?.contains(.code) == true { parsed[run.range].foregroundColor = TerminalInk.cyan }
            }
            output += parsed
            prose = ""
        }
        let lines = source.split(separator: "\n", omittingEmptySubsequences: false)
        for (index, line) in lines.enumerated() {
            let suffix = index + 1 == lines.count ? "" : "\n"
            let indent = line.prefix { $0 == " " }.count
            let body = line.dropFirst(indent)
            let marker = body.first
            let marks = body.prefix { $0 == marker }
            let boundary = (marker == "`" || marker == "~") && marks.count >= 3 && indent <= 3
            if let open = fence {
                let closing = boundary && marker == open.marker && marks.count >= open.length
                    && body.dropFirst(marks.count).allSatisfy { $0.isWhitespace }
                var codeLine = AttributedString(String(line) + suffix)
                codeLine.foregroundColor = closing ? TerminalInk.subtle : TerminalInk.green
                output += codeLine
                if closing { fence = nil }
            } else if boundary, let marker {
                flushProse()
                fence = (marker, marks.count)
                var language = AttributedString(String(line) + suffix)
                language.foregroundColor = TerminalInk.subtle
                output += language
            } else {
                prose += String(line) + suffix
            }
        }
        flushProse()
        return output
    }
}

/// Measures visual lines at the proposed width, including soft wraps and the blank line after Return.
/// AppKit keeps the insertion point and marked text on the same layout as committed text.
class NativeComposerInput: NSTextView {
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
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
            measuredHeight = max(type.lineHeight(size: type.pointSize), ceil(lines.maxY))
            measuredWidth = contentWidth
            measuredText = text
        }
        let expectedHeight = min(165, max(minimum, measuredHeight + 10))
        // Set vertical padding for a short draft; long drafts scroll from the top.
        let inset = max(5, floor((expectedHeight - measuredHeight) / 2))
        if textContainerInset.height != inset { textContainerInset = NSSize(width: 0, height: inset) }
        return CGSize(width: width, height: expectedHeight)
    }
}

private struct TerminalEditor: NSViewRepresentable {
    @Environment(\.nativeTerminalType) private var typography
    private var pointSize: CGFloat { typography.pointSize }
    @Binding var text: String
    let enabled: Bool
    let completion: TerminalSkillCompletion
    let session: Session
    var initialFocus = true
    var enableSuggestions = true
    let submit: () -> Void

    final class Input: NativeComposerInput {
        var send: (() -> Void)?
        var commandKey: ((UInt16) -> Bool)?
        var modalKey: ((NSEvent, Input) -> Bool)?
        override func keyDown(with event: NSEvent) {
            // Let the input method consume selection, conversion and cancellation before terminal shortcuts.
            guard isEditable, !hasMarkedText() else { super.keyDown(with: event); return }
            let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
            if flags.intersection([.command, .option, .control, .shift]).isEmpty,
               commandKey?(event.keyCode) == true { return }
            if flags.intersection([.command, .option, .control]).isEmpty, modalKey?(event, self) == true { return }
            if event.keyCode == 36 || event.keyCode == 76 {
                if !flags.contains(.shift) && !flags.contains(.option) && !flags.contains(.control) {
                    if UserDefaults.standard.bool(forKey: "oneComposerCommandReturn") && !flags.contains(.command) { insertNewline(nil) }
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
            guard digits.allSatisfy(\.isNumber), let number = Int(digits) else { return nil }
            let afterDot = body.index(after: dot)..<body.endIndex
            guard let first = body[afterDot].first, first == " " || first == "\t" else { return nil }
            return "\n" + String(indentation) + "\(number + 1). "
        }
    }

    final class Coordinator: NSObject, NSTextViewDelegate {
        var owner: TerminalEditor
        var offeredFocus = false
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
        input.textContainerInset = NSSize(width: 0, height: 0)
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
        input.commandKey = { code in
            guard enabled else { return false }
            if enableSuggestions && completion.key(code, session: session) { return true }
            if code == 53, session.phase == .running || session.phase == .waiting {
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
        if refreshHints {
            DispatchQueue.main.async { [weak input] in
                guard let input, input.window != nil, input.isEditable else { return }
                completion.update(editor: input, session: session)
            }
        }
        if enabled, initialFocus, !context.coordinator.offeredFocus, let window = input.window {
            context.coordinator.offeredFocus = true
            DispatchQueue.main.async { [weak window, weak input] in
                guard let input, input.window === window else { return }
                window?.makeFirstResponder(input)
            }
        }
    }
}

struct OneMatrix: View {
    @ObservedObject var shelf: ProjectShelf
    @ObservedObject var workspace: Workspace
    let onSelect: (UUID) -> Void
    let onNew: () -> Void
    let onReturn: () -> Void

    var body: some View {
        let groups = shelf.projects.filter { !$0.slots.isEmpty || !$0.history.isEmpty }
        let count = groups.reduce(0) { total, owner in
            let liveIDs = Set(owner.slots.compactMap(\.nativeID))
            return total + owner.slots.count + owner.history.filter { !liveIDs.contains($0.id) }.count
        }
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                HStack(alignment: .firstTextBaseline) {
                    Text("会话总览").font(.system(size: 30, weight: .bold)).tracking(-1.2)
                    Text(String(count)).font(.system(size: 22, design: .monospaced)).foregroundStyle(TerminalInk.green)
                    Spacer()
                }
                if groups.isEmpty {
                    SignalDisplay(animate: false).frame(height: 120)
                    Text("暂无已打开的会话").font(.system(size: 15)).foregroundStyle(TerminalInk.subtle)
                }
                ForEach(groups, id: \.projectURL) { owner in
                    VStack(alignment: .leading, spacing: 0) {
                        HStack(spacing: 7) {
                            Image(systemName: "folder")
                            Text(owner.projectURL?.lastPathComponent ?? "本地项目")
                            if let branch = shelf.branch(for: owner) {
                                Text(branch).font(.system(size: 11, design: .monospaced))
                                    .foregroundStyle(TerminalInk.subtle)
                            }
                        }.font(.system(size: 14, weight: .semibold)).padding(.bottom, 12)
                        Rectangle().fill(TerminalInk.line).frame(height: 1)
                        let liveIDs = Set(owner.slots.compactMap(\.nativeID))
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 430, maximum: 680), spacing: 24)], spacing: 24) {
                            ForEach(owner.slots) { slot in
                                MatrixChannel(slot: slot, selected: owner === workspace && slot.id == workspace.selectedID) {
                                    shelf.activate(owner)
                                    onSelect(slot.id)
                                }
                            }
                            ForEach(owner.history.filter { !liveIDs.contains($0.id) }) { thread in
                                MatrixHistoryChannel(thread: thread, title: owner.displayTitle(for: thread)) {
                                    shelf.activate(owner)
                                    owner.resumeThread(thread.id)
                                    onReturn()
                                }
                            }
                        }
                    }
                }
                Button(action: onNew) {
                    HStack(spacing: 7) {
                        OneToolGlyph(tool: .codex, size: 16)
                        Text("新建 Codex 会话").font(.system(size: 13, weight: .semibold))
                    }
                        .padding(.horizontal, 12).frame(height: 35)
                }
                .buttonStyle(SignalLaunchStyle()).disabled(!workspace.canOpenThread)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 26).padding(.vertical, 24)
        }.foregroundStyle(TerminalInk.text)
    }
}

private struct MatrixHistoryChannel: View {
    let thread: SessionThread
    let title: String
    let open: () -> Void
    @State private var hovered = false

    private var tilt: Double {
        let value = abs(thread.id.hashValue % 5) - 2
        return Double(value) * 0.65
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
                    Image(systemName: "arrow.up.right").font(.system(size: 10)).foregroundStyle(TerminalInk.subtle)
                }
                MatrixTranscriptPreview(history: thread, title: title, tint: TerminalInk.subtle)
                Spacer(minLength: 3)
                HStack {
                    Text("历史会话").font(.system(size: 10, weight: .medium)).foregroundStyle(TerminalInk.subtle)
                    Spacer()
                    if let date = thread.updatedAt {
                        Text(date, style: .relative)
                            .font(.system(size: 10, design: .monospaced))
                            .foregroundStyle(TerminalInk.subtle)
                    }
                }
            }
            .padding(16)
            .frame(minHeight: 304, alignment: .topLeading)
            .background(TerminalInk.panel, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            .overlay(MatrixOrbit(tint: TerminalInk.subtle, phase: hovered ? 0.8 : 0.28)
                .padding(-5).allowsHitTesting(false))
            .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(hovered ? TerminalInk.text.opacity(0.65) : TerminalInk.line, lineWidth: hovered ? 1.1 : 0.8))
            .shadow(color: hovered ? TerminalInk.subtle.opacity(0.22) : .black.opacity(0.22), radius: hovered ? 18 : 8, y: 7)
            .rotationEffect(.degrees(hovered ? 0 : tilt))
            .scaleEffect(hovered ? 1.015 : 1)
            .contentShape(Rectangle())
        }
        .buttonStyle(MatrixCardPressStyle())
        .onHover { hovered = $0 }
    }
}

private struct MatrixChannel: View {
    let slot: WorkspaceSlot
    let selected: Bool
    let open: () -> Void
    @State private var hovered = false

    private var tilt: Double {
        let value = abs(slot.id.uuidString.hashValue % 5) - 2
        return Double(value) * 0.65
    }

    private var state: String {
        slot.terminal?.statusText ?? slot.claude?.statusText ?? slot.phase.terminalLabel
    }

    private var tint: Color {
        if let terminal = slot.terminal { return terminal.isRunning ? TerminalInk.green : TerminalInk.subtle }
        return slot.phase.terminalTint
    }

    private var latest: String? {
        if let tty = slot.terminal {
            let lines = tty.preview.suffix(1700).split(whereSeparator: \.isNewline)
            return lines.suffix(2).joined(separator: "  ")
        }
        return slot.claude?.approval?.name ?? slot.session.approval?.title ??
            slot.session.errorMessage ?? slot.messages.last?.text
    }

    var body: some View {
        Button(action: open) {
            VStack(alignment: .leading, spacing: 13) {
                HStack(spacing: 9) {
                    OneToolGlyph(tool: slot.tool, size: 22)
                    Text(slot.title).font(.system(size: 14, weight: .semibold)).lineLimit(1)
                    Spacer(minLength: 4)
                    Image(systemName: "arrow.up.right").font(.system(size: 10)).foregroundStyle(TerminalInk.subtle)
                }
                MatrixTranscriptPreview(slot: slot, tint: tint)
                Spacer(minLength: 3)
                HStack(spacing: 7) {
                    Circle().fill(tint).frame(width: 5, height: 5)
                    Text(state).font(.system(size: 10, weight: .medium, design: .monospaced)).foregroundStyle(tint)
                    Spacer()
                    if let model = slot.claude?.model ?? slot.session.model {
                        Text(model).font(.system(size: 10, design: .monospaced)).foregroundStyle(TerminalInk.subtle).lineLimit(1)
                    }
                }
            }
            .padding(16)
            .frame(minHeight: 304, alignment: .topLeading)
            .background(TerminalInk.panel, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            .overlay(MatrixOrbit(tint: tint, phase: selected ? 1 : hovered ? 0.72 : 0.2)
                .padding(-5).allowsHitTesting(false))
            .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(selected ? tint.opacity(0.9) : hovered ? tint.opacity(0.65) : TerminalInk.line,
                              lineWidth: selected || hovered ? 1.2 : 0.8))
            .shadow(color: tint.opacity(hovered ? 0.24 : selected ? 0.14 : 0.04), radius: hovered ? 18 : 8, y: 7)
            .rotationEffect(.degrees(hovered ? 0 : tilt))
            .scaleEffect(hovered ? 1.015 : 1)
            .contentShape(Rectangle())
        }
        .buttonStyle(MatrixCardPressStyle())
        .onHover { hovered = $0 }
    }

}

/// A compact transcript that uses the same message renderer as the active
/// session. The overview only limits the number of visible rows and the font
/// size, so user, assistant, tool and error colors remain identical.
private struct MatrixTranscriptPreview: View {
    let slot: WorkspaceSlot?
    let history: SessionThread?
    let title: String?
    let tint: Color
    @OneTypographyPreference private var typography

    init(slot: WorkspaceSlot, tint: Color) {
        self.slot = slot
        self.history = nil
        self.title = nil
        self.tint = tint
    }

    init(history: SessionThread, title: String, tint: Color) {
        self.slot = nil
        self.history = history
        self.title = title
        self.tint = tint
    }

    private var previewTypography: TerminalTypography {
        TerminalTypography(family: typography.family, size: min(12, max(10, typography.pointSize * 0.64)), lineHeight: 1.08)
    }

    private var transcriptMessages: [SessionMessage] {
        Array((slot?.messages ?? []).suffix(5))
    }

    private var terminalLines: [String] {
        guard let preview = slot?.terminal?.preview else { return [] }
        return preview.split(whereSeparator: \.isNewline)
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
            ScrollView(.vertical, showsIndicators: false) {
                LazyVStack(alignment: .leading, spacing: 4) {
                    if !transcriptMessages.isEmpty {
                        ForEach(transcriptMessages) { message in
                            TerminalItem(message: message, session: slot?.isNativeCodex == true ? slot?.session : nil)
                                .environment(\.nativeTerminalType, previewTypography)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    } else if !terminalLines.isEmpty {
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
                .padding(.vertical, 2)
            }
            .frame(maxHeight: 196, alignment: .topLeading)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(TerminalInk.input.opacity(0.42), in: RoundedRectangle(cornerRadius: 11, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 11, style: .continuous).strokeBorder(TerminalInk.line.opacity(0.82)))
        .allowsHitTesting(false)
    }
}

private struct MatrixOrbit: View {
    let tint: Color
    let phase: Double
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        TimelineView(.animation(minimumInterval: reduceMotion ? nil : 0.08)) { context in
            let seconds = context.date.timeIntervalSinceReferenceDate
            let rotation = reduceMotion ? phase * 360 : seconds * 34 + phase * 360
            RoundedRectangle(cornerRadius: 17, style: .continuous)
                .strokeBorder(
                    AngularGradient(colors: [tint.opacity(0), tint.opacity(0.85), tint.opacity(0.08), tint.opacity(0)],
                                    center: .center, angle: .degrees(rotation)),
                    lineWidth: 2
                )
                .shadow(color: tint.opacity(0.32), radius: 7)
        }
    }
}

private struct MatrixCardPressStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.opacity(configuration.isPressed ? 0.78 : 1)
    }
}
