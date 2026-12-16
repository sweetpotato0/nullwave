import SwiftUI

@main
enum TranscriptWorkTests {
    @MainActor static func main() {
        func command(_ id: String, turn: String) -> SessionMessage {
            let info = CommandExecutionInfo(item: ["command": "swift build"], turn: turn, previous: nil)
            var activity = SessionActivity()
            activity.command = info
            activity.groupTurn = turn
            activity.status = "completed"
            return SessionMessage(id: id, role: "tool", text: "Ran swift build", activity: activity)
        }

        func fileChange(_ id: String, turn: String) -> SessionMessage {
            var activity = SessionActivity()
            activity.fileChanges = [FileChangeReference(change: ["path": "Sources/App.swift"])!]
            activity.groupTurn = turn
            activity.status = "completed"
            return SessionMessage(id: id, role: "tool", text: "Changed Sources/App.swift", activity: activity)
        }

        let first = command("command-1", turn: "turn-1")
        let change = fileChange("change-1", turn: "turn-1")
        let second = command("command-2", turn: "turn-1")
        let grouped = TranscriptRow.project([first, change, second])
        precondition(grouped.count == 1)
        guard case .work(let work) = grouped[0] else { preconditionFailure("Expected one combined work row") }
        precondition(work.map(\.id) == ["command-1", "change-1", "command-2"])
        precondition(grouped[0].messageCount == 3 && grouped[0].id == "command-1")

        let nextTurn = command("command-3", turn: "turn-2")
        let byTurn = TranscriptRow.project([first, change, nextTurn])
        precondition(byTurn.count == 2)
        guard case .work(let firstTurn) = byTurn[0], case .work(let secondTurn) = byTurn[1] else {
            preconditionFailure("Expected work rows to retain turn boundaries")
        }
        precondition(firstTurn.map(\.id) == ["command-1", "change-1"])
        precondition(secondTurn.map(\.id) == ["command-3"])

        let replyMessage = SessionMessage(id: "reply", role: "assistant", text: "完成")
        let interrupted = TranscriptRow.project([first, change, replyMessage, second])
        precondition(interrupted.count == 3)
        guard case .work(let beforeReply) = interrupted[0], case .message(let reply) = interrupted[1],
              case .work(let afterReply) = interrupted[2] else {
            preconditionFailure("Expected a normal message to interrupt work grouping")
        }
        precondition(beforeReply.map(\.id) == ["command-1", "change-1"] && reply.id == "reply")
        precondition(afterReply.map(\.id) == ["command-2"])
        print("PASS adjacent commands and file changes group in order and retain boundaries")

        func item(_ id: String, _ type: String, _ fields: [String: Any] = [:]) -> SessionMessage {
            var data = fields
            data["id"] = id
            data["type"] = type
            return Session.project(data, turn: "turn-1", directory: nil)!
        }
        let search = item("search", "webSearch", ["query": "SwiftUI"])
        let read = item("read", "commandExecution", [
            "command": "cat App.swift", "commandActions": [["type": "read", "path": "Sources/App.swift"]]
        ])
        let tool = item("mcp", "mcpToolCall", ["server": "example", "tool": "lookup"])
        let image = SessionMessage(id: "image", role: "tool", text: "已查看图像",
                                   images: [.fileID("image-1")], imageViewTurn: "turn-1")
        let secondImage = SessionMessage(id: "image-2", role: "tool", text: "已查看图像",
                                         images: [.fileID("image-2")], imageViewTurn: "turn-1")
        let agent = item("agent", "subAgentActivity", ["agentThreadId": "child", "kind": "completed"])
        let activeAgent = item("active-agent", "subAgentActivity", ["agentThreadId": "child", "kind": "started"])
        precondition(activeAgent.activity?.status == "inProgress")
        let interactedAgent = item("interacted-agent", "subAgentActivity", ["agentThreadId": "child", "kind": "interacted"])
        let doneAgent = item("done-agent", "subAgentActivity", ["agentThreadId": "child", "kind": "completed"])
        let otherActiveAgent = item("other-active-agent", "subAgentActivity", ["agentThreadId": "other", "kind": "started"])
        precondition(!WorkSummary([activeAgent, interactedAgent, doneAgent]).running)
        precondition(WorkSummary([activeAgent, interactedAgent, doneAgent]).title == "子代理已完成")
        precondition(WorkSummary([doneAgent, otherActiveAgent]).running)
        let finishedCollab = item("finished-collab", "collabAgentToolCall", [
            "status": "inProgress", "agentsStates": ["child": ["status": "completed"]]
        ])
        precondition(!WorkSummary([finishedCollab]).running)
        let operations = [search, first, read, tool, image, secondImage, change, agent,
                          item("tool", "dynamicToolCall"), item("compact", "contextCompaction")]
        let mixed = TranscriptRow.project(operations)
        precondition(mixed.count == 1 && mixed[0].id == search.id && mixed[0].messageCount == operations.count)
        guard case .work(let details) = mixed[0] else { preconditionFailure("Expected a single operations group") }
        precondition(details == operations)
        precondition(WorkSummary(details).title == "执行了 10 项操作")
        precondition(WorkSummary([first, second]).title == "运行了命令")
        precondition(WorkSummary([search]).title == "已搜索网页")
        precondition(WorkSummary([tool]).title == "执行了 1 项操作")
        precondition(WorkSummary([image, secondImage]).title == "已查看 2 张图像")
        print("PASS searches, commands, tools, images, edits and agent activity share one ordered disclosure")

        var activeRead = read, activeSearch = search
        activeRead.activity?.status = "inProgress"
        activeSearch.activity?.status = "inProgress"
        let busy = WorkSummary([activeRead, activeSearch, second])
        precondition(busy.running && busy.title == "正在搜索网页“SwiftUI”")
        let stillReading = WorkSummary([activeRead, search, second])
        precondition(stillReading.running && stillReading.title == "正在读取 App.swift")
        precondition(WorkSummary([activeAgent]).running && WorkSummary([activeAgent]).title == "正在调用子代理")
        let failure = item("failure", "dynamicToolCall", ["status": "failed"])
        precondition(WorkSummary([failure, activeSearch]).failed && !WorkSummary([failure, search]).running)
        print("PASS collapsed status follows the latest active operation and retains failures")

        var approval = change
        approval.activity?.approvalBoundary = true
        for boundary in [replyMessage, approval, item("declined", "commandExecution", ["status": "declined"]),
                         item("generated", "imageGeneration", ["fileId": "generated"]),
                         item("question", "userMessage", ["content": [["type": "text", "text": "继续"]]])] {
            let rows = TranscriptRow.project([first, search, boundary, tool, second])
            precondition(rows.map(\.messageCount) == [2, 1, 2])
            guard case .message(let visible) = rows[1], visible == boundary else {
                preconditionFailure("The boundary must remain visible: \(boundary.id)")
            }
        }
        let manual = item("manual", "commandExecution", ["source": "userShell"])
        let groupedManual = TranscriptRow.project([first, manual, second])
        precondition(groupedManual.count == 1 && groupedManual[0].messageCount == 3)

        let startedAt = Date(timeIntervalSince1970: 1_700_000_000)
        let started = SessionActivity.message([
            "type": "commandExecution", "command": "swift build", "status": "inProgress",
            "startedAtMs": Int64(startedAt.timeIntervalSince1970 * 1_000)
        ], key: "timed", turn: "turn-1")!
        let completedAt = startedAt.addingTimeInterval(12)
        let completed = SessionActivity.message([
            "type": "commandExecution", "command": "swift build", "status": "completed",
            "startedAtMs": Int64(startedAt.timeIntervalSince1970 * 1_000),
            "completedAtMs": Int64(completedAt.timeIntervalSince1970 * 1_000)
        ], key: "timed", previous: started.activity, turn: "turn-1")!
        precondition(completed.activity?.startedAt == startedAt && completed.activity?.completedAt == completedAt)
        print("PASS approvals and generated images remain visible, while adjacent manual commands group")
    }
}
