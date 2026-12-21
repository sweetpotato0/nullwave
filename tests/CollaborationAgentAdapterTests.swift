import Foundation

@main
enum CollaborationAgentAdapterTests {
    private struct Failure: Error, CustomStringConvertible {
        let description: String
    }

    private static func awaitGate(_ gate: CollaborationStartContinuationGate) async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            gate.install(continuation)
        }
    }

    @MainActor
    static func main() async throws {
        let cancelledBeforeInstall = CollaborationStartContinuationGate()
        cancelledBeforeInstall.resolve(.failure(CancellationError()))
        do {
            try await awaitGate(cancelledBeforeInstall)
            throw Failure(description: "Cancellation before continuation installation was lost")
        } catch is CancellationError {}

        let cancelledAfterInstall = CollaborationStartContinuationGate()
        let waiting = Task { try await awaitGate(cancelledAfterInstall) }
        await Task.yield()
        cancelledAfterInstall.resolve(.failure(CancellationError()))
        cancelledAfterInstall.resolve(.success(()))
        do {
            try await waiting.value
            throw Failure(description: "Cancellation after continuation installation was lost")
        } catch is CancellationError {}

        let completed = CollaborationStartContinuationGate()
        completed.resolve(.success(()))
        try await awaitGate(completed)

        guard let namespace = CodexTUIToolRuntime.dynamicTools.first,
              let tools = namespace["tools"] as? [[String: Any]] else {
            throw Failure(description: "Codex collaboration tools are unavailable")
        }
        let names = Set(tools.compactMap { $0["name"] as? String })
        guard names.contains("review_collaboration_artifact"),
              names.contains("revise_collaboration_artifact"),
              names.contains("respond_collaboration_message"),
              names.contains("ack_collaboration_message") else {
            throw Failure(description: "Independent reviews and linked message replies must be available")
        }
        guard let submit = tools.first(where: { $0["name"] as? String == "submit_collaboration_artifact" }),
              let schema = submit["inputSchema"] as? [String: Any],
              let properties = schema["properties"] as? [String: Any],
              properties["targetTaskId"] != nil else {
            throw Failure(description: "Review agents need a scoped parent task target for their report")
        }
        guard let revise = tools.first(where: { $0["name"] as? String == "revise_collaboration_artifact" }),
              let revisionSchema = revise["inputSchema"] as? [String: Any],
              let revisionProperties = revisionSchema["properties"] as? [String: Any],
              revisionProperties["expectedVersion"] != nil,
              revisionProperties["artifactId"] != nil else {
            throw Failure(description: "Artifact revisions must target an existing versioned artifact")
        }
        let adapter = CollaborationAgentAdapter()
        let existingArtifact: JSONValue = .object([
            "artifactType": .string("code_change"),
            "status": .string("pending_review")
        ])
        guard adapter.hasArtifact(ofType: "code_change", in: [existingArtifact]),
              !adapter.hasArtifact(ofType: "test_report", in: [existingArtifact]) else {
            throw Failure(description: "Automatic delivery must skip artifact types already submitted by the Agent")
        }
        let configuredAgent = CollaborationAgent(
            id: "agent-security",
            workspaceID: "workspace-test",
            role: "安全评审",
            name: "独立审查员",
            capability: "检查权限边界和输入验证",
            status: "idle",
            policy: [:],
            createdAt: "2026-12-21T00:00:00Z"
        )
        let identity = adapter.identityInstruction(for: configuredAgent)
        guard identity.contains(configuredAgent.name.debugDescription),
              identity.contains(configuredAgent.capability.debugDescription),
              identity.contains("不得更改当前任务目标") else {
            throw Failure(description: "Agent name and capability must guide its role within fixed task and permission boundaries")
        }
        print("PASS cancellation races, independent review tools, role instructions, and duplicate artifact suppression")
    }
}
