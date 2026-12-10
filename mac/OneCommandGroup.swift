import SwiftUI

/// A projection of transcript items. Session retains each command's identity and its streaming output.
enum TranscriptRow: Identifiable {
    case message(SessionMessage)
    case commands([SessionMessage])

    var id: String {
        switch self {
        case .message(let message): return message.id
        case .commands(let messages): return messages[0].id
        }
    }

    static func project(_ messages: [SessionMessage]) -> [Self] {
        var rows = [Self](), pending = [SessionMessage]()
        func flush() {
            if let first = pending.first {
                rows.append(pending.count == 1 ? .message(first) : .commands(pending))
                pending.removeAll(keepingCapacity: true)
            }
        }
        for message in messages {
            guard message.role == "tool", let activity = message.activity, let command = activity.command,
                  !activity.approvalBoundary, activity.status != "declined", !command.userInitiated else {
                flush(); rows.append(.message(message)); continue
            }
            if let previous = pending.last?.activity?.command, previous.turn != command.turn { flush() }
            pending.append(message)
        }
        flush()
        return rows
    }

    static func commandSummary(_ messages: [SessionMessage]) -> String {
        let commands = messages.compactMap(\.activity)
        let exploring = commands.filter { $0.command?.exploresFiles == true }
        let execution = commands.count - exploring.count
        var parts = [String]()
        if !exploring.isEmpty {
            parts.append(exploring.contains { $0.status == "inProgress" } ? "Exploring files" : "Explored files")
        }
        if execution > 0 {
            let running = commands.contains { $0.command?.exploresFiles == false && $0.status == "inProgress" }
            let verb = running ? (parts.isEmpty ? "Running" : "running") : (parts.isEmpty ? "Ran" : "ran")
            parts.append(verb + " " + String(execution) + (execution == 1 ? " command" : " commands"))
        }
        let failures = commands.filter(\.commandFailed).count
        if failures > 0 { parts.append("\(failures) failed") }
        if commands.contains(where: { $0.status == "interrupted" }) { parts.append("interrupted") }
        return parts.joined(separator: " · ")
    }
}

struct CommandSummaryRow: View {
    let messages: [SessionMessage]
    @Environment(\.nativeTerminalType) private var typography
    @State private var expanded = false
    private var size: CGFloat { typography.pointSize }
    private var summary: String { TranscriptRow.commandSummary(messages) }
    private var failure: Bool { messages.contains { $0.activity?.commandFailed == true } }

    var body: some View {
        VStack(alignment: .leading, spacing: max(3, typography.lineSpacing(size: size))) {
            Button { expanded.toggle() } label: {
                HStack(alignment: .firstTextBaseline, spacing: size * 0.5) {
                    Text(expanded ? "▾" : "▸")
                    Text(verbatim: summary)
                }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }.buttonStyle(StationInteraction(tint: NWInk.cyan, radius: 8)).foregroundColor(failure ? OneStyle.ink(0xff9686) : OneStyle.ink(0x98a99e))
                .accessibilityLabel(summary).accessibilityValue(expanded ? "已展开" : "已折叠")
            if expanded {
                ForEach(messages) { message in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: message.text).fontWeight(.medium).foregroundColor(message.activity?.commandFailed == true ? OneStyle.ink(0xff9686) : OneStyle.ink(0xa3d9b9))
                        if let activity = message.activity {
                            if let command = activity.command, !activity.context.isEmpty,
                               command.raw != command.display || command.display.count > 200 || command.display.contains(where: \.isNewline) {
                                Text(verbatim: activity.context)
                            }
                            if !activity.output.isEmpty { Text(verbatim: activity.output) }
                            if let code = activity.exitCode { Text("Exit code \(code)") }
                        }
                    }.lineSpacing(typography.lineSpacing(size: size)).textSelection(.enabled)
                        .padding(.leading, size * 1.2).padding(.vertical, 2)
                }
            }
        }.font(typography.font(size: size)).padding(.leading, size * 1.3)
            .padding(.vertical, expanded ? 6 : 0).padding(.trailing, 6)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(NWInk.raised.opacity(expanded ? 0.6 : 0), in: RoundedRectangle(cornerRadius: 10))
    }
}
