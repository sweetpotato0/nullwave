import AppKit
import QuartzCore
import SwiftUI

/// Exercise the production thumbnail and orbit in a native, visible scroll view.
@main @MainActor
enum OverviewScrollTests {
    private struct GridFixture: View {
        let messages: [[SessionMessage]]
        let directory: URL

        var body: some View {
            ScrollView {
                LazyVGrid(columns: [.init(.flexible()), .init(.flexible())], spacing: 32) {
                    ForEach(messages.indices, id: \.self) { index in
                        GeometryReader { bounds in
                            MatrixPreviewImage(messages: messages[index].map(MatrixPreviewImage.excerpt),
                                               width: bounds.size.width, height: 224, typography: TerminalTypography(size: 12), directory: directory)
                        }
                        .frame(height: 224)
                        .padding(16)
                        .background(TerminalInk.panel)
                        .overlay(MatrixOrbit(tint: TerminalInk.green, phase: 0.3).allowsHitTesting(false))
                        .padding(8)
                    }
                }
                .padding()
            }
            .preferredColorScheme(.dark)
        }
    }

    static func main() throws {
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        let sections = (0..<21).map { index in
            """
            ## Section \(index)

            A paragraph with **important status** and a [file](Example.swift:21).

            - Build the target.
            - Check the result.

            | Input | Expected |
            | --- | --- |
            | \(index) | Ready |
            """
        }.joined(separator: "\n\n")
        var messages = (0..<9).map { index in
            [SessionMessage(id: "user-\(index)", role: "user", text: "Review session \(index)"),
             SessionMessage(id: "reply-\(index)", role: "assistant", text: sections)]
        }
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: directory) }
        let sample = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 100, pixelsHigh: 60, bitsPerSample: 8,
                                      samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .calibratedRGB,
                                      bytesPerRow: 0, bitsPerPixel: 0)!
        let pixel = sample.bitmapData!
        for y in 0..<60 {
            for x in 0..<100 {
                let offset = y * sample.bytesPerRow + x * 4
                pixel[offset] = 255
                pixel[offset + 1] = 0
                pixel[offset + 2] = 255
                pixel[offset + 3] = 255
            }
        }
        let png = sample.representation(using: .png, properties: [:])!
        try png.write(to: directory.appendingPathComponent("preview.png"))
        let embedded = TranscriptImage.url("data:image/png;base64," + png.base64EncodedString())
        messages[0] = [SessionMessage(id: "pasted", role: "user", text: "", images: [embedded])]
        messages[1] = [SessionMessage(id: "markdown", role: "assistant", text: "![Chart](preview.png)")]
        let host = NSHostingView(rootView: GridFixture(messages: messages, directory: directory).frame(width: 1060, height: 700))
        let window = NSWindow(contentRect: NSRect(x: 80, y: 80, width: 1060, height: 700),
                              styleMask: [.titled, .closable], backing: .buffered, defer: false)
        window.contentView = host
        app.finishLaunching()
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.5))

        func scrollViews(_ parent: NSView) -> [NSScrollView] {
            parent.subviews.compactMap { $0 as? NSScrollView } + parent.subviews.flatMap(scrollViews)
        }
        // Check actual thumbnail pixels in each column, including a cold relative Markdown reference.
        host.layoutSubtreeIfNeeded()
        let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds)!
        host.cacheDisplay(in: host.bounds, to: rep)
        let pixels = rep.bitmapData!
        let channel = rep.bitmapFormat.contains(.alphaFirst) ? 1 : 0
        precondition(rep.bitsPerSample == 8 && rep.samplesPerPixel >= 3)
        var left = 0, right = 0
        for y in stride(from: 0, to: rep.pixelsHigh, by: 8) {
            for x in stride(from: 0, to: rep.pixelsWide, by: 8) {
                let offset = y * rep.bytesPerRow + x * rep.samplesPerPixel + channel
                if pixels[offset] > 200, pixels[offset + 2] > 200, pixels[offset + 1] < 80 {
                    if x < rep.pixelsWide / 2 { left += 1 } else { right += 1 }
                }
            }
        }
        precondition(left > 30 && right > 30, "Missing thumbnail pixels: pasted \(left), Markdown \(right)")
        print("PASS cold attachment and relative Markdown image thumbnails")
        let scrollers = scrollViews(host)
        precondition(scrollers.count == 1, "Only the overview should own a scroll view")
        let scroll = scrollers[0], clip = scroll.contentView
        let distance = (scroll.documentView?.bounds.height ?? 0) - clip.bounds.height
        precondition(distance > 500, "The benchmark window must scroll across multiple rows")

        var times = [Double]()
        var lastTick = CACurrentMediaTime()
        var intervals = [Double]()
        var traveled: CGFloat = 0
        for step in 0..<180 {
            let began = CACurrentMediaTime()
            if step > 0 { intervals.append((began - lastTick) * 1000) }
            lastTick = began
            let phase = Double(step % 48) / 24
            let y = distance * (phase <= 1 ? phase : 2 - phase)
            clip.scroll(to: NSPoint(x: 0, y: y))
            scroll.reflectScrolledClipView(clip)
            host.layoutSubtreeIfNeeded()
            window.displayIfNeeded()
            CATransaction.flush()
            traveled = max(traveled, clip.bounds.minY)
            let cost = CACurrentMediaTime() - began
            times.append(cost * 1000)
            RunLoop.current.run(until: Date(timeIntervalSinceNow: max(0.0001, 1 / 60 - cost)))
        }
        precondition(traveled >= distance - 1, "Test must traverse the whole grid")
        func report(_ name: String, _ samples: [Double]) {
            let sorted = samples.sorted()
            let p95 = sorted[Int(Double(sorted.count - 1) * 0.95)]
            print(String(format: "%@ p95 %.2f ms, >25 ms %d/%d", name, p95,
                         samples.filter { $0 > 25 }.count, samples.count))
        }
        report("Main-thread scroll and layer submission", times)
        report("Main-loop tick interval", intervals)
        print("PASS rendered nine conversation previews in one scroll view")
    }
}
