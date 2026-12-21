import AppKit
import SwiftUI

enum NWInk {
    private static var theme: String { ThemeAppearance.shared.effectiveTheme }
    static var base: Color { OneStyle.background(theme) }
    static var panel: Color { OneStyle.sidebar(theme) }
    static var raised: Color { OneStyle.raisedSurface(theme) }
    static var edge: Color { OneStyle.edgeStroke(theme) }
    static var specular: Color { OneStyle.specularHighlight(theme) }
    static var green: Color { OneStyle.accent(theme == "Obsidian" ? 1 : 2, theme: theme) }
    static var emerald: Color { OneStyle.accent(2, theme: theme) }
    static var text: Color { OneStyle.text(theme) }
    static var muted: Color { OneStyle.mutedText(theme) }
    static var cyan: Color { OneStyle.accent(1, theme: theme) }
    static var amber: Color { OneStyle.accent(3, theme: theme) }
    static var pink: Color { OneStyle.accent(4, theme: theme) }
    static func mono(_ size: CGFloat, _ weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight, design: .monospaced)
    }
}

struct NullwaveMark: View {
    var body: some View {
        Canvas { ctx, size in
            let k = min(size.width, size.height) / 40
            ctx.scaleBy(x: k, y: k)
            var ribbon = Path()
            ribbon.addLines([CGPoint(x: 2,y: 29), CGPoint(x: 10,y: 9), CGPoint(x: 16,y: 9),
                             CGPoint(x: 23,y: 22), CGPoint(x: 29,y: 9), CGPoint(x: 37,y: 9),
                             CGPoint(x: 28,y: 31), CGPoint(x: 22,y: 31), CGPoint(x: 15,y: 18),
                             CGPoint(x: 10,y: 29)])
            ribbon.closeSubpath()
            ctx.fill(ribbon, with: .color(NWInk.green))
        }.accessibilityHidden(true)
    }
}

struct ChromeButton: View {
    let symbol: String
    let label: String
    var active = false
    let action: () -> Void
    @State private var hover = false
    var body: some View {
        Button(action: action) {
            Image(systemName: symbol).font(.system(size: 14, weight: .medium))
                .foregroundStyle(active ? NWInk.green : (hover ? NWInk.text : NWInk.muted))
                .frame(width: 29, height: 28).background(hover ? NWInk.raised : .clear)
                .contentShape(Rectangle())
        }.buttonStyle(StationInteraction(tint: NWInk.cyan)).help(label).accessibilityLabel(label)
            .onHover { hover = $0 }
    }
}

struct StationResizeHandle: View {
    @Binding var fraction: CGFloat
    let available: CGFloat
    let limits: ClosedRange<CGFloat>
    @State private var start: CGFloat?
    @State private var hover = false
    var body: some View {
        ZStack {
            NWInk.panel
            Capsule().fill(hover || start != nil ? NWInk.green : NWInk.muted.opacity(0.65))
                .frame(width: 32, height: 2)
        }.frame(height: 7).contentShape(Rectangle())
            .onHover { hover = $0 }
            .gesture(DragGesture(minimumDistance: 0, coordinateSpace: .global)
                .onChanged { value in
                    if start == nil { start = fraction }
                    fraction = min(limits.upperBound, max(limits.lowerBound, (start ?? fraction) - value.translation.height / max(1, available)))
                }
                .onEnded { _ in start = nil })
            .help("拖动调整上下区域的高度")
            .accessibilityLabel("调整下方面板高度")
            .accessibilityAdjustableAction { direction in
                fraction = min(limits.upperBound, max(limits.lowerBound, fraction + (direction == .increment ? 0.05 : -0.05)))
            }
    }
}

struct StationStatus: View {
    @ObservedObject var shelf: ProjectShelf
    @StateObject private var telemetry = OneTelemetry()
    let showsChart: Bool
    let compact: Bool
    var onSessionStatus: ((Workspace, WorkspaceSlot) -> Void)? = nil

    @State private var showingDetails = false
    @State private var windowVisible = false
    @Environment(\.isEnabled) private var enabled

    var body: some View {
        let sessionStatus = shelf.sessionStatusCounts
        HStack(spacing: 4) {
            Button { showingDetails.toggle() } label: { statusLabel }
                .buttonStyle(StationInteraction(tint: NWInk.cyan, radius: 13))
                .accessibilityLabel("本机资源与进程")
                .accessibilityIdentifier("system-resource-badge")
                .accessibilityValue(sessionStatus.accessibilityText + "，CPU \(cpuText)，内存 \(memoryText)，上传 \(spokenRate(upload))，下载 \(spokenRate(download))")
                .accessibilityAddTraits(showingDetails ? .isSelected : [])
                .help("↑ 整机上传速度，↓ 整机下载速度。点击查看资源曲线和进程排行。")
                .usagePopover(isPresented: showingDetails && enabled, dismiss: { showingDetails = false }) {
                    SystemResourceMonitor(telemetry: telemetry, windowVisible: windowVisible)
                }

            if sessionStatus.needsAttention > 0 {
                sessionCountButton(sessionStatus.needsAttention, symbol: "hand.raised.fill",
                                   label: "待处理", tint: NWInk.amber, kind: .attention)
            }
            if sessionStatus.failed > 0 {
                sessionCountButton(sessionStatus.failed, symbol: "exclamationmark.triangle.fill",
                                   label: "出错", tint: NWInk.amber, kind: .failed)
            }
            if sessionStatus.unreadCompleted > 0 {
                sessionCountButton(sessionStatus.unreadCompleted, symbol: "checkmark.circle.fill",
                                   label: "新完成", tint: NWInk.emerald, kind: .completed)
            }
        }
        .background {
            BackdropWindowObserver { visible in
                windowVisible = visible
                if visible { telemetry.start() } else { telemetry.stop() }
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: .showSystemResources)) { _ in showingDetails = true }
        .onChange(of: enabled) { if !$0 { showingDetails = false } }
        .onDisappear {
            showingDetails = false
            telemetry.stop()
        }
    }

    private enum SessionStatusKind: String { case attention, failed, completed }

    private func sessionCountButton(_ count: Int, symbol: String, label: String, tint: Color,
                                    kind: SessionStatusKind) -> some View {
        Button {
            for owner in shelf.projects {
                guard let slot = owner.slots.first(where: { slot in
                    switch kind {
                    case .attention: return slot.attention != nil
                    case .failed: return slot.phase == .failed
                    case .completed: return shelf.isCompletionUnread(slot, in: owner)
                    }
                }) else { continue }
                if let onSessionStatus { onSessionStatus(owner, slot) }
                else {
                    shelf.activate(owner)
                    owner.selectSlot(slot.id)
                    shelf.markCompletionSeen(slot, in: owner)
                }
                break
            }
        } label: {
            Label(String(count), systemImage: symbol)
                .font(NWInk.mono(10, .semibold)).monospacedDigit()
                .foregroundStyle(tint)
                .padding(.horizontal, 7).frame(height: 27)
                .background(tint.opacity(0.11), in: Capsule())
                .overlay(Capsule().strokeBorder(tint.opacity(0.32), lineWidth: 0.75))
                .contentShape(Capsule())
        }
        .buttonStyle(StationInteraction(tint: tint, radius: 13))
        .accessibilityIdentifier("session-\(kind.rawValue)-count")
        .accessibilityLabel("\(count) 个\(label)会话")
        .help("选择一个\(label)会话")
    }

    private var cpuText: String { telemetry.cpu.map { "\($0)%" } ?? "—" }
    private var memoryText: String { telemetry.memoryGiB.map { String(format: "%.1fG", $0) } ?? "—" }
    private var upload: Double? { telemetry.history.last?.uploadBytesPerSecond }
    private var download: Double? { telemetry.history.last?.downloadBytesPerSecond }

    private func spokenRate(_ rate: Double?) -> String {
        rate == nil ? "暂无数据" : NetworkRateFormat.string(rate)
    }

    private var statusLabel: some View {
        let sessionStatus = shelf.sessionStatusCounts
        return Group {
            if compact {
                VStack(alignment: .leading, spacing: 0) {
                    networkRow("arrow.up", rate: upload)
                    networkRow("arrow.down", rate: download)
                }
            } else {
                HStack(spacing: showsChart ? 7 : 5) {
                    Text(verbatim: "\(sessionStatus.total) 会话")
                    separator
                    if showsChart {
                        cpuLabel
                        Canvas { context, size in
                            for (index, sample) in telemetry.samples.suffix(19).enumerated() {
                                let height = max(2, sample * size.height)
                                let rect = CGRect(x: CGFloat(index) * 2, y: size.height - height, width: 1.2, height: height)
                                context.fill(Path(roundedRect: rect, cornerRadius: 0.6), with: .color(NWInk.green))
                            }
                        }.frame(width: 38, height: 13).accessibilityHidden(true)
                        separator
                        memoryLabel
                    } else {
                        VStack(alignment: .leading, spacing: 0) {
                            cpuLabel
                            memoryLabel
                        }
                    }
                    separator
                    VStack(alignment: .leading, spacing: 0) {
                        networkRow("arrow.up", rate: upload)
                        networkRow("arrow.down", rate: download)
                    }.font(NWInk.mono(10, .semibold)).foregroundStyle(NWInk.text)
                }
            }
        }
        .font(NWInk.mono(showsChart ? 11 : 10)).monospacedDigit().foregroundStyle(NWInk.muted).lineLimit(1)
        .padding(.horizontal, compact ? 7 : (showsChart ? 9 : 7)).frame(height: 30)
        .background(NWInk.base.opacity(0.76), in: Capsule())
        .overlay(Capsule().strokeBorder(showingDetails ? NWInk.cyan.opacity(0.75) : NWInk.edge.opacity(0.85), lineWidth: 0.85))
        .overlay(Capsule().inset(by: 0.8).strokeBorder(NWInk.specular, lineWidth: 0.6))
        .contentShape(Capsule())
    }

    private var separator: some View { Capsule().fill(NWInk.edge).frame(width: 1, height: 15) }

    private var cpuLabel: some View {
        Text(verbatim: "CPU 100%").hidden()
            .overlay(alignment: .leading) { Text(verbatim: "CPU " + cpuText) }
    }

    private var memoryLabel: some View {
        ZStack(alignment: .leading) {
            Text(verbatim: "MEM 999.9G").hidden()
            Text(verbatim: "MEM " + memoryText)
        }
    }

    private func networkRow(_ symbol: String, rate: Double?) -> some View {
        HStack(spacing: 3) {
            Image(systemName: symbol).font(.system(size: 9, weight: .bold))
            Text(verbatim: "999.9 K/s").hidden()
                .overlay(alignment: .leading) { Text(verbatim: NetworkRateFormat.string(rate, compact: true)) }
        }
    }
}

/// Compositor-friendly pointer feedback with zero 60fps TimelineView click timers.
struct StationInteraction: ButtonStyle {
    var tint = NWInk.green
    var radius: CGFloat = 6
    func makeBody(configuration: Configuration) -> some View {
        Surface(label: configuration.label, pressed: configuration.isPressed, tint: tint, radius: radius)
    }
    private struct Surface: View {
        let label: ButtonStyleConfiguration.Label
        let pressed: Bool
        let tint: Color
        let radius: CGFloat
        @State private var hover = false
        @Environment(\.accessibilityReduceMotion) private var reduceMotion
        var body: some View {
            let shape = UnevenRoundedRectangle(
                cornerRadii: RectangleCornerRadii(topLeading: radius,
                                                  bottomLeading: radius * 0.76,
                                                  bottomTrailing: radius,
                                                  topTrailing: radius * 0.7),
                style: .continuous
            )
            label
                .background(LinearGradient(colors: [tint.opacity(pressed ? 0.22 : hover ? 0.12 : 0), .clear],
                                           startPoint: .topLeading, endPoint: .bottomTrailing), in: shape)
                .overlay { shape.strokeBorder(tint.opacity(pressed ? 0.72 : hover ? 0.42 : 0), lineWidth: 0.9).allowsHitTesting(false) }
                .shadow(color: tint.opacity(pressed ? 0.22 : hover ? 0.14 : 0), radius: pressed ? 5 : 2.5)
                .scaleEffect(pressed && !reduceMotion ? 0.985 : hover && !reduceMotion ? 1.012 : 1)
                .offset(y: hover && !pressed && !reduceMotion ? -0.8 : 0)
                .animation(reduceMotion ? nil : .spring(response: 0.24, dampingFraction: 0.8), value: hover)
                .animation(reduceMotion ? nil : .easeOut(duration: 0.08), value: pressed)
                .onHover { hover = $0 }
        }
    }
}

struct StationToolStrip: View {
    @ObservedObject var shelf: ProjectShelf
    let splitOpen: Bool
    let run: (Action) -> Void

    var body: some View {
        HStack(spacing: 10) {
            command("分屏终端", action: .splitTerminal, selected: splitOpen)
            NWInk.edge.frame(width: 1, height: 15)
            ViewThatFits(in: .horizontal) {
                if let path = shelf.current.projectURL?.path {
                    Text(verbatim: (path as NSString).abbreviatingWithTildeInPath)
                        .lineLimit(1).fixedSize()
                }
                Text(verbatim: shelf.current.projectURL?.lastPathComponent ?? "未打开项目").lineLimit(1)
            }.layoutPriority(-1)
            Spacer(minLength: 2)
            if shelf.current.selectedID != nil {
                command("聚焦会话", action: .terminal, selected: false)
            }
        }.font(NWInk.mono(10)).foregroundStyle(NWInk.muted).padding(.horizontal, 12)
            .frame(height: 34).background(NWInk.panel)
            .overlay(alignment: .top) { NWInk.edge.frame(height: 1) }
    }

    private func command(_ title: String, action: Action, selected: Bool) -> some View {
        Button { run(action) } label: {
            HStack(spacing: 5) {
                Image(systemName: action.symbol)
                    .foregroundStyle(selected ? NWInk.green : NWInk.muted)
                Text(title).font(.system(size: 11, weight: .medium))
                StationKeycap(text: action.shortcut)
            }.foregroundStyle(selected ? NWInk.green : NWInk.text)
                .padding(.horizontal, 5).frame(height: 25)
                .background(selected ? NWInk.raised : Color.clear, in: Capsule())
                .contentShape(Rectangle())
        }.fixedSize().buttonStyle(StationInteraction(radius: 12)).help(action.title + "  " + action.shortcut)
    }
}

enum NullwavePreferences {
    static func importEditorPreferences(_ prefs: UserDefaults = .standard) {
        guard !prefs.bool(forKey: "nullwave.preferencesImported") else { return }
        let legacy = prefs.persistentDomain(forName: "local.codexworkbench.desktop") ?? [:]
        for key in [TerminalTypography.familyKey, TerminalTypography.sizeKey, TerminalTypography.heightKey,
                    TerminalTypography.weightKey, TerminalTypography.trackingKey,
                    "oneComposerCommandReturn", "oneComposerVim", "oneComposerSavedPresets", "onePinnedProjects",
                    "oneProjectLocation", "oneModelRateOverrides", "oneRestore",
                    "nullwave.fileWordWrap", "nullwave.editorTabSize"] {
            if prefs.object(forKey: key) == nil, let value = legacy[key] { prefs.set(value, forKey: key) }
        }
        prefs.set(true, forKey: "nullwave.preferencesImported")
    }
}
