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
        return Self.catalog[model]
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

private enum CardInk {
    static let surface = NWInk.panel
    static let body = NWInk.text
    static let blue = NWInk.green
    static let green = OneStyle.ink(0x8ed9b0)
    static let amber = NWInk.amber
    static let violet = OneStyle.ink(0xa0c2a7)
    static let pink = OneStyle.ink(0xefb594)
    static let edge = NWInk.edge
}

private struct CardNumbers {
    let total: Int?
    let last: SessionUsage?
    let window: Int?
    let model: String?
    let effort: String?
    let started: Date?
    let cost: UsageCost

    @MainActor init(session: Session, summary: SessionThread?, log: LogSummary?, custom: Data) {
        let pricing = OnePricing(custom: custom)
        let diskTotal = log?.totalUsage?.total
        let newer = session.usage.map { $0.total >= (diskTotal ?? 0) } ?? false
        total = newer ? session.usage?.total : diskTotal
        last = newer ? (session.lastUsage ?? log?.lastUsage) : log?.lastUsage
        window = newer ? (session.contextWindow ?? log?.contextWindow) : log?.contextWindow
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
    var contextUsed: Int? { last?.input ?? last?.total }
    var fraction: Double? {
        guard let used = contextUsed, let window, window > 0 else { return nil }
        return min(1, Double(used) / Double(window))
    }
}

private struct CardAnchor {
    let anchor: Anchor<CGRect>
    let card: AnyView
    let pinned: Bool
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
    func oneUsageOverlay(enabled: Bool) -> some View {
        overlayPreferenceValue(UsageAnchorKey.self) { payload in
            if enabled, let payload {
                GeometryReader { geo in
                    let anchor = geo[payload.anchor]
                    ZStack(alignment: .topLeading) {
                        if payload.pinned { Color.clear.contentShape(Rectangle()).onTapGesture(perform: payload.dismiss) }
                        UsagePopoverLayout(trigger: anchor) { payload.card }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                }
            }
        }
    }
}

struct OneUsageBadge: View {
    @ObservedObject var session: Session
    let onDashboard: () -> Void
    let onPrompts: () -> Void
    let onHandoff: () -> Void
    @State private var log: LogSummary?
    @State private var visible = false
    @State private var pinned = false
    @State private var closeTask: Task<Void, Never>?
    @AppStorage(OnePricing.preferenceKey) private var customPricing = Data()

    private var summary: SessionThread? { session.threads.first { $0.id == session.threadID } }
    private var numbers: CardNumbers { CardNumbers(session: session, summary: summary, log: log, custom: customPricing) }
    private var tint: Color {
        switch session.phase {
        case .readOnly, .waiting: return CardInk.amber
        case .ready: return CardInk.green
        case .running, .connecting: return CardInk.blue
        case .failed: return CardInk.pink
        case .idle: return .gray
        }
    }

    var body: some View {
        let data = numbers
        Button {
            if pinned { dismiss() } else { closeTask?.cancel(); pinned = true; visible = true }
        } label: {
            HStack(spacing: 6) {
                Circle().fill(tint).frame(width: 6, height: 6)
                OneToolGlyph(tool: .codex, size: 15)
                Text(verbatim: data.model ?? "Codex").font(.system(size: 13, weight: .bold)).lineLimit(1)
                if let effort = data.effort {
                    Text(effort.uppercased()).font(.system(size: 9, weight: .bold))
                        .padding(.horizontal, 5).padding(.vertical, 1)
                        .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(CardInk.blue.opacity(0.55), lineWidth: 0.8))
                }
                Rectangle().fill(.white.opacity(0.09)).frame(width: 1, height: 22)
                Text(CardNumbers.compact(data.total)).foregroundColor(CardInk.amber)
                Text("·").foregroundColor(.secondary)
                Text(data.cost.label).foregroundColor(CardInk.pink)
            }
            .lineLimit(1).font(.system(size: 12, weight: .semibold, design: .monospaced))
            .foregroundColor(CardInk.blue).padding(.horizontal, 11).frame(height: 28)
            .background(CardInk.blue.opacity(visible ? 0.14 : 0.035))
            .overlay(Rectangle().strokeBorder(visible ? CardInk.blue.opacity(0.7) : CardInk.edge))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain).accessibilityLabel("模型与用量详情")
        .accessibilityValue([data.model ?? "Codex", CardNumbers.compact(data.total), data.cost.label].joined(separator: "，"))
        .onHover(perform: hover)
        .anchorPreference(key: UsageAnchorKey.self, value: .bounds) { anchor in
            guard visible else { return nil }
            return CardAnchor(anchor: anchor, card: AnyView(
                OneUsageCard(session: session, numbers: data, data: $customPricing,
                             onRates: { pinned = true }, onDashboard: { dismiss(); onDashboard() },
                             onPrompts: { dismiss(); onPrompts() }, onHandoff: { dismiss(); onHandoff() })
                    .padding(.vertical, 6).contentShape(Rectangle()).onHover(perform: hover)
            ), pinned: pinned, dismiss: dismiss)
        }
        .task(id: DiskRevision(thread: session.threadID, path: summary?.rolloutPath, active: visible, ready: session.phase == .ready)) {
            guard let summary, summary.rolloutPath != nil else { log = nil; return }
            let entries = await DashboardIndex.shared.read([summary])
            guard !Task.isCancelled, session.threadID == summary.id else { return }
            log = entries[summary.id]
        }
        .onDisappear { dismiss() }
    }

    private struct DiskRevision: Equatable {
        let thread: String?
        let path: String?
        let active: Bool
        let ready: Bool
    }
    private func dismiss() { closeTask?.cancel(); pinned = false; visible = false }
    private func hover(_ inside: Bool) {
        closeTask?.cancel()
        if inside { visible = true }
        else if !pinned {
            closeTask = Task { @MainActor in
                try? await Task.sleep(nanoseconds: 220_000_000)
                if !Task.isCancelled && !pinned { visible = false }
            }
        }
    }
}

private struct OneUsageCard: View {
    @ObservedObject var session: Session
    let numbers: CardNumbers
    @Binding var data: Data
    let onRates: () -> Void
    let onDashboard: () -> Void
    let onPrompts: () -> Void
    let onHandoff: () -> Void
    @State private var editing = false

    private var state: (String, Color) {
        switch session.phase {
        case .ready: return (session.messages.contains { $0.role == "assistant" } ? "已完成" : "就绪", CardInk.green)
        case .running: return ("运行中", CardInk.blue)
        case .waiting: return ("等待输入", CardInk.amber)
        case .connecting: return ("连接中", CardInk.blue)
        case .readOnly: return ("只读", CardInk.amber)
        case .failed: return ("出错", CardInk.pink)
        case .idle: return ("未启动", .gray)
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                OneToolGlyph(tool: .codex, size: 18).frame(width: 32, height: 32)
                    .background(CardInk.blue.opacity(0.07), in: RoundedRectangle(cornerRadius: 2))
                    .overlay(RoundedRectangle(cornerRadius: 2).strokeBorder(CardInk.blue.opacity(0.48)))
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 6) {
                        Text(verbatim: numbers.model ?? "Codex").font(.system(size: 16, weight: .bold)).lineLimit(1)
                        if let effort = numbers.effort { Text(effort.uppercased()).bold().foregroundColor(CardInk.blue).font(.system(size: 11)) }
                    }
                    TimelineView(.periodic(from: .now, by: 60)) { time in
                        Text(elapsed(at: time.date)).font(.system(size: 12)).foregroundColor(CardInk.body)
                    }
                }
                Spacer(minLength: 2)
                HStack(spacing: 6) {
                    Circle().fill(state.1).frame(width: 6, height: 6)
                    Text(state.0).foregroundColor(state.1)
                }.font(.system(size: 12, weight: .semibold)).fixedSize()
            }.padding(.horizontal, 19).frame(height: 69)
                .background(CardInk.blue.opacity(0.05))
            Divider()
            HStack(spacing: 0) {
                Button {
                    onRates(); editing = true
                } label: {
                    hero("花费", numbers.cost.label, CardInk.pink)
                }
                .buttonStyle(.plain).help(numbers.cost.detail + "。点击查看或设置模型费率")
                .accessibilityLabel("花费与模型费率").accessibilityValue(numbers.cost.label)
                .disabled(numbers.model == nil)
                .popover(isPresented: $editing) {
                    if let model = numbers.model { RateEditor(model: model, data: $data, close: { editing = false }) }
                }
                hero("Tokens", CardNumbers.compact(numbers.total), CardInk.amber)
            }.frame(height: 76)
            HStack(spacing: 0) {
                metric("缓存比", numbers.hit.map { "\($0)%" } ?? "—", CardInk.green).help("最近一次模型调用的缓存读取占输入的比例")
                Button(action: onPrompts) { metric("提示词  ›", "\(session.messages.filter { $0.role == "user" }.count) 条", CardInk.violet) }
                    .buttonStyle(.plain).accessibilityLabel("展开提示词足迹")
                metric("模型窗口", CardNumbers.compact(numbers.window), CardInk.blue)
            }
            .padding(.horizontal, 18).frame(height: 59).background(CardInk.blue.opacity(0.054))
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 6) {
                    Text("上下文").fontWeight(.bold).foregroundColor(CardInk.violet)
                    Button("交接", action: onHandoff).buttonStyle(.plain)
                        .font(.system(size: 10, weight: .semibold)).padding(.horizontal, 6).padding(.vertical, 2)
                        .background(CardInk.blue.opacity(0.10), in: RoundedRectangle(cornerRadius: 4))
                        .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(CardInk.blue.opacity(0.42)))
                    Text(CardNumbers.compact(numbers.contextUsed) + " / " + CardNumbers.compact(numbers.window)).foregroundColor(CardInk.body)
                    Spacer(minLength: 3)
                    if let capacity = numbers.window, let used = numbers.contextUsed {
                        Text("余 " + CardNumbers.compact(max(0, capacity - used))).foregroundColor(CardInk.green)
                    }
                    Text(numbers.fraction.map { "\(Int(($0 * 100).rounded()))%" } ?? "—").bold().foregroundColor(CardInk.blue)
                }.font(.system(size: 12)).lineLimit(1)
                GeometryReader { geo in
                    ZStack(alignment: .leading) {
                        Capsule().fill(CardInk.edge.opacity(0.48))
                        Capsule().fill(LinearGradient(colors: [CardInk.violet, CardInk.blue], startPoint: .leading, endPoint: .trailing))
                            .frame(width: geo.size.width * (numbers.fraction ?? 0))
                    }
                }.frame(height: 5)
            }.padding(.horizontal, 18).frame(height: 57).background(.black.opacity(0.13))
            Divider()
            HStack(spacing: 9) {
                Text("读缓存  " + CardNumbers.compact(numbers.last?.cachedInput)).foregroundColor(CardInk.green)
                Text("·").foregroundColor(.secondary)
                Text("输出  " + CardNumbers.compact(numbers.last?.output)).foregroundColor(CardInk.amber)
                Spacer(minLength: 0)
                Button("查看用量", action: onDashboard).foregroundColor(CardInk.blue).buttonStyle(.plain)
            }.font(.system(size: 12, weight: .semibold)).padding(.horizontal, 18)
                .frame(height: 45).background(.black.opacity(0.27))
        }
        .frame(width: 348).foregroundColor(CardInk.body)
        .background(CardInk.surface, in: RoundedRectangle(cornerRadius: 3))
        .clipShape(RoundedRectangle(cornerRadius: 3))
        .overlay(RoundedRectangle(cornerRadius: 3).strokeBorder(CardInk.edge.opacity(0.72)))
        .shadow(color: .black.opacity(0.25), radius: 10, y: 5)
        .preferredColorScheme(.dark)
    }

    private func elapsed(at now: Date) -> String {
        guard let start = numbers.started else { return "创建时间未知" }
        let mins = max(0, Int(now.timeIntervalSince(start)) / 60)
        if mins >= 60 { return "已运行 \(mins / 60)h\(mins % 60)m" }
        return "已运行 \(mins)m"
    }

    private func hero(_ label: String, _ value: String, _ tint: Color) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(label).font(.system(size: 11, weight: .semibold)).foregroundColor(tint)
            Text(value).font(.system(size: 22, weight: .bold)).foregroundColor(tint)
            Capsule().fill(tint.opacity(0.48)).frame(width: 20, height: 2)
        }.frame(maxWidth: .infinity, alignment: .leading).padding(.leading, 19).contentShape(Rectangle())
    }

    private func metric(_ label: String, _ value: String, _ tint: Color) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(label).font(.system(size: 11, weight: .semibold))
            Text(value).font(.system(size: 17, weight: .bold))
        }.frame(maxWidth: .infinity, alignment: .leading).foregroundColor(tint)
    }
}

private struct RateEditor: View {
    let model: String
    @Binding var data: Data
    let close: () -> Void
    @State private var inputs: [String] = []
    private let labels = ["输入", "输出", "读缓存", "写缓存"]
    var body: some View {
        VStack(alignment: .leading, spacing: 9) {
            Text(model + " · 模型费率").bold()
            Text("USD / 百万 Tokens · API 等值估算").font(.caption).foregroundColor(.secondary)
            if inputs.count == 4 {
                ForEach(labels.indices, id: \.self) { i in
                    HStack {
                        Text(labels[i]).frame(width: 48, alignment: .leading)
                        TextField("单价", text: $inputs[i]).textFieldStyle(.roundedBorder)
                    }
                }
            }
            HStack {
                Button("使用内置单价") { save(nil) }
                Spacer()
                Button("保存") { if let rate { save(rate) } }.disabled(rate == nil)
            }
        }.padding(15).frame(width: 258).preferredColorScheme(.dark).onAppear {
            let current = OnePricing(custom: data).rate(for: model)
            inputs = [current?.input, current?.output, current?.cached, current?.written].map { $0.map { String($0) } ?? "" }
        }
    }
    private var rate: ModelRate? {
        let values = inputs.compactMap { Double($0.trimmingCharacters(in: .whitespacesAndNewlines)) }
        guard values.count == 4, values.allSatisfy({ $0.isFinite && $0 >= 0 }) else { return nil }
        return ModelRate(values[0], values[1], values[2], values[3])
    }
    private func save(_ value: ModelRate?) {
        var pricing = OnePricing(custom: data)
        if let encoded = pricing.encode(value, for: model) { data = encoded; close() }
    }
}
