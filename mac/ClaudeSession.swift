import Combine
import Darwin
import Foundation

struct ClaudeApproval: Identifiable {
    let id: String
    let name: String
    let detail: String
    fileprivate let input: [String: Any]
}

private final class ClaudeRestoreBuffer {
    var messages: [SessionMessage] = []
}

@MainActor
final class ClaudeSession: ObservableObject {
    typealias Packet = [String: Any]
    let projectURL: URL
    @Published private(set) var sessionID: String?
    @Published private(set) var messages: [SessionMessage] = []
    private(set) var publishingStream = false
    let tokenIndex = TranscriptTokenIndex()
    private var ledger = ClaudeUsageLedger()
    var model: String? { ledger.model }
    func badgeMetrics(customPricing: Data, sub2APIMultiplier: Double? = nil) -> SessionBadgeMetrics {
        ledger.badgeMetrics(customPricing: customPricing, sub2APIMultiplier: sub2APIMultiplier)
    }
    @Published private(set) var isRunning = false
    @Published private(set) var loading = false
    @Published private(set) var runningSince: Date?
    var outputTPS: Double { outputTPSTracker.rate() }
    var outputTPSIsEstimated: Bool { outputTPSTracker.estimated }
    private var outputTPSTracker = OutputTPSTracker()
    @Published private(set) var lastUpdatedAt: Date?
    @Published private(set) var approval: ClaudeApproval?
    private enum Status: String {
        case ready = "Ready", working = "Working", permission = "等待授权", stopping = "正在中断", stopped = "已中断"
        case missing = "未安装", launchFailed = "启动失败", failed = "运行失败"
    }
    private(set) var runVersion: UInt = 0
    @Published private var status: Status = .ready {
        didSet { if status == .working && oldValue != .working { runVersion &+= 1 } }
    }
    var statusText: String { status.rawValue }
    var badgeStatusText: String {
        if loading { return "载入中" }
        switch status {
        case .working: return "运行中"
        case .ready: return receivedAssistantReply ? "已完成" : "就绪"
        default: return status.rawValue
        }
    }
    var prompts: [String] { messages.filter { $0.role == "user" }.map(\.text) }
    var canSend: Bool { !closed && !isRunning && !loading }
    var phase: SessionPhase {
        if closed { return .idle }
        if loading { return .connecting }
        switch status {
        case .working, .stopping: return .running
        case .permission: return .waiting
        case .failed, .launchFailed, .missing: return .failed
        case .ready, .stopped: return .ready
        }
    }
    private var applied: [String: Int] = [:]
    private var assistantID = ""
    private var textBlocks: [Int: String] = [:]
    private var receivedAssistantText = false
    private var receivedAssistantReply = false
    private var queue: [ClaudeApproval] = []
    private var process: Process?
    private var input: FileHandle?
    private var token = UUID()
    var submissionID: UUID { token }
    private var canceled = false
    private var closed = false
    private var hadResult = false
    private var failedResult = false
    private var pendingPrompt: String?
    private var pendingModel: String?
    private var historyTask: Task<Void, Never>?
    private let markdownWarmup = HistoryMarkdownWarmup()
    private var transcriptVisible = false
    private var restoreBuffer: ClaudeRestoreBuffer?
    private var restoreTimestamp: Date?
    private var expectedSessionID: String?

    static func permissionModeArgument(_ mode: AgentPermissionMode) -> String {
        switch mode {
        case .toolDefault: return "default"
        case .workspace: return "acceptEdits"
        case .unrestricted: return "bypassPermissions"
        }
    }

    private func message(at index: Int) -> SessionMessage? {
        if let restoreBuffer { return restoreBuffer.messages[index] }
        guard messages.indices.contains(index) else { return nil }
        return messages[index]
    }

    init(projectURL: URL, resumeID: String? = nil) {
        self.projectURL = projectURL.standardizedFileURL.resolvingSymlinksInPath()
        guard let resumeID, UUID(uuidString: resumeID) != nil else { return }
        self.sessionID = resumeID
        loading = true
        let directory = self.projectURL
        historyTask = Task { [weak self] in
            let task = Task.detached(priority: .utility) { Self.history(project: directory, id: resumeID) }
            let (rows, usage) = await withTaskCancellationHandler(operation: { await task.value }, onCancel: { task.cancel() })
            guard let self, !Task.isCancelled, !self.closed else { return }
            self.ledger = usage
            self.prepareHistoryMarkdown(rows)
            let buffer = ClaudeRestoreBuffer()
            self.restoreBuffer = buffer
            for row in rows { self.restore(row) }
            self.messages = buffer.messages
            self.tokenIndex.invalidate(from: 0)
            self.restoreBuffer = nil
            self.lastUpdatedAt = self.restoreTimestamp
            self.restoreTimestamp = nil
            self.loading = false
            if let text = self.pendingPrompt {
                self.pendingPrompt = nil
                let model = self.pendingModel
                self.pendingModel = nil
                self.send(text, model: model)
            }
        }
    }

    func setTranscriptVisible(_ visible: Bool) {
        transcriptVisible = visible
        if !visible { markdownWarmup.cancel() }
    }

    private func prepareHistoryMarkdown(_ rows: [Packet]) {
        guard transcriptVisible else { return }
        let blocks = rows.suffix(16).reversed().lazy.filter { $0["type"] as? String == "assistant" }.flatMap { row in
            let message = row["message"] as? Packet
            return (message?["content"] as? [Packet] ?? []).suffix(8).reversed()
        }
        markdownWarmup.start(blocks.prefix(16).lazy.compactMap { block -> String? in
            guard block["type"] as? String == "text" else { return nil }
            return block["text"] as? String
        })
    }

    private nonisolated static func history(project: URL, id: String) -> ([Packet], ClaudeUsageLedger) {
        let fm = FileManager.default
        let base =
            ProcessInfo.processInfo.environment["CLAUDE_CONFIG_DIR"].map { URL(fileURLWithPath: $0, isDirectory: true) }
            ?? fm.homeDirectoryForCurrentUser.appendingPathComponent(".claude", isDirectory: true)
        let root = base.appendingPathComponent("projects", isDirectory: true)
        let dirs = (try? fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)) ?? []
        for dir in dirs {
            let path = dir.appendingPathComponent(id + ".jsonl")
            guard let handle = try? FileHandle(forReadingFrom: path) else { continue }
            defer { try? handle.close() }
            var rows: [Packet] = []
            var usage = ClaudeUsageLedger()
            readLines(handle) { row in
                guard !Task.isCancelled, row["sessionId"] as? String == id else { return }
                if row["type"] as? String == "cost-state", row["cwd"] == nil {
                    usage.consume(row)
                    return
                }
                guard let cwd = row["cwd"] as? String,
                    URL(fileURLWithPath: cwd).standardizedFileURL.resolvingSymlinksInPath().path == project.path,
                    row["isSidechain"] as? Bool != true, row["isMeta"] as? Bool != true
                else { return }
                usage.consume(row)
                if ["user", "assistant"].contains(row["type"] as? String ?? "") { rows.append(row) }
            }
            if !rows.isEmpty { return (rows, usage) }
            if Task.isCancelled { break }
        }
        return ([], ClaudeUsageLedger())
    }

    func send(_ text: String, model requestedModel: String? = nil, effort: String? = nil,
              completion: @escaping (String?) -> Void = { _ in }) {
        let prompt = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !closed, !prompt.isEmpty else { completion("当前会话无法发送消息。") ; return }
        if loading {
            guard pendingPrompt == nil else { completion("已有 Agent 任务正在等待会话恢复。") ; return }
            pendingPrompt = prompt
            pendingModel = requestedModel
            let generation = token
            Task { @MainActor [weak self] in
                while let self, self.token == generation, self.loading, !self.closed {
                    try? await Task.sleep(nanoseconds: 100_000_000)
                }
                guard let self, self.token == generation else { return }
                completion(self.closed || self.status == .failed ? (self.messages.last(where: { $0.role == "notice" })?.text ?? "Claude 会话恢复失败。") : nil)
            }
            return
        }
        guard canSend else { completion("当前会话无法发送消息。") ; return }
        guard let bin = WorkbenchTool.claude.executableURL else {
            notice("找不到 Claude Code CLI。请安装 claude，或设置 WORKBENCH_CLAUDE_BIN。")
            status = .missing
            completion("找不到 Claude Code CLI。")
            return
        }
        lastUpdatedAt = Date()
        let proposed = sessionID ?? UUID().uuidString.lowercased()
        let child = Process()
        let stdin = Pipe()
        let stdout = Pipe()
        let stderr = Pipe()
        child.executableURL = bin
        child.arguments = [
            "--print", "--verbose", "--input-format", "stream-json", "--output-format", "stream-json",
            "--include-partial-messages", "--permission-mode", Self.permissionModeArgument(AgentPermissions.currentMode), "--permission-prompt-tool", "stdio",
            sessionID == nil ? "--session-id" : "--resume", proposed,
        ]
        if let requestedModel, !requestedModel.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            child.arguments = (child.arguments ?? []) + ["--model", requestedModel]
        }
        child.currentDirectoryURL = projectURL
        var env = ProcessInfo.processInfo.environment
        env["PATH"] = WorkbenchTool.path(for: bin)
        child.environment = env
        child.standardInput = stdin
        child.standardOutput = stdout
        child.standardError = stderr
        do { try child.run() } catch {
            notice("启动 Claude Code 失败：" + error.localizedDescription)
            status = .launchFailed
            completion(error.localizedDescription)
            return
        }
        try? stdin.fileHandleForReading.close()
        try? stdout.fileHandleForWriting.close()
        try? stderr.fileHandleForWriting.close()
        _ = fcntl(stdin.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
        process = child
        input = stdin.fileHandleForWriting
        expectedSessionID = proposed
        ledger.beginTurn(at: Date())
        token = UUID()
        canceled = false
        hadResult = false
        failedResult = false
        assistantID = ""
        textBlocks.removeAll()
        receivedAssistantText = false
        outputTPSTracker.begin(at: Date())
        runningSince = Date()
        isRunning = true
        status = .working
        let generation = token
        let submissionCompletion = completion
        let user = UUID().uuidString.lowercased()
        put(SessionMessage(id: user, role: "user", text: prompt))
        let tail = ClaudeDiagnostic()
        let errDone = DispatchGroup()
        errDone.enter()
        DispatchQueue.global(qos: .utility).async {
            defer { errDone.leave() }
            while true {
                let chunk = stderr.fileHandleForReading.availableData
                if chunk.isEmpty { break }
                tail.append(chunk)
            }
        }
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            Self.readLines(stdout.fileHandleForReading, stream: true) { row in
                DispatchQueue.main.async { [weak self] in
                    guard let self, self.token == generation, !self.closed else { return }
                    self.receive(row)
                }
            }
            child.waitUntilExit()
            _ = errDone.wait(timeout: .now() + 1)
            DispatchQueue.main.async { [weak self] in
                guard let self, self.token == generation, !self.closed else { return }
                self.finished(child.terminationStatus, diagnostic: tail.text)
                submissionCompletion(self.status == .failed ? (self.messages.last(where: { $0.role == "notice" })?.text ?? "Claude Code 执行失败。") : nil)
            }
        }
        let data: Packet = [
            "type": "user", "session_id": proposed, "parent_tool_use_id": NSNull(),
            "uuid": user, "message": ["role": "user", "content": prompt],
        ]
        write(data)
    }

    private func write(_ payload: Packet) {
        guard let input, var data = try? JSONSerialization.data(withJSONObject: payload) else { return }
        data.append(10)
        // Prompt bytes and protocol replies are ordered and kept off the GUI thread.
        io.async { try? input.write(contentsOf: data) }
    }
    private let io = DispatchQueue(label: "workbench.claude.input")

    private func closeInput() {
        guard let handle = input else { return }
        input = nil
        io.async { try? handle.close() }
    }

    func respondToApproval(allow: Bool, id: String) {
        guard let first = queue.first, first.id == id, !canceled else { return }
        let response: Packet =
            allow
            ? ["behavior": "allow", "updatedInput": first.input]
            : ["behavior": "deny", "message": "用户拒绝此操作。"]
        controlResponse(id, response: response)
        queue.removeFirst()
        approval = queue.first
        status = queue.isEmpty ? .working : .permission
    }

    private func controlResponse(_ id: String, response: Packet) {
        write(["type": "control_response", "response": ["subtype": "success", "request_id": id, "response": response]])
    }

    func stop() {
        guard isRunning, !hadResult, !canceled, let child = process, child.isRunning else { return }
        canceled = true
        status = .stopping
        write(["type": "control_request", "request_id": UUID().uuidString.lowercased(), "request": ["subtype": "interrupt"]])
        let generation = token
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in
            guard let self, self.token == generation, self.process === child, child.isRunning else { return }
            child.interrupt()
            self.closeInput()
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 3) { [weak self] in
            if self?.token == generation, child.isRunning { child.terminate() }
        }
    }

    func close() {
        guard !closed else { return }
        closed = true
        markdownWarmup.cancel()
        token = UUID()
        historyTask?.cancel()
        closeInput()
        if let child = process, child.isRunning { child.terminate() }
        process = nil
        approval = nil
        queue = []
        runningSince = nil
        isRunning = false
        outputTPSTracker.finish()
    }

    private func finished(_ code: Int32, diagnostic: String) {
        closeInput()
        process = nil
        isRunning = false
        approval = nil
        queue = []
        runningSince = nil
        outputTPSTracker.finish()
        lastUpdatedAt = Date()
        if canceled {
            put(SessionMessage(id: UUID().uuidString, role: "interrupted", text: "Conversation interrupted"))
            status = .stopped
        } else if !hadResult || failedResult || code != 0 {
            if !failedResult { notice(diagnostic.isEmpty ? "Claude Code 退出（\(code)），本轮未正常完成。" : diagnostic) }
            status = .failed
        } else {
            status = .ready
        }
    }

    private func receive(_ row: Packet) {
        let kind = row["type"] as? String
        if let id = row["session_id"] as? String {
            guard id.caseInsensitiveCompare(expectedSessionID ?? "") == .orderedSame else { return }
            if sessionID != id { sessionID = id }
        }
        if ledger.consume(row) { objectWillChange.send() }
        guard !hadResult else { return }
        switch kind {
        case "control_request":
            guard !canceled, let id = row["request_id"] as? String, let request = row["request"] as? Packet else { return }
            guard request["subtype"] as? String == "can_use_tool" else {
                write([
                    "type": "control_response",
                    "response": ["subtype": "error", "request_id": id, "error": "Unsupported control request"],
                ])
                return
            }
            let body = request["input"] as? Packet ?? [:]
            let ask = ClaudeApproval(
                id: id, name: request["tool_name"] as? String ?? "Tool", detail: Self.format(body), input: body)
            queue.append(ask)
            approval = queue.first
            status = .permission
        case "control_cancel_request":
            queue.removeAll { $0.id == row["request_id"] as? String }
            approval = queue.first
            if approval == nil && !canceled { status = .working }
        case "stream_event":
            publishingStream = true
            defer { publishingStream = false }
            if let stream = row["event"] as? Packet { streamEvent(stream) }
        case "assistant":
            if let message = row["message"] as? Packet { fullAssistant(message) }
        case "user":
            if let body = row["message"] as? Packet { toolResults(body) }
        case "result":
            // Nested tool results cannot end the foreground user's turn.
            guard row["parent_tool_use_id"] as? String == nil else { return }
            hadResult = true
            failedResult = row["is_error"] as? Bool == true || row["subtype"] as? String != "success"
            outputTPSTracker.finish(accurateTokenCount: ledger.turnOutputTokens)
            if !canceled {
                let output = row["result"] as? String ?? (row["errors"] as? [String])?.joined(separator: "\n") ?? ""
                if failedResult {
                    notice(output.isEmpty ? "Claude Code 运行失败。" : output)
                } else if !output.isEmpty && !receivedAssistantText {
                    put(SessionMessage(id: UUID().uuidString, role: "assistant", text: output))
                }
            }
            // The CLI may remain alive to flush stdout and exit after its final result.
            // Keep its process ownership for cleanup without advertising an active turn.
            queue.removeAll()
            approval = nil
            runningSince = nil
            status = canceled ? .stopped : (failedResult ? .failed : .ready)
            closeInput()
        default: break
        }
    }

    private func streamEvent(_ event: Packet) {
        switch event["type"] as? String {
        case "message_start":
            let message = event["message"] as? Packet
            assistantID = message?["id"] as? String ?? UUID().uuidString
            textBlocks = [:]
        case "content_block_start", "content_block_delta":
            guard let index = event["index"] as? Int else { return }
            if let block = event["content_block"] as? Packet {
                if block["type"] as? String == "text" {
                    textBlocks[index] = block["text"] as? String ?? ""
                } else if block["type"] as? String == "tool_use" {
                    tool(block)
                }
            }
            var appended: String?
            if let delta = event["delta"] as? Packet, delta["type"] as? String == "text_delta",
                let value = delta["text"] as? String
            {
                if event["content_block"] == nil { appended = value }
                textBlocks[index, default: ""] += value
                _ = outputTPSTracker.record(value)
            }
            if let text = textBlocks[index], !text.isEmpty {
                put(SessionMessage(id: assistantID + ":text:" + String(index), role: "assistant", text: text),
                    delta: appended)
                receivedAssistantText = true
            }
        default: break
        }
    }

    private func fullAssistant(_ message: Packet) {
        let id = message["id"] as? String ?? UUID().uuidString
        let blocks = message["content"] as? [Packet] ?? []
        for (index, block) in blocks.enumerated() {
            switch block["type"] as? String {
            case "text":
                guard let value = block["text"] as? String, !value.isEmpty else { continue }
                let match = id == assistantID ? textBlocks.keys.sorted().first { textBlocks[$0] == value } : nil
                put(SessionMessage(id: id + ":text:" + String(match ?? index), role: "assistant", text: value))
                receivedAssistantText = true
            case "tool_use": tool(block)
            default: break
            }
        }
    }

    private func tool(_ block: Packet) {
        guard let id = block["id"] as? String, let name = block["name"] as? String else { return }
        let input = block["input"] as? Packet ?? [:]
        var data = applied[id].flatMap { message(at: $0)?.activity } ?? SessionActivity(status: "inProgress")
        if !input.isEmpty { data.context = SessionActivity.tail(Self.format(input)) }
        let label = (input["command"] ?? input["file_path"] ?? input["pattern"] ?? input["description"]) as? String
        let brief = label?.split(whereSeparator: \.isNewline).first.map { String($0.prefix(180)) }
        let title = (name == "Bash" ? "Running" : name) + (brief.map { " " + $0 } ?? "")
        put(SessionMessage(id: id, role: "tool", text: title, activity: data))
    }
    private func toolResults(_ message: Packet) {
        for part in message["content"] as? [Packet] ?? [] where part["type"] as? String == "tool_result" {
            guard let id = part["tool_use_id"] as? String else { continue }
            let original = applied[id].flatMap { self.message(at: $0) }
            var data = original?.activity ?? SessionActivity()
            data.status = part["is_error"] as? Bool == true ? "failed" : "completed"
            if let value = part["content"] as? String {
                data.output = SessionActivity.tail(value)
            } else if let values = part["content"] as? [Packet] {
                data.output = SessionActivity.tail(values.compactMap { $0["text"] as? String }.joined(separator: "\n"))
            }
            var title = original?.text ?? "Tool"
            if title.hasPrefix("Running ") { title = "Ran " + title.dropFirst(8) }
            put(SessionMessage(id: id, role: "tool", text: title, activity: data))
        }
    }
    private func restore(_ row: Packet) {
        guard let message = row["message"] as? Packet else { return }
        if let stamp = row["timestamp"] as? String,
            let date = try? Date(
                stamp,
                strategy: .iso8601
                    .year().month().day().time(includingFractionalSeconds: true).timeZone(separator: .omitted))
        {
            restoreTimestamp = max(restoreTimestamp ?? date, date)
        }
        if row["type"] as? String == "assistant" {
            fullAssistant(message)
            return
        }
        toolResults(message)
        let value =
            message["content"] as? String
            ?? (message["content"] as? [Packet] ?? [])
            .filter { $0["type"] as? String == "text" }.compactMap { $0["text"] as? String }.joined(separator: "\n")
        if !value.isEmpty {
            put(SessionMessage(id: row["uuid"] as? String ?? UUID().uuidString, role: "user", text: value))
        }
    }
    private static func format(_ value: Packet) -> String {
        if value.count == 1, let command = value["command"] as? String { return command }
        guard
            let bytes = try? JSONSerialization.data(
                withJSONObject: value, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
        else { return "" }
        return String(decoding: bytes, as: UTF8.self)
    }
    private func notice(_ message: String) { put(SessionMessage(id: UUID().uuidString, role: "system", text: message)) }
    private func put(_ row: SessionMessage, delta: String? = nil) {
        if row.role == "assistant" { receivedAssistantReply = true }
        if let restoreBuffer {
            if let i = applied[row.id] {
                restoreBuffer.messages[i] = row
            } else {
                applied[row.id] = restoreBuffer.messages.count
                restoreBuffer.messages.append(row)
            }
        } else if let i = applied[row.id] {
            messages[i] = row
            tokenIndex.invalidate(from: i, delta: i == messages.count - 1 ? delta : nil)
        } else {
            applied[row.id] = messages.count
            messages.append(row)
            tokenIndex.invalidate(from: messages.count - 1)
        }
    }
    private nonisolated static func readLines(_ file: FileHandle, stream: Bool = false, consume: (Packet) -> Void) {
        var pending = Data()
        while true {
            let bytes = stream ? file.availableData : try? file.read(upToCount: 64 * 1024)
            guard let data = bytes, !data.isEmpty else { break }
            pending.append(data)
            var cursor = pending.startIndex
            while let nl = pending[cursor...].firstIndex(of: 10) {
                if let row = try? JSONSerialization.jsonObject(with: pending[cursor..<nl]) as? Packet { consume(row) }
                cursor = pending.index(after: nl)
            }
            pending.removeSubrange(pending.startIndex..<cursor)
        }
        if !pending.isEmpty, let row = try? JSONSerialization.jsonObject(with: pending) as? Packet { consume(row) }
    }
}

private final class ClaudeDiagnostic: @unchecked Sendable {
    private let lock = NSLock()
    private var tail = Data()
    func append(_ bytes: Data) {
        lock.lock()
        defer { lock.unlock() }
        tail.append(bytes.suffix(8192))
        if tail.count > 8192 { tail.removeFirst(tail.count - 8192) }
    }
    var text: String {
        lock.lock()
        defer { lock.unlock() }
        return String(decoding: tail, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
