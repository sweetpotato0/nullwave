import AppKit
import Foundation

@main @MainActor enum CodexTUIToolRuntimeTests {
    struct Failure: Error, CustomStringConvertible {
        let description: String
    }

    nonisolated private static let threadID = "21234567-89ab-4cde-8fab-0123456789ab"

    nonisolated private static func emit(_ packet: [String: Any]) throws {
        var data = try JSONSerialization.data(withJSONObject: packet)
        data.append(10)
        FileHandle.standardOutput.write(data)
    }

    nonisolated private static func serveProject() throws {
        typealias Packet = [String: Any]
        let projectPath = CommandLine.arguments.last!
        let project = URL(fileURLWithPath: projectPath, isDirectory: true)
        let codexHome = URL(fileURLWithPath: ProcessInfo.processInfo.environment["CODEX_HOME"]!, isDirectory: true)
        let threads = ["21234567-89ab-4cde-8fab-0123456789ab"]
        var attachments = [Packet]()
        let dynamicToolsURL = project.appendingPathComponent("registered-dynamic-tools.json")
        let requestLogURL = project.appendingPathComponent("app-server-methods.jsonl")
        let thread: Packet = [
            "id": threadID, "name": "TUI tools fixture", "cwd": project.path,
            "turns": [], "status": ["type": "idle"], "ephemeral": false,
            "environments": [["environmentId": "local", "cwd": project.path]]
        ]
        while let line = readLine(), let packet = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? Packet {
            guard let id = packet["id"] else { continue }
            if let method = packet["method"] as? String {
                let params = packet["params"] as? Packet ?? [:]
                try append(["method": method, "params": params], to: requestLogURL)
                var result: Packet = [:]
                switch method {
                case "initialize":
                    result = ["userAgent": "codex-cli 0.177.4", "codexHome": codexHome.path,
                              "platformFamily": "unix", "platformOs": "macos"]
                case "initialized", "thread/unsubscribe", "thread/name/set", "thread/archive", "thread/unarchive":
                    break
                case "thread/list":
                    if let dynamic = params["dynamicTools"] as? [Packet] {
                        try JSONSerialization.data(withJSONObject: dynamic).write(to: dynamicToolsURL)
                    }
                    result = ["data": threads.map { _ in thread }, "nextCursor": NSNull()]
                case "thread/start", "thread/resume", "thread/read":
                    if method == "thread/start", let dynamic = params["dynamicTools"] as? [Packet] {
                        try JSONSerialization.data(withJSONObject: dynamic).write(to: dynamicToolsURL)
                    }
                    result = ["thread": thread, "model": "fixture-model", "turnsBackwardsCursor": NSNull()]
                case "thread/turns/list":
                    result = ["data": [], "nextCursor": NSNull()]
                case "thread/items/list":
                    result = ["data": [], "nextCursor": NSNull()]
                case "thread/attachment/list":
                    result = ["data": attachments, "nextCursor": NSNull()]
                case "thread/attachment/add":
                    let identity = params["identityKey"] as? String ?? ""
                    if let existing = attachments.first(where: { $0["identityKey"] as? String == identity }) {
                        result = ["attachment": existing, "outcome": "existing"]
                    } else {
                        let attachment: Packet = ["id": UUID().uuidString, "attachmentType": params["attachmentType"] ?? "",
                                                  "identityKey": identity, "payload": params["payload"] ?? [:],
                                                  "createdAt": Int(Date().timeIntervalSince1970)]
                        attachments.append(attachment)
                        result = ["attachment": attachment, "outcome": "created"]
                    }
                case "config/read":
                    let untrusted = FileManager.default.fileExists(atPath: project.appendingPathComponent("mark-untrusted").path)
                    result = ["config": ["projects": [project.path: ["trust_level": untrusted ? "untrusted" : "trusted"]]]]
                default:
                    try emit(["id": id, "error": ["code": -32601, "message": "Method not found"]])
                    continue
                }
                try emit(["id": id, "result": result])
            }
        }
    }

    nonisolated private static func append(_ row: [String: Any], to url: URL) throws {
        var data = (try? Data(contentsOf: url)) ?? Data()
        data.append(try JSONSerialization.data(withJSONObject: row, options: [.sortedKeys]))
        data.append(10)
        try data.write(to: url, options: .atomic)
    }

    private static func wait(_ description: String, timeout: Double = 15,
                             until condition: @MainActor () -> Bool) async throws {
        let deadline = ProcessInfo.processInfo.systemUptime + timeout
        while !condition() {
            guard ProcessInfo.processInfo.systemUptime < deadline else { throw Failure(description: description) }
            try await Task.sleep(nanoseconds: 30_000_000)
        }
    }

    private static func call(_ runtime: CodexTUIToolRuntime, _ tool: String, _ arguments: [String: Any],
                             thread: String) async throws -> [String: Any] {
        try await withCheckedThrowingContinuation { continuation in
            runtime.call(tool: tool, arguments: arguments, threadID: thread) { result in
                continuation.resume(returning: result)
            }
        }
    }

    private static func decodedResult(_ response: [String: Any]) throws -> [String: Any] {
        guard let items = response["contentItems"] as? [[String: Any]],
              let text = items.first?["text"] as? String,
              let data = text.data(using: .utf8),
              let value = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw Failure(description: "Dynamic tool returned invalid structured output")
        }
        return value
    }

    private static func git(_ directory: URL, _ arguments: String...) throws {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/git")
        process.arguments = ["--no-optional-locks", "-C", directory.path] + arguments
        process.standardOutput = Pipe()
        process.standardError = Pipe()
        try process.run()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else { throw Failure(description: "Git fixture setup failed") }
    }

    private static func run() async throws {
        setbuf(stdout, nil)
        let stage = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
        let project = stage.appendingPathComponent("managed-project", isDirectory: true)
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        try "base\n".write(to: project.appendingPathComponent("README.md"), atomically: true, encoding: .utf8)
        try git(project, "init", "--initial-branch=main")
        try git(project, "config", "user.name", "Codex TUI Tools Test")
        try git(project, "config", "user.email", "tools@example.test")
        try git(project, "add", "README.md")
        try git(project, "commit", "-m", "fixture base")

        let namespace = CodexTUIToolRuntime.dynamicTools.first { $0["name"] as? String == "codex_tui" }
        let registered = Set((namespace?["tools"] as? [[String: Any]] ?? []).compactMap { $0["name"] as? String })
        let required: Set<String> = ["create_worktree", "get_worktree_creation_status", "list_worktrees",
                                     "list_threads", "list_archived_threads", "read_thread", "wait_threads",
                                     "send_message_to_thread", "create_thread", "fork_thread", "set_thread_title",
                                     "set_thread_archived", "create_subtask", "invite_collaboration_agent",
                                     "send_collaboration_message", "respond_collaboration_message", "ack_collaboration_message",
                                     "submit_collaboration_artifact", "revise_collaboration_artifact", "review_collaboration_artifact",
                                     "read_collaboration_artifact", "propose_project_memory", "read_collaboration_snapshot",
                                     "bind_collaboration_worktree", "create_collaboration_worktree", "cleanup_collaboration_worktree",
                                     "request_collaboration_action"]
        guard registered == required else {
            throw Failure(description: "Unexpected Codex TUI tool inventory. Missing \(required.subtracting(registered).sorted()), extra \(registered.subtracting(required).sorted())")
        }

        let shelf = ProjectShelf()
        shelf.open(project)
        try await wait("Codex app-server did not finish loading the project") { shelf.current.canOpenThread }
        shelf.current.newThread()
        try await wait("Fixture Codex thread did not start") { shelf.current.selectedSlot?.session.canSend == true }
        guard let session = shelf.current.selectedSlot?.session, let threadID = session.threadID else {
            throw Failure(description: "Fixture Codex session is missing")
        }
        let runtime = CodexTUIToolRuntime(project: project)
        runtime.session = session
        CodexTUIToolRuntime.shelf = shelf

        let active = try await call(runtime, "list_threads", [:], thread: threadID)
        let activeResult = try decodedResult(active)
        let listedThreads = activeResult["threads"] as? [[String: Any]] ?? []
        guard active["success"] as? Bool == true,
              listedThreads.first?["id"] as? String == threadID else {
            throw Failure(description: "list_threads must query the connected app-server")
        }
        let read = try await call(runtime, "read_thread", ["threadId": threadID], thread: threadID)
        let readResult = try decodedResult(read)
        let readThread = readResult["thread"] as? [String: Any]
        guard read["success"] as? Bool == true, readThread?["id"] as? String == threadID else {
            throw Failure(description: "read_thread must return the selected thread from app-server")
        }

        let pendingResponse = try await call(runtime, "create_worktree", ["allowAsync": true], thread: threadID)
        let pending = try decodedResult(pendingResponse)
        guard pendingResponse["success"] as? Bool == true, pending["type"] as? String == "pending",
              let operationID = pending["operationId"] as? String else {
            throw Failure(description: "create_worktree must start a tracked asynchronous operation")
        }
        var status: [String: Any] = [:]
        let deadline = ProcessInfo.processInfo.systemUptime + 20
        while status["type"] as? String == nil || status["type"] as? String == "pending" {
            guard ProcessInfo.processInfo.systemUptime < deadline else { throw Failure(description: "Worktree creation did not settle") }
            try await Task.sleep(nanoseconds: 50_000_000)
            let response = try await call(runtime, "get_worktree_creation_status", ["operationId": operationID], thread: threadID)
            guard response["success"] as? Bool == true else { throw Failure(description: "Worktree creation status returned an error") }
            status = try decodedResult(response)
        }
        guard status["type"] as? String == "created",
              let worktree = status["worktree"] as? [String: Any],
              let root = worktree["root"] as? String,
              FileManager.default.fileExists(atPath: root) else {
            throw Failure(description: "Worktree result did not point to an existing checkout")
        }
        let listed = try await call(runtime, "list_worktrees", [:], thread: threadID)
        let listedRows = try decodedResult(listed)["data"] as? [[String: Any]] ?? []
        guard listed["success"] as? Bool == true,
              listedRows.contains(where: { $0["root"] as? String == root }) else {
            throw Failure(description: "Created checkout was not registered as an app-server attachment")
        }
        let serverMethods = try String(contentsOf: project.appendingPathComponent("app-server-methods.jsonl"), encoding: .utf8)
            .components(separatedBy: .newlines)
            .compactMap { $0.data(using: .utf8) }
            .compactMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
            .compactMap { $0["method"] as? String }
        guard Set(["thread/read", "thread/attachment/list", "config/read", "thread/attachment/add"]).isSubset(of: Set(serverMethods)) else {
            throw Failure(description: "Managed worktree creation must verify capability, trust and durable attachment. Requests: \(serverMethods)")
        }

        FileManager.default.createFile(atPath: project.appendingPathComponent("mark-untrusted").path, contents: Data())
        let worktreesDirectory = URL(fileURLWithPath: ProcessInfo.processInfo.environment["CODEX_HOME"]!, isDirectory: true)
            .appendingPathComponent("worktrees", isDirectory: true)
        let worktreeCountBeforeRefusal = try FileManager.default.contentsOfDirectory(atPath: worktreesDirectory.path).count
        let refused = try await call(runtime, "create_worktree", ["allowAsync": true], thread: threadID)
        guard refused["success"] as? Bool == true, let deniedOperation = try decodedResult(refused)["operationId"] as? String else {
            throw Failure(description: "Trust refusal must be represented as a queryable operation result")
        }
        let trustDeadline = ProcessInfo.processInfo.systemUptime + 8
        var refusal: [String: Any] = [:]
        while refusal["type"] as? String == nil || refusal["type"] as? String == "pending" {
            guard ProcessInfo.processInfo.systemUptime < trustDeadline else { throw Failure(description: "Trust refusal did not settle") }
            try await Task.sleep(nanoseconds: 40_000_000)
            let response = try await call(runtime, "get_worktree_creation_status", ["operationId": deniedOperation], thread: threadID)
            if response["success"] as? Bool == false {
                let error = response["errorMessage"] as? String
                    ?? (response["contentItems"] as? [[String: Any]])?.first?["text"] as? String
                    ?? ""
                guard error.localizedCaseInsensitiveContains("untrusted") else {
                    throw Failure(description: "Explicitly untrusted projects must be rejected before checkout")
                }
                refusal = ["type": "rejected"]
                break
            }
            refusal = try decodedResult(response)
        }
        guard refusal["type"] as? String == "rejected" else { throw Failure(description: "Untrusted project was not rejected") }
        guard try FileManager.default.contentsOfDirectory(atPath: worktreesDirectory.path).count == worktreeCountBeforeRefusal else {
            throw Failure(description: "Untrusted project created a worktree before refusal")
        }
        shelf.archive(shelf.current)
        print("PASS Codex TUI tools are registered; app-server reads, durable worktree creation, status, listing and trust refusal execute")
    }

    static func main() throws {
        if CommandLine.arguments.dropFirst().first == "codex" { try serveProject(); return }
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        Task { @MainActor in
            do { try await run(); exit(0) }
            catch { print("FAIL", error); exit(1) }
        }
        app.run()
    }
}
