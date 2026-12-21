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
        let diffChange = FileChangeReference(change: [
            "path": "Sources/Changed.swift",
            "kind": ["type": "update"],
            "diff": "--- a/Sources/Changed.swift\n+++ b/Sources/Changed.swift\n@@ -1 +1,2 @@\n-old\n+new\n+extra"
        ])!
        precondition(diffChange.operation == .modified && diffChange.additions == 2 && diffChange.deletions == 1)
        let addedChange = FileChangeReference(change: ["path": "Sources/New.swift", "kind": ["type": "add"],
            "diff": "first\nsecond\n"])!
        let deletedChange = FileChangeReference(change: ["path": "Sources/Old.swift", "kind": ["type": "delete"],
            "diff": "first\nsecond\n"])!
        precondition(addedChange.operation == .added && deletedChange.operation == .deleted)
        precondition(addedChange.additions == 2 && addedChange.deletions == 0)
        precondition(deletedChange.additions == 0 && deletedChange.deletions == 2)
        precondition(addedChange.diffLines.map(\.text) == ["first", "second"])
        let rawMarkdown = FileChangeReference(change: ["path": "Notes.md", "kind": ["type": "add"],
            "diff": "--- header\n+++ body\n\nlast"])!
        precondition(rawMarkdown.additions == 4 && rawMarkdown.deletions == 0)
        precondition(rawMarkdown.diffLines.map(\.text) == ["--- header", "+++ body", "", "last"])
        let addedPatch = FileChangeReference(change: ["path": "Sources/Git.swift",
            "diff": "diff --git a/Sources/Git.swift b/Sources/Git.swift\nnew file mode 100644\n--- /dev/null\n+++ b/Sources/Git.swift\n@@ -0,0 +1,2 @@\n+first\n+second\n"])!
        precondition(addedPatch.operation == .added && addedPatch.additions == 2 && addedPatch.deletions == 0)
        let renamedChange = FileChangeReference(change: ["path": "Sources/Old.swift",
            "kind": ["type": "update", "move_path": "Sources/Renamed.swift"]])!
        let unmovedChange = FileChangeReference(change: ["path": "Sources/Old.swift",
            "kind": ["type": "update", "move_path": NSNull()]])!
        precondition(renamedChange.operation == .renamed && unmovedChange.operation == .modified)

        let headerLikeContent = FileChangeReference(change: ["path": "Sources/Content.txt",
            "diff": "--- a/Sources/Content.txt\n+++ b/Sources/Content.txt\n@@ -7,2 +7,2 @@\n--- old content\n+++ new content\n same\n\\ No newline at end of file\n"])!
        precondition(headerLikeContent.additions == 1 && headerLikeContent.deletions == 1)
        precondition(headerLikeContent.diffLines.map(\.text) == ["-- old content", "++ new content", "same"])
        precondition(headerLikeContent.startLine == 7 && headerLikeContent.endLine == 7)
        let multiFile = FileChangeReference(change: ["path": "Sources/Bundle.swift",
            "diff": "--- a/One.swift\n+++ b/One.swift\n@@ -1 +1 @@\n-old\n+new\n--- a/Two.swift\n+++ b/Two.swift\n@@ -1 +1 @@\n-before\n+after\n"])!
        precondition(multiFile.additions == 2 && multiFile.deletions == 2)
        let simpleDiff = FileChangeReference(change: ["path": "Sources/Simple.swift", "diff": "-old\n+new\n"])!
        precondition(simpleDiff.additions == 1 && simpleDiff.deletions == 1)

        func changedMessage(_ id: String, _ changes: [FileChangeReference], status: String = "completed") -> SessionMessage {
            SessionActivity.message(["type": "fileChange", "status": status], key: id,
                previous: { var activity = SessionActivity(); activity.fileChanges = changes; return activity }(),
                turn: "changes")!
        }
        let addedMessage = changedMessage("added", [addedChange])
        let deletedMessage = changedMessage("deleted", [deletedChange])
        let renamedMessage = changedMessage("renamed", [renamedChange])
        precondition(addedMessage.text == "新增了 1 个文件" && WorkSummary([addedMessage]).title == addedMessage.text)
        precondition(deletedMessage.text == "删除了 1 个文件" && WorkSummary([deletedMessage]).title == deletedMessage.text)
        precondition(renamedMessage.text == "重命名了 1 个文件")
        precondition(WorkSummary([addedMessage, addedMessage]).title == "新增了 1 个文件")
        precondition(WorkSummary([addedMessage, deletedMessage]).title == "新增了 1 个文件 · 删除了 1 个文件",
                     "Mixed file operations should retain their categories: \(WorkSummary([addedMessage, deletedMessage]).title)")
        precondition(changedMessage("adding", [addedChange], status: "inProgress").text == "正在新增 1 个文件")
        print("PASS file changes classify operations, preserve patch content, and exclude headers from counts")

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

        let indented = "    保留缩进和换行\n"
        let history: [[String: Any]] = [
            ["id": "one", "type": "commandExecution", "command": "pwd"],
            ["id": "blank", "type": "agentMessage", "text": " "],
            ["id": "comment", "type": "agentMessage", "phase": "commentary", "text": "\t\n　"],
            ["id": "plan", "type": "plan", "text": "\r\n"],
            ["id": "two", "type": "commandExecution", "command": "swift build"],
            ["id": "reply", "type": "agentMessage", "text": indented]
        ]
        let visible = history.compactMap { Session.project($0, turn: "turn-1", directory: nil) }
        precondition(visible.map(\.id) == ["turn-1:one", "turn-1:two", "turn-1:reply"])
        precondition(visible.last?.text == indented)
        precondition(TranscriptRow.project(visible).map(\.messageCount) == [2, 1])
        print("PASS blank assistant messages do not split commands or alter formatted replies")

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
        let rolloutAgent = item("rollout-agent", "SubAgentActivity", [
            "agent_thread_id": "rollout-child", "agent_path": "reviewer", "kind": "started"
        ])
        let rolloutAgentDone = item("rollout-agent-done", "SubAgentActivity", [
            "agent_thread_id": "rollout-child", "agent_path": "reviewer", "kind": "completed"
        ])
        precondition(rolloutAgent.activity?.agentTargets == [AgentThreadTarget(id: "rollout-child", path: "reviewer")])
        let collectedRolloutAgent = ConversationSubagent.collect(from: [rolloutAgent, rolloutAgentDone])
        precondition(collectedRolloutAgent == [ConversationSubagent(threadID: "rollout-child", path: "reviewer", status: .completed)])
        precondition(!WorkSummary([activeAgent, interactedAgent, doneAgent]).running)
        let expanded = WorkSummary([activeAgent, otherActiveAgent, interactedAgent, doneAgent], expanded: true)
        precondition(expanded.running && expanded.superseded == IndexSet([0, 2]))
        precondition(WorkSummary([activeAgent, interactedAgent, doneAgent]).title == "调用了 1 个子代理",
                     "Completed agent summaries should include a count: \(WorkSummary([activeAgent, interactedAgent, doneAgent]).title)")
        precondition(WorkSummary([doneAgent, otherActiveAgent]).running)
        let finishedCollab = item("finished-collab", "collabAgentToolCall", [
            "status": "inProgress", "agentsStates": ["child": ["status": "completed"]]
        ])
        precondition(!WorkSummary([finishedCollab]).running)
        let rolloutCollab = item("rollout-collab", "CollabAgentToolCall", [
            "receiver_thread_ids": ["rollout-child", "rollout-other"],
            "agents_states": [
                "rollout-child": ["status": "completed", "agent_path": "reviewer"],
                "rollout-other": ["status": "running", "agent_path": "implementer"]
            ]
        ])
        precondition(rolloutCollab.activity?.agentTargets == [
            AgentThreadTarget(id: "rollout-child", path: "reviewer"),
            AgentThreadTarget(id: "rollout-other", path: "implementer")
        ])
        precondition(ConversationSubagent.collect(from: [rolloutCollab]).map(\.status) == [.completed, .running])
        let operations = [search, first, read, tool, image, secondImage, change, agent,
                          item("tool", "dynamicToolCall"), item("compact", "contextCompaction")]
        let mixed = TranscriptRow.project(operations)
        precondition(mixed.count == 1 && mixed[0].id == search.id && mixed[0].messageCount == operations.count)
        guard case .work(let details) = mixed[0] else { preconditionFailure("Expected a single operations group") }
        precondition(details == operations)
        let mixedTitle = WorkSummary(details).title
        precondition(mixedTitle == "已加载 2 个工具 · 已读取 1 个文件 · 执行了 1 条命令 · 修改了 1 个文件 · 已查看 2 张图像 · 已搜索网页 1 次 · 调用了 1 个子代理 · 压缩上下文 1 次",
                     "Unexpected mixed work summary: \(mixedTitle)")
        precondition(WorkSummary([first, second]).title == "执行了 2 条命令",
                     "Unexpected command summary: \(WorkSummary([first, second]).title)")
        precondition(WorkSummary([search]).title == "已搜索网页 1 次",
                     "Unexpected web search summary: \(WorkSummary([search]).title)")
        precondition(WorkSummary([tool]).title == "已加载 1 个工具",
                     "Unexpected tool summary: \(WorkSummary([tool]).title)")
        precondition(WorkSummary([image, secondImage]).title == "已查看 2 张图像",
                     "Unexpected image summary: \(WorkSummary([image, secondImage]).title)")
        let fileSearch = item("file-search", "commandExecution", [
            "command": "rg SwiftUI Sources", "commandActions": [["type": "search", "path": "Sources", "query": "SwiftUI"]]
        ])
        let fileList = item("file-list", "commandExecution", [
            "command": "ls Sources", "commandActions": [["type": "listFiles", "path": "Sources"]]
        ])
        precondition(WorkSummary([read, fileSearch, fileList]).title == "已读取 1 个文件 · 已搜索文件 1 次 · 已列出文件",
                     "Unexpected file activity summary: \(WorkSummary([read, fileSearch, fileList]).title)")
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
