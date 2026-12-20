import AppKit
import SwiftUI

/// Only an executing turn or foreground command gets a spinner. Core Animation moves
/// the mark independently of transcript and overview updates.
struct SessionStatusMark: View {
    let phase: SessionPhase
    let tint: Color
    let dotSize: CGFloat

    var body: some View {
        Group {
            if phase == .running {
                Running(tint: tint)
            } else {
                Circle().fill(tint).frame(width: dotSize, height: dotSize)
            }
        }
        .frame(width: 12, height: 12)
        .accessibilityHidden(true)
    }

    private struct Running: View {
        let tint: Color
        @Environment(\.accessibilityReduceMotion) private var reduceMotion
        @AppStorage("oneStill") private var still = false

        var body: some View {
            if reduceMotion || still {
                Image(systemName: "arrow.triangle.2.circlepath")
                    .font(.system(size: 11, weight: .semibold)).foregroundStyle(tint)
            } else {
                SpinningArc(tint: tint)
            }
        }
    }
}

private struct SpinningArc: NSViewRepresentable {
    let tint: Color

    func makeNSView(context: Context) -> SessionSpinIndicatorView {
        SessionSpinIndicatorView(frame: .zero)
    }

    func updateNSView(_ view: SessionSpinIndicatorView, context: Context) {
        view.update(tint: tint)
    }
}

final class SessionSpinIndicatorView: NSView {
    private let track = CAShapeLayer()
    private let firstArc = CAShapeLayer()
    private let secondArc = CAShapeLayer()
    private var observerTokens: [NSObjectProtocol] = []

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        for shape in [track, firstArc, secondArc] {
            shape.fillColor = nil
            shape.lineCap = .round
            layer?.addSublayer(shape)
        }
        track.strokeEnd = 1
        track.lineWidth = 0.85
        firstArc.strokeEnd = 0.58
        firstArc.lineWidth = 2
        secondArc.strokeEnd = 0.25
        secondArc.lineWidth = 1.5
    }

    required init?(coder: NSCoder) { nil }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let ring = bounds.insetBy(dx: 1.5, dy: 1.5)
        for shape in [track, firstArc, secondArc] {
            shape.bounds = CGRect(origin: .zero, size: bounds.size)
            shape.position = CGPoint(x: bounds.midX, y: bounds.midY)
            shape.path = CGPath(ellipseIn: ring, transform: nil)
        }
        CATransaction.commit()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        for token in observerTokens { NotificationCenter.default.removeObserver(token) }
        observerTokens.removeAll(keepingCapacity: true)
        guard let window else {
            stopAnimations()
            return
        }
        let center = NotificationCenter.default
        for name in [NSWindow.didChangeOcclusionStateNotification, NSWindow.didMiniaturizeNotification,
                     NSWindow.didDeminiaturizeNotification, NSWindow.willCloseNotification] {
            observerTokens.append(center.addObserver(forName: name, object: window, queue: .main) { [weak self] _ in
                self?.refreshAnimations()
            })
        }
        for name in [NSApplication.didHideNotification, NSApplication.didUnhideNotification,
                     NSApplication.didBecomeActiveNotification, NSApplication.didResignActiveNotification] {
            observerTokens.append(center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                self?.refreshAnimations()
            })
        }
        refreshAnimations()
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    func update(tint: Color) {
        let color = NSColor(tint).usingColorSpace(.deviceRGB) ?? .systemGreen
        track.strokeColor = color.withAlphaComponent(0.22).cgColor
        firstArc.strokeColor = color.cgColor
        secondArc.strokeColor = color.withAlphaComponent(0.64).cgColor
        refreshAnimations()
    }

    deinit {
        for token in observerTokens { NotificationCenter.default.removeObserver(token) }
    }

    private func refreshAnimations() {
        let visible = window.map {
            $0.isVisible && !$0.isMiniaturized && $0.occlusionState.contains(.visible) && !NSApp.isHidden
        } ?? false
        guard visible else {
            stopAnimations()
            return
        }
        if firstArc.animation(forKey: "running-first-arc") == nil {
            firstArc.add(rotation(duration: 0.9), forKey: "running-first-arc")
        }
        if secondArc.animation(forKey: "running-second-arc") == nil {
            secondArc.add(rotation(duration: 1.35, reverse: true), forKey: "running-second-arc")
        }
    }

    private func stopAnimations() {
        firstArc.removeAnimation(forKey: "running-first-arc")
        secondArc.removeAnimation(forKey: "running-second-arc")
    }

    private func rotation(duration: CFTimeInterval, reverse: Bool = false) -> CABasicAnimation {
        let rotation = CABasicAnimation(keyPath: "transform.rotation.z")
        rotation.fromValue = 0
        rotation.toValue = (reverse ? -2 : 2) * Double.pi
        rotation.duration = duration
        rotation.repeatCount = .infinity
        rotation.timingFunction = CAMediaTimingFunction(name: .linear)
        return rotation
    }
}

extension Session {
    var activityStatusText: String {
        if isRestoredTab { return "历史" }
        switch phase {
        case .running: return "运行中"
        case .ready: return readyStatusText
        case .waiting: return approval == nil ? "等待输入" : "等待批准"
        case .idle: return "未启动"
        case .connecting: return "连接中"
        case .readOnly: return "只读"
        case .failed: return "出错"
        }
    }
}

extension WorkspaceSlot {
    var activityStatusText: String {
        return terminal?.badgeStatus ?? claude?.badgeStatusText ?? session.activityStatusText
    }
}
