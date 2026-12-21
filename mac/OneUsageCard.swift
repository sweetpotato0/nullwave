import SwiftUI

struct ModelRate: Codable {
    let input: Double
    let output: Double
    let cached: Double
    let written: Double

    init(_ input: Double, _ output: Double, _ cached: Double, _ written: Double) {
        self.input = input
        self.output = output
        self.cached = cached
        self.written = written
    }

    var isValid: Bool { [input, output, cached, written].allSatisfy { $0.isFinite && $0 >= 0 } }
}

struct OnePricing {
    static let preferenceKey = "oneModelRateOverrides"
    // USD per million tokens, from the installed One 0.1.3 pricing snapshot.
    // Match the exact model identifier; provider aliases can be configured in the card.
    private static let catalog: [String: ModelRate] = [
        "gpt-6.2-astra": .init(8, 40, 0.4, 10), "gpt-6.2-sol": .init(2, 10, 0.1, 2.5),
        "gpt-6.1-terra": .init(1, 5, 0.05, 1.25), "gpt-6.1-sol": .init(2, 10, 0.1, 2.5),
        "gpt-6-astra": .init(10, 50, 1, 12.5), "gpt-6-sol": .init(2, 10, 0.2, 2.5),
        "gpt-6-luna": .init(0.1, 0.5, 0.01, 0.125),
        "gpt-5.6-sol": .init(4, 20, 0.4, 5), "gpt-5.6-terra": .init(2, 12, 0.2, 2.5),
        "gpt-5.6-luna": .init(0.2, 1.2, 0.02, 0.25), "gpt-5.5": .init(5, 30, 0.5, 0),
        "gpt-5.4": .init(2.5, 15, 0.25, 0), "gpt-5.4-mini": .init(0.75, 4.5, 0.075, 0),
        "gpt-5.3-codex": .init(1.75, 14, 0.175, 0), "gpt-5.2-codex": .init(1.75, 14, 0.175, 0)
    ]
    private(set) var overrides: [String: ModelRate]

    init(custom: Data) {
        overrides = (try? JSONDecoder().decode([String: ModelRate].self, from: custom)) ?? [:]
    }

    func rate(for model: String) -> ModelRate? {
        if let rate = overrides[model], rate.isValid { return rate }
        return Self.catalog[model] ?? ClaudeUsageLedger.standardRate(model)
    }

    mutating func encode(_ rate: ModelRate?, for model: String) -> Data? {
        guard rate?.isValid != false, !model.isEmpty else { return nil }
        overrides[model] = rate
        return try? JSONEncoder().encode(overrides)
    }

    func estimate(_ meter: Meter, model: String) -> Double? {
        guard let rate = rate(for: model), meter.fullInput, meter.fullCache, meter.fullOutput,
              meter.cached <= meter.input, meter.written <= meter.input - meter.cached else { return nil }
        let regular = meter.input - meter.cached - meter.written
        let micro = Double(regular) * rate.input + Double(meter.cached) * rate.cached
            + Double(meter.written) * rate.written + Double(meter.output) * rate.output
        return micro.isFinite ? micro / 1_000_000 : nil
    }

    static func money(_ usd: Double) -> String {
        String(format: "$%.2f", locale: Locale(identifier: "en_US_POSIX"), usd)
    }
}

struct UsageCost {
    var usd: Double = 0
    var priced = 0
    var missing = false

    mutating func add(_ value: Double?) {
        if let value { usd += value; priced += 1 }
        else { missing = true }
    }
    var label: String { priced > 0 ? OnePricing.money(usd) : "—" }
    var detail: String { priced == 0 ? "缺少用量或模型费率" : (missing ? "仅含有费率的记录 · 估算" : "按模型单价折算 · USD") }
}

enum CardInk {
    private static var theme: String { ThemeAppearance.shared.effectiveTheme }
    static var surface: Color { OneStyle.sidebar(theme) }
    static var raised: Color { OneStyle.raisedSurface(theme) }
    static var body: Color { OneStyle.text(theme) }
    static var muted: Color { OneStyle.mutedText(theme) }
    static var blue: Color { OneStyle.accent(1, theme: theme) }
    static var green: Color { OneStyle.accent(2, theme: theme) }
    static var amber: Color { OneStyle.accent(3, theme: theme) }
    static var violet: Color { OneStyle.accent(0, theme: theme) }
    static var pink: Color { OneStyle.accent(4, theme: theme) }
    static var edge: Color { OneStyle.edgeStroke(theme) }
}

struct SessionBadgeMetrics {
    var model: String?
    var effort: String?
    var total: Int?
    var totalIsEstimated = false
    var last: SessionUsage?
    var window: Int?
    var reportedContextUsed: Int?
    var reportedContextFraction: Double?
    var started: Date?
    var cost = UsageCost()
    var reportedCost = false
    var sub2APIMultiplier: Double?

    var costSourceTitle: String {
        sub2APIMultiplier == nil ? (reportedCost ? "花费 · CLI 估算" : "花费") : "花费 · 中转估算"
    }

    var costDetail: String {
        if let sub2APIMultiplier {
            let multiplier = String(format: "%.3g", locale: Locale(identifier: "en_US_POSIX"), sub2APIMultiplier)
            return "当前 Sub2API Token 倍率 ×\(multiplier)。未设置自定义费率的部分按此倍率折算，自定义模型费率按最终中转价格计算。此金额是会话估算，不是 Sub2API 账单明细。"
        }
        guard reportedCost else { return cost.detail }
        return cost.missing ? "CLI 报告的部分用量估算 · USD" : "CLI 报告的费用估算 · USD"
    }

    static func compact(_ count: Int?) -> String {
        guard let count else { return "—" }
        if count < 1000 { return String(count) }
        let divisor: Double = count >= 1_000_000_000 ? 1e9 : (count >= 1_000_000 ? 1e6 : 1000)
        let n = Double(count) / divisor
        return String(format: n < 10 && n != n.rounded() ? "%.1f" : "%.0f", n) + (divisor == 1000 ? "k" : (divisor == 1e6 ? "M" : "B"))
    }
    var hit: Int? {
        guard let input = last?.input, input > 0, let read = last?.cachedInput, read <= input else { return nil }
        return Int((Double(read) * 100 / Double(input)).rounded())
    }
    var contextUsed: Int? { reportedContextUsed ?? last?.input ?? last?.total }
    var fraction: Double? {
        if let fraction = reportedContextFraction, fraction.isFinite, (0...1).contains(fraction) { return fraction }
        guard let used = contextUsed, let window, window > 0 else { return nil }
        return min(1, Double(used) / Double(window))
    }

    var totalLabel: String? {
        guard let total else { return nil }
        return (totalIsEstimated ? "~" : "") + Self.compact(total)
    }

    func withTokenFallback(_ fallback: Int?) -> Self {
        guard total == nil, let fallback else { return self }
        var copy = self
        copy.total = fallback
        copy.totalIsEstimated = true
        return copy
    }
}

extension SessionBadgeMetrics {
    @MainActor init(session: Session, summary: SessionThread?, log: LogSummary?, custom: Data) {
        let pricing = OnePricing(custom: custom)
        let diskTotal = log?.totalUsage?.total
        let newer = session.usage.map { $0.total >= (diskTotal ?? 0) } ?? false
        total = newer ? session.usage?.total : diskTotal
        last = newer ? (session.lastUsage ?? log?.lastUsage) : log?.lastUsage
        window = newer ? (session.contextWindow ?? log?.contextWindow) : log?.contextWindow
        reportedContextUsed = last?.total
        model = session.model ?? log?.latestModel ?? summary?.model
        effort = session.effort ?? log?.latestEffort
        started = summary?.createdAt
        var priced = UsageCost()
        var pricedTokens = 0
        if let log {
            for (key, meter) in log.usage {
                priced.add(pricing.estimate(meter, model: key.model))
                pricedTokens += meter.total
            }
        }
        for sample in session.liveUsage where sample.cumulativeTotal > (diskTotal ?? 0) {
            var meter = Meter()
            let usage = sample.usage
            meter.add(UsageSample(date: sample.date, model: sample.model, total: usage.total, input: usage.input,
                                  cached: usage.cachedInput, written: usage.cacheWriteInput, output: usage.output))
            pricedTokens += usage.total
            priced.add(pricing.estimate(meter, model: sample.model))
        }
        if pricedTokens != total { priced.missing = true }
        cost = priced
    }

}

private struct CardAnchor {
    let anchor: Anchor<CGRect>
    let card: AnyView
    let dismiss: () -> Void
}

private enum UsageAnchorKey: PreferenceKey {
    static var defaultValue: CardAnchor? { nil }
    static func reduce(value: inout CardAnchor?, nextValue: () -> CardAnchor?) {
        if let next = nextValue() { value = next }
    }
}

/// Places the measured card against its trigger without changing the desktop's size.
struct UsagePopoverLayout: Layout {
    let trigger: CGRect

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    static func origin(trigger: CGRect, card: CGSize, viewport: CGRect) -> CGPoint {
        let frame = viewport.insetBy(dx: 6, dy: 6)
        let below = frame.maxY - trigger.maxY
        let above = trigger.minY - frame.minY
        let top = card.height <= below || below >= above ? trigger.maxY : trigger.minY - card.height
        return CGPoint(x: max(frame.minX, min(trigger.midX - card.width / 2, frame.maxX - card.width)),
                       y: max(frame.minY, min(top, frame.maxY - card.height)))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard let view = subviews.first else { return }
        let card = view.sizeThatFits(.unspecified)
        let rect = trigger.offsetBy(dx: bounds.minX, dy: bounds.minY)
        view.place(at: Self.origin(trigger: rect, card: card, viewport: bounds),
                   anchor: .topLeading, proposal: ProposedViewSize(card))
    }
}

extension View {
    func usagePopover<Card: View>(isPresented: Bool, dismiss: @escaping () -> Void,
                                  @ViewBuilder card: @escaping () -> Card) -> some View {
        anchorPreference(key: UsageAnchorKey.self, value: .bounds) { anchor in
            guard isPresented else { return nil }
            return CardAnchor(anchor: anchor, card: AnyView(card().padding(.vertical, 8)), dismiss: dismiss)
        }
    }

    func oneUsageOverlay(enabled: Bool) -> some View {
        overlayPreferenceValue(UsageAnchorKey.self) { payload in
            if enabled, let payload {
                GeometryReader { geo in
                    let anchor = geo[payload.anchor]
                    ZStack(alignment: .topLeading) {
                        Button(action: payload.dismiss) { Color.clear.contentShape(Rectangle()) }
                            .buttonStyle(.plain).focusable(false).accessibilityHidden(true)
                        UsagePopoverLayout(trigger: anchor) { payload.card }
                    }
                    .background {
                        WindowMenuKeyboard { code in
                            guard code == 53 else { return false }
                            payload.dismiss()
                            return true
                        }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                }
            }
        }
    }
}

struct SessionBadgeActions {
    let onDashboard: () -> Void
    let onPrompts: () -> Void
    let onHandoff: () -> Void
}

struct WorkspaceSessionBadge: View {
    let slot: WorkspaceSlot
    @ObservedObject var sub2APIBilling = Sub2APIBillingMonitor.shared
    let actions: SessionBadgeActions
    @AppStorage(OnePricing.preferenceKey) private var pricing = Data()

    var body: some View {
        Group {
            if let terminal = slot.terminal {
                TerminalUsageBadge(terminal: terminal, pricing: $pricing, sub2APIBilling: sub2APIBilling, actions: actions)
            } else if let claude = slot.claude {
                ClaudeUsageBadge(session: claude, pricing: $pricing, sub2APIBilling: sub2APIBilling, actions: actions)
            } else {
                CodexUsageBadge(session: slot.session, pricing: $pricing, actions: actions)
            }
        }
        .id(slot.id)
        .task(id: slot.id) {
            guard slot.tool == .claude else { return }
            await sub2APIBilling.monitor()
        }
    }
}

private struct TranscriptUsage<Content: View>: View {
    let metrics: SessionBadgeMetrics
    @ObservedObject var index: TranscriptTokenIndex
    let messages: () -> [SessionMessage]
    @ViewBuilder let content: (SessionBadgeMetrics) -> Content

    var body: some View {
        content(metrics.withTokenFallback(index.total))
            .task(id: metrics.total == nil ? index.revision : nil) {
                guard metrics.total == nil, !Task.isCancelled else { return }
                await index.refresh(messages())
            }
    }
}

private struct CodexUsageBadge: View {
    @ObservedObject var session: Session
    @Binding var pricing: Data
    let actions: SessionBadgeActions
    @State private var loaded: (thread: String, path: String, log: LogSummary)?
    @State private var visible = false

    var body: some View {
        let summary = session.threads.first { $0.id == session.threadID }
        let log = loaded.flatMap { $0.thread == session.threadID && $0.path == summary?.rolloutPath ? $0.log : nil }
        let metrics = SessionBadgeMetrics(session: session, summary: summary, log: log, custom: pricing)
        TranscriptUsage(metrics: metrics, index: session.tokenIndex, messages: { session.messages }) { numbers in
            SessionStatusCapsule(tool: .codex, title: numbers.model ?? "Codex", source: "Codex", phase: session.phase,
                                 status: session.activityStatusText, numbers: numbers, prompts: visible ? session.messages.lazy.filter { $0.role == "user" }.count : 0,
                                 directory: session.projectURL, nativeCodex: true, pricing: $pricing, visible: $visible, actions: actions)
        }
        .task(id: DiskRevision(thread: session.threadID, path: summary?.rolloutPath, open: visible, ready: session.phase == .ready)) {
            guard let summary, let path = summary.rolloutPath else { loaded = nil; return }
            let entries = await DashboardIndex.shared.read([summary])
            guard !Task.isCancelled, session.threadID == summary.id else { return }
            loaded = entries[summary.id].map { (summary.id, path, $0) }
        }
    }

    private struct DiskRevision: Equatable {
        let thread: String?
        let path: String?
        let open: Bool
        let ready: Bool
    }
}

private struct ClaudeUsageBadge: View {
    @ObservedObject var session: ClaudeSession
    @Binding var pricing: Data
    @ObservedObject var sub2APIBilling: Sub2APIBillingMonitor
    let actions: SessionBadgeActions
    @State private var visible = false

    var body: some View {
        let metrics = session.badgeMetrics(customPricing: pricing,
                                           sub2APIMultiplier: sub2APIBilling.effectiveRateMultiplier)
        TranscriptUsage(metrics: metrics, index: session.tokenIndex, messages: { session.messages }) { numbers in
            SessionStatusCapsule(tool: .claude, title: numbers.model ?? "Claude Code", source: "Claude Code",
                                 phase: session.phase, status: session.badgeStatusText, numbers: numbers,
                                 prompts: visible ? session.messages.lazy.filter { $0.role == "user" }.count : 0,
                                 directory: session.projectURL, pricing: $pricing, visible: $visible, actions: actions)
        }
    }

}

private struct TerminalUsageBadge: View {
    @ObservedObject var terminal: ToolTerminal
    @Binding var pricing: Data
    @ObservedObject var sub2APIBilling: Sub2APIBillingMonitor
    let actions: SessionBadgeActions
    @State private var visible = false

    var body: some View {
        let metrics = terminal.badgeMetrics(customPricing: pricing,
                                            sub2APIMultiplier: sub2APIBilling.effectiveRateMultiplier)
        let name = terminal.tool == .shell ? terminal.shellName : terminal.tool.title
        let source = terminal.tool == .shell ? "Shell" : terminal.tool.title + " CLI"
        SessionStatusCapsule(tool: terminal.tool, title: metrics.model ?? name, source: source,
                             phase: terminal.badgePhase, status: terminal.badgeStatus, numbers: metrics,
                             prompts: terminal.tool == .shell || !terminal.prompts.isEmpty ? terminal.prompts.count : nil,
                             directory: terminal.projectURL,
                             pricing: $pricing, visible: $visible, actions: actions)
            .task { await terminal.observeBadgeMetrics() }
    }
}

private struct SessionStatusCapsuleLabel: View {
    let tool: WorkbenchTool
    let title: String
    let phase: SessionPhase
    let tint: Color
    let effort: String?
    let total: Int?
    let totalIsEstimated: Bool
    let fraction: Double?
    let visible: Bool
    let hovered: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @ViewBuilder
    private var effortBadge: some View {
        if let effort {
            Text(verbatim: effort.uppercased()).font(.system(size: 9, weight: .bold))
                .padding(.horizontal, 4).padding(.vertical, 1)
                .background(CardInk.blue.opacity(0.09), in: RoundedRectangle(cornerRadius: 4))
                .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(CardInk.blue.opacity(0.48), lineWidth: 0.8))
                .fixedSize()
        }
    }

    private var contents: some View {
        HStack(spacing: 6) {
            SessionStatusMark(phase: phase, tint: tint, dotSize: 6)
            OneToolGlyph(tool: tool, size: 15).foregroundStyle(CardInk.body)
            Text(verbatim: title).font(.system(size: 13, weight: .bold)).lineLimit(1).truncationMode(.tail)
                .frame(maxWidth: total == nil ? 165 : 135, alignment: .leading)
            effortBadge
            if let total {
                Rectangle().fill(CardInk.muted.opacity(0.24)).frame(width: 1, height: 15)
                HStack(spacing: 2) {
                    Image(systemName: "number").font(.system(size: 9, weight: .semibold))
                    Text((totalIsEstimated ? "~" : "") + SessionBadgeMetrics.compact(total))
                        .font(.system(size: 11, weight: .semibold, design: .monospaced))
                }
                .foregroundStyle(CardInk.body.opacity(0.88))
                .fixedSize()
                .accessibilityLabel("会话 Tokens \(totalIsEstimated ? "估算 " : "")\(SessionBadgeMetrics.compact(total))")
            }
            if let fraction {
                Rectangle().fill(CardInk.muted.opacity(0.24)).frame(width: 1, height: 15)
                HStack(spacing: 4) {
                    SessionContextRing(fraction: fraction).frame(width: 16, height: 16)
                    Text("\(Int((fraction * 100).rounded()))%")
                        .font(.system(size: 11, weight: .semibold, design: .monospaced))
                        .foregroundStyle(contextColor(fraction))
                }.fixedSize()
            }
        }
    }

    private var capsule: some View {
        contents
            .lineLimit(1).font(.system(size: 12, weight: .semibold)).monospacedDigit()
            .foregroundStyle(CardInk.body).padding(.horizontal, 13)
            .fixedSize(horizontal: true, vertical: false).frame(height: 30)
            .background(CardInk.raised, in: Capsule())
            .overlay(Capsule().strokeBorder(visible ? CardInk.blue.opacity(0.88) : (hovered ? CardInk.blue.opacity(0.55) : CardInk.edge),
                                            lineWidth: visible ? 1.1 : 0.9))
            .shadow(color: CardInk.blue.opacity(visible ? 0.12 : 0), radius: 5)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: visible)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: hovered)
    }

    private func contextColor(_ fraction: Double) -> Color {
        if fraction >= 0.9 { return CardInk.pink }
        if fraction >= 0.7 { return CardInk.amber }
        return CardInk.blue
    }

    var body: some View {
        capsule
            .contentShape(Rectangle())
    }
}

private struct SessionContextRing: View {
    let fraction: Double

    private var color: Color {
        if fraction >= 0.9 { return CardInk.pink }
        if fraction >= 0.7 { return CardInk.amber }
        return CardInk.blue
    }

    var body: some View {
        ZStack {
            Circle().stroke(CardInk.edge, lineWidth: 2)
            Circle()
                .trim(from: 0, to: min(1, max(0, fraction)))
                .stroke(color, style: StrokeStyle(lineWidth: 2, lineCap: .round))
                .rotationEffect(.degrees(-90))
        }
        .accessibilityHidden(true)
    }
}

private struct SessionStatusCapsule: View {
    let tool: WorkbenchTool
    let title: String
    let source: String
    let phase: SessionPhase
    let status: String
    let numbers: SessionBadgeMetrics
    let prompts: Int?
    let directory: URL?
    var nativeCodex = false
    @Binding var pricing: Data
    @Binding var visible: Bool
    let actions: SessionBadgeActions
    @State private var hovered = false
    @Environment(\.isEnabled) private var enabled

    private var contextLabel: String? {
        numbers.fraction.map { "上下文已占用 \(Int(($0 * 100).rounded()))%" }
    }

    private var tint: Color {
        switch phase {
        case .readOnly, .waiting: return CardInk.amber
        case .ready: return CardInk.green
        case .running, .connecting: return CardInk.blue
        case .failed: return CardInk.pink
        case .idle: return .gray
        }
    }

    var body: some View {
        Button { visible.toggle() } label: {
            SessionStatusCapsuleLabel(tool: tool, title: title, phase: phase, tint: tint,
                                      effort: numbers.effort, total: numbers.total, totalIsEstimated: numbers.totalIsEstimated, fraction: numbers.fraction,
                                      visible: visible, hovered: hovered)
        }
        .help([numbers.total.map { "会话 Tokens " + (numbers.totalIsEstimated ? "约 " : "") + SessionBadgeMetrics.compact($0) }, contextLabel,
               "点击查看会话用量详情"].compactMap { $0 }.joined(separator: " · "))
        .buttonStyle(.plain).accessibilityLabel(tool == .shell ? "终端状态详情" : "会话状态与用量详情")
        .accessibilityIdentifier("session-status-badge")
        .accessibilityValue([title, numbers.effort,
                             numbers.total.map { "会话 Tokens " + (numbers.totalIsEstimated ? "约 " : "") + SessionBadgeMetrics.compact($0) }, status, contextLabel]
            .compactMap { $0 }.joined(separator: "，"))
        .accessibilityAddTraits(visible ? .isSelected : [])
        .onHover { hovered = $0 }
        .usagePopover(isPresented: visible && enabled, dismiss: dismiss) {
            OneUsageCard(tool: tool, title: title, source: source, phase: phase, status: status, tint: tint,
                         numbers: numbers, promptCount: prompts, directory: directory, nativeCodex: nativeCodex,
                         actions: SessionBadgeActions(
                            onDashboard: { dismiss(); actions.onDashboard() }, onPrompts: { dismiss(); actions.onPrompts() },
                            onHandoff: { dismiss(); actions.onHandoff() }))
        }
        .onReceive(NotificationCenter.default.publisher(for: .showSystemResources)) { _ in dismiss() }
        .onChange(of: enabled) { enabled in if !enabled { dismiss() } }
        .onDisappear { dismiss() }
    }

    private func dismiss() { visible = false }
}

/// Sits in the space below the capsule, measured to match the capsule's intrinsic width.
struct SessionContextBar: View {
    let fraction: Double
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var color: Color {
        if fraction >= 0.9 { return CardInk.pink }
        if fraction >= 0.7 { return CardInk.amber }
        return CardInk.blue
    }

    var body: some View {
        HStack(spacing: 5) {
            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    Capsule().fill(CardInk.edge)
                    Capsule().fill(color).frame(width: geo.size.width * fraction)
                }
            }
            .frame(height: 3)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: fraction)
            Text(verbatim: "\(Int((fraction * 100).rounded()))%")
                .font(.system(size: 9, weight: .semibold, design: .monospaced))
                .foregroundStyle(color).fixedSize()
        }
        .frame(height: 10)
        .accessibilityHidden(true)
    }
}

private struct OneUsageCard: View {
    let tool: WorkbenchTool
    let title: String
    let source: String
    let phase: SessionPhase
    let status: String
    let tint: Color
    let numbers: SessionBadgeMetrics
    let promptCount: Int?
    let directory: URL?
    let nativeCodex: Bool
    let actions: SessionBadgeActions
    @ObservedObject private var themeAppearance = ThemeAppearance.shared
    private var showsUsage: Bool { nativeCodex || numbers.total != nil }
    private var showsContext: Bool { nativeCodex || numbers.window != nil || numbers.contextUsed != nil || numbers.fraction != nil }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                OneToolGlyph(tool: tool, size: 20).frame(width: 32, height: 32)
                    .background(CardInk.blue.opacity(0.07), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 6) {
                        Text(verbatim: title).font(.system(size: 15, weight: .semibold)).lineLimit(1)
                        if let effort = numbers.effort { Text(effort.uppercased()).bold().foregroundColor(CardInk.blue).font(.system(size: 11)) }
                    }
                    TimelineView(.periodic(from: .now, by: 60)) { time in
                        Text(verbatim: elapsed(at: time.date)).font(.system(size: 12)).foregroundStyle(CardInk.muted)
                    }
                }
                Spacer(minLength: 2)
                HStack(spacing: 6) {
                    SessionStatusMark(phase: phase, tint: tint, dotSize: 6)
                    Text(verbatim: status).foregroundColor(tint)
                }.font(.system(size: 12, weight: .semibold)).fixedSize()
            }.padding(.horizontal, 19).frame(height: 69)
            sectionDivider
            if showsUsage {
                HStack(spacing: 0) {
                    hero("会话 Tokens", (numbers.totalIsEstimated ? "~" : "") + SessionBadgeMetrics.compact(numbers.total), CardInk.blue)
                    Rectangle().fill(CardInk.edge.opacity(0.9)).frame(width: 1, height: 40)
                    VStack(alignment: .leading, spacing: 4) {
                        Text("当前模型").font(.system(size: 11, weight: .medium)).foregroundColor(CardInk.muted)
                        Text(verbatim: numbers.model ?? "—")
                            .font(.system(size: 13, weight: .semibold)).lineLimit(1).truncationMode(.middle)
                            .help(numbers.model ?? "尚未检测到模型")
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.leading, 16).padding(.trailing, 15)
                }.frame(height: 76)
                sectionDivider
            }
            if !nativeCodex, let directory {
                HStack(spacing: 8) {
                    Image(systemName: "folder")
                    Text(verbatim: directory.path).lineLimit(1).truncationMode(.middle).help(directory.path)
                    Spacer(minLength: 0)
                }
                .accessibilityElement(children: .ignore).accessibilityLabel("项目目录").accessibilityValue(directory.path)
                .font(.system(size: 12)).foregroundStyle(CardInk.muted).padding(.horizontal, 18).frame(height: 34)
                sectionDivider
            }
            HStack(spacing: 0) {
                if nativeCodex || numbers.hit != nil {
                    metric("缓存比", numbers.hit.map { "\($0)%" } ?? "—", CardInk.green).help("最近一次模型调用的缓存读取占输入的比例")
                }
                if let promptCount {
                    Button(action: actions.onPrompts) {
                        metric(tool == .shell ? "输入记录  ›" : "提示词  ›", "\(promptCount) 条", CardInk.violet)
                    }
                    .buttonStyle(.plain).accessibilityLabel(tool == .shell ? "查看输入记录" : "展开提示词足迹")
                }
                if nativeCodex || numbers.window != nil { metric("模型窗口", SessionBadgeMetrics.compact(numbers.window), CardInk.blue) }
                if !showsContext { handoff }
            }
            .padding(.horizontal, 18).frame(height: 59)
            if showsContext {
                sectionDivider
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 6) {
                        Text("上下文").fontWeight(.semibold).foregroundColor(CardInk.muted)
                        handoff
                        let used = numbers.contextUsed.map { SessionBadgeMetrics.compact($0) }
                        let capacity = numbers.window.map { SessionBadgeMetrics.compact($0) }
                        if let used {
                            Text(verbatim: [used, capacity].compactMap { $0 }.joined(separator: " / ")).foregroundColor(CardInk.body)
                        } else if let capacity {
                            Text(verbatim: "上限 " + capacity).foregroundColor(CardInk.body)
                        }
                        Spacer(minLength: 3)
                        if let capacity = numbers.window, let used = numbers.contextUsed {
                            Text("余 " + SessionBadgeMetrics.compact(max(0, capacity - used))).foregroundColor(CardInk.green)
                        }
                        if let fraction = numbers.fraction {
                            Text("\(Int((fraction * 100).rounded()))%")
                                .fontWeight(.semibold).foregroundColor(contextColor(fraction))
                        }
                    }.font(.system(size: 12)).lineLimit(1)
                    if let fraction = numbers.fraction {
                        GeometryReader { geo in
                            ZStack(alignment: .leading) {
                                Capsule().fill(CardInk.edge.opacity(0.48))
                                Capsule().fill(contextColor(fraction))
                                    .frame(width: geo.size.width * fraction)
                            }
                        }.frame(height: 5)
                    }
                }.padding(.horizontal, 18).frame(height: 57)
            }
            if tool == .codex || numbers.last?.cachedInput != nil || numbers.last?.output != nil {
                sectionDivider
                HStack(spacing: 9) {
                    if nativeCodex || numbers.last?.cachedInput != nil {
                        Text("读缓存  " + SessionBadgeMetrics.compact(numbers.last?.cachedInput)).foregroundColor(CardInk.muted)
                    }
                    if nativeCodex || numbers.last?.output != nil {
                        Text("输出  " + SessionBadgeMetrics.compact(numbers.last?.output)).foregroundColor(CardInk.muted)
                    }
                    Spacer(minLength: 0)
                    if tool == .codex {
                        Button(action: actions.onDashboard) { Label("打开 Dashboard", systemImage: "arrow.right") }
                            .foregroundStyle(CardInk.blue).buttonStyle(.plain).accessibilityLabel("查看用量")
                    }
                }.font(.system(size: 12, weight: .semibold)).padding(.horizontal, 18)
                    .frame(height: 45)
            }
        }
        .frame(width: 364).foregroundColor(CardInk.body)
        .background(CardInk.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(CardInk.edge.opacity(0.9)))
        .shadow(color: .black.opacity(0.36), radius: 16, y: 7)
        .preferredColorScheme(OneStyle.isLight(themeAppearance.effectiveTheme) ? .light : .dark)
        .accessibilityElement(children: .contain).accessibilityIdentifier("session-status-details")
    }

    private var sectionDivider: some View {
        Rectangle().fill(CardInk.edge.opacity(0.72)).frame(height: 1).padding(.horizontal, 18)
    }

    private var handoff: some View {
        Button(action: actions.onHandoff) {
            Text("交接").font(.system(size: 10, weight: .semibold))
                .padding(.horizontal, 6).padding(.vertical, 3)
                .background(CardInk.blue.opacity(0.10), in: RoundedRectangle(cornerRadius: 5))
                .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(CardInk.blue.opacity(0.42)))
        }.buttonStyle(.plain).accessibilityLabel("交接")
    }

    private func elapsed(at now: Date) -> String {
        guard let start = numbers.started else { return source }
        let mins = max(0, Int(now.timeIntervalSince(start)) / 60)
        let duration: String
        if mins >= 1440 { duration = "\(mins / 1440)d\((mins / 60) % 24)h" }
        else if mins >= 60 { duration = "\(mins / 60)h\(mins % 60)m" }
        else { duration = "\(mins)m" }
        return source + " · " + duration
    }

    private func hero(_ label: String, _ value: String, _ tint: Color) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(label).font(.system(size: 11, weight: .medium)).foregroundColor(CardInk.muted)
            Text(value).font(.system(size: 23, weight: .semibold)).foregroundColor(CardInk.body)
            Capsule().fill(tint.opacity(0.48)).frame(width: 20, height: 2)
        }.frame(maxWidth: .infinity, alignment: .leading).padding(.leading, 19).contentShape(Rectangle())
    }

    private func metric(_ label: String, _ value: String, _ tint: Color) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(label).font(.system(size: 11, weight: .medium)).foregroundColor(CardInk.muted)
            Text(value).font(.system(size: 17, weight: .semibold)).foregroundColor(tint)
        }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
    }

    private func contextColor(_ fraction: Double) -> Color {
        if fraction >= 0.9 { return CardInk.pink }
        if fraction >= 0.7 { return CardInk.amber }
        return CardInk.blue
    }
}
