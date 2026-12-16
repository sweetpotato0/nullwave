import Foundation

@main enum CodexTUIEventPresentationTests {
    static func main() {
        warningKeepsActionableDetails()
        mcpLoginCompletionIsSessionGlobal()
        modelRerouteHasStableIdentity()
        hookCompletionUpdatesStartedEvent()
        print("Codex TUI event presentation tests passed")
    }

    private static func warningKeepsActionableDetails() {
        let event = CodexTUIEventPresentation.event(method: "configWarning", params: [
            "summary": "Unknown setting",
            "path": "/tmp/config.toml",
            "range": ["start": ["line": 8, "column": 4]],
        ])
        precondition(event?.role == "warning")
        precondition(event?.text.contains("Unknown setting") == true)
        precondition(event?.text.contains("/tmp/config.toml") == true)
        precondition(event?.text.contains("Line 8, column 4") == true)
    }

    private static func mcpLoginCompletionIsSessionGlobal() {
        precondition(CodexTUIEventPresentation.isSessionGlobalNotification("mcpServer/oauthLogin/completed"))
    }

    private static func modelRerouteHasStableIdentity() {
        let params: [String: Any] = [
            "fromModel": "gpt-old",
            "toModel": "gpt-new",
            "reason": "highRiskCyberActivity",
            "turnId": "turn-1",
        ]
        let first = CodexTUIEventPresentation.event(method: "model/rerouted", params: params)
        let second = CodexTUIEventPresentation.event(method: "model/rerouted", params: params)
        precondition(first?.id == second?.id)
        precondition(first?.text.contains("gpt-old → gpt-new") == true)
    }

    private static func hookCompletionUpdatesStartedEvent() {
        let base: [String: Any] = [
            "run": [
                "id": "hook-1",
                "eventName": "preToolUse",
                "status": "running",
                "entries": [[String: String]](),
            ],
        ]
        let started = CodexTUIEventPresentation.event(method: "hook/started", params: base)
        var completed = base
        completed["run"] = [
            "id": "hook-1",
            "eventName": "preToolUse",
            "status": "completed",
            "statusMessage": "Policy passed",
            "entries": [["kind": "feedback", "text": "Command allowed"]],
        ] as [String: Any]
        let finished = CodexTUIEventPresentation.event(method: "hook/completed", params: completed)
        precondition(started?.id == finished?.id)
        precondition(finished?.text.contains("Completed") == true)
        precondition(finished?.text.contains("Command allowed") == true)
    }
}
