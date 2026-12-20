import AppKit
import SwiftUI

/// Draws the wave paths once and moves five short light traces along them on
/// Core Animation's render server. A SwiftUI timeline would rebuild every path
/// and invalidate the whole background twelve times each second.
struct TidalWaveBackdrop: NSViewRepresentable {
    let active: Bool

    func makeNSView(context: Context) -> TidalWaveBackdropView {
        TidalWaveBackdropView(frame: .zero)
    }

    func updateNSView(_ view: TidalWaveBackdropView, context: Context) {
        view.setMotion(active)
    }
}

final class TidalWaveBackdropView: NSView {
    private let waves = (0..<5).map { _ in CAShapeLayer() }
    private let traces = (0..<5).map { _ in CAGradientLayer() }
    private var sizeForPaths = CGSize.zero
    private var motionRequested = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.masksToBounds = true
        for index in waves.indices {
            layer?.addSublayer(waves[index])
            traces[index].type = .axial
            traces[index].startPoint = CGPoint(x: 0, y: 0.5)
            traces[index].endPoint = CGPoint(x: 1, y: 0.5)
            traces[index].colors = [NSColor.clear.cgColor,
                                    Self.palette[index].withAlphaComponent(0.04).cgColor,
                                    Self.palette[index].withAlphaComponent(0.9).cgColor,
                                    NSColor.white.withAlphaComponent(0.96).cgColor]
            traces[index].locations = [0, 0.38, 0.88, 1]
            traces[index].cornerRadius = 2
            traces[index].masksToBounds = true
            traces[index].opacity = 0
            layer?.addSublayer(traces[index])
        }
    }

    required init?(coder: NSCoder) { nil }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func layout() {
        super.layout()
        guard bounds.size != sizeForPaths else { return }
        sizeForPaths = bounds.size
        buildWavePaths()
    }

    func setMotion(_ active: Bool) {
        guard active != motionRequested else { return }
        motionRequested = active
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for index in traces.indices {
            let trace = traces[index]
            if active {
                addFlow(to: trace, index: index)
            } else {
                trace.removeAnimation(forKey: "tidal-flow")
                trace.opacity = 0
            }
        }
        CATransaction.commit()
    }

    private static let palette = [
        NSColor(srgbRed: 0.25, green: 0.86, blue: 0.84, alpha: 1),
        NSColor(srgbRed: 0.33, green: 0.56, blue: 0.98, alpha: 1),
        NSColor(srgbRed: 0.63, green: 0.42, blue: 0.92, alpha: 1),
        NSColor(srgbRed: 0.25, green: 0.86, blue: 0.84, alpha: 1),
        NSColor(srgbRed: 0.33, green: 0.56, blue: 0.98, alpha: 1)
    ]

    private func buildWavePaths() {
        guard bounds.width > 0, bounds.height > 0 else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for index in waves.indices {
            waves[index].frame = bounds
            waves[index].path = wavePath(for: index)
            waves[index].fillColor = nil
            waves[index].strokeColor = Self.palette[index].withAlphaComponent(0.22).cgColor
            waves[index].lineWidth = index.isMultiple(of: 2) ? 1 : 0.75
            waves[index].lineCap = .round

            let beamWidth = max(54, min(108, bounds.width * 0.16))
            traces[index].bounds = CGRect(x: 0, y: 0, width: beamWidth, height: 4)
            if motionRequested { addFlow(to: traces[index], index: index) }
        }
        CATransaction.commit()
    }

    private func addFlow(to trace: CAGradientLayer, index: Int) {
        guard let path = waves[index].path else { return }
        let flow = CAKeyframeAnimation(keyPath: "position")
        flow.path = path
        flow.calculationMode = .paced
        flow.rotationMode = .rotateAuto
        flow.duration = 4.8 + Double(index) * 0.62
        flow.repeatCount = .infinity
        flow.timeOffset = flow.duration * Double(index) / Double(waves.count)
        trace.add(flow, forKey: "tidal-flow")
        trace.opacity = 1
    }

    private func wavePath(for index: Int) -> CGPath {
        let baseline = bounds.height * (0.28 + CGFloat(index) * 0.13)
        let amplitude = bounds.height * (0.018 + CGFloat(index) * 0.004)
        let phase = Double(index) * 1.47
        let cycleCount = Double(index + 2)
        let path = CGMutablePath()
        for step in 0...160 {
            let position = CGFloat(step) / 160 * bounds.width
            let progress = Double(position / max(1, bounds.width))
            let y = baseline + amplitude * CGFloat(sin(progress * cycleCount * 2 * .pi + phase))
            let point = CGPoint(x: position, y: y)
            if step == 0 { path.move(to: point) } else { path.addLine(to: point) }
        }
        return path
    }
}
