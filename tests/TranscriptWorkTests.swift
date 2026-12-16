import SwiftUI

@main
enum TranscriptWorkTests {
    static func main() {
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
    }
}
