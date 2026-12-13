import AppKit
import Foundation

@main @MainActor enum CodexTUISwitchTests {
    struct Failure: Error, CustomStringConvertible {
        let description: String
    }

    nonisolated private static func serveCodex() throws {
        typealias Packet = [String: Any]
        let project = CommandLine.arguments.last!
        let counterPath = ProcessInfo.processInfo.environment["CODEX_TUI_THREAD_COUNTER"]!
        let requestsPath = ProcessInfo.processInfo.environment["CODEX_TUI_REQUESTS_LOG"]!
        func emit(_ packet: Packet) throws {
            var data = try JSONSerialization.data(withJSONObject: packet)
            data.append(10)
            FileHandle.standardOutput.write(data)
        }
        func nextThreadID() throws -> String {
            let current = Int((try? String(contentsOfFile: counterPath, encoding: .utf8)) ?? "0") ?? 0
            let next = current + 1
            try String(next).write(toFile: counterPath, atomically: true, encoding: .utf8)
            return String(format: "00000000-0000-4000-8000-%012d", next)
        }
        func thread(_ id: String, status: String = "idle") -> Packet {
            ["id": id, "name": "Codex TUI fixture", "cwd": project, "turns": [],
             "status": ["type": status]]
        }
        func response(_ requestID: Any, _ result: Packet) throws {
            try emit(["id": requestID, "result": result])
        }

        while let line = readLine(),
              let packet = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? Packet {
            guard let method = packet["method"] as? String else { continue }
            let params = packet["params"] as? Packet ?? [:]
            let requestLine = [method, params["threadId"] as? String ?? "", params["name"] as? String ?? ""].joined(separator: "\t") + "\n"
            if let data = requestLine.data(using: .utf8), let handle = FileHandle(forWritingAtPath: requestsPath) {
                defer { try? handle.close() }
                handle.seekToEndOfFile()
                try handle.write(contentsOf: data)
            } else {
                FileManager.default.createFile(atPath: requestsPath, contents: Data(requestLine.utf8))
            }
            guard let requestID = packet["id"] else { continue }
            let threadID = params["threadId"] as? String
            switch method {
            case "initialize":
                try response(requestID, [:])
            case "thread/list":
                try response(requestID, ["data": []])
            case "thread/start":
                let id = try nextThreadID()
                try response(requestID, ["thread": thread(id), "model": "fixture-model"])
            case "thread/resume":
                guard let threadID else { try response(requestID, [:]); continue }
                try response(requestID, ["thread": thread(threadID), "model": "fixture-model"])
            case "thread/read":
                guard let threadID else { try response(requestID, [:]); continue }
                try response(requestID, ["thread": thread(threadID)])
            case "thread/turns/list", "thread/items/list", "thread/queue/list":
                try response(requestID, ["data": []])
            case "thread/name/set":
                try response(requestID, [:])
            case "thread/unsubscribe":
                try response(requestID, ["status": "unsubscribed"])
            case "turn/start":
                guard let threadID else { try response(requestID, [:]); continue }
                let turnID = "fixture-turn"
                try response(requestID, ["turn": ["id": turnID]])
                Thread.sleep(forTimeInterval: 0.8)
                try emit(["method": "turn/completed", "params": ["threadId": threadID,
                          "turn": ["id": turnID, "status": "completed", "items": []] as Packet]])
            default:
                try response(requestID, [:])
            }
        }
    }

    private static func wait(_ reason: String, timeout: Double = 15,
                             until ready: @MainActor () -> Bool) async throws {
        let deadline = ProcessInfo.processInfo.systemUptime + timeout
        while !ready() {
            guard ProcessInfo.processInfo.systemUptime < deadline else {
                throw Failure(description: reason)
            }
            try await Task.sleep(nanoseconds: 30_000_000)
        }
    }

    private static func run(stage: URL) async throws {
        let fileManager = FileManager.default
        let project = stage.appendingPathComponent("codex-tui-project", isDirectory: true)
        try fileManager.createDirectory(at: project, withIntermediateDirectories: true)
        let workspace = Workspace()
        defer { workspace.closeForArchiving(); workspace.browser.close(force: true) }

        workspace.openProject(project)
        try await wait("Codex project history did not connect") { workspace.canOpenThread }
        workspace.newThread()
        guard let firstSlotID = workspace.selectedID else { throw Failure(description: "First Codex slot missing") }
        try await wait("First Codex workbench session did not start") {
            workspace.selectedSlot?.id == firstSlotID && workspace.selectedSlot?.session.canSend == true
        }
        guard let first = workspace.slots.first(where: { $0.id == firstSlotID }) else {
            throw Failure(description: "First Codex slot disappeared")
        }
        let session = first.session
        guard let threadID = session.threadID else { throw Failure(description: "Codex thread ID missing") }

        workspace.newThread()
        guard let secondSlotID = workspace.selectedID else { throw Failure(description: "Second Codex slot missing") }
        try await wait("Second Codex workbench session did not start") {
            workspace.selectedSlot?.id == secondSlotID && workspace.selectedSlot?.session.canSend == true
        }
        workspace.selectSlot(firstSlotID)
        let sidebarOrder = workspace.sidebarEntries?.map(\.id) ?? []
        guard sidebarOrder.count == 2 else { throw Failure(description: "Expected two stable sidebar rows") }

        session.send("wait for the current turn")
        try await wait("Fixture turn did not start") { session.phase == .running }
        workspace.enterCodexTUI(command: "/mcp")
        try await wait("TUI handoff should wait for the running turn") {
            workspace.codexTUISwitchState == .waitingForTurn
        }
        guard workspace.selectedSlot?.terminal == nil else {
            throw Failure(description: "CLI launched before the running workbench turn completed")
        }
        let argsPath = ProcessInfo.processInfo.environment["CODEX_TUI_ARGS_LOG"]!
        let requestsPath = ProcessInfo.processInfo.environment["CODEX_TUI_REQUESTS_LOG"]!
        guard !fileManager.fileExists(atPath: argsPath) else {
            throw Failure(description: "Codex CLI launched while the native turn was still running")
        }

        try await wait("Codex CLI did not take over the same session") {
            workspace.codexTUISwitchState == .active
                && workspace.slots.first(where: { $0.id == firstSlotID })?.terminal?.isRunning == true
        }
        guard let activeSlot = workspace.slots.first(where: { $0.id == firstSlotID }),
              activeSlot.session === session,
              activeSlot.isCodexTUI,
              activeSlot.terminal?.codexTUICommandHint?.text == "/mcp",
              activeSlot.nativeID == threadID,
              workspace.selectedID == firstSlotID,
              workspace.slots.count == 2,
              workspace.sidebarEntries?.map(\.id) == sidebarOrder,
              workspace.savedProject?.selectedThread == threadID,
              workspace.savedProject?.threads.contains(threadID) == true else {
            throw Failure(description: "TUI mode changed the slot, session, ID, selection, or sidebar order")
        }
        try await wait("Codex CLI did not resume the existing ID") {
            guard let args = try? String(contentsOfFile: argsPath, encoding: .utf8) else { return false }
            return args.contains("resume \(threadID)") && !args.contains("/mcp")
        }
        guard session.isReadOnly else {
            throw Failure(description: "Workbench must follow the CLI-owned thread while TUI is active")
        }
        print("PASS waits for active turns, resumes the same thread ID, and keeps the original slot and row order")

        workspace.leaveCodexTUI()
        do {
            try await wait("Workbench did not reacquire the original writer") {
                workspace.codexTUISwitchState == .idle && session.canSend
                    && workspace.slots.first(where: { $0.id == firstSlotID })?.terminal == nil
            }
        } catch {
            let terminal = workspace.slots.first(where: { $0.id == firstSlotID })?.terminal
            fputs("state=\(workspace.codexTUISwitchState) phase=\(session.phase) readOnly=\(session.isReadOnly) canNavigate=\(session.canNavigate) canSend=\(session.canSend) error=\(session.errorMessage ?? "nil") terminal=\(terminal?.statusText ?? "nil") running=\(terminal?.isRunning ?? false)\n", stderr)
            throw error
        }
        guard let restored = workspace.slots.first(where: { $0.id == firstSlotID }),
              restored.session === session,
              restored.nativeID == threadID,
              !restored.isCodexTUI,
              workspace.selectedID == firstSlotID,
              workspace.slots.map(\.id).contains(firstSlotID),
              workspace.sidebarEntries?.map(\.id) == sidebarOrder,
              workspace.savedProject?.selectedThread == threadID else {
            throw Failure(description: "Returning to Workbench changed the session identity or sidebar position")
        }
        print("PASS returns to the same Workbench Session and preserves its selected slot and draft key")

        workspace.selectSlot(secondSlotID)
        guard let blankSession = workspace.selectedSlot?.session else {
            throw Failure(description: "Second Codex Session disappeared")
        }
        let blankThreadTitle = workspace.selectedSlot?.title ?? ""
        let blankThreadID = workspace.selectedSlot?.nativeID
        blankSession.onOpenCodexTUI?("/theme")
        try await wait("Blank session did not hand off to Codex CLI") {
            workspace.codexTUISwitchState == .active
                && workspace.selectedSlot?.id == secondSlotID
                && workspace.selectedSlot?.terminal?.isRunning == true
        }
        let blankRequests = (try? String(contentsOfFile: requestsPath, encoding: .utf8)) ?? "<unreadable>"
        guard workspace.selectedSlot?.session === blankSession,
              workspace.selectedSlot?.nativeID == blankThreadID,
              workspace.selectedSlot?.terminal?.codexSessionID == blankThreadID,
              workspace.selectedSlot?.terminal?.codexTUICommandHint?.text == "/theme",
              blankRequests.contains("thread/name/set\t\(blankThreadID ?? "")\t\(blankThreadTitle)") else {
            fputs("Blank handoff diagnostics selected=\(workspace.selectedSlot?.id.uuidString ?? "nil") expected=\(secondSlotID) sameSession=\(workspace.selectedSlot?.session === blankSession) nativeID=\(workspace.selectedSlot?.nativeID ?? "nil") savedID=\(blankThreadID ?? "nil") threadID=\(blankSession.threadID ?? "nil") hint=\(workspace.selectedSlot?.terminal?.codexTUICommandHint?.text ?? "nil") requests=\(blankRequests)\n", stderr)
            throw Failure(description: "Blank thread was not saved under its original ID or command route was lost")
        }
        print("PASS composer handoff saves a blank thread ID before resuming it and carries the slash command")
        workspace.leaveCodexTUI()
        try await wait("Workbench did not reclaim the blank thread") {
            workspace.codexTUISwitchState == .idle && blankSession.canSend
        }
        blankSession.close(force: true)
        session.close(force: true)
        workspace.browser.close(force: true)
        workspace.slots.filter { $0.id != firstSlotID }.forEach { $0.session.close(force: true) }
    }

    static func main() async throws {
        if CommandLine.arguments.dropFirst().first == "codex" {
            try serveCodex()
            return
        }
        try await run(stage: URL(fileURLWithPath: CommandLine.arguments.last!, isDirectory: true))
    }
}
