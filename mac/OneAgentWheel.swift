import SwiftUI
import AppKit

struct OneToolGlyph: View {
    let tool: WorkbenchTool
    let size: CGFloat
    var tint: Color? = nil

    static func tint(for tool: WorkbenchTool) -> Color {
        let light = OneStyle.isLight(ThemeAppearance.shared.effectiveTheme)
        switch tool {
        case .claude: return NWInk.amber
        case .codex: return NWInk.green
        case .shell: return OneStyle.ink(light ? 0x176650 : 0x8ee7ce)
        case .kimi: return OneStyle.ink(light ? 0x245f91 : 0x9cd7ff)
        case .grok: return OneStyle.ink(light ? 0x805a12 : 0xf3dfa0)
        case .antigravity: return OneStyle.ink(light ? 0x70509a : 0xcab7f8)
        case .cursor: return OneStyle.ink(light ? 0x146292 : 0x67c7ff)
        case .codebuddy: return OneStyle.ink(light ? 0x246743 : 0x9fe3c1)
        }
    }

    private var symbol: String {
        switch tool {
        case .claude: return "sun.max.fill"
        case .codex: return "asterisk"
        case .shell: return "terminal.fill"
        case .kimi: return "moon.stars.fill"
        case .grok: return "bolt.fill"
        case .antigravity: return "triangle.fill"
        case .cursor: return "cursorarrow"
        case .codebuddy: return "bubble.left.and.bubble.right.fill"
        }
    }

    var body: some View {
        Group {
            if let image = Self.officialImage(for: tool) {
                Image(nsImage: image)
                    .resizable()
                    .renderingMode(.template)
                    .scaledToFit()
                    .padding(size * 0.08)
            } else {
                Image(systemName: symbol)
                    .font(.system(size: size * 0.88, weight: .semibold))
            }
        }
        .frame(width: size, height: size)
        .foregroundStyle(tint ?? Self.tint(for: tool))
        .accessibilityHidden(true)
    }

    private static func officialImage(for tool: WorkbenchTool) -> NSImage? {
        officialImages[tool]
    }

    private static let officialImages: [WorkbenchTool: NSImage] = {
        [WorkbenchTool.codex, .claude, .cursor].reduce(into: [WorkbenchTool: NSImage]()) { images, tool in
            let name = "ToolIcons-" + tool.rawValue
            guard let url = Bundle.main.url(forResource: name, withExtension: "svg"),
                  let image = NSImage(contentsOf: url) else { return }
            image.isTemplate = true
            images[tool] = image
        }
    }()
}

private struct DialSector: Shape {
    let index: Int
    let count: Int
    let inner: CGFloat
    let outer: CGFloat

    func path(in rect: CGRect) -> Path {
        let center = CGPoint(x: rect.midX, y: rect.midY)
        let step = 360.0 / Double(count)
        let bearing = Double(index) * step - 90
        let halfArc = step * 0.46
        let start = Angle.degrees(bearing - halfArc)
        let end = Angle.degrees(bearing + halfArc)
        var segment = Path()
        segment.addArc(center: center, radius: outer, startAngle: start, endAngle: end, clockwise: false)
        segment.addArc(center: center, radius: inner, startAngle: end, endAngle: start, clockwise: true)
        segment.closeSubpath()
        return segment
    }
}

@MainActor
struct OneAgentWheel: View {
    static let tools: [WorkbenchTool] = [.shell, .claude, .codex, .kimi, .grok, .antigravity, .cursor, .codebuddy]
    let projectName: String
    let center: CGPoint
    let onSelect: (WorkbenchTool) -> Void
    let onClose: () -> Void
    var onNewNative: (() -> Void)? = nil
    var keyboardEnabled = true
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage("oneStill") private var still = false
    @AppStorage(AgentDisplayPreferences.storageKey) private var visibleAgentIDs = AgentDisplayPreferences.defaultValue
    @State private var selectedTool = WorkbenchTool.shell
    @State private var appeared = false

    private static let diameter: CGFloat = 310
    private static let footer: CGFloat = 34

    private var visibleTools: [WorkbenchTool] {
        Self.tools.filter { $0 == .shell || AgentDisplayPreferences.isVisible($0, in: visibleAgentIDs) }
    }

    /// Keep the complete dial and its shortcut bar inside the active window.
    static func fittedCenter(_ origin: CGPoint, in size: CGSize) -> CGPoint {
        let radius = diameter / 2
        let halfHeight = (diameter + footer) / 2
        let inset: CGFloat = 10
        let x = min(size.width - radius - inset, max(radius + inset, origin.x))
        let y = min(size.height - halfHeight - inset, max(halfHeight + inset, origin.y + footer / 2))
        return CGPoint(x: size.width < diameter + inset * 2 ? size.width / 2 : x,
                       y: size.height < halfHeight * 2 + inset * 2 ? size.height / 2 : y)
    }

    private func hoveredIndex(at point: CGPoint) -> Int? {
        let x = point.x - Self.diameter / 2
        let y = point.y - Self.diameter / 2
        guard (55...143).contains(hypot(x, y)) else { return nil }
        let radians = atan2(y, x) + CGFloat.pi / 2
        let count = visibleTools.count
        let step = 2 * CGFloat.pi / CGFloat(count)
        return (Int((radians / step).rounded()) + count) % count
    }

    private var active: WorkbenchTool {
        visibleTools.first(where: { $0 == selectedTool }) ?? visibleTools.first ?? .shell
    }
    private var selectedIndex: Int { visibleTools.firstIndex(of: active) ?? 0 }
    private func title(for tool: WorkbenchTool) -> String {
        tool == .codex ? CodexPresentation.cli.label : tool.title
    }
    private func tint(for tool: WorkbenchTool) -> Color {
        tool == .codex ? CodexPresentation.cli.tint : OneToolGlyph.tint(for: tool)
    }
    private var hubTint: Color { onNewNative == nil ? tint(for: active) : CodexPresentation.workbench.tint }
    private var motion: Animation? { reduceMotion || still ? nil : .easeOut(duration: 0.16) }

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .topLeading) {
                Color.black.opacity(0.41).onTapGesture(perform: onClose).accessibilityHidden(true)
                VStack(spacing: 0) {
                    ZStack {
                        dialFace
                        ForEach(Array(visibleTools.enumerated()), id: \.element.id) { index, tool in
                            sector(index, tool: tool)
                        }
                        hub
                    }.frame(width: Self.diameter, height: Self.diameter)
                        .onContinuousHover { phase in
                            if case .active(let location) = phase, let index = hoveredIndex(at: location) {
                                highlight(index)
                            }
                        }
                    HStack(spacing: 9) {
                        Text("1–\(visibleTools.count) 直达")
                        Rectangle().fill(NWInk.edge).frame(width: 1, height: 10)
                        Text("← → 选择 · ↵ 启动")
                        Button(action: onClose) { Text("Esc 关闭") }
                            .buttonStyle(.plain).foregroundStyle(NWInk.text).accessibilityLabel("关闭工具轮盘")
                    }
                    .font(NWInk.mono(10, .medium)).foregroundStyle(NWInk.muted)
                    .padding(.horizontal, 11).frame(height: 24)
                    .background(Capsule().fill(NWInk.base))
                    .overlay(Capsule().strokeBorder(NWInk.edge))
                    .frame(height: Self.footer)
                }
                .scaleEffect(appeared || reduceMotion || still ? 1 : 0.965)
                .opacity(appeared || reduceMotion || still ? 1 : 0)
                .position(Self.fittedCenter(center, in: geo.size))
            }
        }
        .onAppear { withAnimation(motion) { appeared = true } }
        .onChange(of: visibleTools) { tools in
            if !tools.contains(selectedTool), let first = tools.first { selectedTool = first }
        }
        .background(WindowMenuKeyboard(enabled: keyboardEnabled, handle: key))
    }

    private var dialFace: some View {
        ZStack {
            Circle()
                .fill(RadialGradient(colors: [NWInk.raised, NWInk.panel, NWInk.base],
                                     center: .center, startRadius: 24, endRadius: Self.diameter / 2))
                .overlay(Circle().strokeBorder(NWInk.edge.opacity(0.95), lineWidth: 1.1))
                .overlay(Circle().inset(by: 1).strokeBorder(NWInk.specular, lineWidth: 0.7))
                .shadow(color: .black.opacity(0.75), radius: 22, y: 10)
            Canvas { ctx, size in
                let mid = CGPoint(x: size.width / 2, y: size.height / 2)
                let edge = size.width / 2 - 4
                let innerRing = Path(ellipseIn: CGRect(x: mid.x - 54, y: mid.y - 54, width: 108, height: 108))
                ctx.stroke(innerRing, with: .color(NWInk.cyan.opacity(0.24)), lineWidth: 0.75)
                for step in 0..<96 {
                    let theta = CGFloat(step) * .pi / 48 - .pi / 2
                    let isIndex = step.isMultiple(of: 16)
                    let radius = edge - (isIndex ? 7 : 3)
                    var mark = Path()
                    mark.move(to: CGPoint(x: mid.x + edge * cos(theta), y: mid.y + edge * sin(theta)))
                    mark.addLine(to: CGPoint(x: mid.x + radius * cos(theta), y: mid.y + radius * sin(theta)))
                    ctx.stroke(mark, with: .color(isIndex ? NWInk.cyan.opacity(0.88) : NWInk.muted.opacity(0.38)),
                               lineWidth: isIndex ? 1.5 : 0.65)
                }
            }
        }.accessibilityHidden(true)
    }

    private func sector(_ index: Int, tool: WorkbenchTool) -> some View {
        let highlighted = selectedTool == tool
        let available = tool.isAvailable
        let title = title(for: tool)
        let tint = tint(for: tool)
        let segment = DialSector(index: index, count: visibleTools.count, inner: 55, outer: 143)
        let step = 2 * CGFloat.pi / CGFloat(visibleTools.count)
        let bearing = CGFloat(index) * step - .pi / 2
        return Button { onSelect(tool) } label: {
            ZStack {
                segment
                    .fill(LinearGradient(colors: [tint.opacity(highlighted ? 0.22 : 0.07), tint.opacity(highlighted ? 0.11 : 0.02)],
                                         startPoint: .topLeading, endPoint: .bottomTrailing))
                    .overlay(segment.stroke(tint.opacity(highlighted ? 0.85 : 0.19), lineWidth: highlighted ? 1.2 : 0.7))
                if highlighted {
                    DialSector(index: index, count: visibleTools.count, inner: 140, outer: 143).fill(tint)
                        .shadow(color: tint.opacity(0.55), radius: 3)
                    DialSector(index: index, count: visibleTools.count, inner: 53, outer: 55).fill(tint)
                    Circle().fill(tint).frame(width: 5, height: 5)
                        .offset(x: 138 * cos(bearing), y: 138 * sin(bearing))
                }
                VStack(spacing: 4) {
                    HStack(spacing: 4) {
                        OneToolGlyph(tool: tool, size: 17, tint: available ? tint : NWInk.muted)
                        if tool == .codex {
                            Image(systemName: CodexPresentation.cli.symbol)
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(tint).accessibilityHidden(true)
                        }
                        Text(verbatim: "\(index + 1)").font(NWInk.mono(9,.semibold)).foregroundStyle(tint)
                            .padding(.horizontal, 3).overlay(RoundedRectangle(cornerRadius: 2).strokeBorder(tint.opacity(0.36)))
                    }
                    Text(verbatim: title).font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(highlighted ? NWInk.text : NWInk.text.opacity(0.86))
                }.opacity(available ? 1 : 0.48).offset(x: 99 * cos(bearing), y: 99 * sin(bearing))
            }.frame(width: Self.diameter, height: Self.diameter)
                .contentShape(segment)
        }.buttonStyle(DialPressStyle(staticMode: reduceMotion || still)).contentShape(segment)
            .disabled(!available)
            .help(available ? (tool == .codex ? "在内置终端中启动 Codex 官方命令行" : "启动 " + title) : title + " 未安装")
            .accessibilityLabel("启动 " + title).accessibilityHint("快捷键 \(index + 1)")
            .accessibilityAddTraits(highlighted ? .isSelected : [])
    }

    private var hub: some View {
        Button {
            if let onNewNative { onNewNative() } else { onSelect(active) }
        } label: {
            VStack(spacing: 4) {
                Text(verbatim: projectName).font(NWInk.mono(9, .medium)).foregroundStyle(NWInk.muted)
                    .lineLimit(1).truncationMode(.middle).frame(width: 72)
                if onNewNative != nil {
                    HStack(spacing: 4) {
                        OneToolGlyph(tool: .codex, size: 13, tint: hubTint)
                        Text(verbatim: CodexPresentation.workbench.label).font(.system(size: 12, weight: .bold))
                    }.fixedSize(horizontal: true, vertical: false)
                    Text(verbatim: Action.new.shortcut).font(NWInk.mono(10, .semibold))
                        .foregroundStyle(hubTint)
                } else {
                    Text(verbatim: title(for: active)).font(.system(size: 12, weight: .bold))
                    Text("↵ 启动").font(.system(size: 10)).foregroundStyle(hubTint)
                }
            }.frame(width: 99, height: 99)
                .background(Circle().fill(RadialGradient(colors: [hubTint.opacity(0.22), NWInk.raised, NWInk.base],
                                                         center: .center, startRadius: 0, endRadius: 49)))
                .overlay(Circle().strokeBorder(hubTint.opacity(0.68), lineWidth: 1.1))
                .overlay(Circle().inset(by: 1.2).strokeBorder(NWInk.specular, lineWidth: 0.6))
                .shadow(color: hubTint.opacity(0.22), radius: 10)
                .contentShape(Circle())
        }.buttonStyle(DialPressStyle(staticMode: reduceMotion || still))
            .disabled(onNewNative == nil && !active.isAvailable)
            .accessibilityLabel(onNewNative == nil ? "启动所选工具 " + title(for: active) : "新建 Codex 工作台会话")
            .help(onNewNative == nil ? "在 " + projectName + " 中启动 " + title(for: active) : "在 Nullwave 工作台中与 Codex 对话，可并排打开文件和子会话")
    }

    private func highlight(_ index: Int) {
        guard visibleTools.indices.contains(index) else { return }
        let tool = visibleTools[index]
        guard tool != selectedTool else { return }
        withAnimation(motion) { selectedTool = tool }
    }

    private func key(_ code: UInt16) -> Bool {
        switch code {
        case 53: onClose()
        case 36, 76:
            if active.isAvailable { onSelect(active) }
        case 48, 123, 124, 125, 126:
            let forward = code == 124 || code == 125 || (code == 48 && !NSEvent.modifierFlags.contains(.shift))
            let count = visibleTools.count
            highlight((selectedIndex + (forward ? 1 : count - 1)) % count)
        case 18, 19, 20, 21, 23, 22, 26, 28:
            let digitCodes: [UInt16] = [18, 19, 20, 21, 23, 22, 26, 28]
            if let index = digitCodes.firstIndex(of: code), index < visibleTools.count {
                let tool = visibleTools[index]
                if tool.isAvailable { onSelect(tool) }
                else { highlight(index) }
            }
        default: return false
        }
        return true
    }
}

private struct DialPressStyle: ButtonStyle {
    let staticMode: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .brightness(configuration.isPressed ? 0.17 : 0)
            .scaleEffect(configuration.isPressed && !staticMode ? 0.988 : 1)
            .animation(staticMode ? nil : .easeOut(duration: 0.08), value: configuration.isPressed)
    }
}

/// Scope keyboard navigation to the window containing the transient menu.
struct WindowMenuKeyboard: NSViewRepresentable {
    let enabled: Bool
    let handle: (UInt16) -> Bool

    init(enabled: Bool = true, handle: @escaping (UInt16) -> Bool) {
        self.enabled = enabled
        self.handle = handle
    }

    final class Monitor: NSView {
        var handle: ((UInt16) -> Bool)?
        var enabled = true
        private var token: Any?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            restart()
        }

        func restart() {
            stop()
            guard enabled, window != nil else { return }
            token = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                guard let self, self.enabled, let window = self.window,
                      (event.window == nil || event.window === window),
                      event.modifierFlags.intersection([.command, .control, .option]).isEmpty,
                      self.handle?(event.keyCode) == true else { return event }
                return nil
            }
        }

        func stop() {
            if let token { NSEvent.removeMonitor(token); self.token = nil }
        }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        deinit { stop() }
    }

    func makeNSView(context: Context) -> Monitor {
        let view = Monitor()
        view.handle = handle
        view.enabled = enabled
        return view
    }
    func updateNSView(_ nsView: Monitor, context: Context) {
        nsView.handle = handle
        if nsView.enabled != enabled {
            nsView.enabled = enabled
            nsView.restart()
        }
    }
    static func dismantleNSView(_ nsView: Monitor, coordinator: ()) { nsView.stop() }
}
