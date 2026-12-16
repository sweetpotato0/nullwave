import Foundation

/// Claude repeats one API response across stream events, content blocks and transcript rows.
struct ClaudeUsageLedger {
    typealias Packet = [String: Any]

    private struct Tokens: Equatable {
        var regular = 0
        var cached = 0
        var written = 0
        var hourWrites = 0
        var output = 0
        var total: Int { regular + cached + written + output }

        init() {}

        init?(_ data: Packet, camelCase: Bool = false) {
            func count(_ name: String) -> Int? {
                guard let n = data[name] as? Int, (0...1_000_000_000_000_000).contains(n) else { return nil }
                return n
            }
            let input = count(camelCase ? "inputTokens" : "input_tokens")
            let generated = count(camelCase ? "outputTokens" : "output_tokens")
            let read = count(camelCase ? "cacheReadInputTokens" : "cache_read_input_tokens")
            let write = count(camelCase ? "cacheCreationInputTokens" : "cache_creation_input_tokens")
            guard input != nil || generated != nil || read != nil || write != nil else { return nil }
            regular = input ?? 0
            output = generated ?? 0
            cached = read ?? 0
            written = write ?? 0
            let cache = data["cache_creation"] as? Packet
            hourWrites = min(written, max(0, count("cacheCreationEphemeral1hInputTokens") ?? cache?["ephemeral_1h_input_tokens"] as? Int ?? 0))
        }

        func merging(_ other: Self) -> Self {
            var result = self
            result.regular = max(regular, other.regular)
            result.cached = max(cached, other.cached)
            result.written = max(written, other.written)
            result.hourWrites = max(hourWrites, other.hourWrites)
            result.output = max(output, other.output)
            return result
        }

        static func - (a: Self, b: Self) -> Self {
            var result = Self()
            result.regular = max(0, a.regular - b.regular)
            result.cached = max(0, a.cached - b.cached)
            result.written = max(0, a.written - b.written)
            result.hourWrites = max(0, a.hourWrites - b.hourWrites)
            result.output = max(0, a.output - b.output)
            return result
        }

        static func + (a: Self, b: Self) -> Self {
            var result = Self()
            result.regular = a.regular + b.regular
            result.cached = a.cached + b.cached
            result.written = a.written + b.written
            result.hourWrites = a.hourWrites + b.hourWrites
            result.output = a.output + b.output
            return result
        }

        var sessionUsage: SessionUsage? {
            SessionUsage(["totalTokens": total, "inputTokens": regular + cached + written, "cachedInputTokens": cached,
                          "cacheWriteInputTokens": written, "outputTokens": output])
        }
    }

    private struct Response {
        let model: String
        var tokens: Tokens
    }

    private var responses: [String: Response] = [:]
    private var observed: [String: Tokens] = [:]
    private var streamID: String?
    private var latestID: String?
    private var cumulativeTokens: [String: Tokens] = [:]
    private var observedAtCheckpoint: [String: Tokens] = [:]
    private var turnStart: [String: Tokens] = [:]
    private var totalsAtTurnStart: [String: Tokens] = [:]
    private var reportedUSD: Double?
    private var reportedIncomplete = false
    private var costBaseline: [String: Tokens] = [:]
    private var windows: [String: Int] = [:]
    private(set) var model: String?
    private(set) var effort: String?
    private(set) var started: Date?

    var turnOutputTokens: Int {
        let current = totals()
        return current.reduce(0) { total, entry in
            total + max(0, entry.value.output - (totalsAtTurnStart[entry.key]?.output ?? 0))
        }
    }

    mutating func beginTurn(at date: Date) {
        if started == nil { started = date }
        turnStart = observed
        totalsAtTurnStart = totals()
        streamID = nil
    }

    @discardableResult
    mutating func consume(_ row: Packet) -> Bool {
        guard row["isSidechain"] as? Bool != true, row["isMeta"] as? Bool != true,
              row["parent_tool_use_id"] == nil || row["parent_tool_use_id"] is NSNull else { return false }
        switch row["type"] as? String {
        case "assistant", "user":
            var changed = false
            if started == nil, let timestamp = row["timestamp"] as? String {
                started = (try? Date(timestamp, strategy: .iso8601.time(includingFractionalSeconds: true)))
                    ?? (try? Date(timestamp, strategy: .iso8601))
                changed = started != nil
            }
            guard row["type"] as? String == "assistant", let message = row["message"] as? Packet else { return changed }
            return record(message) || changed
        case "system":
            guard row["subtype"] as? String == "init" else { return false }
            streamID = nil
            let previous = (model, effort)
            if let name = Self.modelName(row) { model = name }
            effort = row["effort"] as? String ?? (row["effort"] as? Packet)?["level"] as? String
            return previous != (model, effort)
        case "stream_event":
            guard let event = row["event"] as? Packet else { return false }
            switch event["type"] as? String {
            case "message_start":
                guard let message = event["message"] as? Packet else { return false }
                streamID = message["id"] as? String
                return record(message)
            case "message_delta":
                guard let id = streamID, let response = responses[id], let usage = event["usage"] as? Packet else { return false }
                return record(["id": id, "model": response.model, "usage": usage])
            default: return false
            }
        case "result", "cost-state":
            return checkpoint(row)
        default: return false
        }
    }

    private static func modelName(_ packet: Packet) -> String? {
        guard let value = packet["model"] as? String, !value.isEmpty, value != "<synthetic>" else { return nil }
        return value
    }

    private mutating func record(_ message: Packet) -> Bool {
        guard let name = Self.modelName(message), let id = message["id"] as? String, !id.isEmpty else { return false }
        let raw = (message["usage"] as? Packet).flatMap { Tokens($0) }
        let prior = responses[id]
        guard prior == nil || prior?.model == name else { return false }
        let old = prior?.tokens ?? Tokens()
        let new = old.merging(raw ?? Tokens())
        let first = prior == nil
        guard first || old != new else { return false }
        responses[id] = Response(model: name, tokens: new)
        if first {
            latestID = id
            model = name
        }
        if raw != nil { observed[name] = (observed[name] ?? Tokens()) + (new - old) }
        return true
    }

    private mutating func checkpoint(_ row: Packet) -> Bool {
        let result = row["type"] as? String == "result"
        var changed = false
        if let unixMS = row["startTime"] as? Double, unixMS > 0 {
            let date = Date(timeIntervalSince1970: unixMS / 1000)
            started = min(started ?? date, date)
            changed = true
        }
        var reported: [String: Tokens] = [:]
        let models = row["modelUsage"] as? [String: Packet] ?? [:]
        for (name, data) in models {
            if let tokens = Tokens(data, camelCase: true) { reported[name] = tokens }
            if let window = data["contextWindow"] as? Int, window > 0 { windows[name] = window; changed = true }
        }
        let usage = (row["usage"] as? Packet).flatMap { Tokens($0) }
        let modelTotal = reported.values.reduce(0) { $0 + $1.total }
        if modelTotal > 0 {
            // modelUsage covers the resumed session, including subagents. Later API deltas extend this snapshot.
            let current = totals()
            if modelTotal >= current.values.reduce(0, { $0 + $1.total }) {
                cumulativeTokens = reported
                observedAtCheckpoint = observed
                changed = true
            }
        } else if result, let usage, usage.total > 0, let model {
            // Older results may provide only top-level usage for this turn. Attribute just the missing
            // tokens when all observed calls used one model; retain observed totals for mixed-model turns.
            let names = observed.keys.filter { observed[$0] != turnStart[$0] }
            if names.count <= 1 {
                let name = names.first ?? model
                var current = totals()
                let reconciled = (current[name] ?? Tokens()).merging((totalsAtTurnStart[name] ?? Tokens()) + usage)
                if reconciled != current[name] {
                    current[name] = reconciled
                    cumulativeTokens = current
                    observedAtCheckpoint = observed
                    changed = true
                }
            }
        }

        let usd = (result ? row["total_cost_usd"] : row["totalCostUSD"]) as? Double
        if let usd, usd.isFinite, usd >= 0, usd >= (reportedUSD ?? 0),
           usd > 0 || modelTotal > 0 || (result && usage?.total == 0 && observed.isEmpty && row["is_error"] as? Bool != true) {
            // A stale persisted cost-state can be appended again after the next API call starts.
            // Preserve the priced token boundary separately from newer observations.
            if !result, modelTotal == 0, usd == reportedUSD { return changed }
            reportedUSD = usd
            reportedIncomplete = row["hasUnknownModelCost"] as? Bool == true || models.values.contains { $0["costBasis"] as? String == "unknown" }
            costBaseline = modelTotal > 0 ? reported : totals()
            changed = true
        }
        return changed
    }

    private func totals() -> [String: Tokens] {
        var result = cumulativeTokens
        for (name, tokens) in observed {
            result[name] = (result[name] ?? Tokens()) + (tokens - (observedAtCheckpoint[name] ?? Tokens()))
        }
        return result
    }

    func badgeMetrics(customPricing: Data, sub2APIMultiplier: Double? = nil) -> SessionBadgeMetrics {
        var metrics = SessionBadgeMetrics()
        metrics.model = model
        metrics.effort = effort
        metrics.started = started
        metrics.window = model.flatMap { windows[$0] }
        metrics.last = latestID.flatMap { responses[$0] }.flatMap { $0.tokens.total > 0 ? $0.tokens.sessionUsage : nil }
        let counts = totals()
        if !counts.isEmpty { metrics.total = counts.values.reduce(0) { $0 + $1.total } }
        let pricing = OnePricing(custom: customPricing)
        let repricesSession = counts.keys.contains { pricing.overrides[$0]?.isValid == true }
        if let usd = reportedUSD, !repricesSession {
            let adjusted = sub2APIMultiplier.map { usd * $0 } ?? usd
            metrics.cost.add(adjusted)
            metrics.cost.missing = reportedIncomplete
            metrics.reportedCost = true
        }
        for (name, total) in counts {
            let tokens = repricesSession ? total : total - (costBaseline[name] ?? Tokens())
            guard tokens.total > 0 else { continue }
            if !repricesSession { metrics.reportedCost = false }
            let custom = pricing.overrides[name].flatMap { $0.isValid ? $0 : nil }
            let rate = pricing.rate(for: name)
            let estimated = rate.map {
                let hourRate = custom == nil ? $0.input * 2 : $0.written
                return (Double(tokens.regular) * $0.input + Double(tokens.cached) * $0.cached
                    + Double(tokens.written - tokens.hourWrites) * $0.written + Double(tokens.hourWrites) * hourRate
                    + Double(tokens.output) * $0.output) / 1_000_000
            }
            let finalRateEstimate = estimated.map { value in
                guard custom == nil, let sub2APIMultiplier else { return value }
                return value * sub2APIMultiplier
            }
            metrics.cost.add(finalRateEstimate)
        }
        metrics.sub2APIMultiplier = sub2APIMultiplier
        return metrics
    }

    // Standard token rates in USD per million, https://platform.claude.com/docs/en/about-claude/pricing
    static func standardRate(_ name: String) -> ModelRate? {
        var parts = name.split(separator: "-").map(String.init)
        if let last = parts.last, last.count == 8, last.allSatisfy(\.isNumber) { parts.removeLast() }
        switch parts.joined(separator: "-") {
        case "claude-opus-4-5", "claude-opus-4-6", "claude-opus-4-7", "claude-opus-4-8", "claude-opus-5":
            return ModelRate(5, 25, 0.5, 6.25)
        case "claude-opus-4", "claude-opus-4-1": return ModelRate(15, 75, 1.5, 18.75)
        case "claude-sonnet-4", "claude-sonnet-4-5", "claude-sonnet-4-6": return ModelRate(3, 15, 0.3, 3.75)
        case "claude-haiku-4-5": return ModelRate(1, 5, 0.1, 1.25)
        case "claude-sonnet-5": return ModelRate(2, 10, 0.2, 2.5)
        case "claude-sonnet-5-5": return ModelRate(2, 10, 0.1, 2.5)
        case "claude-opus-5-5": return ModelRate(4, 20, 0.2, 5)
        default: return nil
        }
    }
}
