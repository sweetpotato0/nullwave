import AppKit
import SwiftUI

/// Controls which side grows when the divider moves to the right.
///
/// A divider between a leading sidebar and the workspace normally grows the
/// sidebar as it moves right. A divider whose binding stores the trailing
/// panel width needs the inverse behavior.
enum StationColumnResizeDirection {
    case growsToRight
    case growsToLeft

    fileprivate var multiplier: CGFloat {
        switch self {
        case .growsToRight: return 1
        case .growsToLeft: return -1
        }
    }
}

enum StationDividerAxis: Equatable {
    case horizontal
    case vertical
}

/// Draws a narrow separator with a wider drag target. Keep the preferred width
/// in the caller so resizing a small window never overwrites its wider layout.
struct StationColumnDivider: View {
    @Binding var width: Double
    let visibleWidth: CGFloat
    let limits: ClosedRange<CGFloat>
    let defaultWidth: Double
    let label: String
    var axis: StationDividerAxis = .horizontal
    var direction: StationColumnResizeDirection = .growsToRight
    var onEditingChanged: ((Bool) -> Void)? = nil
    @State private var dragStart: CGFloat?
    @State private var hovered = false

    var body: some View {
        ZStack {
            Color.clear
            Capsule().fill(NWInk.edge.opacity(hovered ? 1 : 0.7))
                .frame(width: axis == .horizontal ? 1 : nil,
                       height: axis == .vertical ? 1 : nil)
            Capsule().fill(hovered || dragStart != nil ? NWInk.cyan : NWInk.muted.opacity(0.55))
                .frame(width: axis == .horizontal ? 3 : (hovered ? 42 : 25),
                       height: axis == .vertical ? 3 : (hovered ? 42 : 25))
        }
        .frame(width: axis == .horizontal ? 8 : nil,
               height: axis == .vertical ? 8 : nil)
        .contentShape(Rectangle())
        .background(ResizeCursor(axis: axis))
        .onHover { hovered = $0 }
        .gesture(TapGesture(count: 2).onEnded { reset() }
            .exclusively(before: DragGesture(minimumDistance: 1, coordinateSpace: .global)
                .onChanged { drag in
                    if dragStart == nil {
                        dragStart = visibleWidth
                        onEditingChanged?(true)
                    }
                    let initial = dragStart ?? visibleWidth
                    let movement = axis == .horizontal ? drag.translation.width : drag.translation.height
                    adjust(to: initial + movement * direction.multiplier)
                }
                .onEnded { _ in
                    dragStart = nil
                    onEditingChanged?(false)
                }))
        .help("拖动" + label + "，双击恢复默认宽度")
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(label)
        .accessibilityValue("\(Int(visibleWidth)) 点")
        .accessibilityAdjustableAction { direction in
            let delta: CGFloat = direction == .increment ? 16 : -16
            adjust(to: visibleWidth + delta * self.direction.multiplier)
        }
        .accessibilityAction(named: "恢复默认宽度") {
            reset()
        }
    }

    private func reset() {
        width = defaultWidth
        dragStart = nil
        onEditingChanged?(false)
    }

    private func adjust(to value: CGFloat) {
        width = min(limits.upperBound, max(limits.lowerBound, value))
    }

    private struct ResizeCursor: NSViewRepresentable {
        let axis: StationDividerAxis

        final class Host: NSView {
            var axis: StationDividerAxis = .horizontal

            override func resetCursorRects() {
                super.resetCursorRects()
                addCursorRect(bounds, cursor: axis == .horizontal ? .resizeLeftRight : .resizeUpDown)
            }
            override func hitTest(_ point: NSPoint) -> NSView? { nil }
        }
        func makeNSView(context: Context) -> Host {
            let view = Host()
            view.axis = axis
            return view
        }
        func updateNSView(_ view: Host, context: Context) {
            view.axis = axis
            view.resetCursorRects()
        }
    }
}
