import AppKit
import Combine
import Foundation

@main @MainActor enum SessionInputTests {
    typealias Packet = [String: Any]
    private struct Failure: Error, CustomStringConvertible {
        let description: String
    }

    nonisolated private static func emit(_ packet: Packet) throws {
        var data = try JSONSerialization.data(withJSONObject: packet)
        data.append(10)
        try FileHandle.standardOutput.write(contentsOf: data)
    }

    nonisolated private static func serveCodex() throws {
        let threadID = "input-fixture-thread"
        let project = CommandLine.arguments.last!
        var turnCount = 0
        var activeTurn: String?
        var queue = [Packet]()

        func event(_ method: String, _ params: Packet) throws {
            try emit(["method": method, "params": params.merging(["threadId": threadID]) { old, _ in old }])
        }

        func receipt(_ input: [Packet], clientID: String, turnID: String, itemID: String) throws {
            var content = [Packet]()
            for part in input {
                switch part["type"] as? String {
                case "text":
                    if let text = part["text"] as? String { content.append(["type": "text", "text": text]) }
                case "mention", "skill":
                    content.append(part)
                case "image":
                    if let url = part["url"] as? String { content.append(["type": "image", "url": url]) }
                default: break
                }
            }
            try event("item/completed", [
                "turnId": turnID,
                "item": ["id": itemID, "type": "userMessage", "status": "completed",
                         "clientId": clientID, "content": content]
            ])
        }

        while let line = readLine(), let packet = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? Packet {
            guard let id = packet["id"], let method = packet["method"] as? String else { continue }
            let params = packet["params"] as? Packet ?? [:]
            var result: Packet = [:]
            var error: Packet?
            switch method {
            case "thread/start":
                result = ["thread": ["id": threadID, "cwd": project, "turns": [], "status": ["type": "idle"]]]
            case "thread/queue/list":
                result = ["data": queue]
            case "thread/queue/add":
                let submission: Packet = ["id": "queue-\(queue.count + 1)",
                                          "clientUserMessageId": params["clientUserMessageId"] as? String ?? "",
                                          "input": params["input"] as? [Packet] ?? []]
                queue.append(submission)
                result = ["queuedSubmission": submission]
            case "thread/queue/delete":
                queue.removeAll { $0["id"] as? String == params["queuedSubmissionId"] as? String }
            case "turn/start":
                turnCount += 1
                let turnID = "input-turn-\(turnCount)"
                activeTurn = turnID
                let input = params["input"] as? [Packet] ?? []
                let clientID = params["clientUserMessageId"] as? String ?? ""
                result = ["turn": ["id": turnID, "status": "inProgress", "items": []]]
                let prompt = input.compactMap { $0["text"] as? String }.joined()
                if prompt == "finish-before-start-response" {
                    try event("turn/completed", ["turn": ["id": turnID, "status": "completed", "items": []]])
                    try emit(["id": id, "result": result])
                    activeTurn = nil
                    continue
                }
                try emit(["id": id, "result": result])
                try event("turn/started", ["turn": ["id": turnID, "status": "inProgress"]])
                if prompt == "background stream" {
                    for _ in 0..<18 {
                        try event("item/agentMessage/delta", ["turnId": turnID, "itemId": "body", "delta": "abc"])
                        Thread.sleep(forTimeInterval: 0.028)
                    }
                } else if turnCount == 1 {
                    try receipt(input, clientID: clientID, turnID: turnID, itemID: "initial-user")
                    try event("item/agentMessage/delta", ["turnId": turnID, "itemId": "blank", "delta": " "])
                    try event("item/completed", ["turnId": turnID, "item": ["id": "blank", "type": "agentMessage", "text": " "]])
                    // The indent alone exceeds the initial frame size.
                    for delta in [String(repeating: " ", count: 16), "let", " ", "x = 1\n"] {
                        try event("item/agentMessage/delta", ["turnId": turnID, "itemId": "code", "delta": delta])
                    }
                } else {
                    try receipt(input, clientID: clientID, turnID: turnID, itemID: "retry-user")
                    try event("turn/completed", ["turn": ["id": turnID, "status": "completed", "items": []]])
                    activeTurn = nil
                }
                continue
            case "turn/steer":
                let clientID = params["clientUserMessageId"] as? String ?? ""
                let input = params["input"] as? [Packet] ?? []
                let text = input.compactMap { $0["text"] as? String }.joined()
                if text.contains("fallback") {
                    error = ["code": -32000, "message": "Cannot steer a review turn"]
                } else {
                    result = ["turnId": params["expectedTurnId"] as? String ?? ""]
                    if text == "early receipt" {
                        try receipt(input, clientID: clientID, turnID: activeTurn ?? "", itemID: "early-user")
                        try emit(["id": id, "result": result])
                        continue
                    }
                    try emit(["id": id, "result": result])
                    if !text.hasPrefix("hold ") {
                        try receipt(input, clientID: clientID, turnID: activeTurn ?? "", itemID: UUID().uuidString)
                    }
                    continue
                }
            case "turn/interrupt":
                result = [:]
                try emit(["id": id, "result": result])
                if let turnID = activeTurn {
                    try event("turn/completed", ["turn": ["id": turnID, "status": "interrupted", "items": []]])
                    activeTurn = nil
                }
                continue
            default:
                break
            }
            if let error { try emit(["id": id, "error": error]) }
            else { try emit(["id": id, "result": result]) }
        }
    }

    private static func wait(_ message: String, timeout: Double = 6, until ready: () -> Bool) async throws {
        let deadline = ProcessInfo.processInfo.systemUptime + timeout
        while !ready() {
            guard ProcessInfo.processInfo.systemUptime < deadline else { throw Failure(description: message) }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
    }

    private static func submit(_ action: (@escaping (String?) -> Void) -> Void) async -> String? {
        await withCheckedContinuation { continuation in
            action { continuation.resume(returning: $0) }
        }
    }

    private static func verifyBackgroundStreams(project: URL) async throws {
        let workspace = Workspace()
        defer {
            workspace.browser.close(force: true)
            for slot in workspace.slots { slot.session.close(force: true) }
        }
        workspace.openProject(project)
        try await wait("Workspace did not open") { workspace.browser.phase == .ready }
        let slots = (1...2).compactMap { i in
            workspace.scheduledTaskSlot(for: ScheduledTask(projectPath: project.path, name: "输出 \(i)",
                                                          prompt: "检查", newConversation: false))
        }
        guard slots.count == 2, slots.allSatisfy({ workspace.selectedID != $0.id }) else {
            throw Failure(description: "Expected two unselected conversations")
        }
        try await wait("Background sessions did not open") { slots.allSatisfy { $0.session.canSend } }
        for slot in slots { slot.session.send("background stream") }
        try await wait("Missing first chunk") { slots.allSatisfy { $0.session.messages.last?.role == "assistant" } }
        var updates = 0
        var lastPreview = ""
        let observation = workspace.objectWillChange.sink {
            updates += 1
            lastPreview = slots[0].session.messages.last?.text ?? ""
        }
        defer { observation.cancel() }
        let expected = String(repeating: "abc", count: 18)
        try await wait("Coalescing lost streamed data or the trailing preview") {
            slots.allSatisfy { $0.session.messages.last?.text == expected } && lastPreview == expected
        }
        guard updates < 10 else { throw Failure(description: "Background packets caused \(updates) workspace updates") }
        workspace.selectSlot(slots[0].id)
        guard workspace.session.messages.last?.text == expected else {
            throw Failure(description: "Selecting a background session showed stale output")
        }
        print("PASS background streams share preview updates and selection exposes the latest text")
    }

    private static func verifyScheduledTaskRetirement(project: URL) async throws {
        let workspace = Workspace()
        defer {
            workspace.browser.close(force: true)
            for slot in workspace.slots { slot.session.close(force: true) }
        }
        workspace.openProject(project)
        try await wait("Scheduled workspace did not open") { workspace.browser.phase == .ready }
        let task = ScheduledTask(projectPath: project.path, name: "保留运行会话", prompt: "检查",
                                 newConversation: false)
        guard let slot = workspace.scheduledTaskSlot(for: task) else {
            throw Failure(description: "Could not create the scheduled conversation")
        }
        try await wait("Scheduled conversation did not open") { slot.session.canSend }
        slot.session.send("manual continuation")
        try await wait("Manual continuation did not start") { slot.session.canSteer }
        workspace.retireScheduledTaskSlot(for: task.id)
        guard workspace.selectedID != slot.id,
              let retained = workspace.slots.first(where: { $0.id == slot.id }),
              retained.scheduledTaskID == nil, retained.session === slot.session,
              retained.session.canSteer else {
            throw Failure(description: "Retiring a task interrupted its unselected running conversation")
        }

        let pendingTask = ScheduledTask(projectPath: project.path, name: "保留连接中会话", prompt: "检查")
        guard let pending = workspace.scheduledTaskSlot(for: pendingTask) else {
            throw Failure(description: "Could not create the connecting conversation")
        }
        workspace.retireScheduledTaskSlot(for: pendingTask.id)
        guard workspace.slots.contains(where: { $0.id == pending.id && $0.scheduledTaskID == nil }) else {
            throw Failure(description: "Retiring a task discarded its connecting conversation")
        }
        try await wait("Retired connecting conversation did not finish opening") { pending.session.canSend }

        let idleTask = ScheduledTask(projectPath: project.path, name: "清理空闲会话", prompt: "检查")
        guard let idle = workspace.scheduledTaskSlot(for: idleTask) else {
            throw Failure(description: "Could not create the idle conversation")
        }
        try await wait("Idle scheduled conversation did not open") { idle.session.canSend }
        workspace.retireScheduledTaskSlot(for: idleTask.id)
        guard !workspace.slots.contains(where: { $0.id == idle.id }) else {
            throw Failure(description: "Retiring an unselected idle task left its owned slot open")
        }
        print("PASS task retirement preserves background running and connecting conversations while releasing idle slots")
    }

    static func main() async throws {
        if CommandLine.arguments.dropFirst().first == "codex" {
            try serveCodex()
            return
        }
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let project = root.appendingPathComponent("input-project", isDirectory: true)
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let session = Session()
        defer { session.close(force: true) }
        session.openProject(project, destination: .newThread)
        try await wait("Session fixture did not open") { session.canSend }
        var sawBlankReply = false
        let observation = session.$messages.sink { messages in
            if let last = messages.last, last.role == "assistant", last.text.allSatisfy(\.isWhitespace) {
                sawBlankReply = true
            }
        }
        session.send("begin")
        try await wait("Initial turn did not start") { session.canSteer }
        try await wait("Stream lost indentation, spaces or newlines") {
            session.messages.last?.text == String(repeating: " ", count: 16) + "let x = 1\n"
        }
        observation.cancel()
        guard !sawBlankReply else { throw Failure(description: "Stream published a blank assistant row") }
        print("PASS blank streamed replies stay hidden and whitespace in code is preserved")

        let mention = InlineSkill(name: "a.swift", path: "/tmp/a.swift", detail: "")
        let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 1, pixelsHigh: 1, bitsPerSample: 8,
                                      samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                      colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        let image = try ComposerImage(name: "sample.png", data: bitmap.representation(using: .png, properties: [:])!,
                                      sourceURL: URL(fileURLWithPath: "/tmp/sample.png"))
        let first = await submit { session.steer("same text", mentions: [mention], images: [image], completion: $0) }
        guard first == nil else { throw Failure(description: "Direct steer failed: \(first!)") }
        let second = await submit { session.steer("same text", completion: $0) }
        guard second == nil else { throw Failure(description: "Second same-text steer failed: \(second!)") }
        try await wait("Steer receipts did not reconcile by client ID") {
            session.pendingSteers.isEmpty && session.messages.filter { $0.role == "user" && $0.text == "same text" }.count == 2
        }
        guard let imageMessage = session.messages.first(where: { $0.role == "user" && $0.imagePaths.contains("/tmp/sample.png") }),
              imageMessage.images.count == 1, imageMessage.sourceFiles.contains("/tmp/a.swift") else {
            throw Failure(description: "Steer receipt lost its image or file reference")
        }

        let early = await submit { session.steer("early receipt", completion: $0) }
        guard early == nil else { throw Failure(description: "Early receipt steer failed: \(early!)") }
        try await wait("Receipt arriving before the steer RPC response left a duplicate preview") {
            session.pendingSteers.isEmpty && session.messages.contains { $0.text == "early receipt" }
        }

        let fallback = await submit { session.steer("fallback to queue", completion: $0) }
        guard fallback == nil else { throw Failure(description: "Non-steerable input was not moved to the follow-up queue: \(fallback!)") }
        try await wait("Non-steerable steer was not preserved in the follow-up queue") {
            session.queuedSubmissions.count == 1 && session.pendingSteers.isEmpty
        }

        let heldOne = await submit { session.steer("hold one", completion: $0) }
        let heldTwo = await submit { session.steer("hold two", completion: $0) }
        guard heldOne == nil, heldTwo == nil else { throw Failure(description: "Could not stage pending steers for interrupt retry") }
        try await wait("Pending steers were not shown before interrupt") { session.pendingSteers.count == 2 }
        session.stop()
        try await wait("Esc-style interrupt did not merge and resubmit uncommitted steers") {
            session.pendingSteers.isEmpty && session.canSend
                && session.messages.contains { $0.role == "user" && $0.text.contains("hold one") && $0.text.contains("hold two") }
        }
        guard session.queuedSubmissions.count == 1 else { throw Failure(description: "Interrupt retry changed the separate Tab queue") }
        print("PASS direct steering, client-ID receipts, same-text inputs, image/file references, early receipts, non-steerable fallback, and merged interrupt retry")

        var completionStatus: String?
        session.send("finish-before-start-response", turnCompletion: { _, status in
            completionStatus = status
        })
        try await wait("Completion notification before turn/start response was lost") {
            completionStatus != nil && session.canSend
        }
        guard completionStatus == "completed" else {
            throw Failure(description: "Early turn completion reported \(completionStatus ?? "no status")")
        }
        print("PASS turn completion notification can precede turn/start response")
        try await verifyScheduledTaskRetirement(project: project)
        try await verifyBackgroundStreams(project: project)
    }
}
