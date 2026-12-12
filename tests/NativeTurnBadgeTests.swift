import Foundation

@MainActor
enum NativeTurnBadgeTests {
    typealias Packet = [String: Any]
    private struct Failure: Error, CustomStringConvertible { let description: String }

    nonisolated static func serveCodex() throws {
        let thread = "native-activity"
        func emit(_ packet: Packet) throws {
            var data = try JSONSerialization.data(withJSONObject: packet)
            data.append(10)
            try FileHandle.standardOutput.write(contentsOf: data)
        }
        func event(_ method: String, _ params: Packet) throws {
            try emit(["method": method, "params": params.merging(["threadId": thread]) { original, _ in original }])
        }
        var turns = 0
        while let line = readLine(), let packet = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? Packet {
            guard let id = packet["id"], let method = packet["method"] as? String else { continue }
            var result: Packet = [:]
            switch method {
            case "thread/resume":
                // An old session without a live status retained an unfinished historical turn.
                result = ["thread": ["id": thread, "cwd": CommandLine.arguments.last!,
                                     "turns": [["id": "abandoned", "status": "inProgress", "items": []],
                                               ["id": "finished", "status": "completed", "items": []]]]]
            case "turn/start":
                turns += 1
                result = ["turn": ["id": "turn-\(turns)", "status": turns == 2 ? "completed" : "inProgress", "items": []]]
            case "thread/list":
                result = ["data": []]
            default: break
            }
            try emit(["id": id, "result": result])
            if method == "turn/start", turns == 1 {
                try event("turn/started", ["turn": ["id": "turn-1", "status": "inProgress"]])
                try event("error", ["turnId": "turn-1", "willRetry": true,
                                     "error": ["message": "Reconnecting... 1/5",
                                               "codexErrorInfo": ["responseStreamDisconnected": ["httpStatusCode": NSNull()]],
                                               "additionalDetails": "stream disconnected before completion"]])
                Thread.sleep(forTimeInterval: 0.12)
                try event("error", ["turnId": "turn-1", "willRetry": true,
                                     "error": ["message": "Reconnecting... 2/5",
                                               "codexErrorInfo": ["responseStreamDisconnected": ["httpStatusCode": NSNull()]],
                                               "additionalDetails": "stream disconnected before completion"]])
                Thread.sleep(forTimeInterval: 0.12)
                try event("item/agentMessage/delta", ["turnId": "turn-1", "itemId": "assistant", "delta": "recovered"])
                try emit(["id": "permission-1", "method": "item/commandExecution/requestApproval",
                          "params": ["threadId": thread, "turnId": "turn-1", "itemId": "cmd", "command": "pwd"]])
                try event("thread/status/changed", ["threadId": "foreign-child", "status": ["type": "active"]])
            } else if method == "turn/interrupt" {
                try event("turn/completed", ["turn": ["id": "turn-1", "status": "interrupted", "items": []]])
                try event("turn/started", ["turn": ["id": "turn-1", "status": "inProgress"]])
                try event("turn/started", ["threadId": "foreign-child", "turn": ["id": "foreign-turn", "status": "inProgress"]])
            } else if method == "turn/start", turns == 3 {
                try event("error", ["turnId": "turn-3", "willRetry": true,
                                     "error": ["message": "Reconnecting... 1/5",
                                               "codexErrorInfo": ["responseStreamDisconnected": ["httpStatusCode": NSNull()]],
                                               "additionalDetails": "temporary stream interruption"]])
                Thread.sleep(forTimeInterval: 0.12)
                try event("error", ["turnId": "turn-3", "willRetry": false,
                                     "error": ["message": "terminal provider error",
                                               "codexErrorInfo": ["responseStreamDisconnected": ["httpStatusCode": NSNull()]]]])
                Thread.sleep(forTimeInterval: 0.12)
                try event("turn/completed", ["turn": ["id": "turn-3", "status": "failed", "error": ["message": "fixture failure"]]])
            }
        }
    }

    private static func wait(_ label: String, _ condition: () -> Bool) async throws {
        let deadline = ProcessInfo.processInfo.systemUptime + 6
        while !condition() {
            guard ProcessInfo.processInfo.systemUptime < deadline else { throw Failure(description: label) }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
    }

    static func run() async throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let project = root.appendingPathComponent("native-turn-fixture")
        try fm.createDirectory(at: project, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }
        let codex = Session()
        defer { codex.close() }
        codex.openProject(project, destination: .resume(SessionThread(id: "native-activity", title: "fixture", updatedAt: nil)))
        try await wait("Codex restored stale history as an executing turn") { codex.canSend && codex.readyStatusText == "已完成" }
        codex.send("request approval")
        try await wait("Codex retryable stream interruption was not surfaced") {
            codex.reconnectStatus?.attempt == 1
        }
        guard let reconnectEpisode = codex.reconnectStatus else { throw Failure(description: "Missing reconnection episode") }
        guard reconnectEpisode.limit == 5,
              reconnectEpisode.detail == "stream disconnected before completion" else {
            throw Failure(description: "Codex reconnection detail or retry limit was not preserved")
        }
        try await wait("Codex retry progress did not advance within the same episode") {
            codex.reconnectStatus?.attempt == 2 && codex.reconnectStatus?.id == reconnectEpisode.id
        }
        try await wait("Recovered Codex stream should clear its transient status") {
            codex.phase == .waiting && codex.approval != nil && codex.reconnectStatus == nil
        }
        try await wait("Codex approval should pause activity") { codex.phase == .waiting && codex.approval != nil }
        codex.respondToApproval(allow: true)
        try await wait("Codex resolving the approval should resume activity") { codex.phase == .running && codex.approval == nil }
        codex.stop()
        try await wait("Codex cancellation should stop activity") { codex.canSend && codex.readyStatusText == "已中断" }
        codex.send("finish in start reply")
        try await wait("A completed start reply left Codex running") { codex.canSend && codex.readyStatusText == "已完成" }
        codex.send("fail in completion")
        try await wait("Terminal Codex error should clear its retry status") {
            codex.errorMessage == "terminal provider error" && codex.reconnectStatus == nil
        }
        try await wait("Codex failed turn should stop activity") {
            codex.phase == .failed && codex.canSend && codex.runningSince == nil && codex.reconnectStatus == nil
        }
        print("PASS Codex stale resume, working, retry progress, stable retry episode, recovery, approval, interruption, late/foreign events, completed start reply and terminal failure")

        // Hold the CLI alive after reporting its final result to distinguish process and turn lifetime.
        let script = root.appendingPathComponent("claude-fixture")
        let source = """
        #!/bin/sh
        IFS= read -r prompt || exit 1
        printf '%s\\n' '{"type":"control_request","request_id":"approval","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{}}}'
        IFS= read -r reply || exit 2
        printf '%s\\n' '{"type":"result","subtype":"success","parent_tool_use_id":"child-tool"}'
        printf '%s\\n' '{"type":"assistant","message":{"id":"message","content":[{"type":"text","text":"resumed"}]}}'
        while [ ! -f finish ]; do sleep 0.02; done
        printf '%s\\n' '{"type":"result","subtype":"success","result":"done"}'
        while [ ! -f exit ]; do sleep 0.02; done
        """
        try source.write(to: script, atomically: true, encoding: .utf8)
        try fm.setAttributes([.posixPermissions: 0o700], ofItemAtPath: script.path)
        let previous = ProcessInfo.processInfo.environment["WORKBENCH_CLAUDE_BIN"]
        setenv("WORKBENCH_CLAUDE_BIN", script.path, 1)
        defer {
            if let previous { setenv("WORKBENCH_CLAUDE_BIN", previous, 1) }
            else { unsetenv("WORKBENCH_CLAUDE_BIN") }
        }
        let claude = ClaudeSession(projectURL: project)
        defer { claude.close() }
        precondition(claude.phase == .ready)
        claude.send("run")
        precondition(claude.phase == .running)
        try await wait("Claude permission should pause activity") { claude.phase == .waiting }
        claude.respondToApproval(allow: true, id: "approval")
        try await wait("Nested result ended the parent Claude turn") {
            claude.phase == .running && claude.messages.last?.text == "resumed"
        }
        try Data().write(to: project.appendingPathComponent("finish"))
        try await wait("Claude result still running while the child drains") {
            claude.phase == .ready && claude.isRunning && claude.runningSince == nil && claude.badgeStatusText == "已完成"
        }
        try Data().write(to: project.appendingPathComponent("exit"))
        try await wait("Claude should accept another prompt after CLI cleanup") { claude.canSend }
        print("PASS Claude idle, working, permission wait, resumed work, child tool isolation, result and delayed process exit")
    }
}
