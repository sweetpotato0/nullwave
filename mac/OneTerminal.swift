import AppKit
import SwiftUI

private enum TerminalInk {
    static let text = Color(red: 0.80, green: 0.83, blue: 0.92)
    static let subtle = Color(red: 0.57, green: 0.60, blue: 0.69)
    static let blue = Color(red: 0.48, green: 0.69, blue: 0.94)
    static let green = Color(red: 0.65, green: 0.84, blue: 0.66)
    static let pink = Color(red: 0.94, green: 0.61, blue: 0.73)
    static let amber = Color(red: 0.94, green: 0.83, blue: 0.61)
    static let lavender = Color(red: 0.71, green: 0.61, blue: 0.92)
    static let line = Color.white.opacity(0.085)
    static let prompt = Color(red: 0.255, green: 0.255, blue: 0.312).opacity(0.96)
    static let input = Color(red: 0.226, green: 0.226, blue: 0.277).opacity(0.96)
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
    private var session: Session { workspace.session }

    init(workspace: Workspace, draft: Binding<String>, onNew: @escaping () -> Void, onOpen: @escaping () -> Void) {
        self.workspace = workspace
        _draft = draft
        self.onNew = onNew
        self.onOpen = onOpen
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
    }

    private var pointSize: CGFloat { typography.pointSize }

    private var projectLauncher: some View {
        VStack(alignment: .leading, spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    TerminalHeading(version: session.cliVersion, project: workspace.projectURL)
                        .padding(.bottom, 12)
                    if let error = session.errorMessage { TerminalError(message: error) }
                    if let project = workspace.projectURL {
                        if session.phase == .connecting {
                            HStack { ProgressView().controlSize(.small); Text("正在连接 Codex…") }
                                .foregroundStyle(TerminalInk.subtle)
                        } else if session.phase == .failed {
                            Button("重新连接") { workspace.openProject(project) }
                        } else {
                            Text("•  在此项目开始新的 Codex 会话，或继续已有会话。")
                                .foregroundStyle(TerminalInk.subtle)
                        }
                        if !workspace.history.isEmpty {
                            Text("最近会话").font(typography.font(size: pointSize * 0.8, weight: .semibold))
                                .padding(.top, 12).foregroundStyle(TerminalInk.subtle)
                            ForEach(workspace.history) { thread in
                                Button {
                                    workspace.resumeThread(thread.id)
                                } label: {
                                    Label(thread.title, systemImage: "clock.arrow.circlepath")
                                        .lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                                        .padding(.vertical, 3).contentShape(Rectangle())
                                }.buttonStyle(.plain).disabled(!workspace.canOpenThread)
                            }
                        }
                    } else {
                        Text("•  选择本地项目文件夹，连接 Codex。")
                            .foregroundStyle(TerminalInk.subtle)
                    }
                }
                .padding(.top, 25).padding(.horizontal, 22)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            Button(action: workspace.projectURL == nil ? onOpen : onNew) {
                HStack(spacing: 9) {
                    Text("»").foregroundStyle(TerminalInk.lavender).fontWeight(.bold)
                    Text(workspace.projectURL == nil ? "打开项目文件夹…" : "新建 Codex 会话")
                    Spacer()
                    Image(systemName: workspace.projectURL == nil ? "folder" : "plus")
                }
                .padding(.horizontal, 9).frame(height: 69)
                .background(TerminalInk.input).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(workspace.projectURL != nil && !workspace.canOpenThread)
            HStack(spacing: 7) {
                Text(workspace.projectURL == nil ? "Codex CLI" : session.phase.terminalLabel)
                    .foregroundStyle(session.phase.terminalTint)
                if let project = workspace.projectURL {
                    Text("·")
                    Text(verbatim: displayPath(project)).foregroundStyle(TerminalInk.green)
                        .lineLimit(1).truncationMode(.middle)
                }
            }
            .font(typography.font(size: pointSize * 0.81))
            .foregroundStyle(TerminalInk.subtle).padding(.horizontal, 16).padding(.vertical, 6)
        }
        .padding(.leading, 2).padding(.trailing, 10)
        .font(typography.font(size: pointSize))
    }
}

private struct TerminalHeading: View {
    @Environment(\.nativeTerminalType) private var typography
    private var pointSize: CGFloat { typography.pointSize }
    let version: String?
    let project: URL?

    var body: some View {
        HStack(alignment: .top, spacing: 11) {
            Text(">_").fontWeight(.bold).foregroundStyle(TerminalInk.blue)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 8) {
                    Text("OpenAI Codex").fontWeight(.bold)
                    if let version, !version.isEmpty {
                        Text(version.hasPrefix("v") ? "(\(version))" : "(v\(version))")
                            .foregroundStyle(TerminalInk.subtle)
                    }
                }
                if let project {
                    Text(verbatim: displayPath(project))
                        .foregroundStyle(TerminalInk.subtle).lineLimit(1).truncationMode(.middle)
                        .help(project.path)
                }
            }
        }
        .font(typography.font(size: pointSize))
        .lineSpacing(typography.lineSpacing(size: pointSize))
        .accessibilityElement(children: .combine)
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
            ScrollViewReader { reader in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: max(8, pointSize * 0.60 + typography.lineSpacing(size: pointSize))) {
                        TerminalHeading(version: session.cliVersion, project: session.projectURL)
                            .padding(.leading, 22).padding(.top, 25).padding(.bottom, 9)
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
                    }.frame(maxWidth: .infinity, alignment: .leading).padding(.bottom, 8)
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
                .padding(10).background(TerminalInk.amber.opacity(0.08))
            }
            if session.isReadOnly {
                VStack(alignment: .leading, spacing: 8) {
                    Label("其他 Codex 客户端正在使用此会话，正在跟随已保存的记录。", systemImage: "lock")
                        .foregroundStyle(TerminalInk.amber)
                    HStack {
                        Button("重试写入连接") { session.retryWriting() }
                            .disabled(!session.canNavigate)
                        Button("新建 Codex 会话", action: onNew).disabled(!canOpenThread)
                    }.controlSize(.small)
                }
                .frame(maxWidth: .infinity, alignment: .leading).padding(12)
                .background(TerminalInk.input)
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

            HStack(spacing: 10) {
                if let model = session.model {
                    Text([model, session.effort].compactMap { $0 }.joined(separator: " "))
                        .foregroundStyle(TerminalInk.amber).lineLimit(1).layoutPriority(1)
                    Text("·").foregroundStyle(TerminalInk.subtle)
                }
                if let project = session.projectURL {
                    Text(verbatim: displayPath(project)).foregroundStyle(TerminalInk.green)
                        .lineLimit(1).truncationMode(.middle).help(project.path)
                    Text("·").foregroundStyle(TerminalInk.subtle)
                }
                Text(title).foregroundStyle(TerminalInk.pink).lineLimit(1).truncationMode(.tail)
                Spacer(minLength: 0)
            }
            .font(typography.font(size: pointSize)).padding(.leading, 22).padding(.vertical, 2)
            HStack(spacing: 10) {
                Text(session.phase.terminalLabel).foregroundStyle(session.phase.terminalTint)
                if !session.isReadOnly {
                    if UserDefaults.standard.bool(forKey: "oneComposerVim") { Text(skillCompletion.vimNormal ? "NORMAL" : "INSERT").foregroundStyle(TerminalInk.green) }
                    Text(UserDefaults.standard.bool(forKey: "oneComposerCommandReturn") ? "⌘↵ 发送 · ↵ 换行" : "↵ 发送 · ⇧↵ 换行").lineLimit(1)
                }
                Spacer()
                if let tokens = session.tokens {
                    Text("\(tokens.formatted()) tokens").lineLimit(1)
                }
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
            .buttonStyle(.plain).font(typography.font(size: pointSize * 0.94))
            .foregroundStyle(TerminalInk.subtle).padding(.horizontal, 22).padding(.bottom, 4)
        }
        .sheet(isPresented: $skillCompletion.feedbackOpen) {
            ComposerFeedbackView(session: session) { skillCompletion.feedbackOpen = false }
        }
        .onAppear { session.setTranscriptVisible(true) }
        .onDisappear { session.setTranscriptVisible(false); skillCompletion.invalidate() }
        .onChange(of: enabled) { active in if !active { skillCompletion.dismiss() } }
        .padding(.leading, 2).padding(.trailing, 10)
    }

    private var composer: some View {
        HStack(alignment: .center, spacing: 3) {
            Text("»").font(typography.font(size: pointSize * 1.12, weight: .bold))
                .foregroundStyle(TerminalInk.lavender)
            ZStack(alignment: .leading) {
                if draft.isEmpty {
                    Text("Ask Codex to do anything").foregroundStyle(TerminalInk.subtle)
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
        .padding(.leading, 2).padding(.trailing, 10)
        .fixedSize(horizontal: false, vertical: true)
        .background(TerminalInk.input)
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
    @AppStorage("oneTheme") private var theme = "Catppuccin Mocha"
    @State private var expanded = false

    init(message: SessionMessage, session: Session? = nil) {
        self.message = message
        self.session = session
    }

    var body: some View {
        if message.role == "user" {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text("›").foregroundStyle(TerminalInk.subtle)
                Text(verbatim: message.text).textSelection(.enabled)
                Spacer(minLength: 0)
            }
            .font(typography.font(size: pointSize))
            .padding(.leading, 2).padding(.trailing, 10).padding(.vertical, pointSize * 1.30)
            .background(TerminalInk.prompt)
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
                        Text(detail.isEmpty ? "•" : (expanded ? "▾" : "▸")).foregroundStyle(TerminalInk.subtle)
                        Text(verbatim: heading).fontWeight(.medium).lineLimit(2)
                            .foregroundStyle(message.activity?.commandFailed == true ? TerminalInk.pink : (detail.isEmpty || expanded ? TerminalInk.text : OneStyle.fileSwatches(theme)[1]))
                    }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }.buttonStyle(.plain).accessibilityLabel(heading)
                    .accessibilityValue(detail.isEmpty ? "" : (expanded ? "已展开" : "已折叠"))
                if expanded, !detail.isEmpty {
                    Text(verbatim: detail).foregroundStyle(TerminalInk.subtle)
                        .textSelection(.enabled).padding(.leading, pointSize * 1.25)
                } else if let activity = message.activity, activity.status == "inProgress",
                          let line = activity.output.split(whereSeparator: \.isNewline).last {
                    Text(verbatim: String(line.prefix(300))).lineLimit(1).foregroundStyle(TerminalInk.subtle)
                        .padding(.leading, pointSize * 1.25)
                }
            }.font(typography.font(size: pointSize)).padding(.horizontal, 3)
        } else if message.role == "interrupted" {
            HStack(alignment: .firstTextBaseline, spacing: 7) {
                Text("■")
                Text(verbatim: message.text).textSelection(.enabled)
            }.font(typography.font(size: pointSize))
                .foregroundStyle(OneStyle.ink(0x94959a)).padding(.leading, 3)
        } else {
            HStack(alignment: .firstTextBaseline, spacing: 7) {
                Text("•").foregroundStyle(TerminalInk.subtle)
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
    let message: SessionMessage
    let path: String
    let session: Session?
    @Environment(\.nativeTerminalType) private var typography
    private var pointSize: CGFloat { typography.pointSize }
    @AppStorage("oneTheme") private var theme = "Catppuccin Mocha"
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
                    Text("•").foregroundStyle(TerminalInk.subtle)
                    Text(verbatim: message.text)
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
            rendered = Self.style(source)
            renderedSource = source
        }
    }

    static func style(_ source: String) -> AttributedString {
        var output = AttributedString()
        var prose = ""
        var fence: (marker: Character, length: Int)?
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        func flushProse() {
            guard !prose.isEmpty else { return }
            var parsed = (try? AttributedString(markdown: prose, options: options)) ?? AttributedString(prose)
            for run in Array(parsed.runs) {
                let intent = run.inlinePresentationIntent
                if run.link != nil { parsed[run.range].foregroundColor = TerminalInk.blue }
                else if intent?.contains(.stronglyEmphasized) == true { parsed[run.range].foregroundColor = TerminalInk.pink }
                else if intent?.contains(.code) == true { parsed[run.range].foregroundColor = TerminalInk.green }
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
    private var applied: TerminalTypography?
    private var measuredText = ""
    private var measuredWidth: CGFloat = -1
    private var measuredHeight: CGFloat = 0

    func sync(_ value: String, typography: TerminalTypography) {
        guard !hasMarkedText() else { return }
        let contentReplaced = string != value
        if contentReplaced { string = value }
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
                    insertNewline(nil)
                    return
                }
            }
            super.keyDown(with: event)
        }
    }

    final class Coordinator: NSObject, NSTextViewDelegate {
        var owner: TerminalEditor
        var offeredFocus = false
        init(_ owner: TerminalEditor) { self.owner = owner }
        func textDidChange(_ notification: Notification) {
            guard let input = notification.object as? NSTextView else { return }
            if !input.hasMarkedText() { owner.text = input.string }
            owner.completion.update(editor: input, session: owner.session)
        }
        func textViewDidChangeSelection(_ notification: Notification) {
            guard let input = notification.object as? NSTextView else { return }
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
        input.insertionPointColor = NSColor(TerminalInk.text)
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
            if completion.key(code, session: session) { return true }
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
        input.isEditable = enabled
        input.sync(text, typography: typography)
        if enabled, !context.coordinator.offeredFocus, let window = input.window {
            context.coordinator.offeredFocus = true
            DispatchQueue.main.async { [weak window, weak input] in
                guard let input, input.window === window else { return }
                window?.makeFirstResponder(input)
            }
        }
    }
}

private struct MatrixEntry: Identifiable {
    let owner: Workspace
    let slot: WorkspaceSlot
    var id: UUID { slot.id }
}

struct OneMatrix: View {
    @ObservedObject var shelf: ProjectShelf
    @ObservedObject var workspace: Workspace
    let onSelect: (UUID) -> Void
    let onNew: () -> Void
    let onReturn: () -> Void

    private func tile(_ entry: MatrixEntry) -> some View {
        MatrixTile(slot: entry.slot, project: entry.owner.projectURL, branch: shelf.branch(for: entry.owner),
                   selected: entry.owner === workspace && entry.slot.id == workspace.selectedID) { id in
            shelf.activate(entry.owner)
            onSelect(id)
        }
    }

    var body: some View {
        let entries = shelf.projects.flatMap { owner in
            owner.slots.map { MatrixEntry(owner: owner, slot: $0) }
        }
        let pendingCount = entries.filter { $0.slot.phase == .waiting }.count
        return GeometryReader { geometry in
            let width = max(1, geometry.size.width - 44)
            VStack(alignment: .leading, spacing: 20) {
                HStack(alignment: .center, spacing: 8) {
                    VStack(alignment: .leading, spacing: 11) {
                        HStack(spacing: 8) {
                            Text("Mission Control.").font(.system(size: 18, weight: .bold))
                            label("\(entries.count) 个活跃会话")
                            if pendingCount > 0 { label("\(pendingCount) 个等待", color: TerminalInk.amber) }
                        }
                        Text("Codex 实时终端快照 · 点击任意卡片直达终端")
                            .foregroundStyle(TerminalInk.subtle).font(.system(size: 12))
                    }
                    Spacer(minLength: 5)
                    Button(action: onReturn) {
                        HStack(spacing: 8) {
                            Text("返回当前终端")
                            Text("Esc").font(.system(size: 11, design: .monospaced)).foregroundStyle(TerminalInk.subtle)
                        }.font(.system(size: 12)).padding(.horizontal, 11).frame(height: 29)
                        .background(Color.white.opacity(0.025), in: RoundedRectangle(cornerRadius: 5))
                        .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(TerminalInk.line))
                    }.keyboardShortcut(.escape, modifiers: []).buttonStyle(.plain)
                }
                if entries.count == 1, let only = entries.first {
                    VStack {
                        Spacer()
                        tile(only)
                            .frame(width: min(width, max(368, min(850, width * 0.63))),
                                   height: min(max(170, (geometry.size.height - 95) * 0.8), max(180, min(465, width * 0.35))))
                        Spacer()
                    }.frame(maxWidth: .infinity)
                } else if entries.isEmpty {
                    VStack {
                        Spacer()
                        MatrixNewTile(onNew: onNew, enabled: workspace.canOpenThread)
                            .frame(width: min(width, 430), height: min(230, max(120, geometry.size.height * 0.4)))
                        Spacer()
                    }.frame(maxWidth: .infinity)
                } else {
                    let count = width < 520 ? 1 : (width >= 1500 && entries.count > 4 ? 3 : 2)
                    let cardWidth = (width - CGFloat(count - 1) * 16) / CGFloat(count)
                    let height = max(128, cardWidth * 0.412)
                    ScrollView {
                        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 16), count: count), spacing: 16) {
                            ForEach(entries) { entry in
                                tile(entry)
                                    .frame(height: height)
                            }
                            if entries.count % count != 0 {
                                MatrixNewTile(onNew: onNew, enabled: workspace.canOpenThread).frame(height: height)
                            }
                        }
                    }
                }
            }
            .padding(.horizontal, 22).padding(.top, 25).padding(.bottom, 8)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .foregroundStyle(TerminalInk.text)
    }

    private func label(_ text: String, color: Color = TerminalInk.subtle) -> some View {
        Text(text).font(.system(size: 10, weight: .medium)).foregroundStyle(color)
            .padding(.horizontal, 7).padding(.vertical, 3)
            .background(color.opacity(0.09), in: RoundedRectangle(cornerRadius: 5))
    }
}

private struct MatrixNewTile: View {
    let onNew: () -> Void
    let enabled: Bool
    var body: some View {
        Button(action: onNew) {
            VStack(spacing: 7) {
                Image(systemName: "plus.circle").font(.system(size: 19, weight: .light))
                Text("新建会话").font(.caption)
            }.frame(maxWidth: .infinity, maxHeight: .infinity).contentShape(Rectangle())
        }.buttonStyle(.plain).foregroundStyle(TerminalInk.subtle)
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(TerminalInk.line, style: StrokeStyle(lineWidth: 1, dash: [4, 4])))
            .disabled(!enabled)
    }
}

private struct MatrixTile: View {
    let slot: WorkspaceSlot
    let project: URL?
    let branch: String?
    let selected: Bool
    let onSelect: (UUID) -> Void
    @State private var hovered = false

    var body: some View {
        Button { onSelect(slot.id) } label: {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 6) {
                    OneToolGlyph(tool: slot.tool, size: 15)
                    Text(slot.title).lineLimit(1).font(.system(size: 12, weight: .semibold))
                    Spacer(minLength: 2)
                    if let project {
                        Text(verbatim: [project.lastPathComponent, branch].compactMap { $0 }.joined(separator: " · "))
                            .lineLimit(1).truncationMode(.middle).font(.system(size: 10, design: .monospaced)).foregroundStyle(TerminalInk.blue)
                            .padding(.horizontal, 5).padding(.vertical, 2)
                            .background(TerminalInk.blue.opacity(0.08), in: RoundedRectangle(cornerRadius: 3))
                    }
                }.padding(.horizontal, 12).frame(height: 35).background(Color.white.opacity(0.022))
                Rectangle().fill(TerminalInk.line).frame(height: 1)
                VStack(alignment: .leading, spacing: 5) {
                    if let problem = slot.session.errorMessage {
                        Text(verbatim: problem).foregroundStyle(TerminalInk.pink).lineLimit(3)
                    }
                    if let terminal = slot.terminal {
                        Text(verbatim: terminal.preview.isEmpty ? terminal.statusText : String(terminal.preview.suffix(950)))
                            .lineLimit(9).foregroundStyle(TerminalInk.text)
                    } else if let request = slot.claude?.approval {
                        Text(verbatim: request.name).foregroundStyle(TerminalInk.amber).fontWeight(.semibold)
                        Text(verbatim: request.detail).lineLimit(3)
                    } else if let request = slot.session.approval {
                        Text(verbatim: request.title).foregroundStyle(TerminalInk.amber).fontWeight(.semibold)
                        Text(verbatim: request.detail).lineLimit(3)
                    } else if let message = slot.messages.last {
                        ForEach(slot.messages.suffix(3)) { row in
                            let marker = row.role == "user" ? "› " : "• "
                            let limit = row.id == message.id ? 460 : 120
                            Text(verbatim: marker + String(row.text.prefix(limit)))
                                .lineLimit(row.id == message.id ? 5 : 1)
                                .foregroundStyle(row.role == "user" ? TerminalInk.subtle : TerminalInk.text)
                        }
                    } else if slot.session.isReadOnly {
                        Label("其他客户端正在使用此会话", systemImage: "lock")
                            .foregroundStyle(TerminalInk.amber)
                    } else if slot.session.threadID != nil {
                        Text("» Ask Codex to do anything").foregroundStyle(TerminalInk.subtle)
                        if let model = slot.session.model {
                            Text(verbatim: [model, slot.session.effort].compactMap { $0 }.joined(separator: " "))
                                .foregroundStyle(TerminalInk.amber)
                        }
                        if let project { Text(verbatim: displayPath(project)).lineLimit(1).foregroundStyle(TerminalInk.green) }
                    } else {
                        Text(slot.claude?.statusText ?? slot.phase.terminalLabel).foregroundStyle(slot.phase.terminalTint)
                    }
                }
                .font(.system(size: 10, design: .monospaced))
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(13).clipped()
                Spacer(minLength: 0)
                Rectangle().fill(TerminalInk.line).frame(height: 1)
                HStack(spacing: 5) {
                    Circle().fill(slot.terminal.map { $0.isRunning ? TerminalInk.green : TerminalInk.subtle } ?? slot.phase.terminalTint)
                        .frame(width: 5, height: 5)
                    Text(slot.claude?.statusText ?? slot.terminal?.statusText ?? slot.phase.terminalLabel)
                    Spacer()
                    if let model = slot.claude?.model ?? slot.session.model { Text(model).lineLimit(1) }
                    Text("进入 ↵")
                }.font(.system(size: 11)).foregroundStyle(TerminalInk.subtle).padding(.horizontal, 13).frame(height: 30)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color.white.opacity(hovered ? 0.035 : 0))
            .clipShape(RoundedRectangle(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(hovered || selected ? TerminalInk.blue.opacity(hovered ? 0.75 : 0.44) : TerminalInk.line))
            .contentShape(Rectangle())
        }.buttonStyle(.plain).onHover { hovered = $0 }
    }
}
