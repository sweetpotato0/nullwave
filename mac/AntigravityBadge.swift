import Foundation

struct AntigravityBadge {
    let sessionID: String?
    let metrics: SessionBadgeMetrics
    let phase: SessionPhase
    let status: String?

    init?(title: String, token: String) {
        let prefix = "NW-AGY:" + token + ":"
        guard title.hasPrefix(prefix), title.utf8.count <= 4096,
              let data = Data(base64Encoded: String(title.dropFirst(prefix.count))),
              let row = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let id = row["id"] as? String, id.isEmpty || UUID(uuidString: id) != nil else { return nil }

        sessionID = id.isEmpty ? nil : id
        var value = SessionBadgeMetrics()
        if !id.isEmpty {
            let model = row["model"] as? [String: Any]
            value.model = model?["id"] as? String ?? model?["display_name"] as? String
            value.effort = model?["effort"] as? String
            let window = row["window"] as? [String: Any] ?? [:]
            value.window = Self.tokens(window["context_window_size"]).flatMap { $0 > 0 ? $0 : nil }
            if let input = Self.tokens(window["total_input_tokens"]), let output = Self.tokens(window["total_output_tokens"]) {
                // These fields belong to context_window. Compaction can reduce them; the title
                // protocol does not provide a lifetime token ledger for the conversation.
                value.reportedContextUsed = input + output
            }
            if let pct = window["used_percentage"] as? Double, (0...100).contains(pct) {
                value.reportedContextFraction = pct / 100
            }
            if let last = row["last"] as? [String: Any],
               let input = Self.tokens(last["input_tokens"]), let output = Self.tokens(last["output_tokens"]) {
                let read = Self.tokens(last["cache_read_input_tokens"])
                let write = Self.tokens(last["cache_creation_input_tokens"])
                let allInput = input + (read ?? 0) + (write ?? 0)
                var record = ["inputTokens": allInput, "outputTokens": output, "totalTokens": allInput + output]
                record["cachedInputTokens"] = read
                record["cacheWriteInputTokens"] = write
                value.last = SessionUsage(record)
            }
            if let usd = row["usd"] as? Double, usd.isFinite, usd >= 0 {
                value.cost.add(usd)
                value.reportedCost = true
            }
        }
        metrics = value
        if row["waiting"] as? Bool == true { (phase, status) = (.waiting, "等待授权"); return }
        switch row["state"] as? String {
        case "idle": (phase, status) = (.ready, "就绪")
        case "working", "tool_use": (phase, status) = (.running, "执行中")
        case "reviewing": (phase, status) = (.waiting, "等待审阅")
        case "authenticating": (phase, status) = (.waiting, "等待登录")
        case "initializing": (phase, status) = (.connecting, "连接中")
        case "error": (phase, status) = (.failed, "执行出错")
        default: (phase, status) = (.ready, nil)
        }
    }

    private static func tokens(_ value: Any?) -> Int? {
        (value as? Int).flatMap { (0...1_000_000_000_000_000).contains($0) ? $0 : nil }
    }
}
