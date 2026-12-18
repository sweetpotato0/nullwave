import SwiftUI

enum ConversationSummaryAction {
    case changes(URL)
    case sources
    case file(TranscriptFileLink)
    case childThread(String, String)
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
    @ObservedObject private var observedSession: Session
    @State private var branch: String?
    @State private var summary: GitChangeSummary?
    @State private var problem: String?
    @State private var backgroundTerminals: [ConversationBackgroundTerminal] = []
    @State private var backgroundProblem: String?
    @State private var subagentsExpanded = false

    init(slot: WorkspaceSlot, project: URL, onAction: @escaping (ConversationSummaryAction) -> Void) {
        self.slot = slot
        self.project = project
        self.onAction = onAction
        _observedSession = ObservedObject(wrappedValue: slot.session)
    }

    private var subagents: [ConversationSubagent] {
        ConversationSubagent.collect(from: observedSession.messages)
    }

    private var subagentStatusSummary: String {
        let counts: [(ConversationSubagent.Status, String)] = [
            (.running, "执行中"), (.completed, "已完成"), (.interrupted, "已中断"),
            (.failed, "失败"), (.unknown, "未知")
        ]
        let states = counts.compactMap { status, label -> String? in
            let count = subagents.filter { $0.status == status }.count
            return count > 0 ? "\(label) \(count)" : nil
        }
        return "共 \(subagents.count) 个" + (states.isEmpty ? "" : " · " + states.joined(separator: " · "))
    }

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
            if !subagents.isEmpty {
                Divider().overlay(NWInk.edge).padding(.horizontal, 7).padding(.top, 4)
                Button {
                    withAnimation(.easeInOut(duration: 0.16)) { subagentsExpanded.toggle() }
                } label: {
                    HStack(spacing: 7) {
                        Image(systemName: "person.2").frame(width: 18)
                        Text("子智能体").fixedSize()
                        Text(subagentStatusSummary)
                            .font(.system(size: 10)).foregroundStyle(NWInk.muted)
                            .lineLimit(1).minimumScaleFactor(0.8)
                        Spacer(minLength: 0)
                        Text(subagentsExpanded ? "收起列表" : "展开列表")
                            .font(.system(size: 10, weight: .medium)).foregroundStyle(NWInk.cyan)
                            .fixedSize()
                        Image(systemName: subagentsExpanded ? "chevron.down" : "chevron.right")
                            .font(.system(size: 10, weight: .semibold)).foregroundStyle(NWInk.muted)
                    }
                    .font(.system(size: 12)).foregroundStyle(NWInk.muted)
                    .padding(.horizontal, 7).frame(maxWidth: .infinity, minHeight: 36, alignment: .leading)
                    .contentShape(RoundedRectangle(cornerRadius: 6))
                }
                .buttonStyle(StationInteraction(radius: 6))
                .accessibilityIdentifier("summary-subagents-toggle")
                .accessibilityValue(subagentsExpanded ? "已展开" : "已收起")
                .accessibilityHint(subagentsExpanded ? "收起子智能体列表" : "展开子智能体列表")
                .help(subagentsExpanded ? "收起子智能体列表" : "展开子智能体列表")
                .padding(.top, 3)
                if subagentsExpanded {
                    ScrollView {
                        LazyVStack(spacing: 1) {
                            ForEach(subagents) { agent in
                                Button { onAction(.childThread(agent.threadID, agent.path)) } label: {
                                    HStack(spacing: 8) {
                                        Image(systemName: "point.3.connected.trianglepath.dotted")
                                            .font(.system(size: 11)).frame(width: 18).foregroundStyle(NWInk.cyan)
                                        Text(verbatim: agent.path).lineLimit(1).truncationMode(.middle)
                                        Spacer(minLength: 4)
                                        Text(agent.status.label)
                                            .font(.system(size: 10, weight: .medium))
                                            .foregroundStyle(agent.status.color)
                                            .fixedSize()
                                    }
                                    .font(.system(size: 12)).padding(.horizontal, 7).frame(height: 30)
                                    .contentShape(Rectangle())
                                }
                                .buttonStyle(StationInteraction(radius: 6))
                                .disabled(agent.threadID.isEmpty && agent.path.isEmpty)
                                .help("查看子智能体会话：" + agent.path)
                            }
                        }
                    }
                    .frame(height: min(CGFloat(subagents.count) * 31, 186))
                    .accessibilityIdentifier("summary-subagents")
                    .transition(.opacity.combined(with: .move(edge: .top)))
                }
            }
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
            if !backgroundTerminals.isEmpty {
                Divider().overlay(NWInk.edge).padding(.horizontal, 7).padding(.top, 4)
                HStack {
                    Label("持续运行", systemImage: "dot.radiowaves.left.and.right")
                    Spacer()
                    Text("\(backgroundTerminals.count)").monospacedDigit().foregroundStyle(NWInk.muted)
                    Button { Task { await refreshBackgroundTerminals() } } label: {
                        Image(systemName: "arrow.clockwise").frame(width: 22, height: 22)
                    }
                    .buttonStyle(StationInteraction(radius: 5))
                    .help("刷新持续运行的命令")
                    .accessibilityLabel("刷新持续运行的命令")
                }
                .font(.system(size: 12)).foregroundStyle(NWInk.muted)
                ScrollView {
                    LazyVStack(spacing: 1) {
                        ForEach(backgroundTerminals) { terminal in
                            ConversationBackgroundTerminalRow(terminal: terminal)
                        }
                    }
                }
                .frame(maxHeight: 190)
            } else if backgroundProblem != nil {
                Text("持续运行命令暂时不可用").font(.system(size: 11)).foregroundStyle(NWInk.muted).padding(.horizontal, 7)
            }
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
        .task(id: slot.session.threadID) {
            backgroundTerminals = []
            backgroundProblem = nil
            guard slot.session.threadID != nil else { return }
            while !Task.isCancelled {
                await refreshBackgroundTerminals()
                do { try await Task.sleep(nanoseconds: 5_000_000_000) }
                catch { return }
            }
        }
    }

    @MainActor
    private func refreshBackgroundTerminals() async {
        guard let threadID = slot.session.threadID else {
            backgroundTerminals = []
            return
        }
        let result = await withCheckedContinuation { continuation in
            slot.session.composerRequest("thread/backgroundTerminals/list",
                                         ["threadId": threadID, "limit": 20]) { response, error in
                continuation.resume(returning: (response, error))
            }
        }
        guard !Task.isCancelled, slot.session.threadID == threadID else { return }
        let (response, error) = result
        if let error {
            backgroundProblem = error
            return
        }
        backgroundProblem = nil
        let rows = response?["data"] as? [[String: Any]] ?? []
        backgroundTerminals = rows.compactMap(ConversationBackgroundTerminal.init)
    }
}

struct ConversationSubagent: Identifiable, Equatable {
    enum Status: Equatable {
        case running, completed, interrupted, failed, unknown

        init(_ rawValue: String) {
            switch rawValue.lowercased() {
            case "started", "interacted", "inprogress", "running", "queued", "pending": self = .running
            case "completed", "complete", "finished", "done": self = .completed
            case "interrupted", "cancelled", "canceled": self = .interrupted
            case "failed", "error": self = .failed
            default: self = .unknown
            }
        }

        var label: String {
            switch self {
            case .running: "执行中"
            case .completed: "已完成"
            case .interrupted: "已中断"
            case .failed: "失败"
            case .unknown: "状态未知"
            }
        }

        var color: Color {
            switch self {
            case .running: NWInk.green
            case .completed, .unknown: NWInk.muted
            case .interrupted: NWInk.amber
            case .failed: TerminalInk.pink
            }
        }
    }

    let threadID: String
    let path: String
    let status: Status
    var id: String { threadID.isEmpty ? "path:" + path : threadID }

    static func collect(from messages: [SessionMessage]) -> [ConversationSubagent] {
        var order: [String] = []
        var latest: [String: ConversationSubagent] = [:]
        for message in messages {
            guard let activity = message.activity else { continue }
            for target in activity.agentTargets {
                let path = target.path.isEmpty ? target.id : target.path
                guard !target.id.isEmpty || !path.isEmpty else { continue }
                let key = target.id.isEmpty ? "path:" + path : target.id
                let previous = latest[key]
                let rawStatus = activity.agentStates[target.id] ?? activity.agentStates[path] ?? activity.status
                let status = Status(rawStatus)
                if previous == nil { order.append(key) }
                latest[key] = ConversationSubagent(threadID: target.id, path: path,
                                                   status: status == .unknown ? previous?.status ?? status : status)
            }
        }
        return order.compactMap { latest[$0] }
    }
}


struct ConversationBackgroundTerminal: Identifiable, Equatable {
    let id: String
    let processID: String
    let command: String
    let cwd: String
    let osPID: Int?
    let cpuPercent: Double?
    let rssKB: Int64?

    init?(_ item: [String: Any]) {
        let processID = item["processId"] as? String ?? ""
        let command = item["command"] as? String ?? ""
        guard !processID.isEmpty else { return nil }
        self.id = item["itemId"] as? String ?? processID
        self.processID = processID
        self.command = command
        self.cwd = item["cwd"] as? String ?? ""
        if let value = item["osPid"] as? NSNumber { osPID = value.intValue }
        else if let value = item["osPid"] as? Int { osPID = value }
        else { osPID = nil }
        if let value = item["cpuPercent"] as? NSNumber { cpuPercent = value.doubleValue }
        else if let value = item["cpuPercent"] as? Double { cpuPercent = value }
        else { cpuPercent = nil }
        if let value = item["rssKb"] as? NSNumber { rssKB = value.int64Value }
        else if let value = item["rssKb"] as? Int64 { rssKB = value }
        else { rssKB = nil }
    }

    var serviceURL: URL? {
        let normalized = command.lowercased()
        let isHTTPServer = ["http.server", "http-server", "vite", "next dev", "nuxt dev", "astro dev",
                            "webpack-dev-server", "live-server", " serve", "npm run dev", "yarn dev", "pnpm dev"]
            .contains(where: normalized.contains)
        if let expression = try? NSRegularExpression(pattern: #"(?i)https?://(?:localhost|127\.0\.0\.1|\[::1\]):(\d{2,5})"#),
           let match = expression.firstMatch(in: command, range: NSRange(command.startIndex..., in: command)),
           let range = Range(match.range, in: command), let url = URL(string: String(command[range])) {
            return url
        }
        guard isHTTPServer else { return nil }
        let patterns = [
            #"(?i)(?:http\.server|--port|-p)\s*(?:=\s*)?(\d{2,5})"#,
            #"(?i)(?:localhost|127\.0\.0\.1):(\d{2,5})"#
        ]
        for pattern in patterns {
            guard let expression = try? NSRegularExpression(pattern: pattern),
                  let match = expression.firstMatch(in: command, range: NSRange(command.startIndex..., in: command)),
                  let range = Range(match.range(at: 1), in: command),
                  let port = Int(command[range]), (1...65535).contains(port) else { continue }
            return URL(string: "http://localhost:\(port)")
        }
        return nil
    }
}

private struct ConversationBackgroundTerminalRow: View {
    let terminal: ConversationBackgroundTerminal

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: "circle.fill").font(.system(size: 7)).foregroundStyle(NWInk.green).padding(.top, 5)
            VStack(alignment: .leading, spacing: 3) {
                Text(verbatim: terminal.command).font(.system(size: 12, design: .monospaced))
                    .lineLimit(1).truncationMode(.middle)
                HStack(spacing: 6) {
                    Text(terminal.cwd.isEmpty ? "持续运行中" : terminal.cwd)
                        .lineLimit(1).truncationMode(.middle)
                    if let pid = terminal.osPID { Text("PID \(pid)").monospacedDigit() }
                    if let cpu = terminal.cpuPercent { Text(String(format: "%.1f%% CPU", cpu)).monospacedDigit() }
                    if let rss = terminal.rssKB { Text("\(rss / 1024) MB").monospacedDigit() }
                }
                .font(.system(size: 10)).foregroundStyle(NWInk.muted)
            }
            Spacer(minLength: 0)
            if let serviceURL = terminal.serviceURL {
                Button("打开") { NSWorkspace.shared.open(serviceURL) }
                    .font(.system(size: 11)).buttonStyle(.plain).foregroundStyle(NWInk.cyan)
                    .help(serviceURL.absoluteString)
            }
        }
        .padding(.horizontal, 7).padding(.vertical, 6)
        .background(NWInk.raised.opacity(0.42), in: RoundedRectangle(cornerRadius: 6))
        .contextMenu {
            Button("复制命令") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(terminal.command, forType: .string)
            }
            if let serviceURL = terminal.serviceURL {
                Button("在浏览器中打开") { NSWorkspace.shared.open(serviceURL) }
            }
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
    @State private var previewImage: LoadedTranscriptImage?
    @State private var showingPreview = false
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
        .popover(isPresented: $showingPreview, arrowEdge: .bottom) {
            if let previewImage {
                TranscriptImagePopover(images: [previewImage], selection: .constant(0))
            }
        }
        .task(id: attempt) {
            guard case .image(let image) = source.target, !image.remote || attempt > 0 else { return }
            do {
                let full = try await TranscriptImageLoader.shared.load(image)
                guard !Task.isCancelled else { return }
                loaded = full
                failed = false
                if attempt > 0 {
                    previewImage = full
                    showingPreview = true
                }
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
            if let loaded {
                previewImage = loaded
                showingPreview = true
            } else { attempt += 1 }
        case .file(let link): openFile(link)
        case .web(let url): NSWorkspace.shared.open(url)
        }
    }
}
