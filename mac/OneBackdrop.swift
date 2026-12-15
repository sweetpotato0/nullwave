import AppKit
import SwiftUI

struct OneBackdrop: View {
    let scene: String
    let still: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var windowVisible = false
    @State private var elapsed: TimeInterval = 0
    @State private var anchor: TimeInterval?

    static let scenes = ["纯净深色", "星轨回廊", "潮汐流线", "轨道环", "霓虹地平线", "流星跃迁", "全息花瓣"]
    private var activeScene: String { Self.scenes.contains(scene) ? scene : "纯净深色" }

    private var moving: Bool { windowVisible && !reduceMotion && !still && activeScene != "纯净深色" }
    private var fps: Double {
        switch activeScene {
        case "霓虹地平线", "流星跃迁", "全息花瓣": return 14
        case "星轨回廊": return 12
        case "潮汐流线": return 12
        case "轨道环": return 14
        default: return 10
        }
    }

    var body: some View {
        ZStack {
            if activeScene != "纯净深色" {
                // Removing TimelineView when paused leaves no periodic work in the view.
                if moving {
                    TimelineView(.periodic(from: .now, by: 1 / fps)) { _ in
                        frame(at: elapsed + max(0, ProcessInfo.processInfo.systemUptime - (anchor ?? ProcessInfo.processInfo.systemUptime)))
                    }
                } else {
                    frame(at: elapsed)
                }
            }
            BackdropWindowObserver { visible in windowVisible = visible }.frame(width: 0, height: 0)
        }
        .onChange(of: moving) { enabled in
            let now = ProcessInfo.processInfo.systemUptime
            if enabled { anchor = now }
            else if let start = anchor { elapsed += max(0, now - start); anchor = nil }
        }
        .onDisappear {
            if let start = anchor { elapsed += max(0, ProcessInfo.processInfo.systemUptime - start); anchor = nil }
            windowVisible = false
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private func frame(at time: TimeInterval) -> some View {
        Canvas(opaque: false, rendersAsynchronously: false) { context, size in
            guard size.width > 0 && size.height > 0 else { return }
            switch activeScene {
            case "霓虹地平线": Self.neonHorizon(context, size, time)
            case "流星跃迁": Self.warpStars(context, size, time)
            case "全息花瓣": Self.hologram(context, size, time)
            case "星轨回廊": Self.starTrails(context, size, time)
            case "潮汐流线": Self.tidalWaves(context, size, time)
            case "轨道环": Self.orbitalRings(context, size, time)
            default: break
            }
        }
    }

    private static func neonHorizon(_ context: GraphicsContext, _ size: CGSize, _ time: Double) {
        let horizon = size.height * 0.43
        let center = CGPoint(x: size.width * 0.5, y: horizon)
        glow(context, at: center, radius: min(size.width, size.height) * 0.28,
             color: .pink, opacity: 0.20)
        for i in -10...10 {
            var line = Path()
            line.move(to: center)
            line.addLine(to: CGPoint(x: size.width * 0.5 + CGFloat(i) * size.width / 8, y: size.height))
            context.stroke(line, with: .color(.purple.opacity(0.19)), lineWidth: 0.8)
        }
        for i in 0..<14 {
            let phase = (Double(i) / 14 + time * 0.025).truncatingRemainder(dividingBy: 1)
            let y = horizon + (size.height - horizon) * phase * phase
            var line = Path()
            line.move(to: CGPoint(x: 0, y: y)); line.addLine(to: CGPoint(x: size.width, y: y))
            context.stroke(line, with: .color(.pink.opacity(0.08 + phase * 0.16)), lineWidth: 0.8)
        }
    }

    private static func warpStars(_ context: GraphicsContext, _ size: CGSize, _ time: Double) {
        let center = CGPoint(x: size.width * 0.55, y: size.height * 0.45)
        let span = hypot(size.width, size.height)
        for i in 0..<80 {
            let angle = noise(i, 81) * .pi * 2
            let phase = (noise(i, 82) + time * (0.025 + noise(i, 83) * 0.025)).truncatingRemainder(dividingBy: 1)
            let radius = phase * phase * span
            let tail = max(0, radius - 4 - phase * 34)
            var line = Path()
            line.move(to: CGPoint(x: center.x + cos(angle) * tail, y: center.y + sin(angle) * tail))
            line.addLine(to: CGPoint(x: center.x + cos(angle) * radius, y: center.y + sin(angle) * radius))
            context.stroke(line, with: .color(.cyan.opacity(0.08 + phase * 0.35)), lineWidth: 0.5 + phase)
        }
    }

    private static func hologram(_ context: GraphicsContext, _ size: CGSize, _ time: Double) {
        let center = CGPoint(x: size.width * 0.62, y: size.height * 0.50)
        let scale = min(size.width, size.height) * 0.32
        for layer in 0..<5 {
            var path = Path()
            for step in 0...240 {
                let angle = Double(step) / 240 * .pi * 2
                let radius = scale * (0.63 + 0.28 * cos(angle * 5 + time * 0.18 + Double(layer) * 0.2))
                let rotation = angle + time * 0.04 + Double(layer) * 0.16
                let point = CGPoint(x: center.x + radius * cos(rotation), y: center.y + radius * sin(rotation))
                if step == 0 { path.move(to: point) } else { path.addLine(to: point) }
            }
            context.stroke(path, with: .color(Color(hue: Double(layer) * 0.07 + 0.52, saturation: 0.7, brightness: 0.85).opacity(0.22)), lineWidth: 0.9)
        }
    }

    // A stable field avoids particle jumps while resizing, switching tabs or pausing.
    private static func noise(_ index: Int, _ channel: Int) -> Double {
        var value = (UInt64(index + 1) &* 0x9e3779b97f4a7c15) ^ (UInt64(channel + 1) &* 0xbf58476d1ce4e5b9)
        value ^= value >> 30
        value &*= 0xbf58476d1ce4e5b9
        value ^= value >> 27
        value &*= 0x94d049bb133111eb
        value ^= value >> 31
        return Double(value >> 11) * (1.0 / 9_007_199_254_740_992.0)
    }

    private static func rain(_ context: GraphicsContext, _ size: CGSize, _ time: Double) {
        let count = min(260, max(4, Int(size.width * size.height / 30_000)))
        let ink = Color(.sRGB, red: 0.54, green: 0.60, blue: 0.76, opacity: 1)
        for i in 0..<count {
            let strength = noise(i, 2)
            let length = 16 + 112 * pow(noise(i, 3), 1.65)
            let speed = 23 + 44 * strength
            let span = size.height + length * 2
            let y = (noise(i, 1) * span + time * speed).truncatingRemainder(dividingBy: span) - length
            let x = noise(i, 0) * (size.width + 0.215 * size.height) - 0.215 * y
            let start = CGPoint(x: x, y: y)
            let end = CGPoint(x: x - length * 0.215, y: y + length)
            let opacity = 0.095 + 0.33 * pow(strength, 1.8)
            var line = Path()
            line.move(to: start)
            line.addLine(to: end)
            let ramp = Gradient(stops: [
                .init(color: ink.opacity(opacity * 0.08), location: 0),
                .init(color: ink.opacity(opacity * 0.36), location: 0.26),
                .init(color: ink.opacity(opacity), location: 0.89),
                .init(color: ink.opacity(opacity * 0.45), location: 1),
            ])
            context.stroke(line, with: .linearGradient(ramp, startPoint: start, endPoint: end),
                           lineWidth: 0.42 + 0.42 * strength)
        }
        for i in 0..<max(1, count / 12) {
            let phase = noise(i, 27)
            let x = size.width * noise(i, 26)
            let y = (phase * (size.height + 120) + time * (1.2 + phase))
                .truncatingRemainder(dividingBy: size.height + 120) - 60
            let height = 16 + phase * 34
            let tip = CGPoint(x: x + phase, y: y + height)
            var trail = Path()
            trail.move(to: CGPoint(x: x, y: y))
            trail.addQuadCurve(to: tip, control: CGPoint(x: x - 1.4, y: y + height * 0.55))
            context.stroke(trail, with: .color(ink.opacity(0.065)), lineWidth: 0.64)
            context.fill(Path(ellipseIn: CGRect(x: tip.x - 0.65, y: tip.y, width: 1.3, height: 1.8)),
                         with: .color(ink.opacity(0.16)))
        }
    }

    private static func glow(_ context: GraphicsContext, at center: CGPoint, radius: CGFloat, color: Color, opacity: Double) {
        let bounds = CGRect(x: center.x - radius, y: center.y - radius, width: radius * 2, height: radius * 2)
        let gradient = Gradient(stops: [.init(color: color.opacity(opacity), location: 0),
                                        .init(color: color.opacity(opacity * 0.3), location: 0.36),
                                        .init(color: .clear, location: 1)])
        context.fill(Path(ellipseIn: bounds), with: .radialGradient(gradient, center: center, startRadius: 0, endRadius: radius))
    }

    private static func fireflies(_ context: GraphicsContext, _ size: CGSize, _ time: Double) {
        let count = max(7, min(100, Int(size.width * size.height / 32_000)))
        for i in 0..<count {
            let phase = noise(i, 2) * 2 * .pi
            let center = CGPoint(x: size.width * noise(i, 0) + 15 * sin(time * 0.16 + phase),
                                 y: size.height * noise(i, 1) + 9 * cos(time * 0.24 + phase))
            let light = 0.15 + (1 + sin(time * 0.55 + phase)) * 0.12
            glow(context, at: center, radius: 2 + 3 * noise(i, 3), color: Color(red: 0.77, green: 0.88, blue: 0.53), opacity: light)
        }
    }

    private static func stars(_ context: GraphicsContext, _ size: CGSize, _ time: Double) {
        let count = max(12, min(240, Int(size.width * size.height / 9_500)))
        for i in 0..<count {
            let layer = noise(i, 2)
            let x = (noise(i, 0) * size.width + time * layer * 0.38).truncatingRemainder(dividingBy: size.width)
            let y = noise(i, 1) * size.height
            let radius = 0.25 + 0.57 * layer
            let light = 0.10 + 0.21 * layer + 0.035 * sin(time * 0.65 + noise(i, 3) * .pi * 2)
            context.fill(Path(ellipseIn: CGRect(x: x, y: y, width: radius * 2, height: radius * 2)),
                         with: .color(Color(red: 0.72, green: 0.8, blue: 1).opacity(light)))
        }
    }

    private static func bokeh(_ context: GraphicsContext, _ size: CGSize, _ time: Double) {
        for i in 0..<15 {
            let offset = noise(i, 2)
            let x = i.isMultiple(of: 2) ? size.width * offset * 0.2 : size.width * (1 - offset * 0.2)
            let center = CGPoint(x: x + 8 * sin(time * 0.09 + offset * 6),
                                 y: size.height * noise(i, 1) + 6 * cos(time * 0.08 + offset * 9))
            let color = i.isMultiple(of: 3) ? Color(red: 0.85, green: 0.57, blue: 0.47) : Color(red: 0.50, green: 0.58, blue: 0.88)
            glow(context, at: center, radius: 12 + offset * 36, color: color, opacity: 0.10)
        }
    }

    private static func aurora(_ context: GraphicsContext, _ size: CGSize, _ time: Double) {
        let colors = [Color(red: 0.28, green: 0.92, blue: 0.76),
                      Color(red: 0.38, green: 0.52, blue: 1.0),
                      Color(red: 0.75, green: 0.38, blue: 0.92)]
        for index in 0..<3 {
            let phase = noise(index, 7) * .pi * 2
            let baseline = size.height * (0.30 + CGFloat(index) * 0.20)
            let amplitude = size.height * (0.06 + CGFloat(index) * 0.012)
            var path = Path()
            path.move(to: CGPoint(x: -20, y: baseline))
            for column in stride(from: CGFloat(-20), through: size.width + 20, by: CGFloat(24)) {
                let normalized = column / max(1, size.width)
                let y = baseline + amplitude * sin(normalized * 7 + time * (0.12 + Double(index) * 0.04) + phase)
                path.addLine(to: CGPoint(x: column, y: y))
            }
            context.stroke(path, with: .color(colors[index].opacity(0.08)), lineWidth: 18)
            context.stroke(path, with: .color(colors[index].opacity(0.16)), lineWidth: 1.1)
        }
    }

    private static func circuit(_ context: GraphicsContext, _ size: CGSize, _ time: Double) {
        let grid = Color(red: 0.30, green: 0.76, blue: 0.88)
        let step: CGFloat = 54
        for x in stride(from: 0, through: size.width, by: step) {
            var line = Path(); line.move(to: CGPoint(x: x, y: 0)); line.addLine(to: CGPoint(x: x, y: size.height))
            context.stroke(line, with: .color(grid.opacity(0.045)), lineWidth: 0.55)
        }
        for y in stride(from: 0, through: size.height, by: step) {
            var line = Path(); line.move(to: CGPoint(x: 0, y: y)); line.addLine(to: CGPoint(x: size.width, y: y))
            context.stroke(line, with: .color(grid.opacity(0.045)), lineWidth: 0.55)
        }
        let count = max(8, min(32, Int(size.width * size.height / 90_000)))
        for index in 0..<count {
            let phase = noise(index, 12)
            let x = size.width * noise(index, 13)
            let y = size.height * noise(index, 14)
            let pulse = 0.12 + 0.14 * (0.5 + 0.5 * sin(time * 1.4 + phase * 8))
            context.fill(Path(ellipseIn: CGRect(x: x - 2, y: y - 2, width: 4, height: 4)),
                         with: .color(grid.opacity(pulse)))
            if index.isMultiple(of: 2) {
                var trace = Path(); trace.move(to: CGPoint(x: x, y: y)); trace.addLine(to: CGPoint(x: x + step, y: y))
                context.stroke(trace, with: .color(grid.opacity(0.10)), lineWidth: 0.9)
            }
        }
    }

    private static func quantumParticles(_ context: GraphicsContext, _ size: CGSize, _ time: Double) {
        let count = max(12, min(96, Int(size.width * size.height / 38_000)))
        let palette = [Color(red: 0.45, green: 0.90, blue: 0.82),
                       Color(red: 0.55, green: 0.64, blue: 1.0),
                       Color(red: 0.82, green: 0.58, blue: 0.96)]
        for index in 0..<count {
            let phase = noise(index, 31) * .pi * 2
            let baseX = size.width * noise(index, 32)
            let baseY = size.height * noise(index, 33)
            let x = baseX + 15 * sin(time * 0.22 + phase)
            let y = baseY + 11 * cos(time * 0.18 + phase * 1.7)
            let pulse = 0.08 + 0.18 * (0.5 + 0.5 * sin(time * 0.8 + phase))
            let radius = 1.2 + noise(index, 34) * 2.8
            glow(context, at: CGPoint(x: x, y: y), radius: radius * 5, color: palette[index % palette.count], opacity: pulse)
            context.fill(Path(ellipseIn: CGRect(x: x - radius, y: y - radius, width: radius * 2, height: radius * 2)),
                         with: .color(palette[index % palette.count].opacity(min(0.55, pulse + 0.14))))
        }
    }

    private static func starTrails(_ context: GraphicsContext, _ size: CGSize, _ time: Double) {
        let center = CGPoint(x: size.width * 0.52, y: size.height * 0.42)
        let count = max(18, min(72, Int(size.width * size.height / 52_000)))
        for index in 0..<count {
            let angle = noise(index, 42) * .pi * 2
            let radius = 80 + noise(index, 43) * max(size.width, size.height) * 0.70
            let arc = 0.12 + noise(index, 44) * 0.42
            let phase = time * (0.05 + noise(index, 45) * 0.08)
            let start = angle + phase
            let end = start + arc
            var path = Path()
            path.addArc(center: center, radius: radius, startAngle: .radians(start), endAngle: .radians(end), clockwise: false)
            let tint = Color(red: 0.56 + noise(index, 46) * 0.25,
                             green: 0.70 + noise(index, 47) * 0.20,
                             blue: 1.0)
            context.stroke(path, with: .color(tint.opacity(0.07 + noise(index, 48) * 0.13)), lineWidth: 0.6 + noise(index, 49) * 1.2)
        }
        glow(context, at: center, radius: min(size.width, size.height) * 0.22, color: Color(red: 0.35, green: 0.45, blue: 0.95), opacity: 0.06)
    }

    private static func tidalWaves(_ context: GraphicsContext, _ size: CGSize, _ time: Double) {
        let colors = [Color(red: 0.25, green: 0.86, blue: 0.84),
                      Color(red: 0.33, green: 0.56, blue: 0.98),
                      Color(red: 0.63, green: 0.42, blue: 0.92)]
        for index in 0..<5 {
            let baseline = size.height * (0.28 + CGFloat(index) * 0.13)
            let amplitude = size.height * (0.018 + CGFloat(index) * 0.004)
            let phase = noise(index, 54) * .pi * 2
            var path = Path()
            path.move(to: CGPoint(x: -12, y: baseline))
            for column in stride(from: CGFloat(-12), through: size.width + 12, by: CGFloat(18)) {
                let normalized = column / max(1, size.width)
                let y = baseline + amplitude * sin(normalized * 10 + time * (0.16 + Double(index) * 0.025) + phase)
                path.addLine(to: CGPoint(x: column, y: y))
            }
            context.stroke(path, with: .color(colors[index % colors.count].opacity(0.09)), lineWidth: 8)
            context.stroke(path, with: .color(colors[index % colors.count].opacity(0.19)), lineWidth: 0.85)
        }
    }

    private static func orbitalRings(_ context: GraphicsContext, _ size: CGSize, _ time: Double) {
        let center = CGPoint(x: size.width * 0.64, y: size.height * 0.48)
        let count = 4
        for index in 0..<count {
            let radius = min(size.width, size.height) * (0.13 + CGFloat(index) * 0.075)
            let tilt = 0.20 + noise(index, 61) * 0.38
            let phase = time * (0.14 + Double(index) * 0.04) + noise(index, 62) * .pi * 2
            var path = Path()
            for step in 0...48 {
                let angle = phase + Double(step) / 48 * .pi * 2
                let x = center.x + radius * CGFloat(cos(angle))
                let y = center.y + radius * CGFloat(sin(angle)) * tilt
                if step == 0 { path.move(to: CGPoint(x: x, y: y)) }
                else { path.addLine(to: CGPoint(x: x, y: y)) }
            }
            let tint = Color(red: 0.45 + noise(index, 63) * 0.25,
                             green: 0.72 + noise(index, 64) * 0.18,
                             blue: 0.92)
            context.stroke(path, with: .color(tint.opacity(0.15)), lineWidth: 1.0)
            let markerAngle = phase + 1.9
            let marker = CGPoint(x: center.x + radius * CGFloat(cos(markerAngle)),
                                 y: center.y + radius * CGFloat(sin(markerAngle)) * tilt)
            context.fill(Path(ellipseIn: CGRect(x: marker.x - 2, y: marker.y - 2, width: 4, height: 4)),
                         with: .color(tint.opacity(0.65)))
        }
        glow(context, at: center, radius: 34, color: Color(red: 0.34, green: 0.86, blue: 0.95), opacity: 0.14)
    }
}

struct BackdropWindowObserver: NSViewRepresentable {
    let update: (Bool) -> Void

    final class Observer: NSView {
        var changed: ((Bool) -> Void)?
        private var tokens: [NSObjectProtocol] = []
        private var last: Bool?

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            let center = NotificationCenter.default
            for token in tokens { center.removeObserver(token) }
            tokens = []
            if let window {
                for n in [NSWindow.didChangeOcclusionStateNotification, NSWindow.didMiniaturizeNotification,
                          NSWindow.didDeminiaturizeNotification, NSWindow.willCloseNotification] {
                    tokens.append(center.addObserver(forName: n, object: window, queue: .main) { [weak self] event in
                        if event.name == NSWindow.willCloseNotification { self?.publish(false) }
                        else { self?.refresh() }
                    })
                }
                for n in [NSApplication.didHideNotification, NSApplication.didUnhideNotification] {
                    tokens.append(center.addObserver(forName: n, object: nil, queue: .main) { [weak self] _ in self?.refresh() })
                }
            }
            refresh()
        }

        func refresh() {
            guard let window else { publish(false); return }
            publish(window.occlusionState.contains(.visible) && window.isVisible && !window.isMiniaturized && !NSApp.isHidden)
        }

        private func publish(_ flag: Bool) {
            guard last != flag else { return }
            last = flag
            DispatchQueue.main.async { [weak self] in
                guard let self, self.last == flag else { return }
                self.changed?(flag)
            }
        }
        deinit { for token in tokens { NotificationCenter.default.removeObserver(token) } }
    }

    func makeNSView(context: Context) -> Observer {
        let view = Observer()
        view.changed = update
        return view
    }
    func updateNSView(_ nsView: Observer, context: Context) { nsView.changed = update }
}
