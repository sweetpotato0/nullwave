import AppKit
import SwiftUI

enum NWInk {
    static let base = OneStyle.ink(0x0b100e)
    static let panel = OneStyle.ink(0x101612)
    static let raised = OneStyle.ink(0x1a231b)
    static let edge = OneStyle.ink(0x2b372e)
    static let green = OneStyle.ink(0xb5ff69)
    static let text = OneStyle.ink(0xe4eae0)
    static let muted = OneStyle.ink(0x91a095)
    static let cyan = OneStyle.ink(0x72dfdd)
    static let amber = OneStyle.ink(0xffae68)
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
    @ObservedObject var workspace: Workspace
    @ObservedObject var telemetry: OneTelemetry
    let onPrompts: () -> Void
    let onHandoff: () -> Void
    let onDashboard: () -> Void

    var body: some View {
        HStack(spacing: 9) {
            Label("当前会话", systemImage: "dot.radiowaves.left.and.right")
                .font(.system(size: 11, weight: .medium)).foregroundStyle(NWInk.muted)
            if let slot = workspace.selectedSlot {
                if slot.isNativeCodex {
                    OneUsageBadge(session: slot.session, onDashboard: onDashboard, onPrompts: onPrompts, onHandoff: onHandoff)
                        .id(slot.id)
                } else {
                    OneToolGlyph(tool: slot.tool, size: 15)
                    Text(verbatim: slot.claude?.model ?? slot.tool.title).font(NWInk.mono(12, .semibold))
                    Text(verbatim: slot.terminal?.statusText ?? slot.claude?.statusText ?? "")
                        .font(NWInk.mono(10)).foregroundStyle(NWInk.cyan)
                }
                ChromeButton(symbol: "clock.arrow.circlepath", label: "提示词足迹  " + Action.prompts.shortcut, action: onPrompts)
                ChromeButton(symbol: "arrow.triangle.branch", label: "交接会话", action: onHandoff)
            } else {
                Text("尚未选择").font(NWInk.mono(11)).foregroundStyle(NWInk.muted)
            }
            Spacer(minLength: 4)
            Text(verbatim: "\(shelf.projects.reduce(0) { $0 + $1.slots.count }) 会话")
            NWInk.edge.frame(width: 1, height: 13)
            Text(verbatim: "CPU " + (telemetry.cpu.map { "\($0)%" } ?? "—"))
            Canvas { context, size in
                for (index, sample) in telemetry.samples.suffix(25).enumerated() {
                    let height = max(2, sample * size.height)
                    let rect = CGRect(x: CGFloat(index) * 2.2, y: size.height - height, width: 1.4, height: height)
                    context.fill(Path(rect), with: .color(NWInk.green.opacity(0.9)))
                }
            }.frame(width: 55, height: 14).accessibilityHidden(true)
            NWInk.edge.frame(width: 1, height: 13)
            Text(verbatim: "MEM " + (telemetry.memoryGiB.map { String(format: "%.1fG", $0) } ?? "—"))
        }.lineLimit(1).font(NWInk.mono(11)).foregroundStyle(NWInk.text)
            .padding(.horizontal, 15).frame(height: 36)
            .background(LinearGradient(colors: [NWInk.raised.opacity(0.88), NWInk.panel, NWInk.base],
                                       startPoint: .leading, endPoint: .trailing))
            .overlay(alignment: .bottom) { NWInk.edge.frame(height: 1) }
    }
}

/// Pointer feedback runs only while interacting. Reduced motion keeps the border feedback.
struct StationInteraction: ButtonStyle {
    var tint = NWInk.green
    var radius: CGFloat = 4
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
            let shape = RoundedRectangle(cornerRadius: radius)
            label
                .background(LinearGradient(colors: [tint.opacity(pressed ? 0.23 : hover ? 0.14 : 0), .clear],
                                           startPoint: .leading, endPoint: .trailing), in: shape)
                .overlay { shape.strokeBorder(tint.opacity(pressed ? 0.75 : hover ? 0.47 : 0), lineWidth: 1).allowsHitTesting(false) }
                .shadow(color: tint.opacity(hover ? 0.18 : 0), radius: pressed ? 4 : 2)
                .scaleEffect(pressed && !reduceMotion ? 0.98 : 1)
                .animation(reduceMotion ? nil : .easeOut(duration: 0.13), value: hover)
                .animation(reduceMotion ? nil : .easeOut(duration: 0.09), value: pressed)
                .onHover { hover = $0 }
        }
    }
}

struct StationToolStrip: View {
    @ObservedObject var shelf: ProjectShelf
    let splitOpen: Bool
    let overviewOpen: Bool
    let usageOpen: Bool
    let run: (Action) -> Void

    var body: some View {
        HStack(spacing: 10) {
            command("分屏终端", action: .splitTerminal, selected: splitOpen)
            command("会话总览", action: .matrix, selected: overviewOpen)
            command("用量", action: .dashboard, selected: usageOpen)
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
                .background(selected ? NWInk.raised : Color.clear, in: RoundedRectangle(cornerRadius: 3))
                .contentShape(Rectangle())
        }.fixedSize().buttonStyle(StationInteraction()).help(action.title + "  " + action.shortcut)
    }
}

enum NullwavePreferences {
    static func importEditorPreferences(_ prefs: UserDefaults = .standard) {
        guard !prefs.bool(forKey: "nullwave.preferencesImported") else { return }
        let legacy = prefs.persistentDomain(forName: "local.codexworkbench.desktop") ?? [:]
        for key in [TerminalTypography.familyKey, TerminalTypography.sizeKey, TerminalTypography.heightKey,
                    "oneComposerCommandReturn", "oneComposerVim", "oneComposerSavedPresets", "onePinnedProjects",
                    "oneProjectLocation", "oneModelRateOverrides", "oneRestore"] {
            if prefs.object(forKey: key) == nil, let value = legacy[key] { prefs.set(value, forKey: key) }
        }
        prefs.set(true, forKey: "nullwave.preferencesImported")
    }
}
