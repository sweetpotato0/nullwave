import AppKit
import Darwin
import SwiftUI
import WebKit

@MainActor
final class ToolTerminal: ObservableObject {
    let tool: WorkbenchTool
    let projectURL: URL
    private let reviewsUncommittedChanges: Bool
    let createdAt = Date()
    let id: UUID
    @Published private(set) var isRunning = false
    @Published private(set) var lastActivityAt: Date?
    @Published private(set) var statusText = "准备连接"
    @Published private(set) var preview = ""
    @Published private(set) var prompts: [String] = []
    @Published private(set) var launchDraft: String?
    @Published private(set) var codexSessionID: String?
    @Published private(set) var antigravitySessionID: String?
    @Published private(set) var kimiSessionID: String?
    @Published private(set) var codexTUICommandHint: CodexTUICommandHint?
    var onCodexTUIExit: (() -> Void)?
    var onReturnToWorkbench: (() -> Void)?

    @Published private(set) var badgePhase: SessionPhase = .idle {
        didSet {
            // A short run can begin and finish between two terminal snapshots.
            if badgePhase == .running && oldValue != .running { runVersion &+= 1 }
        }
    }
    private(set) var runVersion: UInt = 0
    private var turnStatus: String?
    var badgeStatus: String { turnStatus ?? statusText }
    var conversationID: String? {
        switch tool {
        case .claude: observedTranscriptID ?? id.uuidString.lowercased()
        case .codex: codexSessionID
        case .kimi: kimiSessionID
        case .antigravity: antigravitySessionID
        default: nil
        }
    }
    private var processStarted: Date?
    private var codexIdentity: String?
    private var codexIdentityLookup: Task<Void, Never>?
    private var claudeProgramStatus = false
    private var claudeObserver: URL?
    private var antigravity: AntigravityBadge?
    private var antigravityProgramStatus = false
    private var observedTranscriptID: String?
    private var kimiSessionEnded = false
    private var kimiToken = UUID().uuidString + UUID().uuidString
    private var kimiOutputTail = Data()
    private lazy var kimiExitHint = Data(("To resume this session: kimi -r " + id.uuidString.lowercased()).utf8)
    private var activitySource: DispatchSourceFileSystemObject?
    private var observedActivityFile: URL?
    private var activityRefresh: Task<Void, Never>?
    private var activityPending = false
    private var badgeRead: TerminalBadgeReport?
    private var badgeReader = TerminalBadgeReader()

    func badgeMetrics(customPricing: Data, sub2APIMultiplier: Double? = nil) -> SessionBadgeMetrics {
        let multiplier = tool == .claude ? sub2APIMultiplier : nil
        var metrics = antigravity?.metrics ?? badgeRead?.metrics(custom: customPricing,
                                                                 sub2APIMultiplier: multiplier) ?? SessionBadgeMetrics()
        if metrics.total == nil, tool != .shell {
            metrics.total = estimatedTokenCount
            metrics.totalIsEstimated = true
        }
        if metrics.started == nil { metrics.started = processStarted }
        return metrics
    }

    /// Only the selected tool's badge polls. File IO, lookup, and JSON parsing run off the UI actor.
    func observeBadgeMetrics() async {
        guard tool == .codex || tool == .claude || tool == .kimi else { return }
        while !Task.isCancelled {
            let process = processStarted
            let identity: String?
            switch tool {
            case .codex: identity = codexIdentity
            case .claude:
                if let claudeObserver {
                    let event = await badgeReader.claudeEvent(observer: claudeObserver, project: projectURL, initial: id.uuidString.lowercased())
                    identity = event?.id
                }
                else { identity = id.uuidString.lowercased() }
            case .kimi: identity = kimiSessionEnded ? nil : (kimiSessionID ?? id.uuidString.lowercased())
            default: return
            }
            guard !Task.isCancelled, process == processStarted else { continue }
            if observedTranscriptID != identity {
                objectWillChange.send()
                badgeRead = nil
                observedTranscriptID = identity
                badgeReader = TerminalBadgeReader()
            }
            let reader = badgeReader
            if let identity {
                let report = await reader.read(tool: tool, id: identity, project: projectURL)
                if !Task.isCancelled, reader === badgeReader, tool != .codex || codexIdentity == identity, !kimiSessionEnded,
                   process == processStarted {
                    if report?.version != badgeRead?.version {
                        objectWillChange.send()
                        badgeRead = report
                        if let report, case let .codex(thread, _, _, _) = report.source,
                           let date = thread.updatedAt {
                            markActivity(at: date)
                        }
                    }
                }
            }
            do { try await Task.sleep(nanoseconds: tool == .kimi || tool == .claude ? 500_000_000 : 2_000_000_000) } catch { return }
        }
    }

    private func applyObservedTurn(_ state: TerminalTurnState?) {
        guard isRunning else { return }
        let phase = state?.display.0 ?? .ready
        let status = state?.display.1
        if phase == .running, badgePhase != .running {
            outputTPSTracker.begin()
        } else if phase != .running, badgePhase == .running {
            outputTPSTracker.finish()
        }
        if phase != badgePhase || status != turnStatus {
            objectWillChange.send()
            badgePhase = phase
            turnStatus = status
        }
    }

    // Watch this launch's own Claude hook directory or Kimi wire log even when
    // its tab is in the background. Vnode notifications coalesce bursts of writes.
    private func watchActivity(_ url: URL?) {
        guard url != observedActivityFile else { return }
        activitySource?.cancel()
        activitySource = nil
        observedActivityFile = nil
        guard let url else { return }
        let fd = open(url.path, O_EVTONLY | O_CLOEXEC)
        guard fd >= 0 else { return }
        let source = DispatchSource.makeFileSystemObjectSource(fileDescriptor: fd, eventMask: [.write, .rename, .delete], queue: .main)
        source.setCancelHandler { Darwin.close(fd) }
        source.setEventHandler { [weak self] in
            guard let self, self.observedActivityFile == url else { return }
            self.markActivity()
            if let flags = self.activitySource?.data, !flags.intersection([.rename, .delete]).isEmpty {
                self.watchActivity(nil)
            }
            self.queueActivityRefresh()
        }
        activitySource = source
        observedActivityFile = url
        source.resume()
    }

    private func queueActivityRefresh() {
        guard isRunning, tool == .claude || tool == .kimi else { return }
        activityPending = true
        guard activityRefresh == nil else { return }
        activityRefresh = Task { [weak self] in
            while let self, self.activityPending, !Task.isCancelled {
                self.activityPending = false
                await self.refreshActivity()
                do { try await Task.sleep(nanoseconds: 120_000_000) } catch { return }
            }
            self?.activityRefresh = nil
        }
    }

    private func refreshActivity() async {
        if tool == .claude, !claudeProgramStatus, let claudeObserver {
            let event = await badgeReader.claudeEvent(observer: claudeObserver, project: projectURL, initial: id.uuidString.lowercased())
            guard !Task.isCancelled, !claudeProgramStatus, self.claudeObserver == claudeObserver else { return }
            applyObservedTurn(event?.state)
        } else if tool == .kimi, !kimiSessionEnded {
            let reader = badgeReader
            let identity = kimiSessionID ?? id.uuidString.lowercased()
            let report = await reader.read(tool: .kimi, id: identity, project: projectURL)
            let file = await reader.kimiActivityFile
            guard !Task.isCancelled, reader === badgeReader, !kimiSessionEnded else { return }
            if observedActivityFile != file {
                watchActivity(file)
                // Cover writes between the first log read and installing the watch.
                if observedActivityFile != nil { activityPending = true }
            }
            applyObservedTurn(report?.currentTurn(processStarted: processStarted, isRunning: isRunning))
        }
    }

    private func stopActivityObservation() {
        activityRefresh?.cancel()
        activityRefresh = nil
        activityPending = false
        watchActivity(nil)
    }

    fileprivate func acceptShellActivity(_ event: String) {
        guard tool == .shell, isRunning else { return }
        switch event {
        case sessionToken + ";working": applyObservedTurn(.working)
        case sessionToken + ";ready": applyObservedTurn(.ready)
        default: break
        }
    }

    fileprivate func acceptTitle(_ title: String) {
        if tool == .antigravity, isRunning, let value = AntigravityBadge(title: title, token: sessionToken) {
            objectWillChange.send()
            antigravity = value
            if let sessionID = value.sessionID {
                antigravitySessionID = sessionID
            }
            if value.status != nil || !antigravityProgramStatus {
                badgePhase = value.phase
                turnStatus = value.status
            }
            return
        }
        guard tool == .codex, isRunning else { return }
        let prefix = TerminalBadgeReader.codexIdentity(in: title)
        if prefix != codexIdentity {
            objectWillChange.send()
            codexIdentity = prefix
            badgeRead = nil
            codexIdentityLookup?.cancel()
            if let prefix { resolveCodexSessionID(prefix: prefix) }
        }
    }

    private func resolveCodexSessionID(prefix: String) {
        if let id = UUID(uuidString: prefix) {
            codexSessionID = id.uuidString.lowercased()
            return
        }

        let identity = prefix
        let project = projectURL
        let reader = TerminalBadgeReader()
        codexIdentityLookup = Task { [weak self] in
            while !Task.isCancelled {
                guard let self, self.isRunning, self.codexIdentity == identity else { return }
                if let id = await reader.resolveCodexThreadID(prefix: identity, project: project) {
                    guard !Task.isCancelled, self.isRunning, self.codexIdentity == identity else { return }
                    self.codexSessionID = id
                    return
                }
                do { try await Task.sleep(nanoseconds: 500_000_000) } catch { return }
            }
        }
    }

    fileprivate func acceptKimiReport(_ value: String) {
        guard tool == .kimi, isRunning,
              let identity = KimiTerminalReport.parse(value, token: kimiToken, pid: child, project: projectURL) else { return }
        let id: String?
        switch identity {
        case .session(let session): id = session
        case .clear: id = nil
        }
        guard kimiSessionID != id || kimiSessionEnded != (id == nil) else { return }
        objectWillChange.send()
        kimiSessionID = id
        kimiSessionEnded = id == nil
        badgeRead = nil
        badgeReader = TerminalBadgeReader()
        watchActivity(nil)
        applyObservedTurn(nil)
        if id != nil { queueActivityRefresh() }
    }

    fileprivate func acceptProgramStatus(_ payload: String) {
        guard isRunning, tool == .codex || tool == .claude || tool == .grok || tool == .antigravity else { return }
        if payload == "?" {
            write(Data("\u{1b}]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\u{1b}\\".utf8))
            return
        }
        guard let update = Self.programStatus(payload, app: tool.rawValue) else { return }
        if tool == .claude { claudeProgramStatus = true }
        if tool == .antigravity { antigravityProgramStatus = payload != "state=clear" }
        if turnStatus != update.1 || badgePhase != update.0 {
            objectWillChange.send()
            badgePhase = update.0
            turnStatus = update.1
        }
    }

    nonisolated static func codexProgramStatus(_ payload: String) -> (SessionPhase, String?)? {
        programStatus(payload, app: "codex")
    }

    nonisolated static func programStatus(_ payload: String, app: String) -> (SessionPhase, String?)? {
        if payload == "state=clear" { return (.ready, nil) }
        let parts = payload.split(separator: ":")
        guard parts.contains(Substring("app=" + app)), !parts.contains(where: { $0.hasPrefix("id=") }) else { return nil }
        switch parts.first {
        case "state=idle": return (.ready, "就绪")
        case "state=working": return (.running, "执行中")
        case "state=done": return (.ready, "已完成")
        case "state=error": return (.failed, "执行出错")
        case "state=blocked":
            if parts.contains("kind=permission") { return (.waiting, "等待授权") }
            if parts.contains("kind=auth") { return (.waiting, "等待登录") }
            return (.waiting, "等待输入")
        default: return nil
        }
    }

    fileprivate func acceptProgress(_ state: Int) {
        guard tool == .antigravity, isRunning, antigravity?.status == nil, !antigravityProgramStatus else { return }
        let update: (SessionPhase, String?)
        switch state {
        case 4: update = (.waiting, "等待输入")
        case 2: update = (.failed, "执行出错")
        case 0: update = (.ready, nil)
        case 1, 3: update = TerminalTurnState.working.display
        default: return
        }
        if turnStatus != update.1 || badgePhase != update.0 {
            objectWillChange.send()
            badgePhase = update.0
            turnStatus = update.1
        }
    }

    private var child: pid_t = 0
    private var master: Int32 = -1
    private var readSource: DispatchSourceRead?
    private var writeSource: DispatchSourceWrite?
    private var paused = false
    private var output = Data()
    private var outputTPSTracker = OutputTPSTracker()
    var outputTPS: Double { outputTPSTracker.rate() }
    var outputTPSIsEstimated: Bool { outputTPSTracker.estimated }
    private var estimate = NWTerminalEstimate()
    private(set) var publishingStream = false
    @Published private(set) var estimatedTokenCount = 0
    private var input = Data()
    private var inFlight = false
    private var started = false
    private var deferredLaunch = false
    private var legacyThreadIDs: Set<String>?
    private var launchLookup: Task<Void, Never>?
    var isStarting: Bool { launchLookup != nil }
    private var closed = false
    private var ready = false
    private(set) var launchVersion = UUID()
    private(set) var localInputVersion = UUID()
    private(set) var lastTerminalOutput: Date?
    private let sessionToken = UUID().uuidString
    private var renderer: ToolScreen?
    private var screenRequested = false
    private var pendingInput: [(text: String, submit: Bool)] = []
    private var typography = TerminalTypography()
    private var recoveringScreen = false
    private var didNotifyCodexTUIExit = false

    init(tool: WorkbenchTool, projectURL: URL, id: UUID = UUID(), codexSessionID: String? = nil,
         antigravitySessionID: String? = nil,
         kimiSessionID: String? = nil,
         reviewsUncommittedChanges: Bool = false, codexTUICommandHint: CodexTUICommandHint? = nil) {
        self.id = id
        self.tool = tool
        self.projectURL = projectURL.standardizedFileURL.resolvingSymlinksInPath()
        self.reviewsUncommittedChanges = reviewsUncommittedChanges
        self.codexSessionID = codexSessionID.flatMap { UUID(uuidString: $0)?.uuidString.lowercased() }
        self.antigravitySessionID = antigravitySessionID.flatMap { UUID(uuidString: $0) == nil ? nil : $0 }
        self.kimiSessionID = kimiSessionID.flatMap(KimiTerminalReport.normalizedID)
        self.codexTUICommandHint = codexTUICommandHint
    }

    func deferLaunch(legacyThreadIDs: Set<String>? = nil) {
        guard !started, !closed else { return }
        deferredLaunch = true
        self.legacyThreadIDs = legacyThreadIDs
        statusText = "未启动"
    }

    func startIfDeferred() {
        if deferredLaunch { start() }
    }

    func start(initialPrompt: String? = nil, restoring: Bool = false) {
        guard !started, !closed, !isStarting else { return }
        if restoring {
            statusText = codexSessionID == nil ? "正在恢复 Codex 会话" : "等待启动"
            return
        }
        deferredLaunch = false
        guard tool == .claude || legacyThreadIDs != nil else {
            launch(initialPrompt: initialPrompt, resumeClaude: false)
            return
        }
        // A terminal may be closed while its saved identity is being checked.
        // Leave the PTY and WebKit unallocated until the lookup completes.
        let legacy = legacyThreadIDs
        legacyThreadIDs = nil
        launchLookup = Task { [weak self, badgeReader, projectURL, id] in
            var codexID: String?
            var resumeClaude = false
            if let legacy {
                codexID = await badgeReader.latestCodexThreadID(project: projectURL, in: legacy)
            } else {
                resumeClaude = await badgeReader.hasClaudeTranscript(id: id, project: projectURL)
            }
            guard !Task.isCancelled, let self, !self.closed else { return }
            self.launchLookup = nil
            if legacy != nil { self.codexSessionID = codexID }
            self.launch(initialPrompt: initialPrompt, resumeClaude: resumeClaude)
        }
        badgePhase = .connecting
        statusText = "正在恢复会话"
    }

    private func launch(initialPrompt: String?, resumeClaude: Bool) {
        started = true
        estimate = NWTerminalEstimate()
        estimatedTokenCount = 0
        guard let command = tool.executableURL else {
            badgePhase = .failed
            statusText = "未找到 " + tool.title + " CLI"
            preview = "安装相应 CLI，或将 " + tool.configurationVariable + " 指向可执行文件。"
            return
        }
        guard let helper = Bundle.main.executableURL?.deletingLastPathComponent().appendingPathComponent("pty-session"),
              FileManager.default.isExecutableFile(atPath: helper.path),
              let resources = Bundle.main.resourceURL?.appendingPathComponent("Terminal"),
              FileManager.default.fileExists(atPath: resources.appendingPathComponent("index.html").path) else {
            badgePhase = .failed
            statusText = "终端组件缺失"
            return
        }
        var env = ProcessInfo.processInfo.environment
        env["TERM"] = "xterm-256color"
        env["NULLWAVE_AGENT_PERMISSION_MODE"] = AgentPermissions.currentMode.rawValue
        env["COLORTERM"] = "truecolor"
        env["PATH"] = WorkbenchTool.path(for: command)
        env["PWD"] = projectURL.path
        if env["LANG"] == nil { env["LANG"] = "en_US.UTF-8" }
        env.removeValue(forKey: "TERM_PROGRAM_VERSION")
        env["TERM_PROGRAM"] = "Nullwave"
        let prompt = initialPrompt.flatMap { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : $0 }
        let argumentPrompt = tool == .claude || reviewsUncommittedChanges ? prompt : nil
        var arguments = [helper.path, projectURL.path]
        if tool == .shell {
            arguments.append(command.path)
            env["WORKBENCH_TERMINAL_ID"] = sessionToken
            switch command.lastPathComponent {
            case "zsh":
                let directory = resources.appendingPathComponent("zsh").path
                env["WORKBENCH_REAL_ZDOTDIR"] = env["ZDOTDIR"]
                env["WORKBENCH_HAD_ZDOTDIR"] = env["ZDOTDIR"] == nil ? nil : "1"
                env["WORKBENCH_SHELL_INIT"] = directory
                env["ZDOTDIR"] = directory
                arguments.append("-il")
            case "bash":
                env["WORKBENCH_SHELL_LOGIN"] = "1"
                arguments += ["--rcfile", resources.appendingPathComponent("bash/rc").path, "-i"]
            default: arguments.append("-il")
            }
        } else {
            let shell = WorkbenchTool.shell.executableURL?.path ?? "/bin/zsh"
            env["NULLWAVE_AGENT_RUNNER"] = resources.appendingPathComponent("agent-launch").path
            env["NULLWAVE_PROJECT"] = projectURL.path
            env["NULLWAVE_EXECUTABLE"] = command.path
            env["NULLWAVE_EXPLICIT_BIN"] = env[tool.configurationVariable]
            env["NULLWAVE_COMMAND"] = tool.commandNames[0]
            env["NULLWAVE_ALT_COMMAND"] = tool.commandNames.dropFirst().first
            env["NULLWAVE_INITIAL_PROMPT"] = argumentPrompt
            env["NULLWAVE_CODEX_RESUME_ID"] = tool == .codex && !reviewsUncommittedChanges ? codexSessionID : nil
            env["NULLWAVE_CODEX_REVIEW"] = tool == .codex && reviewsUncommittedChanges ? "uncommitted" : nil
            if tool == .antigravity {
                env["NULLWAVE_AGY_TOKEN"] = sessionToken
                env["NULLWAVE_AGY_PROJECT"] = projectURL.path
                env["NULLWAVE_AGY_RESUME_ID"] = antigravitySessionID
            }
            if tool == .kimi {
                env["NULLWAVE_KIMI_ID"] = id.uuidString.lowercased()
                env["NULLWAVE_KIMI_RESUME_ID"] = kimiSessionID
                env["OSC7577_TOKEN"] = kimiToken
            }
            if tool == .claude {
                let observer = FileManager.default.temporaryDirectory.appendingPathComponent("nullwave-claude-" + UUID().uuidString, isDirectory: true)
                if (try? FileManager.default.createDirectory(at: observer, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])) != nil {
                    claudeObserver = observer
                    env["NULLWAVE_CLAUDE_OBSERVER"] = observer.path
                    env["NULLWAVE_CLAUDE_PLUGIN"] = resources.appendingPathComponent("session-observer").path
                }
                env["NULLWAVE_CLAUDE_ID"] = id.uuidString.lowercased()
                env["NULLWAVE_CLAUDE_MODE"] = resumeClaude ? "--resume" : "--session-id"
            }
            arguments += [shell, "-lic", #"exec "$NULLWAVE_AGENT_RUNNER""#]
        }
        if argumentPrompt == nil, let prompt { launchDraft = prompt }

        var slave: Int32 = -1
        var size = winsize(ws_row: 30, ws_col: 100, ws_xpixel: 0, ws_ypixel: 0)
        guard openpty(&master, &slave, nil, nil, &size) == 0 else { failure(errno); return }
        defer { Darwin.close(slave) }
        _ = fcntl(master, F_SETFD, FD_CLOEXEC)
        _ = fcntl(master, F_SETFL, O_NONBLOCK)
        var actions: posix_spawn_file_actions_t?, attributes: posix_spawnattr_t?
        posix_spawn_file_actions_init(&actions)
        posix_spawnattr_init(&attributes)
        defer { posix_spawn_file_actions_destroy(&actions); posix_spawnattr_destroy(&attributes) }
        for fd in [STDIN_FILENO, STDOUT_FILENO, STDERR_FILENO] {
            posix_spawn_file_actions_adddup2(&actions, slave, fd)
        }
        posix_spawnattr_setflags(&attributes, Int16(bitPattern: UInt16(POSIX_SPAWN_SETSID | POSIX_SPAWN_CLOEXEC_DEFAULT | POSIX_SPAWN_SETSIGMASK | POSIX_SPAWN_SETSIGDEF)))
        var mask: sigset_t = 0, defaults: sigset_t = 0
        for signal in [SIGINT, SIGHUP, SIGQUIT, SIGPIPE, SIGTSTP, SIGTTIN, SIGTTOU] { sigaddset(&defaults, signal) }
        posix_spawnattr_setsigmask(&attributes, &mask)
        posix_spawnattr_setsigdefault(&attributes, &defaults)
        let argv = arguments.map { strdup($0) } + [nil]
        let envp = env.map { strdup($0.key + "=" + $0.value) } + [nil]
        defer { argv.forEach { free($0) }; envp.forEach { free($0) } }
        let observed = fcntl(master, F_DUPFD_CLOEXEC, 3)
        guard observed >= 0 else { failure(errno); return }
        var pid: pid_t = 0
        let launchTime = Date()
        let error = posix_spawn(&pid, helper.path, &actions, &attributes, argv, envp)
        guard error == 0 else { Darwin.close(observed); failure(error); return }
        child = pid
        processStarted = launchTime
        badgePhase = .ready
        isRunning = true
        if let argumentPrompt {
            markActivity(at: launchTime)
            prompts.append(argumentPrompt)
        }
        statusText = "就绪"
        if let claudeObserver { watchActivity(claudeObserver) }
        queueActivityRefresh()
        let source = DispatchSource.makeReadSource(fileDescriptor: observed, queue: .main)
        readSource = source
        source.setCancelHandler { Darwin.close(observed) }
        source.setEventHandler { [weak self] in self?.readAvailable() }
        source.resume()
        if screenRequested { attachScreen() }
        DispatchQueue.global(qos: .utility).async { [weak self] in
            var status: Int32 = 0
            var result: pid_t
            repeat { result = waitpid(pid, &status, 0) } while result < 0 && errno == EINTR
            let exit = status
            DispatchQueue.main.async { [weak self] in self?.exited(pid, status: exit) }
        }
    }

    func attachScreen() {
        screenRequested = true
        guard started, !closed, renderer == nil,
              let resources = Bundle.main.resourceURL?.appendingPathComponent("Terminal"),
              FileManager.default.fileExists(atPath: resources.appendingPathComponent("index.html").path) else { return }
        objectWillChange.send()
        renderer = ToolScreen(owner: self, directory: resources)
    }

    func restart() {
        guard !closed, !isRunning, !isStarting, child == 0 else { return }
        localInputVersion = UUID()
        lastTerminalOutput = nil
        launchVersion = UUID()
        started = false
        didNotifyCodexTUIExit = false
        if let claudeObserver { try? FileManager.default.removeItem(at: claudeObserver); self.claudeObserver = nil }
        antigravity = nil
        claudeProgramStatus = false
        antigravityProgramStatus = false
        observedTranscriptID = nil
        kimiSessionEnded = false
        kimiToken = UUID().uuidString + UUID().uuidString
        kimiOutputTail.removeAll()
        codexIdentityLookup?.cancel()
        codexIdentityLookup = nil
        codexIdentity = nil
        turnStatus = nil
        badgeRead = nil
        badgeReader = TerminalBadgeReader()
        processStarted = nil
        badgePhase = .idle
        ready = false
        inFlight = false
        recoveringScreen = false
        stopIO()
        output.removeAll()
        pendingInput.removeAll()
        preview = ""
        renderer = nil
        start()
    }

    var shellName: String { tool.executableURL?.lastPathComponent ?? tool.title }

    private func failure(_ code: Int32) {
        if master >= 0 { Darwin.close(master); master = -1 }
        badgePhase = .failed
        statusText = "终端启动失败"
        preview = String(cString: strerror(code))
    }

    func close() {
        guard !closed else { return }
        closed = true
        launchLookup?.cancel()
        launchLookup = nil
        legacyThreadIDs = nil
        codexIdentityLookup?.cancel()
        codexIdentityLookup = nil
        if child > 0 {
            let group = master >= 0 ? tcgetpgrp(master) : -1
            if group > 0 && group != child { kill(-group, SIGHUP) }
            kill(-child, SIGHUP)
        }
        stopIO()
        stopActivityObservation()
        output = Data()
        pendingInput = []
        screenRequested = false
        renderer = nil
        isRunning = false
        turnStatus = nil
        badgePhase = .idle
        statusText = "已关闭"
    }

    private func exited(_ pid: pid_t, status: Int32) {
        guard child == pid else { return }
        child = 0
        let wasRunning = isRunning
        stopActivityObservation()
        isRunning = false
        if wasRunning {
            turnStatus = nil
            let signal = status & 0x7f
            badgePhase = status == 0 ? .idle : .failed
            statusText = signal == 0 ? "已退出（" + String((status >> 8) & 255) + "）" : "已终止（信号 " + String(signal) + "）"
        }
        // Drain buffered terminal output before closing. An exited leader can
        // leave a slave open in background jobs; an empty nonblocking read is enough.
        if !paused { readAvailable() }
        if onCodexTUIExit != nil, !didNotifyCodexTUIExit {
            didNotifyCodexTUIExit = true
            onCodexTUIExit?()
        }
    }

    private func stopIO() {
        if paused { readSource?.resume(); paused = false }
        readSource?.cancel(); readSource = nil
        writeSource?.cancel(); writeSource = nil
        if master >= 0 { Darwin.close(master); master = -1 }
        input.removeAll()
    }

    private func readAvailable() {
        guard master >= 0 else { return }
        let previous = estimate.quarters
        var bytes = [UInt8](repeating: 0, count: 32_768)
        while output.count < 256 * 1024 {
            let count = Darwin.read(master, &bytes, bytes.count)
            if count > 0 {
                lastTerminalOutput = Date()
                estimate = nw_terminal_estimate(estimate, bytes, count)
                if tool == .kimi, kimiSessionID == nil, !kimiSessionEnded {
                    // Kimi can immediately redraw its TUI after /new or /resume. Observe
                    // its lifecycle notice before the renderer coalesces that output.
                    kimiOutputTail.append(contentsOf: bytes[..<count])
                    if kimiOutputTail.range(of: kimiExitHint) != nil {
                        objectWillChange.send()
                        kimiSessionEnded = true
                        badgeRead = nil
                        watchActivity(nil)
                        applyObservedTurn(nil)
                    }
                    kimiOutputTail = Data(kimiOutputTail.suffix(kimiExitHint.count - 1))
                }
                if tool == .kimi, observedActivityFile == nil, !kimiSessionEnded { queueActivityRefresh() }
                output.append(contentsOf: bytes[..<count])
                continue
            }
            if count < 0 && errno == EINTR { continue }
            if count == 0 || (errno != EWOULDBLOCK && errno != EAGAIN) || child == 0 { stopIO() }
            break
        }
        if output.count >= 256 * 1024, !paused, let readSource { readSource.suspend(); paused = true }
        if estimate.quarters > previous {
            _ = outputTPSTracker.record(estimatedTokens: Double(estimate.quarters - previous) / 4)
            let total = Int((Double(estimate.quarters) / 4).rounded())
            if total != estimatedTokenCount {
                publishingStream = true
                estimatedTokenCount = total
                publishingStream = false
            }
        }
        // An unseen tab still needs xterm to drain output, deliver status
        // events and resume the PTY when the bounded output queue fills.
        if !output.isEmpty, renderer == nil { attachScreen() }
        flushOutput()
    }

    fileprivate func screenReady() {
        localInputVersion = UUID()
        ready = true
        inFlight = false
        flushOutput()
        applyTypography(typography)
        let queued = pendingInput
        pendingInput.removeAll()
        for item in queued { stage(item.text, submitted: item.submit) }
    }

    fileprivate func applyTypography(_ value: TerminalTypography) {
        typography = value
        guard ready, let screen = renderer else { return }
        let family = value.family.isEmpty ? "" : (value.nsFont(size: value.pointSize).familyName ?? "")
        screen.web.callAsyncJavaScript("window.setTypography(family, size, spacing)",
            arguments: ["family": family, "size": Double(value.pointSize), "spacing": value.heightMultiplier],
            in: nil, in: .page, completionHandler: nil)
    }

    fileprivate func screenLost() {
        localInputVersion = UUID()
        ready = false
        inFlight = false
        if recoveringScreen {
            preview = "终端画面载入失败"
            close()
            return
        }
        recoveringScreen = true
        renderer?.reload()
    }

    private func flushOutput() {
        guard ready, !inFlight, !output.isEmpty, let renderer else { return }
        let count = min(output.count, 65536)
        let chunk = Data(output.prefix(count)).base64EncodedString()
        output.removeFirst(count)
        if paused, output.count < 128 * 1024 { paused = false; readSource?.resume() }
        inFlight = true
        renderer.web.callAsyncJavaScript("window.writeOutput(data)", arguments: ["data": chunk], in: nil, in: .page) { [weak self, weak renderer] result in
            guard let self, let renderer, self.renderer === renderer else { return }
            if case .failure = result { self.screenLost() }
        }
    }

    fileprivate func drained() {
        recoveringScreen = false; inFlight = false; flushOutput()
    }

    fileprivate func resize(columns: Int, rows: Int) {
        guard master >= 0 else { return }
        var size = winsize(ws_row: UInt16(clamping: max(1,min(rows,500))), ws_col: UInt16(clamping: max(2,min(columns,1000))), ws_xpixel: 0, ws_ypixel: 0)
        _ = ioctl(master, TIOCSWINSZ, &size)
    }

    fileprivate func write(_ data: Data) {
        guard isRunning, master >= 0, !data.isEmpty else { return }
        // Older Claude TUIs do not emit the program-status reset on user interrupt.
        // Only the standalone Escape / Ctrl-C key qualifies, never an arrow sequence.
        if tool == .claude, !claudeProgramStatus, badgePhase == .running, data.count == 1,
           data.first == 0x1b || data.first == 0x03 {
            applyObservedTurn(.interrupted)
        }
        input.append(data)
        flushInput()
    }

    private func flushInput() {
        while !input.isEmpty, master >= 0 {
            let count = input.withUnsafeBytes { bytes in Darwin.write(master, bytes.baseAddress, bytes.count) }
            if count > 0 { input.removeFirst(count); continue }
            if count < 0 && errno == EINTR { continue }
            if count < 0 && (errno == EWOULDBLOCK || errno == EAGAIN) {
                if writeSource == nil {
                    let descriptor = fcntl(master, F_DUPFD_CLOEXEC, 3)
                    guard descriptor >= 0 else {
                        statusText = "无法写入终端：" + String(cString: strerror(errno))
                        input.removeAll()
                        return
                    }
                    let notifier = DispatchSource.makeWriteSource(fileDescriptor: descriptor, queue: .main)
                    notifier.setCancelHandler { Darwin.close(descriptor) }
                    notifier.setEventHandler { [weak self] in self?.flushInput() }
                    writeSource = notifier; notifier.resume()
                }
                return
            }
            input.removeAll()
        }
        writeSource?.cancel(); writeSource = nil
    }

    func insertLaunchDraft() {
        guard isRunning, let draft = launchDraft else { return }
        paste(draft)
        launchDraft = nil
    }

    func paste(_ text: String) { stage(text, submitted: false) }
    func submit(_ text: String) { stage(text, submitted: true) }

    struct AgentFrame {
        let lines: [String]
        let hasDraft: Bool
        let revision: Int
        let inputVersion: UUID
        let runVersion: UInt
    }

    var agentScreenReady: Bool {
        ready && isRunning && !inFlight && output.isEmpty && lastTerminalOutput != nil
    }

    fileprivate func localEdit() { localInputVersion = UUID() }

    func agentFrame() async -> AgentFrame? {
        guard tool != .shell, ready, let renderer else { return nil }
        let version = localInputVersion
        let run = runVersion
        let result = try? await renderer.web.callAsyncJavaScript("return window.agentFrame()", contentWorld: .page)
        guard !Task.isCancelled, self.renderer === renderer, version == localInputVersion,
              let frame = result as? [String: Any], let lines = frame["lines"] as? [String],
              let revision = frame["localRevision"] as? Int, let draft = frame["hasDraft"] as? Bool else { return nil }
        return AgentFrame(lines: lines, hasDraft: draft, revision: revision, inputVersion: version, runVersion: run)
    }

    func submitAgentText(_ text: String, after frame: AgentFrame) async -> Bool {
        guard !Task.isCancelled, tool != .shell, !reviewsUncommittedChanges, badgePhase == .ready,
              agentScreenReady, !frame.hasDraft, frame.inputVersion == localInputVersion, frame.runVersion == runVersion,
              launchDraft == nil, !text.isEmpty, let renderer else { return false }
        let result = try? await renderer.web.callAsyncJavaScript("return window.submitAgentText(value, revision)",
            arguments: ["value": text, "revision": frame.revision], contentWorld: .page)
        guard result as? Bool == true, self.renderer === renderer else { return false }
        markActivity()
        return true
    }

    func interruptAgent(inputVersion: UUID) {
        guard isRunning, tool != .shell, inputVersion == localInputVersion else { return }
        write(Data([tool == .codex || tool == .claude ? 0x1b : 0x03]))
    }

    private func stage(_ text: String, submitted: Bool) {
        startIfDeferred()
        if isStarting {
            pendingInput.append((text, submitted))
            screenRequested = true
            return
        }
        guard isRunning else {
            if !closed, !text.isEmpty { launchDraft = (launchDraft ?? "") + text }
            return
        }
        if submitted, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { markActivity() }
        let filtered = String(text.unicodeScalars.filter { $0.value >= 32 && $0.value != 127 || $0 == "\n" || $0 == "\r" || $0 == "\t" })
        let safe = tool == .shell ? filtered.components(separatedBy: .newlines).joined(separator: " ").replacingOccurrences(of: "\t", with: " ") : filtered
        guard ready else {
            pendingInput.append((safe, submitted))
            if renderer == nil { attachScreen() }
            return
        }
        renderer?.web.callAsyncJavaScript("window.stageText(value, submitted)", arguments: ["value": safe, "submitted": submitted], in: nil, in: .page, completionHandler: nil)
    }

    fileprivate func acceptPreview(_ value: String) {
        guard preview != value else { return }
        publishingStream = true
        preview = value
        publishingStream = false
    }

    fileprivate func recordCommand(_ text: String) {
        let pieces = text.split(separator: ";", maxSplits: 1)
        guard tool == .shell, pieces.count == 2, pieces[0] == sessionToken, pieces[1].count <= 44_000,
              let bytes = Data(base64Encoded: String(pieces[1])), let line = String(data: bytes, encoding: .utf8),
              !line.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        markActivity()
        prompts.append(line)
        if prompts.count > 500 { prompts.removeFirst(prompts.count-500) }
    }

    private func markActivity(at date: Date = Date()) {
        guard date > (lastActivityAt ?? .distantPast) else { return }
        lastActivityAt = date
    }

    fileprivate var webView: WKWebView? { renderer?.web }

    deinit {
        launchLookup?.cancel()
        codexIdentityLookup?.cancel()
        activityRefresh?.cancel()
        activitySource?.cancel()
        if let claudeObserver { try? FileManager.default.removeItem(at: claudeObserver) }
        if paused { readSource?.resume() }
        readSource?.cancel(); writeSource?.cancel()
        if master >= 0 { Darwin.close(master) }
        if child > 0 { kill(-child, SIGHUP) }
    }
}

@MainActor
private final class ToolScreen: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
    let web: WKWebView
    private weak var owner: ToolTerminal?
    private let directory: URL

    init(owner: ToolTerminal, directory: URL) {
        self.owner = owner; self.directory = directory
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        self.web = WKWebView(frame: CGRect(x: 0,y: 0,width: 850,height: 550), configuration: config)
        super.init()
        // The handler must retain its owner weakly. The terminal owns its screen for
        // the lifetime of the tab, including when another project is foregrounded.
        config.userContentController.add(WeakBridge(self), name: "terminal")
        web.setValue(false, forKey: "drawsBackground")
        web.navigationDelegate = self
        web.setAccessibilityLabel(owner.tool.title + " 交互终端")
        reload()
    }

    func reload() { web.loadFileURL(directory.appendingPathComponent("index.html"), allowingReadAccessTo: directory) }

    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        let permitted = navigationAction.targetFrame?.isMainFrame == true && navigationAction.request.url?.standardizedFileURL == directory.appendingPathComponent("index.html").standardizedFileURL
        decisionHandler(permitted ? .allow : .cancel)
    }
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        guard owner?.webView === webView else { return }
        owner?.screenLost()
    }

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        guard message.frameInfo.isMainFrame, let owner, owner.webView === web,
              let event = message.body as? [String: Any], let type = event["type"] as? String else { return }
        switch type {
        case "ready": owner.screenReady()
        case "local-edit": owner.localEdit()
        case "drained": owner.drained()
        case "resize":
            if let dims = event["value"] as? [Int], dims.count == 2 { owner.resize(columns: dims[0], rows: dims[1]) }
        case "kimi-resume":
            if let value = event["value"] as? String { owner.acceptKimiReport(value) }
        case "program-status":
            if let text = event["value"] as? String { owner.acceptProgramStatus(text) }
        case "progress-state":
            if let state = event["value"] as? Int { owner.acceptProgress(state) }
        case "title":
            if let title = event["value"] as? String { owner.acceptTitle(title) }
        case "preview":
            if let text = event["value"] as? String { owner.acceptPreview(String(text.prefix(2000))) }
        case "shell-activity":
            if let event = event["value"] as? String { owner.acceptShellActivity(event) }
        case "command":
            if let command = event["value"] as? String { owner.recordCommand(command) }
        case "input":
            if let text = event["value"] as? String { owner.write(Data(text.utf8)) }
        case "binary":
            if let text = event["value"] as? String, let data = Data(base64Encoded: text) { owner.write(data) }
        default: break
        }
    }

    private final class WeakBridge: NSObject, WKScriptMessageHandler {
        weak var screen: ToolScreen?
        init(_ screen: ToolScreen) { self.screen = screen }
        func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
            screen?.userContentController(userContentController, didReceive: message)
        }
    }
}

struct ToolTerminalView: View {
    @ObservedObject var terminal: ToolTerminal
    var isPrimary = true
    @OneTypographyPreference private var typography
    private let phosphor = Color(red: 0.71, green: 1, blue: 0.41)
    private let surface = Color(red: 11 / 255, green: 16 / 255, blue: 14 / 255)

    var body: some View {
        VStack(spacing: 0) {
            if terminal.isStarting {
                ProgressView(terminal.statusText).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if terminal.webView != nil {
                ToolWebHost(terminal: terminal, typography: typography, isPrimary: isPrimary)
                if !terminal.isRunning {
                    HStack {
                        Text(terminal.statusText).foregroundStyle(.secondary)
                        Spacer()
                        Button("重新启动") { terminal.restart() }.controlSize(.small)
                    }.font(.caption).padding(.horizontal, 10).padding(.vertical, 5)
                }
            } else if terminal.isRunning {
                VStack(spacing: 12) {
                    Image(systemName: "terminal").font(.system(size: 30)).foregroundColor(phosphor)
                    Text(terminal.statusText).font(.headline)
                    Text("终端进程仍在运行，正在准备显示画面。")
                        .foregroundStyle(.secondary)
                    Button("重新连接画面") { terminal.attachScreen() }
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                VStack(spacing: 12) {
                    Image(systemName: "terminal").font(.system(size: 30)).foregroundColor(phosphor)
                    Text(terminal.statusText).font(.headline)
                    if !terminal.preview.isEmpty { Text(terminal.preview).foregroundStyle(.secondary).textSelection(.enabled) }
                    Button("启动 " + terminal.tool.title) { terminal.restart() }
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            if let draft = terminal.launchDraft {
                HStack(spacing: 12) {
                    Image(systemName: "doc.on.clipboard")
                    Text(draft).lineLimit(2).font(.caption).textSelection(.enabled)
                    Spacer()
                    Button("插入终端") { terminal.insertLaunchDraft() }.disabled(!terminal.isRunning)
                }.padding(10).background(phosphor.opacity(0.06))
            }
            if terminal.onReturnToWorkbench != nil {
                HStack(spacing: 9) {
                    Image(systemName: "command")
                    if let command = terminal.codexTUICommandHint {
                        VStack(alignment: .leading, spacing: 3) {
                            Text("Codex CLI 就绪后，将命令放入输入框")
                                .foregroundStyle(.secondary)
                            Text(command.text)
                                .font(.system(.caption, design: .monospaced))
                                .textSelection(.enabled)
                        }
                        Button("放入输入框") {
                            if let hint = terminal.codexTUICommandHint { terminal.paste(hint.text) }
                        }
                            .disabled(!terminal.isRunning)
                            .help("只填入 CLI 输入框，不会自动执行")
                            .accessibilityIdentifier("codex-tui-command-insert")
                        Button("复制") {
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(command.text, forType: .string)
                        }
                        .accessibilityIdentifier("codex-tui-command-copy")
                    } else {
                        Text("此会话已在 Codex CLI 中打开")
                            .foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 0)
                    Button("返回工作台") { terminal.onReturnToWorkbench?() }
                        .controlSize(.small)
                        .accessibilityIdentifier("codex-tui-return-workbench")
                }
                .font(.caption)
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .background(phosphor.opacity(0.06))
            }
        }
        .background(surface)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .onAppear { terminal.attachScreen() }
    }

}

private struct ToolWebHost: NSViewRepresentable {
    let terminal: ToolTerminal
    let typography: TerminalTypography
    let isPrimary: Bool

    final class Host: NSView {
        weak var web: WKWebView?
        var typography: TerminalTypography?
        var isPrimary = false

        @objc private func focusFromWorkspace() {
            guard isPrimary, !isHiddenOrHasHiddenAncestor, window?.isKeyWindow == true else { return }
            focusWeb()
        }

        func focusWeb() {
            DispatchQueue.main.async { [weak self] in
                guard let self, let web = self.web, let window = self.window, web.superview === self else { return }
                window.makeFirstResponder(web)
                web.evaluateJavaScript("window.focusTerminal?.()", completionHandler: nil)
            }
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            let center = NotificationCenter.default, name = Notification.Name("nullwave.focusConsole")
            center.removeObserver(self, name: name, object: nil)
            if window != nil {
                center.addObserver(self, selector: #selector(focusFromWorkspace), name: name, object: nil)
                if isPrimary { focusWeb() }
            }
        }
    }

    func makeNSView(context: Context) -> Host { Host() }

    func updateNSView(_ host: Host, context: Context) {
        host.isPrimary = isPrimary
        guard let web = terminal.webView else { return }
        if host.web !== web || web.superview !== host {
            host.web?.removeFromSuperview()
            web.removeFromSuperview()
            host.web = web
            web.frame = host.bounds
            web.autoresizingMask = [.width, .height]
            host.addSubview(web)
            host.typography = nil
            if isPrimary && host.window != nil { host.focusWeb() }
        }
        if host.typography != typography {
            host.typography = typography
            terminal.applyTypography(typography)
        }
    }
}
