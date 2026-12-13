import Foundation
import SQLite3
import CryptoKit

enum TerminalTurnState {
    case ready, working, waiting, completed, interrupted, failed

    var display: (SessionPhase, String) {
        switch self {
        case .ready: return (.ready, "就绪")
        case .working: return (.running, "执行中")
        case .waiting: return (.waiting, "等待输入")
        case .completed: return (.ready, "已完成")
        case .interrupted: return (.ready, "已中断")
        case .failed: return (.failed, "执行出错")
        }
    }

    static func claude(_ event: String?) -> Self? {
        switch event {
        case "SessionStart", "Notification": return .ready
        case "UserPromptSubmit", "PostToolUse", "PostToolUseFailure": return .working
        case "PermissionRequest", "PreToolUse": return .waiting
        case "Stop": return .completed
        case "StopFailure": return .failed
        default: return nil
        }
    }
}

struct TerminalBadgeReport {
    enum DataSource {
        case codex(SessionThread, Int?, String?, LogSummary?)
        case claude(ClaudeUsageLedger)
        case kimi(SessionBadgeMetrics)
    }

    let version: String
    let source: DataSource
    var turn: (state: TerminalTurnState, timestamp: Date)?

    func currentTurn(processStarted: Date?, isRunning: Bool) -> TerminalTurnState? {
        guard isRunning, let processStarted, let turn, turn.timestamp >= processStarted else { return nil }
        return turn.state
    }

    func metrics(custom: Data, sub2APIMultiplier: Double? = nil) -> SessionBadgeMetrics {
        switch source {
        case .claude(let ledger):
            return ledger.badgeMetrics(customPricing: custom, sub2APIMultiplier: sub2APIMultiplier)
        case .kimi(let metrics): return metrics
        case .codex(let thread, let indexedTotal, let effort, let log):
            var metrics = SessionBadgeMetrics()
            metrics.model = log?.latestModel ?? thread.model
            metrics.effort = log?.latestEffort ?? effort
            metrics.total = [indexedTotal, log?.totalUsage?.total].compactMap { $0 }.max()
            metrics.started = thread.createdAt
            if (log?.totalUsage?.total ?? 0) >= (indexedTotal ?? 0) {
                metrics.last = log?.lastUsage
                metrics.reportedContextUsed = metrics.last?.total
                metrics.window = log?.contextWindow
            }
            let pricing = OnePricing(custom: custom)
            var priced = 0
            for (key, meter) in log?.usage ?? [:] {
                priced += meter.total
                metrics.cost.add(pricing.estimate(meter, model: key.model))
            }
            if priced != metrics.total { metrics.cost.missing = true }
            return metrics
        }
    }
}

actor TerminalBadgeReader {
    private let codexHome: URL
    private let claudeProjects: URL
    private let kimiCodeHome: URL
    private let kimiHome: URL
    private var transcript: URL?
    var kimiActivityFile: URL? { transcript.flatMap { FileManager.default.fileExists(atPath: $0.path) ? $0 : nil } }
    private var inode: UInt64?
    private var offset: UInt64 = 0
    private var modified: Date?
    private var partial = Data()
    private var skipLine = false
    private var verifiedClaude = false
    private var ledger = ClaudeUsageLedger()
    private var kimi = KimiWireUsage()
    private var kimiLogStamp: Date?
    private var version: UInt64 = 0

    init(environment: [String: String] = ProcessInfo.processInfo.environment, home: URL = FileManager.default.homeDirectoryForCurrentUser) {
        func directory(_ variable: String, _ fallback: String) -> URL {
            environment[variable].map { URL(fileURLWithPath: $0, isDirectory: true) } ?? home.appendingPathComponent(fallback)
        }
        codexHome = directory("CODEX_HOME", ".codex")
        claudeProjects = directory("CLAUDE_CONFIG_DIR", ".claude").appendingPathComponent("projects")
        kimiCodeHome = directory("KIMI_CODE_HOME", ".kimi-code")
        kimiHome = directory("KIMI_SHARE_DIR", ".kimi")
    }

    /// Codex's TUI currently abbreviates the session-id title field to 29 UUID characters and "...".
    /// Accept only the explicit identity field, never an arbitrary UUID in a project or session title.
    nonisolated static func codexIdentity(in title: String) -> String? {
        let first = (title.components(separatedBy: " | ").first ?? "").lowercased()
        if let uuid = UUID(uuidString: first), first == uuid.uuidString.lowercased() { return first }
        guard first.count == 32, first.hasSuffix("...") else { return nil }
        let prefix = String(first.dropLast(3))
        guard UUID(uuidString: prefix + "0000000") != nil else { return nil }
        if let last = title.components(separatedBy: " | ").dropFirst().first?.lowercased(),
           let uuid = UUID(uuidString: last), last.hasPrefix(prefix) { return uuid.uuidString.lowercased() }
        return prefix
    }

    func resolveCodexThreadID(prefix: String, project: URL) -> String? {
        let files = (try? FileManager.default.contentsOfDirectory(at: codexHome, includingPropertiesForKeys: nil)) ?? []
        let databases = files.filter {
            $0.lastPathComponent.range(of: #"^state_[0-9]+\.sqlite$"#, options: .regularExpression) != nil
        }.sorted { $0.lastPathComponent.localizedStandardCompare($1.lastPathComponent) == .orderedDescending }
        guard let database = databases.first else { return nil }
        var db: OpaquePointer?
        guard sqlite3_open_v2(database.path, &db, SQLITE_OPEN_READONLY | SQLITE_OPEN_NOMUTEX, nil) == SQLITE_OK else {
            sqlite3_close(db)
            return nil
        }
        defer { sqlite3_close(db) }

        var statement: OpaquePointer?
        let query = "SELECT id,cwd FROM threads WHERE id GLOB ? LIMIT 2"
        guard sqlite3_prepare_v2(db, query, -1, &statement, nil) == SQLITE_OK else { return nil }
        defer { sqlite3_finalize(statement) }
        let pattern = prefix + "*"
        guard pattern.withCString({
            sqlite3_bind_text(statement, 1, $0, -1, unsafeBitCast(-1, to: sqlite3_destructor_type.self))
        }) == SQLITE_OK,
              sqlite3_step(statement) == SQLITE_ROW,
              let rawID = sqlite3_column_text(statement, 0),
              let rawDirectory = sqlite3_column_text(statement, 1) else { return nil }
        let id = String(cString: rawID).lowercased()
        let cwd = URL(fileURLWithPath: String(cString: rawDirectory), isDirectory: true)
            .standardizedFileURL.resolvingSymlinksInPath()
        guard UUID(uuidString: id) != nil, sqlite3_step(statement) == SQLITE_DONE else { return nil }

        guard isCodexDirectory(cwd, in: project) else { return nil }
        return id
    }

    func latestCodexThreadID(project: URL, in threadIDs: Set<String>) -> String? {
        guard !threadIDs.isEmpty else { return nil }
        let files = (try? FileManager.default.contentsOfDirectory(at: codexHome, includingPropertiesForKeys: nil)) ?? []
        let databases = files.filter {
            $0.lastPathComponent.range(of: #"^state_[0-9]+\.sqlite$"#, options: .regularExpression) != nil
        }.sorted { $0.lastPathComponent.localizedStandardCompare($1.lastPathComponent) == .orderedDescending }
        guard let database = databases.first else { return nil }
        var db: OpaquePointer?
        guard sqlite3_open_v2(database.path, &db, SQLITE_OPEN_READONLY | SQLITE_OPEN_NOMUTEX, nil) == SQLITE_OK else {
            sqlite3_close(db)
            return nil
        }
        defer { sqlite3_close(db) }

        var statement: OpaquePointer?
        let query = "SELECT id,cwd,updated_at FROM threads WHERE source='cli' AND archived=0 ORDER BY updated_at DESC LIMIT 50"
        guard sqlite3_prepare_v2(db, query, -1, &statement, nil) == SQLITE_OK else { return nil }
        defer { sqlite3_finalize(statement) }

        var match: String?
        var newestTimestamp: Int64?
        var hasNewestTie = false
        while sqlite3_step(statement) == SQLITE_ROW {
            guard let rawID = sqlite3_column_text(statement, 0),
                  let rawDirectory = sqlite3_column_text(statement, 1) else { continue }
            let id = String(cString: rawID).lowercased()
            guard threadIDs.contains(id), UUID(uuidString: id) != nil else { continue }
            let cwd = URL(fileURLWithPath: String(cString: rawDirectory), isDirectory: true)
                .standardizedFileURL.resolvingSymlinksInPath()
            guard isCodexDirectory(cwd, in: project) else { continue }
            let timestamp = sqlite3_column_int64(statement, 2)
            if let newestTimestamp {
                if timestamp == newestTimestamp { hasNewestTie = true }
                continue
            }
            match = id
            newestTimestamp = timestamp
        }
        return hasNewestTie ? nil : match
    }

    private func isCodexDirectory(_ directory: URL, in project: URL) -> Bool {
        let projectRoot = project.standardizedFileURL.resolvingSymlinksInPath()
        let worktreeRoots = (try? WorktreeDevelopment.worktreeRoots(in: projectRoot)) ?? []
        return ([projectRoot] + worktreeRoots).contains { WorktreeDevelopment.isWithin(directory, root: $0) }
    }

    func claudeEvent(observer: URL, project: URL, initial: String) -> (id: String, state: TerminalTurnState?)? {
        let file = observer.appendingPathComponent("active.json")
        if !FileManager.default.fileExists(atPath: file.path) { return (initial, nil) }
        guard let data = try? Data(contentsOf: file), data.count <= 16_384,
              let row = try? JSONSerialization.jsonObject(with: data) as? [String: String],
              let id = row["id"].flatMap(UUID.init(uuidString:)), let cwd = row["cwd"],
              URL(fileURLWithPath: cwd).standardizedFileURL.resolvingSymlinksInPath().path == project.path else { return nil }
        return (id.uuidString.lowercased(), .claude(row["event"]))
    }

    func read(tool: WorkbenchTool, id: String, project: URL) async -> TerminalBadgeReport? {
        if tool == .codex { return await codex(prefix: id, project: project) }
        guard tool == .claude || tool == .kimi, UUID(uuidString: id) != nil || tool == .kimi && KimiTerminalReport.validID(id) else { return nil }
        let fm = FileManager.default
        if let transcript, !fm.fileExists(atPath: transcript.path) { self.transcript = nil; inode = nil }
        if transcript == nil || tool == .claude {
            if tool == .kimi, KimiTerminalReport.validID(id) {
                transcript = KimiTerminalReport.transcript(home: kimiCodeHome, id: id, project: project)
            } else if tool == .kimi {
                let digest = Insecure.MD5.hash(data: Data(project.path.utf8)).map { String(format: "%02x", $0) }.joined()
                transcript = kimiHome.appendingPathComponent("sessions/\(digest)/\(id)/wire.jsonl")
            } else {
                let projects = (try? fm.contentsOfDirectory(at: claudeProjects, includingPropertiesForKeys: nil)) ?? []
                let matches = projects.map { $0.appendingPathComponent(id + ".jsonl") }.filter { fm.fileExists(atPath: $0.path) }
                guard matches.count == 1 else { return nil }
                if transcript != matches[0] { inode = nil }
                transcript = matches[0]
            }
        }
        guard let file = transcript, let attrs = try? fm.attributesOfItem(atPath: file.path),
              attrs[.type] as? FileAttributeType == .typeRegular,
              let size = (attrs[.size] as? NSNumber)?.uint64Value else { return nil }
        let identity = (attrs[.systemFileNumber] as? NSNumber)?.uint64Value
        let stamp = attrs[.modificationDate] as? Date
        if inode != identity || size < offset || stamp != modified && size == offset {
            ledger = ClaudeUsageLedger(); kimi = KimiWireUsage(); verifiedClaude = false
            offset = 0; partial.removeAll(); skipLine = false
            version += 1
        }
        modified = stamp
        inode = identity
        if size > offset {
            guard let handle = try? FileHandle(forReadingFrom: file) else { return nil }
            defer { try? handle.close() }
            do {
                try handle.seek(toOffset: offset)
                while offset < size && !Task.isCancelled {
                    guard let chunk = try handle.read(upToCount: Int(min(65_536, size - offset))), !chunk.isEmpty else { break }
                    offset += UInt64(chunk.count)
                    var start = chunk.startIndex
                    while start < chunk.endIndex {
                        let end = chunk[start...].firstIndex(of: 10) ?? chunk.endIndex
                        if !skipLine {
                            if partial.count + end - start <= 2_097_152 { partial.append(chunk[start..<end]) }
                            else { partial.removeAll(); skipLine = true }
                        }
                        if end < chunk.endIndex {
                            if !skipLine, let row = try? JSONSerialization.jsonObject(with: partial) as? [String: Any] {
                                if tool == .kimi { if kimi.consume(row) { version += 1 } }
                                else if row["sessionId"] as? String == id, row["isSidechain"] as? Bool != true, row["isMeta"] as? Bool != true {
                                    if let cwd = row["cwd"] as? String, URL(fileURLWithPath: cwd).standardizedFileURL.resolvingSymlinksInPath().path == project.path {
                                        verifiedClaude = true
                                        if ledger.consume(row) { version += 1 }
                                    } else if verifiedClaude, row["cwd"] == nil, row["type"] as? String == "cost-state", ledger.consume(row) { version += 1 }
                                }
                            }
                            partial.removeAll(keepingCapacity: partial.count < 65536); skipLine = false
                        }
                        start = end + 1
                    }
                }
            } catch { return nil }
        }
        if tool == .kimi, KimiTerminalReport.validID(id) {
            let directory = file.deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            let log = directory.appendingPathComponent("logs/kimi-code.log")
            let stamp = (try? fm.attributesOfItem(atPath: log.path))?[.modificationDate] as? Date
            if let stamp, stamp != kimiLogStamp {
                kimiLogStamp = stamp
                if let request = KimiTerminalReport.lastModelRequest(log: log), kimi.applyRequest(request) { version += 1 }
            }
        }
        guard !Task.isCancelled, tool != .claude || verifiedClaude else { return nil }
        let value: TerminalBadgeReport.DataSource = tool == .claude ? .claude(ledger) : .kimi(kimi.metrics)
        return TerminalBadgeReport(version: String(version), source: value, turn: tool == .kimi ? kimi.turn : nil)
    }

    private func codex(prefix: String, project: URL) async -> TerminalBadgeReport? {
        // Read the CLI's own index by identity. A prefix must resolve uniquely across *all* projects.
        let files = (try? FileManager.default.contentsOfDirectory(at: codexHome, includingPropertiesForKeys: nil)) ?? []
        let databases = files.filter { $0.lastPathComponent.range(of: #"^state_[0-9]+\.sqlite$"#, options: .regularExpression) != nil }
            .sorted { $0.lastPathComponent.localizedStandardCompare($1.lastPathComponent) == .orderedDescending }
        guard let database = databases.first else { return nil }
        var db: OpaquePointer?
        guard sqlite3_open_v2(database.path, &db, SQLITE_OPEN_READONLY | SQLITE_OPEN_NOMUTEX, nil) == SQLITE_OK else {
            sqlite3_close(db); return nil
        }
        defer { sqlite3_close(db) }
        var stmt: OpaquePointer?
        let query = "SELECT id,cwd,rollout_path,model,reasoning_effort,tokens_used,created_at,updated_at FROM threads WHERE id GLOB ? LIMIT 2"
        guard sqlite3_prepare_v2(db, query, -1, &stmt, nil) == SQLITE_OK else { return nil }
        defer { sqlite3_finalize(stmt) }
        let pattern = prefix + "*"
        guard pattern.withCString({ sqlite3_bind_text(stmt, 1, $0, -1, unsafeBitCast(-1, to: sqlite3_destructor_type.self)) }) == SQLITE_OK,
              sqlite3_step(stmt) == SQLITE_ROW else { return nil }
        func string(_ i: Int32) -> String? { sqlite3_column_text(stmt, i).map { String(cString: $0) } }
        func integer(_ i: Int32) -> Int? { sqlite3_column_type(stmt, i) == SQLITE_INTEGER ? Int(exactly: sqlite3_column_int64(stmt, i)) : nil }
        guard let id = string(0), UUID(uuidString: id) != nil, let cwd = string(1),
              URL(fileURLWithPath: cwd).standardizedFileURL.resolvingSymlinksInPath().path == project.path else { return nil }
        let rawPath = string(2), model = string(3), effort = string(4)
        let indexedTotal = integer(5).flatMap { $0 >= 0 ? $0 : nil }
        let started = integer(6).map { Date(timeIntervalSince1970: Double($0)) }
        let updated = integer(7)
        guard sqlite3_step(stmt) == SQLITE_DONE else { return nil }
        let root = codexHome.standardizedFileURL.resolvingSymlinksInPath()
        let path = rawPath.flatMap { path -> String? in
            let url = URL(fileURLWithPath: path).standardizedFileURL.resolvingSymlinksInPath()
            guard url.lastPathComponent.lowercased().hasSuffix(id.lowercased() + ".jsonl"),
                  ["sessions","archived_sessions"].contains(where: { url.pathComponents.starts(with: root.appendingPathComponent($0).pathComponents) })
            else { return nil }
            return url.path
        }
        let thread = SessionThread(id: id, title: "", updatedAt: updated.map { Date(timeIntervalSince1970: Double($0)) },
                                   createdAt: started, rolloutPath: path, model: model)
        let log = await DashboardIndex.shared.read([thread])[id]
        let version = [id, model ?? "", effort ?? "", String(indexedTotal ?? -1), String(updated ?? -1),
                       String(log?.totalUsage?.total ?? -1), log?.latestModel ?? "", log?.latestEffort ?? "",
                       String(log?.contextWindow ?? -1), String(log?.lastUsage?.total ?? -1)].joined(separator: "|")
        return TerminalBadgeReport(version: version, source: .codex(thread, indexedTotal, effort, log))
    }
}

private struct KimiWireUsage {
    var metrics = SessionBadgeMetrics()
    var turn: (state: TerminalTurnState, timestamp: Date)?
    private var perMessage: [String: Int] = [:]
    private var configurationDate = Date.distantPast
    mutating func applyRequest(_ request: (Date, String, String?)) -> Bool {
        guard request.0 >= configurationDate else { return false }
        configurationDate = request.0
        metrics.model = request.1
        if let effort = request.2 { metrics.effort = effort }
        return true
    }
    mutating func consume(_ row: [String: Any]) -> Bool {
        if row["agentId"] as? String == "main" { return consumeKimiCode(row) }
        guard let envelope = row["message"] as? [String: Any], let type = envelope["type"] as? String,
              let payload = envelope["payload"] as? [String: Any] else { return false }
        if metrics.started == nil, let timestamp = row["timestamp"] as? Double { metrics.started = Date(timeIntervalSince1970: timestamp) }
        if let stamp = row["timestamp"] as? Double {
            let state: TerminalTurnState?
            switch type {
            case "TurnBegin": state = .working
            case "TurnEnd": state = .completed
            case "StepInterrupted": state = .interrupted
            default: state = nil
            }
            if let state {
                turn = (state, Date(timeIntervalSince1970: stamp))
                return true
            }
        }
        guard type == "StatusUpdate" else { return false }
        if let window = payload["max_context_tokens"] as? Int, window > 0 { metrics.window = window }
        if let used = payload["context_tokens"] as? Int, used >= 0 { metrics.reportedContextUsed = used }
        if let fraction = payload["context_usage"] as? Double, (0...1).contains(fraction) { metrics.reportedContextFraction = fraction }
        guard let fields = payload["token_usage"] as? [String: Any] else { return payload["max_context_tokens"] != nil || payload["context_tokens"] != nil || payload["context_usage"] != nil }
        func count(_ key: String) -> Int? { (fields[key] as? Int).flatMap { (0...1_000_000_000_000).contains($0) ? $0 : nil } }
        guard let regular = count("input_other"), let output = count("output") else { return false }
        let cached = count("input_cache_read") ?? 0, written = count("input_cache_creation") ?? 0
        let input = regular + cached + written, total = input + output
        metrics.last = SessionUsage(["totalTokens": total, "inputTokens": input, "outputTokens": output,
                                     "cachedInputTokens": cached, "cacheWriteInputTokens": written])
        let id = payload["message_id"] as? String
        let prior = id.flatMap { perMessage[$0] } ?? 0
        metrics.total = (metrics.total ?? 0) - prior + total
        if let id { perMessage[id] = total }
        return true
    }
    /// Kimi Code 2 persists main-agent wire operations separately from child agents.
    /// usage.record is the authoritative accounting operation; step.end repeats that usage.
    private mutating func consumeKimiCode(_ row: [String: Any]) -> Bool {
        guard let kind = row["type"] as? String, let t = row["time"] as? Double else { return false }
        let date = Date(timeIntervalSince1970: t / 1000)
        if metrics.started == nil { metrics.started = date }
        switch kind {
        case "config.update", "profile.bind", "llm.request":
            if kind == "llm.request", row["kind"] as? String != "loop" { return false }
            guard date >= configurationDate else { return false }
            configurationDate = date
            if let model = (row["model"] ?? row["modelAlias"]) as? String {
                metrics.model = model == "__kimi_env_model__" ? nil : model
            }
            if let effort = (row["thinkingEffort"] ?? row["thinkingLevel"]) as? String { metrics.effort = effort }
        case "turn.prompt": turn = (.working, date)
        case "turn.ended":
            switch row["reason"] as? String {
            case "completed": turn = (.completed, date)
            case "interrupted", "cancelled": turn = (.interrupted, date)
            case "error", "failed": turn = (.failed, date)
            default: turn = nil
            }
        case "usage.record":
            guard let usage = row["usage"] as? [String: Any], let inputOther = usage["inputOther"] as? Int,
                  let output = usage["output"] as? Int else { return false }
            let read = (usage["inputCacheRead"] as? Int) ?? 0, written = (usage["inputCacheCreation"] as? Int) ?? 0
            guard [inputOther, output, read, written].allSatisfy({ (0...1_000_000_000_000).contains($0) }) else { return false }
            let input = inputOther + read + written
            let total = input + output
            metrics.total = (metrics.total ?? 0) + total
            if row["usageScope"] as? String == "turn" {
                metrics.last = SessionUsage(["totalTokens": total, "inputTokens": input, "outputTokens": output,
                                             "cachedInputTokens": read, "cacheWriteInputTokens": written])
            }
        default: return false
        }
        return true
    }

}
