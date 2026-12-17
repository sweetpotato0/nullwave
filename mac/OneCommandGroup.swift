import SwiftUI

/// Preserve item identity and order. A consecutive run of operations stays one
/// row in Session's incremental cache, with its original messages retained.
enum TranscriptRow: Identifiable {
    case message(SessionMessage)
    case work([SessionMessage])

    var id: String {
        switch self {
        case .message(let message): return message.id
        case .work(let messages): return messages[0].id
        }
    }

    var messageCount: Int {
        switch self {
        case .message: return 1
        case .work(let messages): return messages.count
        }
    }

    private static func workTurn(_ message: SessionMessage) -> String? {
        guard message.role == "tool" else { return nil }
        if let turn = message.imageViewTurn { return turn }
        guard let activity = message.activity, !activity.approvalBoundary,
              activity.status != "declined" else { return nil }
        return activity.groupTurn
    }

    static func project<Messages: Sequence>(_ messages: Messages) -> [Self] where Messages.Element == SessionMessage {
        var rows = [Self](), pending = [SessionMessage]()
        var turn: String?
        func flush() {
            guard !pending.isEmpty else { return }
            rows.append(.work(pending))
            pending = []
        }
        for message in messages {
            let next = workTurn(message)
            if next != turn { flush(); turn = next }
            if turn == nil { rows.append(.message(message)) }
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
        case .work(let messages): WorkSummaryRow(messages: messages)
        }
    }
}

struct WorkSummary {
    let icon: String
    let title: String
    let running: Bool
    let failed: Bool

    init(_ messages: [SessionMessage]) {
        let activeIndex = messages.indices.last { index in
            Self.isRunning(messages[index], at: index, among: messages)
        }
        let active = activeIndex.map { messages[$0] }
        running = activeIndex != nil
        failed = messages.contains { $0.activity?.commandFailed == true }

        if let active, let action = active.actions.last {
            if active.activity?.kind == .subAgentActivity || active.activity?.kind == .collabAgentToolCall {
                icon = "person.2"
                title = "正在调用子代理"
            } else {
                icon = action.icon(for: active.activity)
                title = active.label(for: action)
            }
        } else if messages.contains(where: { $0.activity?.status == "interrupted" }) {
            icon = "stop.circle"
            title = "操作已中断"
        } else if failed {
            icon = "list.bullet"
            title = messages.count == 1 ? "操作失败" : "共 \(messages.count) 项操作"
        } else if messages.allSatisfy({ $0.activity?.command != nil }) {
            icon = "terminal"
            title = "运行了命令"
        } else if messages.allSatisfy({ $0.activity?.kind == .fileChange || $0.activity?.fileChanges.isEmpty == false }) {
            let changes = messages.flatMap { $0.activity?.fileChanges ?? [] }
            let operation = FileChangeOperation.combined(changes)
            icon = operation.icon
            title = operation.summary(fileCount: Set(changes.map(\.path)).count)
        } else if messages.allSatisfy({ $0.imageViewTurn != nil }) {
            let count = messages.reduce(0) { $0 + $1.images.count }
            icon = "photo.on.rectangle.angled"
            title = "已查看 \(count) 张图像"
        } else if messages.allSatisfy({ $0.activity?.kind == .webSearch }) {
            icon = "globe"
            title = "已搜索网页"
        } else if messages.allSatisfy({ $0.activity?.kind == .subAgentActivity || $0.activity?.kind == .collabAgentToolCall }),
                  let agent = messages.last {
            icon = "person.2"
            title = agent.activity?.status == "interrupted" ? "子代理已中断" : "子代理已完成"
        } else if messages.count == 1, messages.first?.activity?.agentTargets.isEmpty == false {
            icon = "person.2"
            title = "子代理活动"
        } else {
            icon = "list.bullet"
            title = "执行了 \(messages.count) 项操作"
        }
    }

    private static func isRunning(_ message: SessionMessage, at index: Int, among messages: [SessionMessage]) -> Bool {
        guard let activity = message.activity, activity.status == "inProgress" else { return false }
        switch activity.kind {
        case .subAgentActivity:
            guard let target = activity.agentTargets.first else { return true }
            return !messages.dropFirst(index + 1).contains { later in
                guard later.activity?.kind == .subAgentActivity,
                      later.activity?.groupTurn == activity.groupTurn,
                      let laterTarget = later.activity?.agentTargets.first else { return false }
                return laterTarget.id == target.id && later.activity?.status != "inProgress"
            }
        case .collabAgentToolCall:
            return activity.agentStates.isEmpty || activity.agentStates.values.contains(where: isActiveAgentState)
        default:
            return true
        }
    }

    private static func isActiveAgentState(_ state: String) -> Bool {
        ["started", "interacted", "running", "active", "inprogress", "in_progress"].contains(state.lowercased())
    }
}

private struct WorkSummaryRow: View {
    let messages: [SessionMessage]

    // Combine adjacent image inspections only for display, not in the session's row cache.
    private var details: [SessionMessage] {
        var result = [SessionMessage]()
        for (index, message) in messages.enumerated() {
            if let activity = message.activity, activity.kind == .subAgentActivity,
               let target = activity.agentTargets.first,
               messages.dropFirst(index + 1).contains(where: { later in
                   later.activity?.kind == .subAgentActivity
                       && later.activity?.groupTurn == activity.groupTurn
                       && later.activity?.agentTargets.first?.id == target.id
               }) { continue }
            if message.imageViewTurn != nil, result.last?.imageViewTurn != nil {
                result[result.count - 1].images.append(contentsOf: message.images)
            } else {
                result.append(message)
            }
        }
        return result
    }

    var body: some View {
        let summary = WorkSummary(messages)
        TranscriptDisclosure(icon: summary.icon, summary: summary.title, running: summary.running, failed: summary.failed) {
            VStack(alignment: .leading, spacing: 6) {
                ForEach(details) { message in
                    if message.imageViewTurn != nil {
                        TranscriptImageGallery(images: message.images, compact: true)
                    } else if message.activity?.fileChanges.isEmpty == false {
                        FileChangeRow(message: message, compact: true)
                    } else if message.activity?.agentTargets.isEmpty == false {
                        TerminalItem(message: message)
                    } else {
                        ActivityDetailRow(message: message, compact: true)
                    }
                }
            }
        }
    }
}

private extension CommandAction {
    func icon(for activity: SessionActivity?) -> String {
        switch activity?.kind {
        case .webSearch: return "globe"
        case .fileChange: return "pencil.line"
        case .subAgentActivity, .collabAgentToolCall: return "person.2"
        case .contextCompaction: return "rectangle.compress.vertical"
        default: break
        }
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
    func label(for action: CommandAction) -> String {
        guard let activity, activity.groupTurn != nil else { return text }
        switch activity.kind {
        case .fileChange, .contextCompaction: return text
        case .subAgentActivity, .collabAgentToolCall:
            return activity.status == "inProgress" ? "正在调用子代理" : "子代理已完成"
        default: return action.label(for: activity)
        }
    }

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
                let label = message.label(for: action)
                Button { preview?(message, source) } label: {
                    HStack(spacing: 8) {
                        Image(systemName: action.icon(for: activity)).frame(width: size)
                        Text(verbatim: label).lineLimit(1).truncationMode(.tail)
                        if activity?.toolTitle != nil, activity?.kind != .webSearch {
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
