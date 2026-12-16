import SwiftUI

/// Preserve item identity and ordering. A compound command still counts as one
/// message in Session's incremental cache, even when it has several actions.
enum TranscriptRow: Identifiable {
    case message(SessionMessage)
    case activities([SessionMessage])
    case fileChanges([SessionMessage])
    case work([SessionMessage])
    case imageViews([SessionMessage])

    var id: String {
        switch self {
        case .message(let message): return message.id
        case .activities(let messages), .fileChanges(let messages), .work(let messages), .imageViews(let messages): return messages[0].id
        }
    }

    var messageCount: Int {
        switch self {
        case .message: return 1
        case .activities(let messages), .fileChanges(let messages), .work(let messages), .imageViews(let messages): return messages.count
        }
    }

    private enum Group: Equatable {
        case activities(turn: String)
        case fileChanges
        case work(turn: String)
        case imageViews(turn: String)

        init?(_ message: SessionMessage) {
            guard message.role == "tool" else { return nil }
            if let turn = message.imageViewTurn {
                self = .imageViews(turn: turn)
            } else if let activity = message.activity,
                      !activity.fileChanges.isEmpty || activity.command != nil,
                      let turn = activity.groupTurn {
                self = .work(turn: turn)
            } else if let activity = message.activity, let turn = activity.groupTurn,
                      !activity.approvalBoundary, activity.status != "declined", activity.command?.userInitiated != true {
                self = .activities(turn: turn)
            } else { return nil }
        }
    }

    static func project<Messages: Sequence>(_ messages: Messages) -> [Self] where Messages.Element == SessionMessage {
        var rows = [Self](), pending = [SessionMessage]()
        var group: Group?
        func flush() {
            switch group {
            case .activities: rows.append(.activities(pending))
            case .fileChanges: rows.append(.fileChanges(pending))
            case .work: rows.append(.work(pending))
            case .imageViews: rows.append(.imageViews(pending))
            case nil: return
            }
            pending = []
        }
        for message in messages {
            let next = Group(message)
            if next != group { flush(); group = next }
            if group == nil { rows.append(.message(message)) }
            else { pending.append(message) }
        }
        flush()
        return rows
    }
}

struct TranscriptRowView: View {
    let row: TranscriptRow

    var body: some View {
        switch row {
        case .message(let message):
            VStack(alignment: .leading, spacing: 12) {
                TerminalItem(message: message)
                ForEach(message.webPreviews, id: \.self) { url in
                    TranscriptWebPreviewCard(url: url, showDestination: message.webPreviews.count > 1)
                }
            }
        case .activities(let messages): ActivitySummaryRow(messages: messages)
        case .fileChanges(let messages): FileChangeSummaryRow(messages: messages)
        case .work(let messages): WorkSummaryRow(messages: messages)
        case .imageViews(let messages):
            let images = messages.flatMap(\.images)
            TranscriptDisclosure(icon: "photo.on.rectangle.angled", summary: "已查看 \(images.count) 张图像") {
                TranscriptImageGallery(images: images, compact: true)
            }
        }
    }
}

struct WorkSummaryRow: View {
    let messages: [SessionMessage]
    private var fileChanges: [SessionMessage] { messages.filter { !($0.activity?.fileChanges.isEmpty ?? true) } }
    private var commands: [SessionMessage] { messages.filter { $0.activity?.command != nil } }
    private var running: Bool { messages.last?.activity?.status == "inProgress" }
    private var failed: Bool { messages.contains { $0.activity?.commandFailed == true } }

    var body: some View {
        let summary: String = {
            if fileChanges.isEmpty { return "运行了 \(commands.count == 1 ? "命令" : "\(commands.count) 条命令")" }
            if commands.isEmpty { return "修改了 \(fileChanges.reduce(0) { $0 + ($1.activity?.fileChanges.count ?? 0) }) 个文件" }
            return "运行了 \(commands.count) 条命令 · 修改了 \(fileChanges.reduce(0) { $0 + ($1.activity?.fileChanges.count ?? 0) }) 个文件"
        }()
        TranscriptDisclosure(icon: fileChanges.isEmpty ? "terminal" : "hammer",
                             summary: summary, running: running, failed: failed) {
            VStack(alignment: .leading, spacing: 6) {
                ForEach(messages) { message in
                    if !((message.activity?.fileChanges.isEmpty) ?? true) {
                        FileChangeRow(message: message)
                    } else {
                        ActivityDetailRow(message: message, compact: true)
                    }
                }
            }
        }
    }
}

private extension CommandAction {
    var icon: String {
        switch self {
        case .read: return "book"
        case .search: return "magnifyingglass"
        case .list: return "folder"
        case .run: return "terminal"
        case .tool: return "wrench.and.screwdriver"
        }
    }

    func label(for activity: SessionActivity?) -> String {
        if let exit = activity?.backgroundExit { return exit }
        let running = activity?.status == "inProgress"
        let phrase: String
        switch self {
        case .read(let name): phrase = "读取 " + name
        case .list(let name): phrase = "浏览 " + name
        case .search(let name, let query):
            let scope = name.isEmpty ? "" : " \(name)"
            let term = query.isEmpty ? "" : (name.isEmpty ? "“" : " 中的“") + String(query.prefix(100)) + "”"
            phrase = "搜索" + scope + term
        case .run(let command):
            let first = command.prefix(160).prefix { !$0.isNewline }
            phrase = first.isEmpty ? "运行命令" : "运行 " + first
        case .tool(let name):
            phrase = activity?.toolTitle ?? ("调用 " + name)
        }
        if activity?.status == "declined" { return "已拒绝 · " + phrase }
        if activity?.status == "interrupted" { return "已中断 · " + phrase }
        if activity?.commandFailed == true { return "失败 · " + phrase }
        return (running ? "正在" : "已") + phrase
    }
}

private extension SessionMessage {
    var actions: [CommandAction] {
        if activity?.backgroundExit != nil { return [.run(text)] }
        return activity?.command?.actions ?? [.tool(String(text.prefix { !$0.isNewline }))]
    }
}

private struct ActivityLabel: View {
    let label: String
    let running: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isOverviewPreview) private var overview

    var body: some View {
        let text = Text(verbatim: label).lineLimit(1).truncationMode(.tail)
        if running && !reduceMotion && !overview {
            TimelineView(.animation(minimumInterval: 1.0 / 24)) { frame in
                let t = frame.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1.65) / 1.65
                let x = CGFloat(t) * 1.7 - 0.35
                text.foregroundStyle(LinearGradient(colors: [TerminalInk.cyan.opacity(0.7), TerminalInk.text,
                                                              TerminalInk.cyan.opacity(0.7)],
                                                    startPoint: UnitPoint(x: x - 0.3, y: 0.5),
                                                    endPoint: UnitPoint(x: x + 0.3, y: 0.5)))
            }
        } else { text }
    }
}

struct ActivitySummaryRow: View {
    let messages: [SessionMessage]

    var body: some View {
        let active = messages.last { $0.activity?.status == "inProgress" }
        if let current = active ?? messages.last, let action = current.actions.last {
            let finishedGroup = active == nil && (messages.count > 1 || current.actions.count > 1)
            let failed = messages.contains { $0.activity?.commandFailed == true }
            TranscriptDisclosure(icon: finishedGroup ? "terminal" : action.icon,
                                 summary: finishedGroup ? "运行了命令" : action.label(for: current.activity),
                                 running: active != nil, failed: failed) {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(messages) { message in
                        ActivityDetailRow(message: message, compact: true)
                    }
                }
            }
        }
    }
}

struct FileChangeSummaryRow: View {
    let messages: [SessionMessage]

    private var changes: [FileChangeReference] { messages.flatMap { $0.activity?.fileChanges ?? [] } }
    private var active: Bool { messages.last?.activity?.status == "inProgress" }
    private var failed: Bool { messages.contains { $0.activity?.commandFailed == true } }
    private var aggregate: SessionMessage? {
        guard var message = messages.last else { return nil }
        var activity = message.activity ?? SessionActivity()
        activity.fileChanges = changes
        message.activity = activity
        message.text = (active ? "正在修改 " : "已修改 ") + "\(changes.count) 个文件"
        return message
    }

    var body: some View {
        TranscriptDisclosure(icon: "pencil.line",
                             summary: (active ? "正在修改 " : "已修改 ") + "\(changes.count) 个文件",
                             running: active, failed: failed) {
            VStack(alignment: .leading, spacing: 6) {
                if let aggregate {
                    FileChangeRow(message: aggregate)
                }
            }
        }
    }
}

private struct TranscriptDisclosure<Details: View>: View {
    let icon: String
    let summary: String
    var running = false
    var failed = false
    @ViewBuilder let details: () -> Details
    @Environment(\.nativeTerminalType) private var typography
    @State private var expanded = false
    private var size: CGFloat { typography.pointSize }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button { expanded.toggle() } label: {
                HStack(spacing: 8) {
                    Image(systemName: icon).frame(width: size)
                    ActivityLabel(label: summary, running: running)
                    if failed {
                        Image(systemName: "exclamationmark.circle").foregroundStyle(TerminalInk.pink)
                    }
                    Image(systemName: expanded ? "chevron.down" : "chevron.right")
                        .font(.system(size: size * 0.68, weight: .semibold))
                }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }
            .buttonStyle(StationInteraction(tint: NWInk.cyan, radius: 6))
            .foregroundStyle(running ? TerminalInk.cyan : (failed ? TerminalInk.pink : TerminalInk.subtle))
            .accessibilityLabel(failed ? summary + "，有活动失败" : summary)
            .accessibilityValue(expanded ? "已展开" : "已折叠")
            if expanded {
                details()
                    .padding(.leading, size * 1.4)
                    .overlay(alignment: .leading) { Rectangle().fill(TerminalInk.line).frame(width: 1) }
                    .padding(.leading, size / 2)
            }
        }.font(typography.font(size: size)).padding(.horizontal, 3)
    }
}

struct ActivityDetailRow: View {
    let message: SessionMessage
    var compact = false
    @Environment(\.nativeTerminalType) private var typography
    @Environment(\.conversationActivityPreview) private var preview
    @Environment(\.transcriptSession) private var source

    var body: some View {
        let activity = message.activity
        let size = typography.pointSize * (compact ? 0.9 : 1)
        let tint = activity?.commandFailed == true ? TerminalInk.pink :
            (activity?.status == "inProgress" ? TerminalInk.cyan : TerminalInk.subtle)
        VStack(alignment: .leading, spacing: 6) {
            ForEach(Array(message.actions.enumerated()), id: \.offset) { _, action in
                let label = activity?.groupTurn == nil ? message.text : action.label(for: activity)
                Button { preview?(message, source) } label: {
                    HStack(spacing: 8) {
                        Image(systemName: action.icon).frame(width: size)
                        Text(verbatim: label).lineLimit(1).truncationMode(.tail)
                        if activity?.toolTitle != nil, message.text != "网页搜索" {
                            Text(verbatim: message.text).font(.caption).lineLimit(1).foregroundStyle(TerminalInk.subtle)
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }
                .buttonStyle(.plain).foregroundStyle(tint).disabled(preview == nil)
                .accessibilityHint("打开活动详情")
            }
        }.font(typography.font(size: size))
    }
}
