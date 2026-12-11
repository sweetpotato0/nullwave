import AppKit
import SwiftUI

/// Run with tests/run-markdown-first-frame.sh [optional local Markdown fixture].
@main @MainActor
enum MarkdownFirstFrameTests {
    private struct Answer: View {
        let source: String
        let messageID: Int
        var viewport = false

        var body: some View {
            if viewport {
                ScrollView { reply }.frame(width: 760, height: 480)
            } else {
                reply
            }
        }

        private var reply: some View {
            TerminalAnswer(source: source)
                .id(messageID)
                .padding(10)
                .frame(width: 760, alignment: .leading)
                .fixedSize(horizontal: false, vertical: true)
                .foregroundStyle(.white)
                .background(Color.black)
                .preferredColorScheme(.dark)
        }
    }

    private struct Frame {
        let bitmap: NSBitmapImageRep
        let layoutMilliseconds: Double
        let milliseconds: Double

        // A plain transcript is monochrome. Emphasis and list markers use the terminal palette.
        func styledSamples() -> Int {
            guard let data = bitmap.bitmapData, bitmap.bitsPerSample == 8, bitmap.samplesPerPixel >= 3 else {
                fatalError("Expected an RGB bitmap")
            }
            let channel = bitmap.bitmapFormat.contains(.alphaFirst) ? 1 : 0
            var found = 0
            for y in stride(from: 0, to: bitmap.pixelsHigh, by: 2) {
                for x in stride(from: 0, to: bitmap.pixelsWide, by: 2) {
                    let i = y * bitmap.bytesPerRow + x * bitmap.samplesPerPixel + channel
                    let r = Int(data[i]), g = Int(data[i + 1]), b = Int(data[i + 2])
                    if g > 120, g - min(r, b) > 45 { found += 1 }
                }
            }
            return found
        }
    }

    static func main() async throws {
        NSApplication.shared.setActivationPolicy(.accessory)
        let linked = TranscriptMarkdownDocument.styled("""
            See [Full.swift:21](Full.swift:21), `mac/App.swift:3`, @src/lib.rs#L8-L10 and @"Sources/File Name.swift"#L2-L5.
            A [web link](https://example.test/No.swift) and `cat example.txt` keep their original behavior.
            """)
        let local = linked.runs.compactMap { run -> TranscriptFileLink? in
            guard let url = run.link, let file = TranscriptFileLink(url: url) else { return nil }
            precondition(run.underlineStyle == .single, "Every file destination must have a visible underline")
            return file
        }
        precondition(local.map(\.location?.line) == [21, 3, 8, 2])
        precondition(local.last?.path == "./Sources/File Name.swift" && local.last?.location?.endLine == 5)
        precondition(linked.runs.filter { $0.link?.scheme == "https" }.count == 1)

        let defaultSource = (1...13).map { i in
            "\(i). **Module \(i)** accepts 'input' and [links](https://example.test/docs/\(i))."
        }.joined(separator: "\n\n")
        let source = try CommandLine.arguments.dropFirst().first.map {
            try String(contentsOfFile: $0, encoding: .utf8)
        } ?? defaultSource
        let window = NSWindow(contentRect: NSRect(x: -9000, y: 0, width: 760, height: 300),
                              styleMask: .borderless, backing: .buffered, defer: false)
        window.orderBack(nil)
        defer { window.orderOut(nil) }
        let host = NSHostingView(rootView: Answer(source: "warm up", messageID: 0))
        window.contentView = host

        // No main-actor task can publish between assigning the reply and taking its first bitmap.
        func capture(_ text: String, messageID: Int, viewport: Bool = false) -> Frame {
            let start = ProcessInfo.processInfo.systemUptime
            host.rootView = Answer(source: text, messageID: messageID, viewport: viewport)
            window.setContentSize(NSSize(width: 760, height: ceil(host.fittingSize.height)))
            host.layoutSubtreeIfNeeded()
            let laidOut = ProcessInfo.processInfo.systemUptime
            host.displayIfNeeded()
            guard let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) else {
                fatalError("No drawable transcript")
            }
            host.cacheDisplay(in: host.bounds, to: rep)
            return Frame(bitmap: rep, layoutMilliseconds: (laidOut - start) * 1000,
                         milliseconds: (ProcessInfo.processInfo.systemUptime - start) * 1000)
        }
        _ = capture("warm up", messageID: 0)
        try await Task.sleep(nanoseconds: 200_000_000)
        var failures = 0
        func verify(_ name: String, _ first: Frame, _ reference: Frame) {
            let actual = first.styledSamples(), expected = reference.styledSamples()
            let ms = String(format: "%.1f", first.milliseconds)
            let layout = String(format: "%.1f", first.layoutMilliseconds)
            print("\(name): layout \(layout) ms, with bitmap \(ms) ms, formatted pixels sampled \(actual) / \(expected)")
            if expected < 25 || abs(actual - expected) > expected / 10 || first.bitmap.pixelsHigh != reference.bitmap.pixelsHigh {
                print("FAIL \(name): initial frame does not contain the laid-out Markdown")
                failures += 1
            }
        }

        let cold = capture(source, messageID: 1)
        try await Task.sleep(nanoseconds: 400_000_000)
        let stable = capture(source, messageID: 1)
        verify("cold history", cold, stable)

        _ = capture("an unrelated conversation", messageID: 2)
        try await Task.sleep(nanoseconds: 200_000_000)
        verify("return to history", capture(source, messageID: 1), stable)

        // Keep the same row identity as a streamed delta. The new tail must already occupy
        // space and carry its inline style before the first run-loop yield.
        let appended = source + "\n\n**A newly streamed paragraph**"
        let delta = capture(appended, messageID: 1)
        try await Task.sleep(nanoseconds: 400_000_000)
        let final = capture(appended, messageID: 1)
        verify("streamed append", delta, final)
        if delta.bitmap.pixelsHigh <= stable.bitmap.pixelsHigh ||
            delta.styledSamples() <= stable.styledSamples() {
            print("FAIL streamed append: latest styled paragraph missing from first draw")
            failures += 1
        }

        // A bounded viewport exercises the actual lazy stack. A full-document bitmap would
        // also measure SwiftUI's estimate of how tall offscreen rows will be.
        let large = (1...30).map { i in
            "## Change \(i)\n\n\(i). **Module \(i)** [details](https://example.test/docs/\(i)).\n\n" +
            "| Module | State |\n| --- | --- |\n| **API \(i)** | Complete |"
        }.joined(separator: "\n\n")
        let page = capture(large, messageID: 3, viewport: true)
        try await Task.sleep(nanoseconds: 400_000_000)
        let renderedPage = capture(large, messageID: 3, viewport: true)
        verify("30-table viewport", page, renderedPage)

        _ = capture("an unrelated conversation", messageID: 2, viewport: true)
        try await Task.sleep(nanoseconds: 200_000_000)
        verify("return to 30-table viewport", capture(large, messageID: 3, viewport: true), renderedPage)

        guard failures == 0 else { exit(1) }
    }
}
