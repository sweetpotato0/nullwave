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

struct WorkSummarySegment: Identifiable {
    let icon: String
    let title: String
    let tint: Color
    var id: String { icon + "\u{0}" + title }
}

struct WorkSummary {
    let segments: [WorkSummarySegment]
    let running: Bool
    let failed: Bool
    var icon: String { segments.first?.icon ?? "list.bullet" }
    var title: String { segments.map(\.title).joined(separator: " · ") }

    init(_ messages: [SessionMessage]) {
        let activeIndex = messages.indices.last { index in
            Self.isRunning(messages[index], at: index, among: messages)
        }
        let active = activeIndex.map { messages[$0] }
        running = activeIndex != nil
        failed = messages.contains { $0.activity?.commandFailed == true }

        if let active, let action = active.actions.last {
            let icon = active.activity?.kind == .subAgentActivity || active.activity?.kind == .collabAgentToolCall
                ? "person.2" : action.icon(for: active.activity)
            let title = active.activity?.kind == .subAgentActivity || active.activity?.kind == .collabAgentToolCall
                ? "正在调用子代理" : active.label(for: action)
            segments = [WorkSummarySegment(icon: icon, title: title, tint: NWInk.cyan)]
            return
        }

        var toolNames = Set<String>()
        var readFiles = Set<String>()
        var searchCount = 0
        var listedCount = 0
        var commandCount = 0
        var changedFiles: [FileChangeOperation: Set<String>] = [:]
        var imageCount = 0
        var webSearchCount = 0
        var agentIDs = Set<String>()
        var agentCountWithoutID = 0
        var compactionCount = 0

        func collectCommandActions(_ actions: [CommandAction]) {
            for action in actions {
                switch action {
                case .read(let name): readFiles.insert(name)
                case .search: searchCount += 1
                case .list: listedCount += 1
                case .run: commandCount += 1
                case .tool: break
                }
            }
        }
        func collectFileChanges(_ changes: [FileChangeReference]) {
            for change in changes {
                changedFiles[change.operation, default: []].insert(change.path)
            }
        }

        for message in messages {
            guard let activity = message.activity else {
                if message.imageViewTurn != nil { imageCount += message.images.count }
                continue
            }
            if activity.kind != .fileChange, !activity.fileChanges.isEmpty {
                collectFileChanges(activity.fileChanges)
            }
            switch activity.kind {
            case .mcpToolCall, .dynamicToolCall:
                let name = message.text.trimmingCharacters(in: .whitespacesAndNewlines)
                toolNames.insert(name.isEmpty ? activity.toolTitle ?? "工具" : name)
            case .commandExecution:
                collectCommandActions(message.actions)
            case .fileChange:
                collectFileChanges(activity.fileChanges)
            case .webSearch:
                webSearchCount += 1
            case .subAgentActivity, .collabAgentToolCall:
                let ids = activity.agentTargets.map(\.id).filter { !$0.isEmpty }
                if ids.isEmpty { agentCountWithoutID += 1 }
                else { agentIDs.formUnion(ids) }
            case .contextCompaction:
                compactionCount += 1
            case nil:
                if activity.command != nil { collectCommandActions(message.actions) }
                if message.imageViewTurn != nil { imageCount += message.images.count }
            }
        }

        func segment(_ icon: String, _ title: String, _ tint: Color) -> WorkSummarySegment {
            WorkSummarySegment(icon: icon, title: title, tint: tint)
        }
        var summaries = [WorkSummarySegment]()
        if !toolNames.isEmpty { summaries.append(segment("wrench.and.screwdriver", "已加载 \(toolNames.count) 个工具", NWInk.cyan)) }
        if !readFiles.isEmpty { summaries.append(segment("book.closed", "已读取 \(readFiles.count) 个文件", NWInk.green)) }
        if searchCount > 0 { summaries.append(segment("magnifyingglass", "已搜索文件 \(searchCount) 次", NWInk.cyan)) }
        if listedCount > 0 { summaries.append(segment("folder", listedCount == 1 ? "已列出文件" : "已列出文件 \(listedCount) 次", NWInk.amber)) }
        if commandCount > 0 { summaries.append(segment("terminal", "执行了 \(commandCount) 条命令", NWInk.cyan)) }
        for operation in [FileChangeOperation.added, .modified, .deleted, .renamed, .mixed] {
            let paths = changedFiles[operation] ?? []
            guard !paths.isEmpty else { continue }
            let title = operation.summary(fileCount: paths.count)
            let tint = operation == .deleted ? NWInk.amber : (operation == .added ? NWInk.emerald : NWInk.pink)
            summaries.append(segment(operation.icon, title, tint))
        }
        if imageCount > 0 { summaries.append(segment("photo", "已查看 \(imageCount) 张图像", NWInk.emerald)) }
        if webSearchCount > 0 { summaries.append(segment("globe", "已搜索网页 \(webSearchCount) 次", NWInk.cyan)) }
        let agentCount = agentIDs.count + agentCountWithoutID
        if agentCount > 0 { summaries.append(segment("person.2", "调用了 \(agentCount) 个子代理", NWInk.emerald)) }
        if compactionCount > 0 { summaries.append(segment("rectangle.compress.vertical", "压缩上下文 \(compactionCount) 次", NWInk.muted)) }

        if summaries.isEmpty {
            if messages.contains(where: { $0.activity?.status == "interrupted" }) {
                summaries = [segment("stop.circle", "操作已中断", NWInk.amber)]
            } else if failed {
                summaries = [segment("exclamationmark.circle", "操作失败", NWInk.pink)]
            } else {
                summaries = [segment("list.bullet", "执行了 \(messages.count) 项操作", NWInk.muted)]
            }
        }
        segments = summaries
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
        TranscriptDisclosure(icon: summary.icon, summary: summary.title, segments: summary.segments,
                             running: summary.running, failed: summary.failed) {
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
    let segments: [WorkSummarySegment]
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
                    if running {
                        Image(systemName: icon).frame(width: size)
                        ActivityLabel(label: summary, running: true)
                    } else {
                        SummaryFlowLayout(horizontalSpacing: 10, verticalSpacing: 4) {
                            ForEach(segments) { segment in
                                HStack(spacing: 4) {
                                    Image(systemName: segment.icon).foregroundStyle(segment.tint)
                                    Text(verbatim: segment.title).foregroundStyle(TerminalInk.subtle)
                                }
                                .fixedSize(horizontal: true, vertical: false)
                            }
                        }
                    }
                    if failed {
                        Image(systemName: "exclamationmark.circle").foregroundStyle(TerminalInk.pink)
                    }
                    Spacer(minLength: 0)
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

private struct SummaryFlowLayout: Layout {
    let horizontalSpacing: CGFloat
    let verticalSpacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width.flatMap { $0.isFinite ? $0 : nil }
            ?? subviews.reduce(CGFloat.zero) { $0 + $1.sizeThatFits(.unspecified).width }
        return layout(subviews, width: width).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let result = layout(subviews, width: bounds.width)
        for (index, subview) in subviews.enumerated() {
            subview.place(at: CGPoint(x: bounds.minX + result.positions[index].x,
                                      y: bounds.minY + result.positions[index].y),
                          proposal: .unspecified)
        }
    }

    private func layout(_ subviews: Subviews, width: CGFloat) -> (positions: [CGPoint], size: CGSize) {
        var positions = [CGPoint]()
        var x: CGFloat = 0
        var y: CGFloat = 0
        var lineHeight: CGFloat = 0
        var maxX: CGFloat = 0

        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > 0 && x + size.width > width {
                y += lineHeight + verticalSpacing
                x = 0
                lineHeight = 0
            }
            positions.append(CGPoint(x: x, y: y))
            x += size.width + horizontalSpacing
            lineHeight = max(lineHeight, size.height)
            maxX = max(maxX, x - horizontalSpacing)
        }
        return (positions, CGSize(width: min(width, maxX), height: y + lineHeight))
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
