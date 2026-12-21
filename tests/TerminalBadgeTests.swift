import Foundation
import SQLite3
import CryptoKit

enum TerminalBadgeTests {
    struct Failure: Error { let message: String }

    @MainActor private static func checkTerminalConversationIDs(in project: URL) throws {
        let id = "01234567-89ab-7cde-8fab-abcdef123456"
        let claudeID = UUID(uuidString: id)!
        let kimiID = "session_" + id
        let claude = ToolTerminal(tool: .claude, projectURL: project, id: claudeID)
        let codex = ToolTerminal(tool: .codex, projectURL: project, codexSessionID: id)
        let kimi = ToolTerminal(tool: .kimi, projectURL: project, id: claudeID, kimiSessionID: kimiID)
        let antigravity = ToolTerminal(tool: .antigravity, projectURL: project, antigravitySessionID: id)

        precondition(claude.conversationID == id, "Claude CLI must expose the UUID it launches with")
        precondition(codex.conversationID == id, "Codex CLI must expose its resolved conversation ID")
        precondition(kimi.conversationID == kimiID, "Kimi must expose its native resumable session ID")
        precondition(ToolTerminal(tool: .kimi, projectURL: project).conversationID == nil,
                     "Kimi must not expose the workspace UUID as a CLI session ID")
        precondition(antigravity.conversationID == id, "Antigravity must expose its conversation ID")
        precondition(ToolTerminal(tool: .grok, projectURL: project).conversationID == nil,
                     "Tools without a native session identity must not invent one")

        let saved = SavedTerminal(id: claudeID, tool: .kimi, name: nil, kimiSessionID: kimiID)
        let restored = try JSONDecoder().decode(SavedTerminal.self, from: JSONEncoder().encode(saved))
        precondition(restored.kimiSessionID == kimiID, "Kimi must retain its CLI session ID in workspace snapshots")
        let legacy = try JSONDecoder().decode(SavedTerminal.self, from: Data(
            #"{"id":"01234567-89ab-7cde-8fab-abcdef123456","tool":"kimi","name":null}"#.utf8))
        precondition(legacy.kimiSessionID == nil, "Older workspace snapshots without a Kimi ID must still decode")
        print("PASS CLI conversation IDs for Claude, Codex, Kimi and Antigravity")
    }

    private static func git(_ directory: URL, _ arguments: String...) throws {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/git")
        process.arguments = ["--no-optional-locks", "-C", directory.path] + arguments
        let output = Pipe()
        let errors = Pipe()
        process.standardOutput = output
        process.standardError = errors
        try process.run()
        let result = output.fileHandleForReading.readDataToEndOfFile()
        let problem = errors.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else {
            throw Failure(message: "git \(arguments.joined(separator: " ")) failed: \(String(decoding: problem.isEmpty ? result : problem, as: UTF8.self))")
        }
    }

    static func isolateLaunchers(in stage: URL) throws {
        let home = stage.appendingPathComponent("terminal-home")
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        for key in ["HOME", "ZDOTDIR", "KIMI_SHARE_DIR", "KIMI_CODE_HOME"] { setenv(key, home.path, 1) }
        setenv("HISTFILE", home.appendingPathComponent("history").path, 1)
        let fixture = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("fixtures/TerminalActivityCLI.sh")
        for tool in WorkbenchTool.allCases where tool != .shell {
            let exe = home.appendingPathComponent(tool.rawValue)
            try FileManager.default.copyItem(at: fixture, to: exe)
            try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: exe.path)
            setenv(tool.configurationVariable, exe.path, 1)
        }
        setenv(WorkbenchTool.shell.configurationVariable, "/bin/zsh", 1)
    }

    @MainActor private static func checkLiveActivity(in project: URL) async throws {
        func wait(_ name: String, _ test: () -> Bool) async throws {
            let deadline = ProcessInfo.processInfo.systemUptime + 8
            while !test() {
                guard ProcessInfo.processInfo.systemUptime < deadline else { throw Failure(message: name) }
                try await Task.sleep(nanoseconds: 20_000_000)
            }
        }
        // No top bar or view observes these terminals. Activity must reach background tabs.
        let other = ToolTerminal(tool: .codex, projectURL: project)
        other.start()
        defer { other.close() }
        for tool in [WorkbenchTool.codex, .claude, .grok] {
            let terminal = ToolTerminal(tool: tool, projectURL: project)
            terminal.start()
            defer { terminal.close() }
            try await wait("Missing ready fixture " + tool.title) {
                terminal.preview.contains("fixture ready") && terminal.badgePhase == .ready
            }
            for (input, phase) in [("work", SessionPhase.running), ("ask", .waiting), ("done", .ready)] {
                terminal.submit(input)
                try await wait("Missing " + tool.title + " " + input) { terminal.badgePhase == phase }
                precondition(terminal.isRunning && other.isRunning && other.badgePhase == .ready)
            }
            print("PASS live \(tool.title) PTY ready → running → waiting → completed without a selected view")
        }
        for shell in ["/bin/zsh", "/bin/bash"] {
            setenv(WorkbenchTool.shell.configurationVariable, shell, 1)
            defer { setenv(WorkbenchTool.shell.configurationVariable, "/bin/zsh", 1) }
            let terminal = ToolTerminal(tool: .shell, projectURL: project)
            terminal.start()
            defer { terminal.close() }
            try await wait("Missing shell prompt " + shell) { !terminal.preview.isEmpty && terminal.badgePhase == .ready }
            terminal.submit("sleep 1")
            try await wait("Shell never entered command execution " + shell) { terminal.badgePhase == .running }
            try await wait("Shell continued reporting execution at the prompt " + shell) { terminal.badgePhase == .ready }
            precondition(terminal.isRunning && other.badgePhase == .ready)
            print("PASS live \(shell) sleep command and return to prompt")
        }
        let kimi = ToolTerminal(tool: .kimi, projectURL: project)
        let pathHash = Insecure.MD5.hash(data: Data(project.path.utf8)).map { String(format: "%02x", $0) }.joined()
        let wire = URL(fileURLWithPath: ProcessInfo.processInfo.environment["KIMI_SHARE_DIR"]!)
            .appendingPathComponent("sessions/\(pathHash)/\(kimi.id.uuidString.lowercased())/wire.jsonl")
        try FileManager.default.createDirectory(at: wire.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data().write(to: wire)
        kimi.start()
        defer { kimi.close() }
        try await wait("Missing idle Kimi fixture") { kimi.preview.contains("fixture ready") && kimi.badgePhase == .ready }
        let log = try FileHandle(forWritingTo: wire)
        defer { try? log.close() }
        for (kind, phase) in [("TurnBegin", SessionPhase.running), ("StepInterrupted", .ready)] {
            var row = try JSONSerialization.data(withJSONObject: ["timestamp": Date().timeIntervalSince1970,
                "message": ["type": kind, "payload": [:]] as [String: Any]])
            row.append(10)
            try log.write(contentsOf: row)
            try await wait("Background Kimi missed " + kind) { kimi.badgePhase == phase }
            precondition(kimi.isRunning && other.badgePhase == .ready)
        }
        print("PASS background Kimi wire turn start and interrupt")
    }

    @MainActor private static func checkCodexResumeLaunch(in project: URL) async throws {
        let sessionID = "01234567-89ab-7cde-8fab-abcdef123456"
        let capture = project.appendingPathComponent("codex-resume-arguments")
        setenv("TERMINAL_CAPTURE_ARGS", capture.path, 1)
        defer { unsetenv("TERMINAL_CAPTURE_ARGS") }

        let terminal = ToolTerminal(tool: .codex, projectURL: project, codexSessionID: sessionID)
        precondition(terminal.codexSessionID == sessionID)
        terminal.start()
        defer { terminal.close() }
        let deadline = ProcessInfo.processInfo.systemUptime + 8
        while !FileManager.default.fileExists(atPath: capture.path) {
            guard ProcessInfo.processInfo.systemUptime < deadline else {
                throw Failure(message: "Codex terminal did not launch its saved session")
            }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        let arguments = try String(contentsOf: capture, encoding: .utf8).split(whereSeparator: \.isNewline).map(String.init)
        precondition(arguments.contains("resume") && arguments.contains(sessionID),
                     "a restored Codex terminal must pass its original session ID to codex resume")
        print("PASS Codex terminal restores its saved CLI session ID")
    }

    @MainActor private static func checkDeferredRestore(in project: URL) throws {
        let shells = (1...8).map { SavedTerminal(id: UUID(), tool: .shell, name: "Shell \($0)") }
        let selected = shells[0].id
        let workspace = Workspace()
        workspace.openProject(project)
        workspace.setCurrentProject(false)
        workspace.prepareRestoration(SavedProject(path: project.path, threads: [], selectedThread: nil,
                                                  terminals: shells, selectedTerminal: selected), stamp: nil)
        defer { workspace.closeForArchiving() }
        let terminals = workspace.slots.compactMap(\.terminal)
        precondition(terminals.count == shells.count && terminals.allSatisfy { !$0.isRunning && !$0.isStarting && $0.badgePhase == .idle })
        precondition(workspace.savedProject?.terminals?.map(\.id) == shells.map(\.id))
        workspace.setCurrentProject(true)
        precondition(terminals.filter(\.isRunning).count == 1 && workspace.selectedSlot?.terminal === terminals[0])
        let launch = terminals[0].launchVersion
        workspace.prepareSplitShell()
        precondition(workspace.splitTerminal === terminals[1] && terminals[1].isRunning)
        workspace.prepareBackgroundAgent(workspace.slots[2])
        precondition(terminals[2].isRunning && workspace.selectedID == selected)
        workspace.selectSlot(shells[3].id)
        workspace.selectSlot(selected)
        precondition(terminals.filter(\.isRunning).count == 4 && terminals[0].launchVersion == launch)
        print("PASS eight restored terminals launch zero in a background project, one on activation and only requested tabs thereafter")
    }

    @MainActor private static func checkKimiResumeLaunch(in project: URL) async throws {
        let sessionID = "session_01234567-89ab-7cde-8fab-abcdef123456"
        let terminalID = UUID()
        let capture = project.appendingPathComponent("kimi-resume-arguments")
        setenv("TERMINAL_CAPTURE_ARGS", capture.path, 1)
        defer { unsetenv("TERMINAL_CAPTURE_ARGS") }

        let savedTerminal = SavedTerminal(id: terminalID, tool: .kimi, name: nil, kimiSessionID: sessionID)
        let savedProject = SavedProject(path: project.path, threads: [], selectedThread: nil,
                                        terminals: [savedTerminal], selectedTerminal: terminalID)
        let restored = try JSONDecoder().decode(SavedProject.self, from: JSONEncoder().encode(savedProject))
        let workspace = Workspace()
        workspace.openProject(project)
        workspace.prepareRestoration(restored, stamp: nil)
        defer { workspace.browser.close(force: true) }
        guard let slot = workspace.slots.first(where: { $0.id == terminalID }),
              let terminal = slot.terminal else {
            throw Failure(message: "Saved Kimi terminal did not restore into the workspace")
        }
        defer { terminal.close() }
        precondition(slot.conversationID == sessionID,
                     "A restored Kimi row must expose its native session ID to the context menu")
        precondition(workspace.savedProject?.terminals?.first?.kimiSessionID == sessionID,
                     "Workspace snapshots must retain the Kimi conversation ID")
        let deadline = ProcessInfo.processInfo.systemUptime + 8
        while !FileManager.default.fileExists(atPath: capture.path) {
            guard ProcessInfo.processInfo.systemUptime < deadline else {
                throw Failure(message: "Kimi terminal did not launch its saved session")
            }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        let arguments = try String(contentsOf: capture, encoding: .utf8).split(whereSeparator: \.isNewline).map(String.init)
        precondition(arguments.contains("-r") && arguments.contains(sessionID),
                     "Kimi Code 2 must resume its saved native session ID")
        print("PASS Kimi Code 2 terminal restores its saved CLI session ID")
    }

    @MainActor private static func checkAntigravityRestore(in project: URL) async throws {
        let sessionID = "01234567-89ab-7cde-8fab-abcdef123456"
        let terminalID = UUID()
        let capture = project.appendingPathComponent("antigravity-resume-arguments")
        setenv("TERMINAL_CAPTURE_ARGS", capture.path, 1)
        defer { unsetenv("TERMINAL_CAPTURE_ARGS") }

        let savedTerminal = SavedTerminal(id: terminalID, tool: .antigravity, name: nil,
                                          antigravitySessionID: sessionID)
        let savedProject = SavedProject(path: project.path, threads: [], selectedThread: nil,
                                        terminals: [savedTerminal], selectedTerminal: terminalID)
        let persisted = try JSONEncoder().encode(savedProject)
        let restored = try JSONDecoder().decode(SavedProject.self, from: persisted)
        let workspace = Workspace()
        workspace.openProject(project)
        workspace.prepareRestoration(restored, stamp: nil)
        defer { workspace.browser.close(force: true) }

        guard let slot = workspace.slots.first(where: { $0.id == terminalID }),
              let terminal = slot.terminal else {
            throw Failure(message: "Saved Antigravity terminal did not restore into the workspace")
        }
        defer { terminal.close() }
        guard slot.conversationID == sessionID else {
            throw Failure(message: "The restored Antigravity session row lost its conversation ID")
        }
        guard workspace.savedProject?.terminals?.first?.antigravitySessionID == sessionID else {
            throw Failure(message: "The workspace snapshot lost the Antigravity conversation ID")
        }

        let deadline = ProcessInfo.processInfo.systemUptime + 8
        while !FileManager.default.fileExists(atPath: capture.path) || terminal.isRunning {
            guard ProcessInfo.processInfo.systemUptime < deadline else {
                throw Failure(message: "Restored Antigravity terminal did not finish its launch")
            }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        let arguments = try String(contentsOf: capture, encoding: .utf8).split(whereSeparator: \.isNewline).map(String.init)
        guard arguments.contains("--conversation") && arguments.contains(sessionID) else {
            throw Failure(message: "Restored Antigravity arguments did not include the saved conversation ID: \(arguments)")
        }

        try FileManager.default.removeItem(at: capture)
        terminal.restart()
        let restartDeadline = ProcessInfo.processInfo.systemUptime + 8
        while !FileManager.default.fileExists(atPath: capture.path) || terminal.isRunning {
            guard ProcessInfo.processInfo.systemUptime < restartDeadline else {
                throw Failure(message: "Restarted Antigravity terminal did not finish its launch")
            }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        let restartedArguments = try String(contentsOf: capture, encoding: .utf8)
            .split(whereSeparator: \.isNewline).map(String.init)
        guard restartedArguments.contains("--conversation") && restartedArguments.contains(sessionID) else {
            throw Failure(message: "Restarted Antigravity arguments did not include the saved conversation ID: \(restartedArguments)")
        }
        print("PASS Antigravity ID persistence, context-menu identity, app restoration and terminal restart")
    }

    static func run() async throws {
        let first = "01234567-89ab-7cde-8fab-abcdef123456"
        let second = "21234567-89ab-7cde-8fab-abcdef123456"
        let prefix = String(first.prefix(29))
        let named = prefix + "... | Fix indentation"
        let unnamed = prefix + "... | " + first
        precondition(TerminalBadgeReader.codexIdentity(in: named) == prefix)
        precondition(TerminalBadgeReader.codexIdentity(in: unnamed) == first)
        precondition(TerminalBadgeReader.codexIdentity(in: "Fix " + first) == nil)
        precondition(TerminalBadgeReader.codexIdentity(in: "") == nil)
        precondition(TerminalBadgeReader.codexIdentity(in: second) == second)
        precondition(ToolTerminal.codexProgramStatus("state=working:app=codex")?.0 == .running)
        precondition(ToolTerminal.codexProgramStatus("state=blocked:app=codex:kind=question")?.0 == .waiting)
        precondition(ToolTerminal.codexProgramStatus("state=done:app=codex")?.0 == .ready)
        precondition(ToolTerminal.codexProgramStatus("state=clear")?.0 == .ready)
        precondition(ToolTerminal.codexProgramStatus("state=blocked:app=codex:kind=question:id=child") == nil)
        let fm = FileManager.default
        let home = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try fm.createDirectory(at: home, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: home) }
        let root = home.standardizedFileURL.resolvingSymlinksInPath()
        try await checkTerminalConversationIDs(in: root)
        try await checkDeferredRestore(in: root)
        try await checkAntigravityRestore(in: root)
        try await checkCodexResumeLaunch(in: root)
        try await checkKimiResumeLaunch(in: root)
        try await checkLiveActivity(in: root)
        let codex = home.appendingPathComponent(".codex")
        try fm.createDirectory(at: codex, withIntermediateDirectories: true)
        var db: OpaquePointer?
        guard sqlite3_open(codex.appendingPathComponent("state_5.sqlite").path, &db) == SQLITE_OK else { throw Failure(message: "sqlite open") }
        defer { sqlite3_close(db) }
        func sql(_ value: String) throws {
            guard sqlite3_exec(db, value, nil, nil, nil) == SQLITE_OK else { throw Failure(message: "fixture sqlite") }
        }
        try sql("CREATE TABLE threads (id TEXT,cwd TEXT,rollout_path TEXT,model TEXT,reasoning_effort TEXT,tokens_used INTEGER,created_at INTEGER,updated_at INTEGER,source TEXT,archived INTEGER)")
        try sql("INSERT INTO threads VALUES ('\(first)','\(root.path)',NULL,'model-one','high',222,1800000000,1800000011,'cli',0)")
        try sql("INSERT INTO threads VALUES ('\(second)','\(root.path)',NULL,'model-two','high',555,1800000000,1800000010,'vscode',0)")
        let reader = TerminalBadgeReader(environment: [:], home: home)
        let resolvedID = await reader.resolveCodexThreadID(prefix: prefix, project: root)
        precondition(resolvedID == first)
        let latestCLI = await reader.latestCodexThreadID(project: root, in: [first, second])
        precondition(latestCLI == first)
        let one = await reader.read(tool: .codex, id: prefix, project: root)?.metrics(custom: Data())
        let two = await reader.read(tool: .codex, id: second, project: root)?.metrics(custom: Data())
        precondition(one?.total == 222 && one?.model == "model-one" && one?.effort == "high")
        precondition(two?.total == 555 && two?.model == "model-two")
        let otherProject = await reader.read(tool: .codex, id: prefix, project: root.appendingPathComponent("elsewhere"))
        precondition(otherProject == nil)
        try sql("INSERT INTO threads VALUES ('\(prefix)0000000','/foreign',NULL,'wrong',NULL,999,1,1,'cli',0)")
        let collision = await reader.read(tool: .codex, id: prefix, project: root)
        precondition(collision == nil)

        let repository = home.appendingPathComponent("codex-project", isDirectory: true)
        try fm.createDirectory(at: repository, withIntermediateDirectories: true)
        try git(repository, "init", "--initial-branch=main")
        try git(repository, "config", "user.name", "Codex terminal test")
        try git(repository, "config", "user.email", "codex-terminal@example.test")
        try "base\n".write(to: repository.appendingPathComponent("seed.txt"), atomically: true, encoding: .utf8)
        try git(repository, "add", "seed.txt")
        try git(repository, "commit", "-m", "base")
        let linkedWorktree = home.appendingPathComponent("codex-worktree", isDirectory: true)
        try git(repository, "worktree", "add", "-b", "feature/cli", linkedWorktree.path)
        let worktreeID = "31234567-89ab-7cde-8fab-abcdef123456"
        try sql("INSERT INTO threads VALUES ('\(worktreeID)','\(linkedWorktree.path)',NULL,'worktree-model','high',10,1800000000,1800000012,'cli',0)")
        let worktreeIdentity = await reader.resolveCodexThreadID(prefix: String(worktreeID.prefix(29)), project: repository)
        precondition(worktreeIdentity == worktreeID,
                     "a terminal's Codex identity must resolve when its thread cwd is a linked worktree")

        let folder = home.appendingPathComponent(".claude/projects/folder")
        try fm.createDirectory(at: folder, withIntermediateDirectories: true)
        func line(_ packet: [String: Any]) throws -> Data {
            var bytes = try JSONSerialization.data(withJSONObject: packet)
            bytes.append(10)
            return bytes
        }
        func reply(_ id: String, _ message: String, _ input: Int, _ output: Int) throws -> Data {
            try line(["sessionId": id, "cwd": root.path, "type": "assistant",
                      "message": ["id": message, "role": "assistant", "model": "claude-test", "usage": ["input_tokens": input, "output_tokens": output]]])
        }
        var claudeBytes = try reply(first, "a", 12, 3)
        claudeBytes.append(try reply(second, "b", 99, 9))
        claudeBytes.append(try reply(first, "a", 12, 3))
        let log = folder.appendingPathComponent(first + ".jsonl")
        try claudeBytes.write(to: log)
        let claude = TerminalBadgeReader(environment: [:], home: home)
        let emptyIdentity = await claude.claudeEvent(observer: folder, project: root, initial: first)
        precondition(emptyIdentity?.id == first)
        let marker = folder.appendingPathComponent("active.json")
        try line(["id": second, "cwd": root.path, "event":"UserPromptSubmit"]).write(to: marker)
        let resumed = await claude.claudeEvent(observer: folder, project: root, initial: first)
        precondition(resumed?.id == second && resumed?.state == .working)
        try line(["id": second, "cwd": "/foreign"]).write(to: marker)
        precondition(TerminalTurnState.claude("SessionStart") == .ready && TerminalTurnState.claude("Stop") == .completed)
        precondition(TerminalTurnState.claude("StopFailure") == .failed && TerminalTurnState.claude("SubagentStop") == nil)
        let foreignMarker = await claude.claudeEvent(observer: folder, project: root, initial: first)
        precondition(foreignMarker == nil)
        let before = await claude.read(tool: .claude, id: first, project: root)?.metrics(custom: Data())
        precondition(before?.total == 15 && before?.model == "claude-test")
        let extra = try reply(first, "c", 20, 2)
        let writer = try FileHandle(forWritingTo: log)
        try writer.seekToEnd()
        try writer.write(contentsOf: extra.dropLast())
        let partial = await claude.read(tool: .claude, id: first, project: root)?.metrics(custom: Data())
        precondition(partial?.total == 15)
        try writer.write(contentsOf: Data([10])); try writer.close()
        let complete = await claude.read(tool: .claude, id: first, project: root)?.metrics(custom: Data())
        precondition(complete?.total == 37)

        let duplicateDir = folder.deletingLastPathComponent().appendingPathComponent("second-worktree")
        try fm.createDirectory(at: duplicateDir, withIntermediateDirectories: true)
        try fm.copyItem(at: log, to: duplicateDir.appendingPathComponent(first + ".jsonl"))
        let ambiguous = await claude.read(tool: .claude, id: first, project: root)
        precondition(ambiguous == nil)
        try fm.removeItem(at: duplicateDir)
        try fm.removeItem(at: log)
        let deleted = await claude.read(tool: .claude, id: first, project: root)
        precondition(deleted == nil)
        try reply(first, "fresh", 1, 1).write(to: log)
        let replaced = await claude.read(tool: .claude, id: first, project: root)?.metrics(custom: Data())
        precondition(replaced?.total == 2)
        let digest = Insecure.MD5.hash(data: Data(root.path.utf8)).map { String(format: "%02x", $0) }.joined()
        let dir = home.appendingPathComponent(".kimi/sessions/\(digest)/\(first)")
        try fm.createDirectory(at: dir, withIntermediateDirectories: true)
        let update = try line(["timestamp": 1_800_000_000, "message": ["type": "StatusUpdate", "payload": [
            "max_context_tokens": 8192, "context_tokens": 1800, "context_usage": 0.22, "message_id":"turn1", "token_usage":["input_other": 10, "input_cache_read": 7, "output": 2]]]])
        try (update + update).write(to: dir.appendingPathComponent("wire.jsonl"))
        let kimi = TerminalBadgeReader(environment: [:], home: home)
        let usage = await kimi.read(tool: .kimi, id: first, project: root)?.metrics(custom: Data())
        precondition(usage?.total == 19 && usage?.last?.cachedInput == 7 && usage?.window == 8192 && usage?.model == nil && usage?.reportedContextUsed == 1800 && usage?.reportedContextFraction == 0.22)
        let markerFile = dir.appendingPathComponent("wire.jsonl")
        let lifecycle = try FileHandle(forWritingTo: markerFile)
        try lifecycle.seekToEnd()
        let launch = Date(timeIntervalSince1970: 1_800_000_000)
        for (type, delta, expected) in [("TurnBegin", -2.0, nil), ("TurnBegin", 1.0, TerminalTurnState.working),
                                        ("StepInterrupted", 2.0, .interrupted), ("TurnEnd", 3.0, .completed)] {
            try lifecycle.write(contentsOf: line(["timestamp": launch.timeIntervalSince1970 + delta, "message": ["type": type, "payload": [:]]]))
            let report = await kimi.read(tool: .kimi, id: first, project: root)
            precondition(report?.currentTurn(processStarted: launch, isRunning: true) == expected)
            precondition(report?.currentTurn(processStarted: launch, isRunning: false) == nil)
        }
        try lifecycle.close()
        let codeID = "session_" + first
        let codeHome = home.appendingPathComponent(".kimi-code")
        let modern = codeHome.appendingPathComponent("sessions/wd_fixture/" + codeID)
        let main = modern.appendingPathComponent("agents/main")
        try fm.createDirectory(at: main, withIntermediateDirectories: true)
        try line(["id": codeID, "cwd": root.path]).write(to: modern.appendingPathComponent("state.json"))
        let clock = Date(timeIntervalSince1970: 1_800_000_000)
        let secret = "known test token"
        func framed(_ body: String) -> String {
            let hash = SHA256.hash(data: Data((body + ":" + secret).utf8)).map { String(format: "%02x", $0) }.joined()
            return body + ":mac=" + hash
        }
        func b64(_ name: String) -> String { Data(name.utf8).base64EncodedString() }
        let command = ["kimi","-r",codeID].map(b64).joined(separator: ",")
        let payload = framed("pid=1234:time=1800000000:argv=" + command + ":cwd=" + b64(root.path))
        precondition(KimiTerminalReport.parse(payload, token: secret, pid: 1234, project: root, now: clock) == .session(codeID))
        let legacyCommand = ["kimi", "--session", first].map(b64).joined(separator: ",")
        let legacyPayload = framed("pid=1234:time=1800000000:argv=" + legacyCommand + ":cwd=" + b64(root.path))
        precondition(KimiTerminalReport.parse(legacyPayload, token: secret, pid: 1234, project: root, now: clock) == .session(first),
                     "Legacy Kimi session UUIDs must be accepted only with the --session launch argument")
        let invalidLegacyCommand = ["kimi", "-r", first].map(b64).joined(separator: ",")
        let invalidLegacyPayload = framed("pid=1234:time=1800000000:argv=" + invalidLegacyCommand + ":cwd=" + b64(root.path))
        precondition(KimiTerminalReport.parse(invalidLegacyPayload, token: secret, pid: 1234, project: root, now: clock) == nil)
        precondition(KimiTerminalReport.parse(payload, token: "foreign", pid: 1234, project: root, now: clock) == nil)
        precondition(KimiTerminalReport.parse(payload, token: secret, pid: 1235, project: root, now: clock) == nil)
        precondition(KimiTerminalReport.parse(payload, token: secret, pid: 1234, project: root, now: clock.addingTimeInterval(120)) == nil)
        precondition(KimiTerminalReport.parse(framed("pid=1234:time=1800000000:clear=1"), token: secret, pid: 1234, project: root, now: clock) == .clear)
        var modernBytes = try line(["type":"profile.bind","agentId":"main","modelAlias":"session-alias","thinkingEffort":"high","time":1800000000000])
        modernBytes.append(try line(["type":"usage.record","agentId":"main","model":"session-alias","usageScope":"turn","usage":["inputOther":13,"inputCacheRead":2,"output":7],"time":1800000000300]))
        modernBytes.append(try line(["type":"turn.ended","agentId":"main","reason":"completed","time":1800000000500]))
        let logFile = main.appendingPathComponent("wire.jsonl")
        try modernBytes.write(to: logFile)
        let code = TerminalBadgeReader(environment: [:], home: home)
        let modernReport = await code.read(tool: .kimi, id: codeID, project: root)
        let modernMetrics = modernReport?.metrics(custom: Data())
        precondition(modernMetrics?.model == "session-alias" && modernMetrics?.effort == "high" && modernMetrics?.total == 22)
        precondition(modernReport?.currentTurn(processStarted: clock, isRunning: true) == .completed)
        let logs = modern.appendingPathComponent("logs")
        try fm.createDirectory(at: logs, withIntermediateDirectories: true)
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        let diagnostic = formatter.string(from: clock.addingTimeInterval(1))
            + " INFO  llm config  turnStep=0.1 provider=test model=real-model modelAlias=session-alias thinkingEffort=low\n"
        try Data(diagnostic.utf8).write(to: logs.appendingPathComponent("kimi-code.log"))
        let refined = await code.read(tool: .kimi, id: codeID, project: root)?.metrics(custom: Data())
        precondition(refined?.model == "real-model" && refined?.effort == "low")
        modernBytes.append(try line(["type":"config.update","agentId":"main","modelAlias":"newer","thinkingEffort":"off","time":1800000002000]))
        try modernBytes.write(to: logFile)
        let changed = await code.read(tool: .kimi, id: codeID, project: root)?.metrics(custom: Data())
        precondition(changed?.model == "newer" && changed?.effort == "off")
        let foreignCode = await TerminalBadgeReader(environment: [:], home: home).read(tool: .kimi, id: codeID, project: root.appendingPathComponent("foreign"))
        precondition(foreignCode == nil)
        print("PASS terminal telemetry: scoped Codex identity, ambiguous/foreign rejection, incremental Claude isolation, Kimi wire deduplication")
    }
}
