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
    static let surface = OneStyle.ink(0x191925)
    static let raised = OneStyle.ink(0x252839)
    static let body = OneStyle.ink(0xe7e8f5)
    static let muted = OneStyle.ink(0xb8bfda)
    static let blue = OneStyle.ink(0x92b7ff)
    static let green = OneStyle.ink(0xa5dfae)
    static let amber = OneStyle.ink(0xffb57f)
    static let violet = OneStyle.ink(0xcfb0ff)
    static let pink = OneStyle.ink(0xf291b8)
    static let edge = OneStyle.ink(0x454b65)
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
                        Color.clear.contentShape(Rectangle()).onTapGesture(perform: payload.dismiss)
                            .accessibilityHidden(true)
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

struct OneUsageBadge: View {
    @ObservedObject var session: Session
    let onDashboard: () -> Void
    let onPrompts: () -> Void
    let onHandoff: () -> Void
    let statusOverride: String?
    let modelOverride: String?
    @State private var log: LogSummary?
    @State private var visible = false
    @State private var hovered = false
    @Environment(\.isEnabled) private var enabled
    @AppStorage(OnePricing.preferenceKey) private var customPricing = Data()

    init(session: Session, onDashboard: @escaping () -> Void, onPrompts: @escaping () -> Void,
         onHandoff: @escaping () -> Void, statusOverride: String? = nil, modelOverride: String? = nil) {
        self.session = session
        self.onDashboard = onDashboard
        self.onPrompts = onPrompts
        self.onHandoff = onHandoff
        self.statusOverride = statusOverride
        self.modelOverride = modelOverride
    }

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

    private var statusText: String {
        switch session.phase {
        case .ready: return session.messages.contains { $0.role == "assistant" } ? "已完成" : "就绪"
        case .running: return "运行中"
        case .waiting: return "等待输入"
        case .connecting: return "连接中"
        case .readOnly: return "只读"
        case .failed: return "出错"
        case .idle: return "未启动"
        }
    }

    var body: some View {
        let data = numbers
        Button { visible.toggle() } label: {
            HStack(spacing: 6) {
                Circle().fill(tint).frame(width: 6, height: 6)
                Image(systemName: "command").foregroundStyle(CardInk.body)
                Text(verbatim: modelOverride ?? data.model ?? "Codex").font(.system(size: 13, weight: .bold)).truncationMode(.tail)
                if let effort = data.effort {
                    Text(verbatim: effort.uppercased()).font(.system(size: 9, weight: .bold))
                        .padding(.horizontal, 4).padding(.vertical, 1)
                        .background(CardInk.blue.opacity(0.09), in: RoundedRectangle(cornerRadius: 4))
                        .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(CardInk.blue.opacity(0.48), lineWidth: 0.8))
                        .fixedSize()
                }
                Rectangle().fill(CardInk.muted.opacity(0.24)).frame(width: 1, height: 15)
                Text(verbatim: CardNumbers.compact(data.total)).foregroundStyle(CardInk.amber).fixedSize()
                Text("·").foregroundStyle(CardInk.muted)
                Text(verbatim: data.cost.label).foregroundStyle(CardInk.pink).fixedSize()
                Text("·").foregroundStyle(CardInk.muted)
                Text(statusOverride ?? statusText).foregroundStyle(tint).fixedSize()
            }
            .lineLimit(1).font(.system(size: 12, weight: .semibold, design: .monospaced))
            .foregroundStyle(CardInk.blue).padding(.horizontal, 12).frame(height: 30)
            .background(LinearGradient(colors: [OneStyle.ink(0x414a65), OneStyle.ink(0x2c3043)],
                                       startPoint: .leading, endPoint: .trailing), in: Capsule())
            .overlay(Capsule().strokeBorder(CardInk.blue.opacity(visible || hovered ? 0.95 : 0.56)))
            .shadow(color: CardInk.blue.opacity(hovered ? 0.19 : 0), radius: 4)
            .contentShape(Capsule())
        }
        .buttonStyle(.plain).accessibilityLabel("模型与用量详情")
        .accessibilityValue([modelOverride ?? data.model ?? "Codex", data.effort, CardNumbers.compact(data.total), data.cost.label,
                             statusOverride ?? statusText]
            .compactMap { $0 }.joined(separator: "，"))
        .accessibilityAddTraits(visible ? .isSelected : [])
        .onHover { hovered = $0 }
        .anchorPreference(key: UsageAnchorKey.self, value: .bounds) { anchor in
            guard visible && enabled else { return nil }
            return CardAnchor(anchor: anchor, card: AnyView(
                OneUsageCard(session: session, numbers: data, data: $customPricing,
                             onDashboard: { dismiss(); onDashboard() }, onPrompts: { dismiss(); onPrompts() },
                             onHandoff: { dismiss(); onHandoff() })
                    .padding(.vertical, 8)
            ), dismiss: dismiss)
        }
        .onChange(of: enabled) { enabled in if !enabled { dismiss() } }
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
    private func dismiss() { visible = false }
}

private struct OneUsageCard: View {
    @ObservedObject var session: Session
    let numbers: CardNumbers
    @Binding var data: Data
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
                Image(systemName: "command").font(.system(size: 17, weight: .semibold)).frame(width: 32, height: 32)
                    .background(CardInk.blue.opacity(0.07), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(CardInk.blue.opacity(0.48)))
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 6) {
                        Text(verbatim: numbers.model ?? "Codex").font(.system(size: 16, weight: .bold)).lineLimit(1)
                        if let effort = numbers.effort { Text(effort.uppercased()).bold().foregroundColor(CardInk.blue).font(.system(size: 11)) }
                    }
                    TimelineView(.periodic(from: .now, by: 60)) { time in
                        Text(verbatim: elapsed(at: time.date)).font(.system(size: 12)).foregroundStyle(CardInk.muted)
                    }
                }
                Spacer(minLength: 2)
                HStack(spacing: 6) {
                    Circle().fill(state.1).frame(width: 6, height: 6)
                    Text(state.0).foregroundColor(state.1)
                }.font(.system(size: 12, weight: .semibold)).fixedSize()
            }.padding(.horizontal, 19).frame(height: 69)
                .background(LinearGradient(colors: [CardInk.raised, CardInk.surface], startPoint: .topLeading, endPoint: .bottomTrailing))
            Divider()
            HStack(spacing: 0) {
                Button {
                    editing = true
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
            .padding(.horizontal, 18).frame(height: 59).background(CardInk.raised.opacity(0.58))
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 6) {
                    Text("上下文").fontWeight(.bold).foregroundColor(CardInk.violet)
                    Button(action: onHandoff) {
                        Text("交接").font(.system(size: 10, weight: .semibold))
                            .padding(.horizontal, 6).padding(.vertical, 3)
                            .background(CardInk.blue.opacity(0.10), in: RoundedRectangle(cornerRadius: 5))
                            .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(CardInk.blue.opacity(0.42)))
                            .contentShape(Rectangle())
                    }.buttonStyle(.plain).accessibilityLabel("交接")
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
                Button(action: onDashboard) {
                    HStack(spacing: 4) {
                        Text("打开 Dashboard")
                        Image(systemName: "arrow.right")
                    }
                }.foregroundStyle(CardInk.blue).buttonStyle(.plain).accessibilityLabel("查看用量")
            }.font(.system(size: 12, weight: .semibold)).padding(.horizontal, 18)
                .frame(height: 45).background(.black.opacity(0.27))
        }
        .frame(width: 364).foregroundColor(CardInk.body)
        .background(CardInk.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(CardInk.edge.opacity(0.72)))
        .shadow(color: .black.opacity(0.25), radius: 10, y: 5)
        .preferredColorScheme(.dark)
    }

    private func elapsed(at now: Date) -> String {
        guard let start = numbers.started else { return "Codex" }
        let mins = max(0, Int(now.timeIntervalSince(start)) / 60)
        let duration: String
        if mins >= 1440 { duration = "\(mins / 1440)d\((mins / 60) % 24)h" }
        else if mins >= 60 { duration = "\(mins / 60)h\(mins % 60)m" }
        else { duration = "\(mins)m" }
        return "Codex · 已运行 " + duration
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
        }.frame(maxWidth: .infinity, alignment: .leading).foregroundColor(tint).contentShape(Rectangle())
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
        }
        .padding(15)
        .frame(width: 258)
        .preferredColorScheme(.dark)
        .background(WindowMenuKeyboard { code in
            guard code == 53 else { return false }
            close()
            return true
        })
        .onExitCommand(perform: close)
        .onAppear {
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
