import AppKit
import SwiftUI

/// Only an executing turn or foreground command gets a spinner. Core Animation rotates
/// the mark independently of the surrounding transcript and overview cards.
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

    final class Indicator: NSView {
        let arc = CAShapeLayer()

        override init(frame: NSRect) {
            super.init(frame: frame)
            wantsLayer = true
            arc.fillColor = nil
            arc.lineWidth = 1.8
            arc.lineCap = .round
            arc.strokeEnd = 0.73
            layer?.addSublayer(arc)
        }

        required init?(coder: NSCoder) { nil }

        override func layout() {
            super.layout()
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            arc.bounds = CGRect(origin: .zero, size: bounds.size)
            arc.position = CGPoint(x: bounds.midX, y: bounds.midY)
            arc.path = CGPath(ellipseIn: arc.bounds.insetBy(dx: 1.5, dy: 1.5), transform: nil)
            CATransaction.commit()
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            guard window != nil else { arc.removeAnimation(forKey: "spin"); return }
            let spin = CABasicAnimation(keyPath: "transform.rotation.z")
            spin.fromValue = 0
            spin.toValue = 2 * Double.pi
            spin.duration = 0.9
            spin.repeatCount = .infinity
            arc.add(spin, forKey: "spin")
        }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }

    func makeNSView(context: Context) -> Indicator { Indicator(frame: .zero) }

    func updateNSView(_ view: Indicator, context: Context) {
        view.arc.strokeColor = NSColor(tint).cgColor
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
        terminal?.badgeStatus ?? claude?.badgeStatusText ?? session.activityStatusText
    }
}
