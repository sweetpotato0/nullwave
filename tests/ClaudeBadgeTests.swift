import Foundation

enum ClaudeBadgeTests {
    @MainActor static func run() async throws {
        let model = "claude-opus-4-8"
        let usage = ["input_tokens": 10, "cache_read_input_tokens": 5, "cache_creation_input_tokens": 4, "output_tokens": 1]
        let message: [String: Any] = ["id": "msg-first", "model": model, "usage": usage]
        var ledger = ClaudeUsageLedger()
        ledger.beginTurn(at: Date(timeIntervalSince1970: 12))
        ledger.consume(["type": "system", "subtype": "init", "model": model, "effort": "high"])
        ledger.consume(["type": "stream_event", "event": ["type": "message_start", "message": message]])
        let row: [String: Any] = ["type": "assistant", "message": message]
        ledger.consume(row)
        ledger.consume(["type": "stream_event", "event": ["type": "message_delta", "usage": ["output_tokens": 7]]])
        ledger.consume(row)
        ledger.consume(["type": "assistant", "parent_tool_use_id": "tool-x", "message": ["id": "child", "model": "other", "usage": usage]])
        ledger.consume(["type": "assistant", "message": ["id": "error", "model": "<synthetic>", "usage": usage]])
        ledger.consume(["type": "cost-state", "totalCostUSD": 0, "modelUsage": [:]])
        var numbers = ledger.badgeMetrics(customPricing: Data())
        precondition(numbers.total == 26 && numbers.last?.input == 19 && numbers.last?.output == 7)
        precondition(numbers.model == model && numbers.effort == "high" && !numbers.reportedCost)
        precondition(abs(numbers.cost.usd - (50 + 2.5 + 25 + 175) / 1_000_000) < 1e-12)

        let result: [String: Any] = ["type": "result", "total_cost_usd": 0.017,
                                     "modelUsage": [model: ["inputTokens": 10, "cacheReadInputTokens": 5, "cacheCreationInputTokens": 4,
                                                           "outputTokens": 9, "contextWindow": 200000]]]
        ledger.consume(result)
        ledger.consume(result)
        numbers = ledger.badgeMetrics(customPricing: Data())
        precondition(numbers.total == 28 && numbers.window == 200000 && numbers.reportedCost && numbers.cost.usd == 0.017)
        let relayedReportedCost = ledger.badgeMetrics(customPricing: Data(), sub2APIMultiplier: 2.5)
        precondition(relayedReportedCost.cost.usd == 0.0425 && relayedReportedCost.sub2APIMultiplier == 2.5)
        precondition(relayedReportedCost.costSourceTitle == "花费 · 中转估算")

        ledger.beginTurn(at: Date())
        ledger.consume(["type": "assistant", "message": ["id": "msg-next", "model": model, "usage": ["input_tokens": 3, "output_tokens": 2]]])
        ledger.consume(["type": "cost-state", "totalCostUSD": 0.017, "modelUsage": result["modelUsage"]!])
        numbers = ledger.badgeMetrics(customPricing: Data())
        precondition(numbers.total == 33 && !numbers.reportedCost && numbers.cost.usd > 0.017)
        let relayedEstimate = ledger.badgeMetrics(customPricing: Data(), sub2APIMultiplier: 2.5)
        precondition(abs(relayedEstimate.cost.usd - numbers.cost.usd * 2.5) < 1e-12)
        ledger.consume(["type": "result", "subtype": "error_during_execution", "is_error": true, "total_cost_usd": 0,
                        "modelUsage": [:], "usage": ["input_tokens": 0, "output_tokens": 0]])
        precondition(ledger.badgeMetrics(customPricing: Data()).total == 33)
        let noModelUsage: [String: Any] = ["type": "result", "usage": ["input_tokens": 3, "output_tokens": 8], "total_cost_usd": 0.019]
        ledger.consume(noModelUsage)
        ledger.consume(noModelUsage)
        numbers = ledger.badgeMetrics(customPricing: Data())
        precondition(numbers.total == 39 && numbers.cost.usd == 0.019 && numbers.reportedCost)

        var customOnly = ClaudeUsageLedger()
        customOnly.consume(["type": "assistant", "message": ["id": "custom", "model": "local-proxy", "usage": usage]])
        precondition(customOnly.badgeMetrics(customPricing: Data()).cost.missing)
        let customPricing = try JSONEncoder().encode(["local-proxy": ModelRate(1, 2, 0.1, 1.5)])
        let estimated = customOnly.badgeMetrics(customPricing: customPricing)
        precondition(!estimated.cost.missing && abs(estimated.cost.usd - 18.5e-6) < 1e-12)
        let customRelayRate = customOnly.badgeMetrics(customPricing: customPricing, sub2APIMultiplier: 7)
        precondition(customRelayRate.cost.usd == estimated.cost.usd && customRelayRate.sub2APIMultiplier == 7)

        var mixed = ClaudeUsageLedger()
        mixed.consume(row)
        mixed.consume(["type": "assistant", "message": ["id": "msg-haiku", "model": "claude-haiku-4-5",
                                                        "usage": ["input_tokens": 30, "output_tokens": 2]]])
        mixed.consume(row)
        let afterSwitch = mixed.badgeMetrics(customPricing: Data())
        precondition(afterSwitch.model == "claude-haiku-4-5" && afterSwitch.total == 52 && afterSwitch.last?.input == 30)
        precondition(abs(afterSwitch.cost.usd - (50 + 2.5 + 25 + 25 + 30 + 10) / 1_000_000) < 1e-12)

        let base = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let dir = base.appendingPathComponent("projects/sample")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: base) }
        let id = UUID().uuidString.lowercased()
        let otherID = UUID().uuidString.lowercased()
        let actual: [String: Any] = ["type": "assistant", "sessionId": id, "cwd": base.path, "message": message,
                                     "timestamp": "2026-05-02T12:00:00.000Z"]
        let cost: [String: Any] = ["type": "cost-state", "sessionId": id, "modelUsage": result["modelUsage"]!, "totalCostUSD": 0.024]
        let rows = [actual, actual,
                    actual.merging(["isSidechain": true, "message": ["id": "other", "model": "other", "usage": usage]]) { $1 },
                    actual.merging(["sessionId": otherID, "message": ["id": "bad", "model": "bad", "usage": usage]]) { $1 },
                    cost, cost.merging(["sessionId": otherID, "totalCostUSD": 999]) { $1 }]
        var log = Data()
        for item in rows { log.append(try JSONSerialization.data(withJSONObject: item)); log.append(10) }
        try log.write(to: dir.appendingPathComponent(id + ".jsonl"))
        let oldDirectory = ProcessInfo.processInfo.environment["CLAUDE_CONFIG_DIR"]
        setenv("CLAUDE_CONFIG_DIR", base.path, 1)
        defer {
            if let oldDirectory { setenv("CLAUDE_CONFIG_DIR", oldDirectory, 1) }
            else { unsetenv("CLAUDE_CONFIG_DIR") }
        }
        let restored = ClaudeSession(projectURL: base, resumeID: id)
        let wrongProject = ClaudeSession(projectURL: dir, resumeID: id)
        let timeout = Date().addingTimeInterval(5)
        while restored.loading || wrongProject.loading {
            precondition(Date() < timeout, "history did not load")
            try await Task.sleep(nanoseconds: 5_000_000)
        }
        numbers = restored.badgeMetrics(customPricing: Data())
        precondition(numbers.started != nil && numbers.model == model && numbers.effort == nil)
        precondition(numbers.total == 28 && numbers.cost.usd == 0.024 && numbers.reportedCost)
        precondition(wrongProject.badgeMetrics(customPricing: Data()).total == nil)
        restored.close()
        wrongProject.close()
        print("PASS Claude history scoping, repeated blocks, partial stream, resumed totals, cache pricing and crash recovery")
    }
}
