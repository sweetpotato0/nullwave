import AppKit
import SwiftUI

/// Keeps the detailed waveform as one cached image and moves only a small beam
/// on Core Animation's compositor while sessions are running.
struct SessionActivitySignal: NSViewRepresentable {
    let active: Bool
    let animating: Bool
    let tint: Color
    let muted: Color

    func makeNSView(context: Context) -> SessionActivitySignalView {
        SessionActivitySignalView(frame: .zero)
    }

    func updateNSView(_ view: SessionActivitySignalView, context: Context) {
        view.update(active: active, animating: animating, tint: tint, muted: muted)
    }
}

final class SessionActivitySignalView: NSView {
    private let waveformLayer = CALayer()
    private let beamLayer = CAGradientLayer()
    private let beamMask = CAShapeLayer()
    private var artworkSize = CGSize.zero
    private var running = false
    private var animating = false
    private var foregroundColor = NSColor.systemGreen
    private var mutedColor = NSColor.secondaryLabelColor

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.masksToBounds = true
        layer?.addSublayer(waveformLayer)
        beamLayer.type = .axial
        beamLayer.startPoint = CGPoint(x: 0, y: 0.5)
        beamLayer.endPoint = CGPoint(x: 1, y: 0.5)
        beamLayer.locations = [0, 0.2, 0.78, 1]
        beamLayer.mask = beamMask
        beamMask.fillColor = NSColor.white.cgColor
        layer?.addSublayer(beamLayer)
    }

    required init?(coder: NSCoder) { nil }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func layout() {
        super.layout()
        refreshArtwork()
        updateBeam()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        refreshArtwork()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        updateBeam()
    }

    func update(active: Bool, animating: Bool, tint: Color, muted: Color) {
        let foreground = NSColor(tint).usingColorSpace(.deviceRGB) ?? .systemGreen
        let inactive = NSColor(muted).usingColorSpace(.deviceRGB) ?? .secondaryLabelColor
        if running != active || foregroundColor != foreground || mutedColor != inactive {
            running = active
            foregroundColor = foreground
            mutedColor = inactive
            artworkSize = .zero
            refreshArtwork()
        }
        self.animating = animating
        updateBeam()
    }

    private func refreshArtwork() {
        guard bounds.width > 0, bounds.height > 0 else { return }
        let scale = window?.backingScaleFactor ?? 2
        let width = max(1, Int((bounds.width * scale).rounded()))
        let height = max(1, Int((bounds.height * scale).rounded()))
        let size = CGSize(width: width, height: height)
        guard size != artworkSize || waveformLayer.contentsScale != scale else { return }
        artworkSize = size
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        waveformLayer.frame = bounds
        waveformLayer.contents = Self.waveformImage(foreground: foregroundColor, muted: mutedColor,
                                                    active: running, width: width, height: height)
        waveformLayer.contentsScale = scale
        beamLayer.colors = [NSColor.clear.cgColor,
                            foregroundColor.withAlphaComponent(0.10).cgColor,
                            foregroundColor.withAlphaComponent(0.42).cgColor,
                            NSColor.white.withAlphaComponent(0.96).cgColor]
        CATransaction.commit()
    }

    private func updateBeam() {
        // SessionExecutionSignal already observes window visibility and motion preferences.
        guard running, animating, window != nil, bounds.width > 0, bounds.height > 0 else {
            beamLayer.removeAnimation(forKey: "signal-beam")
            return
        }
        let beamWidth = min(bounds.width, max(48, bounds.width * 0.30))
        let destination = bounds.width + beamWidth / 2
        if let current = beamLayer.animation(forKey: "signal-beam") as? CABasicAnimation,
           current.toValue as? CGFloat == destination, beamLayer.bounds.height == bounds.height { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        beamLayer.bounds = CGRect(x: 0, y: 0, width: beamWidth, height: bounds.height)
        beamLayer.position = CGPoint(x: -beamWidth, y: bounds.midY)
        beamMask.frame = beamLayer.bounds
        let beamPath = CGMutablePath()
        beamPath.move(to: CGPoint(x: 0, y: bounds.height * 0.32))
        beamPath.addLine(to: CGPoint(x: beamWidth, y: bounds.midY))
        beamPath.addLine(to: CGPoint(x: 0, y: bounds.height * 0.68))
        beamPath.closeSubpath()
        beamMask.path = beamPath
        CATransaction.commit()

        let travel = CABasicAnimation(keyPath: "position.x")
        travel.fromValue = -beamWidth / 2
        travel.toValue = destination
        travel.duration = 1.35
        travel.timingFunction = CAMediaTimingFunction(name: .linear)
        travel.repeatCount = .infinity
        beamLayer.add(travel, forKey: "signal-beam")
    }

    private static func waveformImage(foreground: NSColor, muted: NSColor, active: Bool,
                                      width pixelWidth: Int, height pixelHeight: Int) -> CGImage? {
        guard let context = CGContext(data: nil, width: pixelWidth, height: pixelHeight,
                                      bitsPerComponent: 8, bytesPerRow: 0,
                                      space: CGColorSpaceCreateDeviceRGB(),
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        let count = 28
        let midpoint = CGFloat(pixelHeight) / 2
        let spacing = CGFloat(pixelWidth) / CGFloat(count)
        for index in 0..<count {
            let position = (Double(index) + 0.5) / Double(count)
            let envelope = pow(max(0, sin((position + 0.08) * .pi)), 0.45)
            let barHeight = active ? max(1, CGFloat(pixelHeight) * (0.10 + CGFloat(envelope) * 0.7))
                                   : CGFloat(pixelHeight) * (index.isMultiple(of: 4) ? 0.10 : 0.065)
            let barWidth = spacing * 0.43
            let bar = CGRect(x: spacing * (CGFloat(index) + 0.5) - barWidth / 2,
                             y: midpoint - barHeight / 2, width: barWidth, height: barHeight)
            let path = CGPath(roundedRect: bar, cornerWidth: barWidth, cornerHeight: barWidth, transform: nil)
            if active && (index == 2 || index == 11 || index == 16 || index == 25) {
                context.saveGState()
                context.setShadow(offset: .zero, blur: 9,
                                  color: foreground.withAlphaComponent(0.58).cgColor)
            }
            let color = active ? foreground.withAlphaComponent(index.isMultiple(of: 3) ? 0.96 : 0.82)
                               : muted.withAlphaComponent(index.isMultiple(of: 4) ? 0.46 : 0.22)
            context.setFillColor(color.cgColor)
            context.addPath(path)
            context.fillPath()
            if active && (index == 2 || index == 11 || index == 16 || index == 25) {
                context.restoreGState()
            }
        }
        return context.makeImage()
    }
}
