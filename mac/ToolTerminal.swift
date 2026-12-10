import AppKit
import Darwin
import SwiftUI
import WebKit

@MainActor
final class ToolTerminal: ObservableObject {
    let tool: WorkbenchTool
    let projectURL: URL
    let createdAt = Date()
    let id: UUID
    @Published private(set) var isRunning = false
    @Published private(set) var statusText = "准备连接"
    @Published private(set) var preview = ""
    @Published private(set) var prompts: [String] = []
    @Published private(set) var launchDraft: String?

    private var child: pid_t = 0
    private var master: Int32 = -1
    private var readSource: DispatchSourceRead?
    private var writeSource: DispatchSourceWrite?
    private var paused = false
    private var output = Data()
    private var input = Data()
    private var inFlight = false
    private var started = false
    private var closed = false
    private var ready = false
    private let sessionToken = UUID().uuidString
    private var renderer: ToolScreen?
    private var pendingInput: [(text: String, submit: Bool)] = []
    private var typography = TerminalTypography()
    private var recoveringScreen = false

    init(tool: WorkbenchTool, projectURL: URL, id: UUID = UUID()) {
        self.id = id
        self.tool = tool
        self.projectURL = projectURL.standardizedFileURL.resolvingSymlinksInPath()
    }

    func start(initialPrompt: String? = nil, restoring: Bool = false) {
        guard !started, !closed else { return }
        if restoring {
            statusText = "等待启动"
            return
        }
        started = true
        guard let command = tool.executableURL else {
            statusText = "未找到 " + tool.title + " CLI"
            preview = "安装相应 CLI，或将 " + tool.configurationVariable + " 指向可执行文件。"
            return
        }
        guard let helper = Bundle.main.executableURL?.deletingLastPathComponent().appendingPathComponent("pty-session"),
              FileManager.default.isExecutableFile(atPath: helper.path),
              let resources = Bundle.main.resourceURL?.appendingPathComponent("Terminal"),
              FileManager.default.fileExists(atPath: resources.appendingPathComponent("index.html").path) else {
            statusText = "终端组件缺失"
            return
        }
        var env = ProcessInfo.processInfo.environment
        env["TERM"] = "xterm-256color"
        env["COLORTERM"] = "truecolor"
        env["PATH"] = WorkbenchTool.path(for: command)
        env["PWD"] = projectURL.path
        if env["LANG"] == nil { env["LANG"] = "en_US.UTF-8" }
        env.removeValue(forKey: "TERM_PROGRAM_VERSION")
        env["TERM_PROGRAM"] = "Nullwave"
        let prompt = initialPrompt.flatMap { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : $0 }
        let argumentPrompt = tool == .claude ? prompt : nil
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
            if tool == .claude {
                env["NULLWAVE_CLAUDE_ID"] = id.uuidString.lowercased()
                env["NULLWAVE_CLAUDE_MODE"] = hasClaudeTranscript() ? "--resume" : "--session-id"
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
        let error = posix_spawn(&pid, helper.path, &actions, &attributes, argv, envp)
        guard error == 0 else { Darwin.close(observed); failure(error); return }
        child = pid
        isRunning = true
        if let argumentPrompt { prompts.append(argumentPrompt) }
        statusText = "运行中"
        let source = DispatchSource.makeReadSource(fileDescriptor: observed, queue: .main)
        readSource = source
        source.setCancelHandler { Darwin.close(observed) }
        source.setEventHandler { [weak self] in self?.readAvailable() }
        source.resume()
        renderer = ToolScreen(owner: self, directory: resources)
        DispatchQueue.global(qos: .utility).async { [weak self] in
            var status: Int32 = 0
            var result: pid_t
            repeat { result = waitpid(pid, &status, 0) } while result < 0 && errno == EINTR
            let exit = status
            DispatchQueue.main.async { [weak self] in self?.exited(pid, status: exit) }
        }
    }

    /// Claude uses project-scoped transcripts. Only look up this tab's own UUID.
    private func hasClaudeTranscript() -> Bool {
        let fm = FileManager.default
        let base = ProcessInfo.processInfo.environment["CLAUDE_CONFIG_DIR"].map { URL(fileURLWithPath: $0) }
            ?? fm.homeDirectoryForCurrentUser.appendingPathComponent(".claude")
        let projects = base.appendingPathComponent("projects", isDirectory: true)
        let name = id.uuidString.lowercased() + ".jsonl"
        let directories = (try? fm.contentsOfDirectory(at: projects, includingPropertiesForKeys: nil)) ?? []
        for directory in directories {
            let file = directory.appendingPathComponent(name)
            guard let handle = try? FileHandle(forReadingFrom: file) else { continue }
            defer { try? handle.close() }
            // Session metadata is stored near the head. Avoid parsing an entire large
            // conversation on the UI thread when an unrelated archive lacks metadata.
            var pending = Data()
            var remaining = 2 * 1_048_576
            while remaining > 0, let chunk = try? handle.read(upToCount: min(remaining, 32_768)), !chunk.isEmpty {
                remaining -= chunk.count
                pending.append(chunk)
                while let end = pending.firstIndex(of: 10) {
                    let line = Data(pending[..<end])
                    pending.removeSubrange(...end)
                    guard let row = try? JSONSerialization.jsonObject(with: line) as? [String: Any],
                          row["sessionId"] as? String == id.uuidString.lowercased(),
                          let cwd = row["cwd"] as? String else { continue }
                    return URL(fileURLWithPath: cwd).standardizedFileURL.resolvingSymlinksInPath().path == projectURL.path
                }
                // Conversation data may contain very large embedded tool payloads.
                // Skip an oversized line instead of allocating the entire record.
                if pending.count > 1_048_576 { pending.removeAll() }
            }
        }
        return false
    }

    func restart() {
        guard !closed, !isRunning, child == 0 else { return }
        started = false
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
        statusText = "终端启动失败"
        preview = String(cString: strerror(code))
    }

    func close() {
        guard !closed else { return }
        closed = true
        if child > 0 {
            let group = master >= 0 ? tcgetpgrp(master) : -1
            if group > 0 && group != child { kill(-group, SIGHUP) }
            kill(-child, SIGHUP)
        }
        stopIO()
        isRunning = false
        statusText = "已关闭"
        renderer = nil
        child = 0
    }

    private func exited(_ pid: pid_t, status: Int32) {
        guard child == pid else { return }
        child = 0
        let wasRunning = isRunning
        isRunning = false
        if wasRunning {
            let signal = status & 0x7f
            statusText = signal == 0 ? "已退出（" + String((status >> 8) & 255) + "）" : "已终止（信号 " + String(signal) + "）"
        }
        // Drain buffered terminal output before closing. An exited leader can
        // leave a slave open in background jobs; an empty nonblocking read is enough.
        if !paused { readAvailable() }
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
        var bytes = [UInt8](repeating: 0, count: 32_768)
        while output.count < 256 * 1024 {
            let count = Darwin.read(master, &bytes, bytes.count)
            if count > 0 { output.append(contentsOf: bytes[0..<count]); continue }
            if count < 0 && errno == EINTR { continue }
            if count == 0 || (errno != EWOULDBLOCK && errno != EAGAIN) || child == 0 { stopIO() }
            break
        }
        if output.count >= 256 * 1024, !paused, let readSource { readSource.suspend(); paused = true }
        flushOutput()
    }

    fileprivate func screenReady() {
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

    private func stage(_ text: String, submitted: Bool) {
        guard isRunning else {
            if !closed, !text.isEmpty { launchDraft = (launchDraft ?? "") + text }
            return
        }
        let filtered = String(text.unicodeScalars.filter { $0.value >= 32 && $0.value != 127 || $0 == "\n" || $0 == "\r" || $0 == "\t" })
        let safe = tool == .shell ? filtered.components(separatedBy: .newlines).joined(separator: " ").replacingOccurrences(of: "\t", with: " ") : filtered
        guard ready else {
            pendingInput.append((safe, submitted))
            return
        }
        renderer?.web.callAsyncJavaScript("window.stageText(value, submitted)", arguments: ["value": safe, "submitted": submitted], in: nil, in: .page, completionHandler: nil)
    }

    fileprivate func acceptPreview(_ value: String) {
        if preview != value { preview = value }
    }

    fileprivate func recordCommand(_ text: String) {
        let pieces = text.split(separator: ";", maxSplits: 1)
        guard tool == .shell, pieces.count == 2, pieces[0] == sessionToken, pieces[1].count <= 44_000,
              let bytes = Data(base64Encoded: String(pieces[1])), let line = String(data: bytes, encoding: .utf8),
              !line.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        prompts.append(line)
        if prompts.count > 500 { prompts.removeFirst(prompts.count-500) }
    }

    fileprivate var webView: WKWebView? { renderer?.web }

    deinit {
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
        case "drained": owner.drained()
        case "resize":
            if let dims = event["value"] as? [Int], dims.count == 2 { owner.resize(columns: dims[0], rows: dims[1]) }
        case "preview":
            if let text = event["value"] as? String { owner.acceptPreview(String(text.prefix(2000))) }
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
            SignalHeading(tool: terminal.tool, title: terminal.tool == .shell ? terminal.shellName : terminal.tool.title,
                          subtitle: (terminal.projectURL.path as NSString).abbreviatingWithTildeInPath) {
                Circle().fill(terminal.isRunning ? phosphor : Color.secondary).frame(width: 5, height: 5)
                Text(terminal.statusText).lineLimit(1)
                if isPrimary { StationKeycap(text: Action.terminal.shortcut).help("聚焦终端") }
                if terminal.webView != nil && !terminal.isRunning {
                    Button("重新启动") { terminal.restart() }.controlSize(.small)
                }
            }
            if terminal.webView != nil {
                ToolWebHost(terminal: terminal, typography: typography, isPrimary: isPrimary)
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
        }
        .background(surface)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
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
