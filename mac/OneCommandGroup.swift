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

    var messageCount: Int {
        switch self {
        case .message: return 1
        case .commands(let messages): return messages.count
        }
    }

    static func project<Messages: Sequence>(_ messages: Messages) -> [Self] where Messages.Element == SessionMessage {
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
                    CommandDetailRow(message: message, compact: true)
                        .padding(.leading, size * 1.2).padding(.vertical, 2)
                }
            }
        }.font(typography.font(size: size)).padding(.leading, size * 1.3)
            .padding(.vertical, expanded ? 6 : 0).padding(.trailing, 6)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(NWInk.raised.opacity(expanded ? 0.6 : 0), in: RoundedRectangle(cornerRadius: 10))
    }
}

struct CommandDetailRow: View {
    let message: SessionMessage
    var compact = false
    @Environment(\.nativeTerminalType) private var typography
    @State private var expanded = false
    @State private var showingRawCommand = false
    private var size: CGFloat { typography.pointSize * (compact ? 0.9 : 1) }
    private var tint: Color {
        if message.activity?.commandFailed == true { return TerminalInk.pink }
        if message.activity?.status == "inProgress" { return TerminalInk.cyan }
        return TerminalInk.green
    }

    var body: some View {
        let activity = message.activity
        let rawCommand = Self.rawCommand(from: activity)
        let hasDetails = rawCommand != nil || activity?.output.isEmpty == false || activity?.exitCode != nil
        VStack(alignment: .leading, spacing: 4) {
            if hasDetails {
                Button { expanded.toggle() } label: { heading(expanded ? "▾" : "▸") }
                .buttonStyle(.plain).accessibilityLabel(message.text)
                    .accessibilityValue(expanded ? "已展开" : "已折叠")
            } else {
                heading("•")
            }
            if expanded, let activity {
                VStack(alignment: .leading, spacing: 4) {
                    if let rawCommand {
                        Button(showingRawCommand ? "隐藏原始命令" : "查看原始命令") {
                            showingRawCommand.toggle()
                        }
                        .buttonStyle(.plain).foregroundStyle(TerminalInk.cyan)
                        if showingRawCommand {
                            ScrollView(.vertical) {
                                Text(verbatim: rawCommand).frame(maxWidth: .infinity, alignment: .leading)
                                    .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                            }.frame(maxHeight: 120)
                                .padding(7).background(TerminalInk.prompt, in: RoundedRectangle(cornerRadius: 6))
                        }
                    }
                    if !activity.output.isEmpty {
                        CommandOutputDisclosure(output: activity.output)
                    }
                    if let code = activity.exitCode {
                        Text("Exit code \(code)")
                            .foregroundStyle(code == 0 ? TerminalInk.green : TerminalInk.pink)
                    }
                }.padding(.leading, size * 1.25)
            } else if let activity, activity.status == "inProgress",
                      let line = Self.latestLine(of: activity.output) {
                Text(verbatim: line).lineLimit(1).foregroundStyle(TerminalInk.cyan)
                    .padding(.leading, size * 1.25)
            }
        }
        .font(typography.font(size: size))
        .lineSpacing(typography.lineSpacing(size: size))
        .textSelection(.enabled)
    }

    private func heading(_ marker: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(verbatim: marker).accessibilityHidden(true)
            Text(verbatim: message.text).fontWeight(.medium).lineLimit(2)
        }
        .foregroundStyle(tint)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }

    private static func rawCommand(from activity: SessionActivity?) -> String? {
        guard let activity, !activity.context.isEmpty, let command = activity.command else { return nil }
        let sample = command.display.prefix(201)
        if command.raw != command.display || sample.count > 200 || sample.contains(where: \.isNewline) {
            return activity.context
        }
        return nil
    }

    private static func latestLine(of output: String) -> String? {
        let line = output.reversed().drop(while: \.isNewline).prefix(300).prefix { !$0.isNewline }
        return line.isEmpty ? nil : String(line.reversed())
    }
}

private struct CommandOutputDisclosure: View {
    let output: String
    @Environment(\.nativeTerminalType) private var typography
    @State private var expanded = false

    private var size: CGFloat { typography.pointSize * 0.84 }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if expanded {
                ScrollView(.vertical) {
                    Text(verbatim: output).frame(maxWidth: .infinity, alignment: .leading)
                        .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                }
                .frame(maxHeight: 240)
                .padding(7).background(TerminalInk.prompt, in: RoundedRectangle(cornerRadius: 6))
                Button("收起完整输出") { expanded = false }
                    .buttonStyle(.plain).foregroundStyle(TerminalInk.cyan)
            } else {
                preview
            }
        }
        .foregroundStyle(TerminalInk.green.opacity(0.92))
        .font(typography.font(size: size))
        .lineSpacing(typography.lineSpacing(size: size))
    }

    @ViewBuilder private var preview: some View {
        let end = Self.previewEnd(in: output)
        let text = String(output[..<end])
        if end != output.endIndex {
            clippedPreview(text)
        } else {
            ViewThatFits(in: .vertical) {
                Text(verbatim: text).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                clippedPreview(text)
            }
            .frame(maxHeight: typography.lineHeight(size: size) * 8, alignment: .topLeading)
        }
    }

    private func clippedPreview(_ text: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(verbatim: text).lineLimit(8).textSelection(.enabled)
            Button("显示完整输出") { expanded = true }
                .buttonStyle(.plain).foregroundStyle(TerminalInk.cyan)
        }
    }

    private static func previewEnd(in output: String) -> String.Index {
        var end = output.startIndex
        var remainingLines = 8
        for _ in 0..<1200 {
            guard end < output.endIndex else { break }
            if output[end].isNewline {
                remainingLines -= 1
                if remainingLines == 0 { break }
            }
            output.formIndex(after: &end)
        }
        return end
    }
}
