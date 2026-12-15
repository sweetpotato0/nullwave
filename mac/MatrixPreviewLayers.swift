import AppKit
import QuartzCore
import SwiftUI

private struct OverviewPreviewKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    var isOverviewPreview: Bool {
        get { self[OverviewPreviewKey.self] }
        set { self[OverviewPreviewKey.self] = newValue }
    }
}

/// Cache the same transcript rows as one layer per card. The card itself owns
/// the click target; nested text views and table scrollers need no event loop.
struct MatrixPreviewImage: View {
    let messages: [SessionMessage]
    let width: CGFloat
    let height: CGFloat
    let typography: TerminalTypography
    var directory: URL? = nil
    @Environment(\.displayScale) private var scale
    @Environment(\.colorScheme) private var scheme
    @AppStorage("oneTheme") private var savedTheme = "Phosphor"
    @ObservedObject private var themeAppearance = ThemeAppearance.shared
    private var theme: String { themeAppearance.previewTheme ?? savedTheme }
    @State private var image: CGImage?
    @State private var lastRender: TimeInterval = 0

    // A card shows a short, non-interactive excerpt. Avoid laying out
    // entire answers, code blocks and command logs behind its clipped edge.
    static func excerpt(_ source: SessionMessage) -> SessionMessage {
        var result = source
        if source.role == "user" || source.role == "assistant" {
            let prefix = source.text.prefix(1400)
            result.text = String(prefix.split(separator: "\n", maxSplits: 18, omittingEmptySubsequences: false)
                .prefix(18).joined(separator: "\n"))
        }
        return result
    }

    private struct RenderKey: Equatable {
        let messages: [SessionMessage]
        let width: CGFloat
        let height: CGFloat
        let scale: CGFloat
        let typography: TerminalTypography
        let scheme: ColorScheme
        let theme: String
        let directory: URL?
    }

    var body: some View {
        Group {
            if let image {
                Image(decorative: image, scale: scale)
                    .resizable().interpolation(.high)
            } else { Color.clear }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .task(id: RenderKey(messages: messages, width: width, height: height, scale: scale,
                            typography: typography, scheme: scheme, theme: theme, directory: directory)) {
            guard width > 0 else { return }
            // Coalesce token bursts without starving a preview during a long-running turn.
            let wait = lastRender + 0.25 - ProcessInfo.processInfo.systemUptime
            if image != nil, wait > 0 {
                do { try await Task.sleep(nanoseconds: UInt64(wait * 1_000_000_000)) } catch { return }
            }
            if messages.contains(where: { !$0.images.isEmpty || $0.text.contains("![") }) {
                await TranscriptImageLoader.shared.prepareOverview(messages, directory: directory)
                guard !Task.isCancelled else { return }
            }
            lastRender = ProcessInfo.processInfo.systemUptime

            let rows = VStack(alignment: .leading, spacing: 4) {
                ForEach(TranscriptRow.project(messages)) { row in
                    TranscriptRowView(row: row).frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.vertical, 2)
            .environment(\.nativeTerminalType, typography)
            .environment(\.isOverviewPreview, true)
            .environment(\.transcriptImageDirectory, directory)
            .environment(\.colorScheme, scheme)
            .lineSpacing(typography.lineSpacing(size: typography.pointSize))
            .tracking(typography.tracking)
            .fixedSize(horizontal: false, vertical: true)
            .frame(width: width, height: height, alignment: .topLeading)
            .clipped()
            let renderer = ImageRenderer(content: rows)
            renderer.scale = scale
            image = renderer.cgImage
        }
    }
}

// Only decode thumbnails while a visible preview actually needs them. Remote
// images are fetched by the conversation view; the overview can reuse those thumbnails.
private extension TranscriptImageLoader {
    func prepareOverview(_ messages: [SessionMessage], directory: URL?) async {
        var remaining = 4
        for message in messages where message.imageViewTurn == nil && message.activity == nil {
            var sources = Array(message.images.prefix(remaining))
            if sources.count < remaining, message.text.contains("!["), let parsed = try? AttributedString(
                markdown: message.text, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)
            ) {
                for run in parsed.runs {
                    if let url = run.imageURL, let source = TranscriptImage.markdown(url, directory: directory) {
                        sources.append(source)
                        if sources.count == remaining { break }
                    }
                }
            }
            for source in sources where !source.remote {
                guard !Task.isCancelled else { return }
                if cached(source) == nil { _ = try? await load(source) }
            }
            remaining -= sources.count
            if remaining == 0 { break }
        }
    }
}

/// Animate the highlight on the compositor so scrolling never drives a SwiftUI
/// timeline or re-renders the transcript underneath the orbit.
struct MatrixOrbit: NSViewRepresentable {
    let tint: Color
    let phase: Double
    var isVisible = true
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    final class Border: NSView {
        private let gradient = CAGradientLayer()
        private let outline = CAShapeLayer()

        override init(frame: NSRect) {
            super.init(frame: frame)
            wantsLayer = true
            gradient.type = .conic
            gradient.startPoint = CGPoint(x: 0.5, y: 0.5)
            gradient.endPoint = CGPoint(x: 0.5, y: 1)
            outline.fillColor = nil
            outline.strokeColor = NSColor.white.cgColor
            outline.lineWidth = 2
            layer?.addSublayer(gradient)
            layer?.mask = outline
        }
        required init?(coder: NSCoder) { nil }

        override func layout() {
            super.layout()
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            let side = hypot(bounds.width, bounds.height)
            gradient.bounds = CGRect(x: 0, y: 0, width: side, height: side)
            gradient.position = CGPoint(x: bounds.midX, y: bounds.midY)
            outline.frame = bounds
            outline.path = CGPath(roundedRect: bounds.insetBy(dx: 1, dy: 1), cornerWidth: 17, cornerHeight: 17, transform: nil)
            CATransaction.commit()
        }

        func apply(tint: Color, phase: Double, animated: Bool) {
            let ink = NSColor(tint)
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            gradient.colors = [0, 0.85, 0.08, 0].map { ink.withAlphaComponent($0).cgColor }
            gradient.setAffineTransform(CGAffineTransform(rotationAngle: phase * 2 * .pi))
            if animated, gradient.animation(forKey: "orbit") == nil {
                let spin = CABasicAnimation(keyPath: "transform.rotation.z")
                spin.fromValue = 0
                spin.toValue = 2 * Double.pi
                spin.isAdditive = true
                spin.duration = 360 / 34.0
                spin.repeatCount = .infinity
                gradient.add(spin, forKey: "orbit")
            } else if !animated {
                gradient.removeAnimation(forKey: "orbit")
            }
            CATransaction.commit()
        }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }

    func makeNSView(context: Context) -> Border { Border(frame: .zero) }

    func updateNSView(_ view: Border, context: Context) {
        view.apply(tint: tint, phase: phase, animated: isVisible && !reduceMotion)
    }
}
