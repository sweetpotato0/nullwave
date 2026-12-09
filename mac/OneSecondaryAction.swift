import SwiftUI
import AppKit

extension View {
    func oneSecondaryAction(_ label: String, in space: String, hover: ((Bool) -> Void)? = nil, perform: @escaping (CGPoint) -> Void) -> some View {
        modifier(SecondaryAction(label: label, space: space, hover: hover, perform: perform))
    }
}

private struct SecondaryAction: ViewModifier {
    let label: String
    let space: String
    let hover: ((Bool) -> Void)?
    let perform: (CGPoint) -> Void
    @State private var rect = CGRect.zero

    func body(content: Content) -> some View {
        content.overlay {
            GeometryReader { proxy in
                let frame = proxy.frame(in: .named(space))
                SecondaryClickSurface(hover: hover) { local in
                    perform(CGPoint(x: frame.minX + local.x, y: frame.minY + local.y))
                }
                    .accessibilityHidden(true)
                    .onAppear { rect = frame }
                    .onChange(of: frame) { rect = $0 }
            }
        }
        .accessibilityAction(named: Text(label)) { perform(CGPoint(x: rect.midX, y: rect.midY)) }
    }
}

/// The normal SwiftUI button handles primary clicks, tab focus, scrolling and accessibility.
/// Only the secondary mouse action takes this AppKit route so the menu can use the actual click location.
private struct SecondaryClickSurface: NSViewRepresentable {
    let hover: ((Bool) -> Void)?
    let show: (CGPoint) -> Void

    final class Surface: NSView {
        var show: ((CGPoint) -> Void)?
        var hover: ((Bool) -> Void)?
        private var tracking: NSTrackingArea?
        override var isFlipped: Bool { true }

        override func updateTrackingAreas() {
            super.updateTrackingAreas()
            if let tracking { removeTrackingArea(tracking); self.tracking = nil }
            guard hover != nil else { return }
            let area = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
                                      owner: self, userInfo: nil)
            addTrackingArea(area)
            tracking = area
        }
        override func mouseEntered(with event: NSEvent) { hover?(true) }
        override func mouseExited(with event: NSEvent) { hover?(false) }

        override func hitTest(_ point: NSPoint) -> NSView? {
            guard super.hitTest(point) != nil, let event = NSApp.currentEvent else { return nil }
            guard event.type == .rightMouseDown || (event.type == .leftMouseDown && event.modifierFlags.contains(.control))
                else { return nil }
            return self
        }

        override func rightMouseDown(with event: NSEvent) { show?(convert(event.locationInWindow, from: nil)) }
        override func mouseDown(with event: NSEvent) {
            if event.modifierFlags.contains(.control) { rightMouseDown(with: event) }
            else { super.mouseDown(with: event) }
        }
    }

    func makeNSView(context: Context) -> Surface {
        let surface = Surface()
        surface.show = show
        surface.hover = hover
        return surface
    }

    func updateNSView(_ nsView: Surface, context: Context) {
        nsView.show = show
        nsView.hover = hover
    }
}

