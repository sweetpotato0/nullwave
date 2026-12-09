import AppKit
import Darwin
import SwiftUI

/// Each tracked tab launches its CLI in the selected terminal application. The launcher reports its
/// own PID and TTY, so restoring Workbench never starts another copy of an existing task.
struct ExternalTerminalLaunch {
    let directory: URL
    let project: URL
    let executable: URL?
    let tool: WorkbenchTool
    let resources: URL
    var ephemeral = false
    var launcher: URL { directory.appendingPathComponent(tool.title + ".command") }

    static func quote(_ value: String) -> String { "'" + value.replacingOccurrences(of: "'", with: "'\\''") + "'" }

    func prepare() throws {
        let fm = FileManager.default
        try fm.createDirectory(at: directory, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        let state = Self.quote(directory.path)
        let explicit = ProcessInfo.processInfo.environment[tool.configurationVariable].flatMap {
            $0.isEmpty ? nil : ($0 as NSString).expandingTildeInPath
        }
        var lines = [
            "#!/bin/bash", "umask 077", "state=" + state, "cd -- " + Self.quote(project.path) + " || exit 1",
            #"printf '%s\n%s\n' "$$" "$(/usr/bin/tty)" > "$state/live.$$" && /bin/mv -f "$state/live.$$" "$state/live" || exit 1"#,
        ]
        if ephemeral {
            lines.append(#"trap '/bin/rm -f -- "$state/live" "$state/run-cli" "$state/"*.command; /bin/rmdir "$state" 2>/dev/null || :' EXIT"#)
        } else {
            lines.append(#"trap 'exit_status=$?; printf "%s\n" "$exit_status" > "$state/exit.$$"; /bin/mv -f "$state/exit.$$" "$state/exit"' EXIT"#)
        }
        let accountShell = getpwuid(getuid()).flatMap { $0.pointee.pw_shell }.map { String(cString: $0) } ?? "/bin/zsh"
        lines.append("login_shell=" + Self.quote(accountShell))
        lines.append(#"[[ -z "${SHELL:-}" ]] || login_shell="$SHELL""#)
        lines.append(#"[[ -x "$login_shell" ]] || login_shell=/bin/zsh"#)
        if tool == .shell {
            if let explicit { lines.append("login_shell=" + Self.quote(explicit)) }
            if !ephemeral {
                lines.append(#"export WORKBENCH_HISTORY_FILE="$state/history""#)
                lines += [
                    #"case "${login_shell##*/}" in"#,
                    "zsh)",
                    #"  export WORKBENCH_REAL_ZDOTDIR="${ZDOTDIR-}" WORKBENCH_HAD_ZDOTDIR="${ZDOTDIR+1}""#,
                    "  export WORKBENCH_SHELL_INIT=" + Self.quote(resources.appendingPathComponent("zsh").path),
                    #"  export ZDOTDIR="$WORKBENCH_SHELL_INIT" ;; "#,
                    "bash)",
                    #"  export WORKBENCH_SHELL_LOGIN=1"#,
                    "  \"$login_shell\" --rcfile " + Self.quote(resources.appendingPathComponent("bash/rc").path) + " -i; exit $? ;;",
                    "esac",
                ]
            }
            lines.append(#""$login_shell" -il"#)
        } else {
            // The host's normal interactive login shell loads profile/rc files before it runs
            // the CLI. Only the requested executable is forwarded, never Workbench's env/PATH.
            let runCLI = directory.appendingPathComponent("run-cli")
            var child = ["#!/bin/bash", "unset WORKBENCH_CLI_LAUNCHER", "cd -- " + Self.quote(project.path) + " || exit 1"]
            if let explicit { child.append("exec " + Self.quote(explicit)) }
            else {
                let names = tool.commandNames.map(Self.quote).joined(separator: " ")
                child += ["for name in " + names + "; do",
                          #"  candidate=$(type -P "$name") && exec "$candidate""#, "done"]
                if let executable { child.append("if [[ -x " + Self.quote(executable.path) + " ]]; then exec " + Self.quote(executable.path) + "; fi") }
                child += ["echo " + Self.quote("未找到 " + tool.title + " CLI。请在此终端安装 " + tool.commandNames[0] + "。") + " >&2",
                          #"exec "${SHELL:-/bin/zsh}" -il"#]
            }
            try Data((child.joined(separator: "\n") + "\n").utf8).write(to: runCLI, options: .atomic)
            try fm.setAttributes([.posixPermissions: 0o700], ofItemAtPath: runCLI.path)
            lines += ["export WORKBENCH_CLI_LAUNCHER=" + Self.quote(runCLI.path), #""$login_shell" -lic 'exec "$WORKBENCH_CLI_LAUNCHER"'"#]
        }
        let data = Data((lines.joined(separator: "\n") + "\n").utf8)
        try data.write(to: launcher, options: .atomic)
        try fm.setAttributes([.posixPermissions: 0o700], ofItemAtPath: launcher.path)
    }
}

struct TerminalProcess: Codable, Equatable {
    let pid: Int32
    let tty: String
    let seconds: UInt64
    let microseconds: UInt64

    static func identify(_ pid: Int32, tty: String) -> Self? {
        guard pid > 1, tty.range(of: #"^/dev/ttys[0-9]+$"#, options: .regularExpression) != nil else { return nil }
        var device = stat(), info = proc_bsdinfo()
        let size = Int32(MemoryLayout.size(ofValue: info))
        guard lstat(tty, &device) == 0, device.st_mode & S_IFMT == S_IFCHR,
              proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, size) == size,
              info.pbi_uid == getuid(), info.e_tdev == UInt32(bitPattern: device.st_rdev) else { return nil }
        return Self(pid: pid, tty: tty, seconds: info.pbi_start_tvsec, microseconds: info.pbi_start_tvusec)
    }
}

@MainActor
final class ToolTerminal: ObservableObject {
    let tool: WorkbenchTool
    let projectURL: URL
    let createdAt = Date()
    @Published private(set) var isRunning = false
    @Published private(set) var statusText = "准备连接"
    @Published private(set) var preview = ""
    @Published private(set) var prompts: [String] = []
    @Published var launchDraft = "" {
        didSet { if started && launchDraft != oldValue { saveDraft() } }
    }
    @Published private(set) var launching = false
    @Published private(set) var notice: String?
    private let folder: URL
    private var task: Task<Void, Never>?
    private var started = false
    private var closed = false
    private var launchTime: Date?
    private var identity: TerminalProcess?
    @Published private(set) var host = ExternalTerminalApp.preferred.effective
    private var targetWindow: ExternalTerminalApp.Window?
    private var historyOffset: UInt64 = 0
    private var historyTail = Data()

    init(tool: WorkbenchTool, projectURL: URL, id: UUID = UUID()) {
        self.tool = tool
        self.projectURL = projectURL
        folder = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("CodexWorkbench/TerminalSessions/" + id.uuidString, isDirectory: true)
    }

    var shellName: String { tool.executableURL?.lastPathComponent ?? tool.title }
    var canLaunch: Bool { tool.isAvailable || isRunning }
    var deviceName: String? { identity?.tty }
    var launchCommand: String? {
        guard let executable = tool.executableURL else { return nil }
        return "cd " + ExternalTerminalLaunch.quote(projectURL.path) + " && "
            + ExternalTerminalLaunch.quote(executable.path) + (tool == .shell ? " -i" : "")
    }

    func start(initialPrompt: String? = nil, restoring: Bool = false) {
        guard !started else { return }
        launchDraft = (try? String(contentsOf: file("draft"), encoding: .utf8)) ?? ""
        started = true
        if let initialPrompt, !initialPrompt.isEmpty { launchDraft = initialPrompt }
        if let data = try? Data(contentsOf: file("identity")) { identity = try? JSONDecoder().decode(TerminalProcess.self, from: data) }
        if let name = try? String(contentsOf: file("host"), encoding: .utf8), let savedHost = ExternalTerminalApp(rawValue: name) {
            host = savedHost
        } else if identity != nil { host = .terminal }
        if let data = try? Data(contentsOf: file("window")) {
            targetWindow = try? JSONDecoder().decode(ExternalTerminalApp.Window.self, from: data)
        }
        refresh()
        if !isRunning {
            if restoring {
                if statusText == "准备连接" {
                    if tool.isAvailable { statusText = "待打开" } else { missingExecutable() }
                }
            } else { openTerminal() }
        }
        task = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 1_000_000_000)
                if Task.isCancelled { break }
                self?.refresh()
            }
        }
    }

    func openTerminal() {
        guard !closed, !launching else { return }
        if let identity, isRunning, identity == TerminalProcess.identify(identity.pid, tty: identity.tty) {
            focus(identity)
            return
        }
        guard let resources = Bundle.main.resourceURL?.appendingPathComponent("ExternalTerminal") else {
            statusText = "找不到终端启动器"; return
        }
        host = ExternalTerminalApp.preferred.effective
        let launch = ExternalTerminalLaunch(directory: folder, project: projectURL, executable: tool.executableURL, tool: tool, resources: resources)
        do {
            try launch.prepare()
            for name in ["live", "identity", "exit", "window"] where FileManager.default.fileExists(atPath: file(name).path) {
                try FileManager.default.removeItem(at: file(name))
            }
            try host.rawValue.write(to: file("host"), atomically: true, encoding: .utf8)
        } catch { statusText = "无法准备终端"; notice = error.localizedDescription; return }
        identity = nil; targetWindow = nil; launchTime = Date(); launching = true; isRunning = false; notice = nil
        statusText = "正在打开 " + host.title
        preview = ""
        Task {
            do {
                let target = try await host.launch(launch.launcher)
                guard !closed else { return }
                remember(target)
                refresh()
            } catch {
                guard !closed else { return }
                launching = false; launchTime = nil; statusText = "启动失败"; notice = error.localizedDescription
            }
        }
    }

    /// Launch directly from a wheel or menu without switching the workspace to an intermediate tab.
    static func openExternal(_ tool: WorkbenchTool, projectURL: URL, onError: @escaping (String) -> Void) {
        let host = ExternalTerminalApp.preferred.effective
        Task {
            let directory = FileManager.default.temporaryDirectory.appendingPathComponent("workbench-cli-" + UUID().uuidString)
            do {
                guard let resources = Bundle.main.resourceURL?.appendingPathComponent("ExternalTerminal") else { throw CocoaError(.fileNoSuchFile) }
                let launch = ExternalTerminalLaunch(directory: directory, project: projectURL, executable: tool.executableURL, tool: tool, resources: resources, ephemeral: true)
                try launch.prepare()
                _ = try await host.launch(launch.launcher)
            } catch {
                try? FileManager.default.removeItem(at: directory)
                onError("无法在 " + host.title + " 打开 " + tool.title + "：" + error.localizedDescription)
            }
        }
    }

    private func file(_ name: String) -> URL { folder.appendingPathComponent(name) }

    private func missingExecutable() {
        statusText = "未找到 " + tool.title + " CLI"
        preview = "安装 " + tool.title + "，或将 " + tool.configurationVariable + " 指向可执行文件。"
    }

    private func saveDraft() {
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
            try launchDraft.write(to: file("draft"), atomically: true, encoding: .utf8)
        } catch { notice = "草稿暂存失败：" + error.localizedDescription }
    }

    private func refresh() {
        guard !closed else { return }
        if tool == .shell { readHistory() }
        if let exitCode = (try? String(contentsOf: file("exit"), encoding: .utf8))?.trimmingCharacters(in: .whitespacesAndNewlines),
           !exitCode.isEmpty {
            let label = "已退出（" + exitCode + "）"
            if statusText != label { isRunning = false; launching = false; statusText = label }
            return
        }
        if identity == nil, let live = try? String(contentsOf: file("live"), encoding: .utf8) {
            let rows = live.split(separator: "\n")
            if rows.count == 2, let pid = Int32(rows[0]), let match = TerminalProcess.identify(pid, tty: String(rows[1])) {
                identity = match
                try? JSONEncoder().encode(match).write(to: file("identity"), options: .atomic)
            }
        }
        if let identity {
            let active = identity == TerminalProcess.identify(identity.pid, tty: identity.tty)
            let label = active ? host.title + " 运行中" : "已结束"
            if statusText != label {
                isRunning = active; launching = false; statusText = label
                preview = active ? identity.tty + " · " + projectURL.path : ""
            }
        } else if launching, let launchTime, Date().timeIntervalSince(launchTime) > 20 {
            launching = false; statusText = "等待终端启动"
        }
    }

    private func readHistory() {
        guard let handle = try? FileHandle(forReadingFrom: file("history")) else { return }
        defer { try? handle.close() }
        guard let end = try? handle.seekToEnd(), end > historyOffset else { return }
        // A restored tab needs only recent commands, even after a long external shell session.
        let minimum = end > 250_000 ? end - 250_000 : 0
        if historyOffset < minimum { historyOffset = minimum; historyTail = Data() }
        guard (try? handle.seek(toOffset: historyOffset)) != nil,
              let data = try? handle.read(upToCount: 250_000), !data.isEmpty else { return }
        historyOffset += UInt64(data.count)
        historyTail.append(data)
        guard let split = historyTail.lastIndex(of: 10) else { return }
        let additions = historyTail[..<split].split(separator: 10).compactMap { row -> String? in
            guard let bytes = Data(base64Encoded: Data(row)) else { return nil }
            return String(data: bytes, encoding: .utf8)
        }
        historyTail = Data(historyTail.suffix(from: historyTail.index(after: split)))
        if !additions.isEmpty { prompts = Array((prompts + additions).suffix(150)) }
    }

    private func focus(_ expected: TerminalProcess) {
        launching = true
        Task {
            let result = await host.focus(expected.tty, window: targetWindow)
            guard !closed else { return }
            launching = false
            guard expected == identity, expected == TerminalProcess.identify(expected.pid, tty: expected.tty), let result else {
                notice = "请在 " + host.title + " 中切换至 " + expected.tty + "。"; return
            }
            remember(result)
        }
    }

    private func remember(_ target: ExternalTerminalApp.Window?) {
        targetWindow = target
        if let target { try? JSONEncoder().encode(target).write(to: file("window"), options: .atomic) }
    }

    func paste(_ text: String) { launchDraft += text }

    func copyDraftAndFocus() {
        guard !launchDraft.isEmpty else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(launchDraft, forType: .string)
        notice = "草稿已复制，在系统终端按 ⌘V 粘贴。"
        openTerminal()
    }

    func close() { closed = true; task?.cancel(); task = nil }
    deinit { task?.cancel() }
}

struct ToolTerminalView: View {
    @ObservedObject var terminal: ToolTerminal
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 9) {
                OneToolGlyph(tool: terminal.tool, size: 22)
                Text(terminal.tool.title).font(.system(size: 17, weight: .semibold))
                Spacer()
                Circle().fill(terminal.isRunning ? Color.green : .secondary).frame(width: 6, height: 6)
                Text(terminal.statusText).font(.caption)
            }
            HStack(spacing: 8) {
                Image(systemName: "folder")
                Text(terminal.projectURL.path).textSelection(.enabled).lineLimit(2)
                if let tty = terminal.deviceName, terminal.isRunning {
                    Text("· " + tty).font(.system(.caption, design: .monospaced))
                }
            }.foregroundStyle(.secondary)
            HStack {
                Button(terminal.isRunning ? "切换到 " + terminal.host.title : "在 " + ExternalTerminalApp.preferred.effective.title + " 打开") { terminal.openTerminal() }
                    .disabled(terminal.launching || !terminal.canLaunch)
                if let command = terminal.launchCommand {
                    Button("复制启动命令") {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(command, forType: .string)
                    }
                }
                Button("复制项目路径") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(terminal.projectURL.path, forType: .string)
                }
            }
            if !terminal.canLaunch { Text(terminal.preview).foregroundStyle(.secondary).textSelection(.enabled) }
            Divider()
            Text("终端草稿").font(.headline)
            TextEditor(text: $terminal.launchDraft)
                .font(.system(size: 13, design: .monospaced)).scrollContentBackground(.hidden)
                .padding(8).frame(minHeight: 68, maxHeight: 180)
                .background(.white.opacity(0.045), in: RoundedRectangle(cornerRadius: 6))
                .accessibilityLabel("终端草稿")
            HStack {
                Button("复制草稿") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(terminal.launchDraft, forType: .string)
                }.disabled(terminal.launchDraft.isEmpty)
                Button("复制并切换到系统终端") { terminal.copyDraftAndFocus() }
                    .disabled(terminal.launchDraft.isEmpty || terminal.launching || !terminal.canLaunch)
            }
            if let notice = terminal.notice { Text(notice).font(.caption).foregroundStyle(.secondary) }
            Spacer()
        }.padding(24).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}
