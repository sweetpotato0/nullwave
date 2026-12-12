import SwiftUI

/// An XY trace shared by the desk and its instrument headers.
struct SignalDisplay: View {
    var animate = true
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.controlActiveState) private var activation
    @AppStorage("oneStill") private var still = false
    @State private var visible = false
    @State private var pointer = CGSize.zero

    var body: some View {
        GeometryReader { geo in
            Group {
                if animate && visible && activation != .inactive && !still && !reduceMotion {
                    TimelineView(.animation(minimumInterval: 1.0 / 12)) { tick in
                        Trace(phase: tick.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 64) * (.pi / 32), pointer: pointer)
                    }
                } else {
                    Trace(phase: 0, pointer: .zero)
                }
            }
            .contentShape(Rectangle())
            .onContinuousHover { phase in
                guard animate, visible, !reduceMotion, !still else { return }
                switch phase {
                case .active(let point):
                    pointer = CGSize(width: point.x / max(1, geo.size.width) - 0.5,
                                     height: point.y / max(1, geo.size.height) - 0.5)
                case .ended: pointer = .zero
                }
            }
        }
        .background { if animate { BackdropWindowObserver { visible = $0 } } }
        .allowsHitTesting(animate).accessibilityHidden(true)
    }

    private struct Sample {
        let c: Double, s: Double, ring: Double, lift: Double, twist: Double, turn: Double
    }

    private struct Trace: View {
        let phase: Double
        let pointer: CGSize
        private static let samples: [Sample] = (0...160).map { step in
            let t = Double(step) * (.pi / 80)
            return Sample(c: cos(2*t), s: sin(2*t), ring: 0.70 + 0.32*cos(3*t),
                          lift: 0.43*sin(3*t), twist: cos(3*t), turn: sin(3*t))
        }

        var body: some View {
            Canvas { ctx, size in
                let width = size.width, height = size.height
                guard width > 0, height > 0 else { return }
                let box = CGRect(origin: .zero, size: size)
                let center = CGPoint(x: width * 0.52, y: height * 0.50)
                let scale = min(width * 0.35, height * 0.45)
                let mint = Color(red: 0.40, green: 0.99, blue: 0.86)
                let lime = NWInk.green
                ctx.fill(Path(box), with: .radialGradient(Gradient(colors: [mint.opacity(0.12), .clear]),
                                                           center: center, startRadius: 0, endRadius: scale * 1.5))
                let step = max(18, scale / 3)
                var graticule = Path()
                for x in stride(from: center.x.truncatingRemainder(dividingBy: step), to: width, by: step) {
                    graticule.move(to: CGPoint(x: x, y: 0)); graticule.addLine(to: CGPoint(x: x, y: height))
                }
                for y in stride(from: center.y.truncatingRemainder(dividingBy: step), to: height, by: step) {
                    graticule.move(to: CGPoint(x: 0, y: y)); graticule.addLine(to: CGPoint(x: width, y: y))
                }
                ctx.stroke(graticule, with: .radialGradient(Gradient(colors: [mint.opacity(0.23), .clear]),
                    center: center, startRadius: scale * 0.28, endRadius: scale * 1.49), lineWidth: 0.55)

                let bearing = 0.26 + 0.37 * sin(phase) + pointer.width * 0.7
                let tilt = 0.80 + 0.18 * sin(phase * 2) + pointer.height * 0.35
                let cb = cos(bearing), sb = sin(bearing), ct = cos(tilt), st = sin(tilt)
                let bank = -0.34, ck = cos(bank), sk = sin(bank)
                let start = CGPoint(x: center.x - scale, y: center.y + scale * 0.34)
                let end = CGPoint(x: center.x + scale * 0.88, y: center.y - scale * 0.26)
                for strand in 0..<34 {
                    let a = 2 * Double.pi * Double(strand) / 34
                    let ca = cos(a), sa = sin(a)
                    var path = Path()
                    for (i, sample) in Self.samples.enumerated() {
                        let r = sample.ring + 0.14 * (ca * sample.twist - sa * sample.turn)
                        let z = sample.lift + 0.19 * (sa * sample.twist + ca * sample.turn)
                        let x = r * (sample.c * cb - sample.s * sb)
                        let y = r * (sample.s * cb + sample.c * sb) * ct - z * st
                        let point = CGPoint(x: center.x + scale * (x * ck - y * sk),
                                            y: center.y + scale * (x * sk + y * ck))
                        if i == 0 { path.move(to: point) } else { path.addLine(to: point) }
                    }
                    let highlight = (ca + 1) * 0.5
                    let colors = Gradient(stops: [
                        .init(color: Color(red: 0.47, green: 0.63, blue: 1).opacity(0.36 + highlight * 0.36), location: 0),
                        .init(color: mint.opacity(0.43 + highlight * 0.54), location: 0.40),
                        .init(color: lime.opacity(0.34 + highlight * 0.58), location: 0.80),
                        .init(color: Color(red: 0.95, green: 0.99, blue: 0.58).opacity(0.55), location: 1)
                    ])
                    if strand.isMultiple(of: 7) {
                        ctx.stroke(path, with: .color(mint.opacity(0.075)), lineWidth: 3)
                    }
                    ctx.stroke(path, with: .linearGradient(colors, startPoint: start, endPoint: end),
                               lineWidth: strand.isMultiple(of: 6) ? 1.18 : 0.68)
                }
            }
        }
    }
}

struct SignalHeading<Accessory: View>: View {
    let tool: WorkbenchTool
    let title: String?
    let subtitle: String?
    var presentation: CodexPresentation? = nil
    @ViewBuilder var accessory: () -> Accessory

    var body: some View {
        HStack(spacing: 10) {
            OneToolGlyph(tool: tool, size: 18, tint: presentation?.tint).frame(width: 28, height: 28)
                .background(RoundedRectangle(cornerRadius: 5).fill(NWInk.raised))
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 7) {
                    if let presentation { CodexModeLabel(presentation: presentation) }
                    if let title {
                        Text(verbatim: title).lineLimit(1).font(.system(size: 14, weight: .semibold))
                            .help(title)
                    }
                }
                if let subtitle {
                    Text(verbatim: subtitle).lineLimit(1).truncationMode(.middle)
                        .foregroundStyle(NWInk.muted).font(NWInk.mono(10)).help(subtitle)
                }
            }
            Spacer(minLength: 4)
            accessory().font(NWInk.mono(10, .medium))
        }.padding(.horizontal, 13).frame(height: 45)
            .foregroundStyle(NWInk.text)
            .background(LinearGradient(colors: [NWInk.raised.opacity(0.66), NWInk.panel, NWInk.base],
                                       startPoint: .leading, endPoint: .trailing))
            .overlay(alignment: .bottomLeading) {
                Rectangle().fill(LinearGradient(colors: [(presentation?.tint ?? NWInk.green).opacity(0.78),
                                                        (presentation?.tint ?? .mint).opacity(0.27), NWInk.edge],
                                                startPoint: .leading, endPoint: .trailing)).frame(height: 1)
            }
    }
}

/// The pointer lights the part of the control being inspected. On press the two
/// corner marks close into a single outline, even with reduced motion enabled.
struct SignalControlStyle: ButtonStyle {
    var accent = NWInk.green
    func makeBody(configuration: Configuration) -> some View {
        Face(label: configuration.label, accent: accent, pressed: configuration.isPressed)
    }

    private struct Face: View {
        let label: ButtonStyleConfiguration.Label
        let accent: Color
        let pressed: Bool
        @Environment(\.accessibilityReduceMotion) private var reduceMotion
        @Environment(\.isEnabled) private var enabled
        @AppStorage("oneStill") private var still = false
        @State private var pointer: CGPoint?

        var body: some View {
            let lit = enabled && (pointer != nil || pressed)
            label.padding(.horizontal, 5).padding(.vertical, 1)
                .background {
                    Canvas { ctx, size in
                        guard lit, size.width > 1, size.height > 1 else { return }
                        let box = CGRect(origin: .zero, size: size)
                        let shape = Path(roundedRect: box, cornerRadius: 4)
                        let resting = CGPoint(x: size.width / 2, y: size.height / 2)
                        let center = reduceMotion || still ? resting : (pointer ?? resting)
                        ctx.fill(shape, with: .color(accent.opacity(pressed ? 0.18 : 0.045)))
                        ctx.fill(shape, with: .radialGradient(Gradient(colors: [accent.opacity(0.19), .clear]),
                            center: center, startRadius: 0, endRadius: max(46, size.width * 0.36)))
                    }
                }
                .overlay {
                    if lit {
                        Canvas { ctx, size in
                            let rect = CGRect(origin: .zero, size: size).insetBy(dx: 0.75, dy: 0.75)
                            if pressed {
                                ctx.stroke(Path(roundedRect: rect, cornerRadius: 4), with: .color(accent), lineWidth: 1)
                            } else {
                                var marks = Path()
                                marks.move(to: CGPoint(x: rect.minX, y: rect.minY + 7))
                                marks.addLine(to: CGPoint(x: rect.minX, y: rect.minY))
                                marks.addLine(to: CGPoint(x: rect.minX + 10, y: rect.minY))
                                marks.move(to: CGPoint(x: rect.maxX - 10, y: rect.maxY))
                                marks.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY))
                                marks.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY - 7))
                                ctx.stroke(marks, with: .color(accent.opacity(0.85)), lineWidth: 1)
                            }
                        }.allowsHitTesting(false)
                    }
                }
                .contentShape(Rectangle()).opacity(enabled ? 1 : 0.50)
                .scaleEffect(pressed && !reduceMotion && !still ? 0.985 : 1)
                .animation(reduceMotion || still ? nil : .easeOut(duration: 0.13), value: pressed)
                .onContinuousHover { phase in
                    switch phase {
                    case .active(let point): pointer = point
                    case .ended: pointer = nil
                    }
                }
        }
    }
}
