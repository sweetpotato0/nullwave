import SwiftUI
import AppKit

struct OneToolGlyph: View {
    let tool: WorkbenchTool
    let size: CGFloat

    private static let images: [WorkbenchTool: NSImage] = {
        guard let url = Bundle.main.url(forResource: "ToolGlyphs", withExtension: "png"),
              let data = try? Data(contentsOf: url),
              let cg = NSBitmapImageRep(data: data)?.cgImage else { return [:] }
        let side = cg.height
        guard side > 0, cg.width == side * OneAgentWheel.tools.count else { return [:] }
        var icons: [WorkbenchTool: NSImage] = [:]
        for (index, tool) in OneAgentWheel.tools.enumerated() {
            if let crop = cg.cropping(to: CGRect(x: index * side, y: 0, width: side, height: side)) {
                icons[tool] = NSImage(cgImage: crop, size: NSSize(width: side / 2, height: side / 2))
            }
        }
        return icons
    }()

    var body: some View {
        Group {
            if let image = Self.images[tool] {
                Image(nsImage: image).resizable().interpolation(.high).scaledToFit()
            } else {
                Image(systemName: tool == .shell ? "terminal" : "terminal.fill")
                    .resizable().scaledToFit().foregroundColor(.white)
            }
        }.frame(width: size, height: size).accessibilityHidden(true)
    }
}

@MainActor
struct OneAgentWheel: View {
    static let tools: [WorkbenchTool] = [.antigravity, .codex, .claude, .kimi, .grok, .shell]
    let projectName: String
    let center: CGPoint
    let onSelect: (WorkbenchTool) -> Void
    let onClose: () -> Void
    @State private var highlighted: WorkbenchTool?
    private let blue = Color(red: 0.52, green: 0.67, blue: 0.92)
    private let text = Color(red: 0.80, green: 0.83, blue: 0.94)

    /// Mouse activation uses the pressed title button as the hub, including at the window edges.
    static func fittedCenter(_ point: CGPoint, in size: CGSize, radius: CGFloat = 124) -> CGPoint {
        func fit(_ n: CGFloat, _ span: CGFloat) -> CGFloat {
            guard span > radius * 2 + 8 else { return span / 2 }
            return min(span - radius - 4, max(radius + 4, n))
        }
        return CGPoint(x: fit(point.x, size.width), y: fit(point.y, size.height))
    }

    static func toolPosition(at index: Int) -> CGPoint {
        let angle = (CGFloat(index) / 6) * 2 * .pi - .pi / 2
        return CGPoint(x: 124 + 90 * cos(angle), y: 124 + 90 * sin(angle))
    }

    var body: some View {
        GeometryReader { proxy in
            ZStack(alignment: .topLeading) {
                Color.clear.contentShape(Rectangle()).onTapGesture(perform: onClose)
                ZStack {
                    Circle().fill(Color(red: 0.083, green: 0.084, blue: 0.119).opacity(0.98))
                        .overlay(Circle().strokeBorder(blue.opacity(0.31), lineWidth: 1))
                        .shadow(color: .black.opacity(0.27), radius: 14, y: 5)
                    Circle().fill(Color(red: 0.107, green: 0.113, blue: 0.163))
                        .overlay(Circle().strokeBorder(blue.opacity(0.25), style: StrokeStyle(lineWidth: 1.2, dash: [7, 7])))
                        .frame(width: 181, height: 181)
                    Circle().fill(Color(red: 0.06, green: 0.06, blue: 0.086))
                        .overlay(Circle().strokeBorder(.white.opacity(0.11)))
                        .frame(width: 96, height: 96)
                    VStack(spacing: 7) {
                        Text(highlighted?.title ?? projectName)
                            .font(.system(size: 12, weight: .semibold)).foregroundColor(text)
                            .lineLimit(1).truncationMode(.middle).frame(width: 83)
                        Button(action: onClose) {
                            Image(systemName: "xmark").font(.system(size: 8, weight: .medium))
                                .foregroundColor(text.opacity(0.66)).frame(width: 22, height: 22)
                                .background(Circle().fill(.white.opacity(0.052)))
                                .overlay(Circle().strokeBorder(.white.opacity(0.095)))
                        }.buttonStyle(.plain).help("关闭工具轮盘").accessibilityLabel("关闭工具轮盘")
                    }
                    ForEach(Array(Self.tools.enumerated()), id: \.element.id) { index, tool in
                        Button { onSelect(tool) } label: {
                            OneToolGlyph(tool: tool, size: 21)
                                .frame(width: 44, height: 44)
                                .background(Circle().fill(tool == .shell ? Color(red: 0.045, green: 0.045, blue: 0.062)
                                    : Color(red: 0.098, green: 0.098, blue: 0.137)))
                                .overlay(Circle().strokeBorder(highlighted == tool ? blue : .white.opacity(tool == .shell ? 0.23 : 0.13),
                                            style: StrokeStyle(lineWidth: highlighted == tool ? 1.5 : 1,
                                                dash: tool == .shell ? [4, 4] : [])))
                                .contentShape(Circle())
                        }.buttonStyle(.plain)
                            .accessibilityLabel("启动 " + tool.title)
                            .help("在独立终端窗口打开 " + tool.title)
                            .onHover { over in
                                if over { highlighted = tool } else if highlighted == tool { highlighted = nil }
                            }
                            .position(Self.toolPosition(at: index))
                    }
                }.frame(width: 248, height: 248)
                    .position(Self.fittedCenter(center, in: proxy.size))
            }
        }
        .background(WindowMenuKeyboard { key in
            switch key {
            case 53: onClose()
            case 36, 76: onSelect(highlighted ?? .codex)
            case 48, 123, 124, 125, 126:
                let forward = key == 124 || key == 125 || (key == 48 && !NSEvent.modifierFlags.contains(.shift))
                if let highlighted, let index = Self.tools.firstIndex(of: highlighted) {
                    self.highlighted = Self.tools[(index + (forward ? 1 : 5)) % 6]
                } else {
                    self.highlighted = .codex
                }
            default: return false
            }
            return true
        })
    }
}

/// Scope keyboard navigation to the window containing the transient menu.
struct WindowMenuKeyboard: NSViewRepresentable {
    let handle: (UInt16) -> Bool

    final class Monitor: NSView {
        var handle: ((UInt16) -> Bool)?
        private var token: Any?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            stop()
            guard window != nil else { return }
            token = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                guard let self, let window = self.window, event.window === window,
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

    func makeNSView(context: Context) -> Monitor { let view = Monitor(); view.handle = handle; return view }
    func updateNSView(_ nsView: Monitor, context: Context) { nsView.handle = handle }
    static func dismantleNSView(_ nsView: Monitor, coordinator: ()) { nsView.stop() }
}
