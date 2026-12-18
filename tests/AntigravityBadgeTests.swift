import Foundation

enum AntigravityBadgeTests {
    static func run() throws {
        let sessionID = "01234567-89ab-7cde-8fab-abcdef123456"
        let savedTerminalJSON = Data("""
            {"id":"21234567-89ab-7cde-8fab-abcdef123456","tool":"antigravity","name":null,"antigravitySessionID":"\(sessionID)"}
            """.utf8)
        let restoredTerminal = try JSONDecoder().decode(SavedTerminal.self, from: savedTerminalJSON)
        let restoredJSON = try JSONSerialization.jsonObject(with: JSONEncoder().encode(restoredTerminal)) as! [String: Any]
        precondition(restoredJSON["antigravitySessionID"] as? String == sessionID,
                     "Saved Antigravity terminals must retain their conversation ID across app launches")

        let token = "private-test-nonce"
        func title(_ data: [String: Any]) throws -> String {
            "NW-AGY:" + token + ":" + (try JSONSerialization.data(withJSONObject: data)).base64EncodedString()
        }
        let payload: [String: Any] = [
            "id": UUID().uuidString, "state": "working", "model": ["id": "agent-model", "effort": "medium"],
            "window": ["total_input_tokens": 300, "total_output_tokens": 100, "context_window_size": 9000, "used_percentage": 3.5],
            "last": ["input_tokens": 70, "output_tokens": 8, "cache_read_input_tokens": 100, "cache_creation_input_tokens": 5],
            "usd": 0.02
        ]
        let content = try title(payload)
        let summary = AntigravityBadge(title: content, token: token)!
        precondition(summary.sessionID == payload["id"] as? String,
                     "Antigravity badge parsing must retain the conversation ID for the session row")
        precondition(summary.metrics.model == "agent-model" && summary.metrics.effort == "medium" && summary.phase == .running)
        precondition(summary.metrics.total == nil && summary.metrics.reportedContextUsed == 400)
        precondition(summary.metrics.window == 9000 && summary.metrics.last?.input == 175)
        precondition(summary.metrics.reportedContextFraction == 0.035 && summary.metrics.last?.output == 8)
        precondition(summary.metrics.reportedCost && summary.metrics.cost.usd == 0.02)
        let empty = try title(payload.merging(["id": "", "state": "authenticating"]) { $1 })
        let welcome = AntigravityBadge(title: empty, token: token)!
        precondition(welcome.sessionID == nil, "A welcome screen must not retain a previous conversation ID")
        precondition(welcome.phase == .waiting && welcome.metrics.model == nil && welcome.metrics.total == nil)
        precondition(AntigravityBadge(title: content, token: "another-process") == nil)
        let malformed = try title(["id": "not-an-id"])
        precondition(AntigravityBadge(title: malformed, token: token) == nil)
        precondition(ToolTerminal.programStatus("state=blocked:app=grok:kind=auth", app: "grok")?.0 == .waiting)
        precondition(ToolTerminal.programStatus("state=done:app=grok:id=subagent", app: "grok") == nil)
        precondition(ToolTerminal.programStatus("state=error:app=codex", app: "grok") == nil)
        print("PASS Antigravity conversation isolation, session counters, context, states and Grok program reports")
    }
}
