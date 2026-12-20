import AppKit
import SwiftUI

@MainActor enum SessionAnimationTests {
    private struct Failure: Error, CustomStringConvertible {
        let description: String
    }

    private struct Fixture: View {
        @AppStorage("oneStill") var still = false
        var running: Bool

        var body: some View {
            VStack {
                SessionExecutionSignal(runningCount: running ? 1 : 0)
                SessionStatusMark(phase: running ? .running : .ready, tint: .green, dotSize: 4)
                OneBackdrop(scene: "潮汐流线", still: still).frame(height: 48)
            }
        }
    }

    private static func find<View: NSView>(_ type: View.Type, in parent: NSView) -> View? {
        if let view = parent as? View { return view }
        for child in parent.subviews {
            if let found = find(type, in: child) { return found }
        }
        return nil
    }

    static func run() async throws {
        let defaults = UserDefaults.standard
        let previous = defaults.object(forKey: "oneStill")
        defaults.set(true, forKey: "oneStill")
        defer { defaults.set(previous, forKey: "oneStill") }

        let window = NSWindow(contentRect: CGRect(x: 80, y: 80, width: 282, height: 148),
                              styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        // AppKit may lay out the layer before SwiftUI supplies RGB theme colors.
        let unconfigured = SessionActivitySignalView(frame: CGRect(x: 0, y: 0, width: 210, height: 34))
        unconfigured.layout()
        guard unconfigured.layer?.sublayers?.first?.contents != nil else {
            throw Failure(description: "Initial signal artwork missing")
        }

        let host = NSHostingView(rootView: Fixture(running: true))
        window.contentView = host
        window.orderFrontRegardless()
        func expectMotion(_ reason: String, signal: Bool, icon: Bool, backdrop: Bool) async throws {
            let deadline = ProcessInfo.processInfo.systemUptime + 3
            var observed = ""
            repeat {
                try await Task.sleep(nanoseconds: 20_000_000)
                guard let bar = find(SessionActivitySignalView.self, in: host),
                      let waves = find(TidalWaveBackdropView.self, in: host) else { continue }
                let mark = find(SessionSpinIndicatorView.self, in: host)
                let beams = bar.layer?.sublayers?.filter { $0.animation(forKey: "signal-beam") != nil }.count ?? 0
                let traces = waves.layer?.sublayers?.filter { $0.animation(forKey: "tidal-flow") != nil }.count ?? 0
                let arcs = mark?.layer?.sublayers?.filter {
                    $0.animation(forKey: "running-first-arc") != nil || $0.animation(forKey: "running-second-arc") != nil
                }.count ?? 0
                if beams == (signal ? 1 : 0), arcs == (icon ? 2 : 0), traces == (backdrop ? 5 : 0) { return }
                observed = "signal=\(beams) arcs=\(arcs) traces=\(traces)"
            } while ProcessInfo.processInfo.systemUptime < deadline
            throw Failure(description: "Unexpected motion for \(reason): \(observed)")
        }

        try await expectMotion("static mode", signal: false, icon: false, backdrop: false)
        let enabled = !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        defaults.set(false, forKey: "oneStill")
        try await expectMotion("running", signal: enabled, icon: enabled, backdrop: enabled)
        window.orderOut(nil)
        try await expectMotion("hidden", signal: false, icon: false, backdrop: false)
        window.orderFrontRegardless()
        try await expectMotion("visible again", signal: enabled, icon: enabled, backdrop: enabled)
        host.rootView = Fixture(running: false)
        try await expectMotion("idle", signal: false, icon: false, backdrop: enabled)
        host.rootView = Fixture(running: true)
        try await expectMotion("running again", signal: enabled, icon: enabled, backdrop: enabled)
        defaults.set(true, forKey: "oneStill")
        try await expectMotion("static mode restored", signal: false, icon: false, backdrop: false)
        print("PASS session animations follow preferences, running state and window visibility")
    }
}
