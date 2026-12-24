import AppKit
import ImageIO
import SwiftUI

// Only the launcher control fixtures seed a pointer or a mouse-down state.
enum PixelControl {
    static let live = UserDefaults.standard.bool(forKey: "pixelLive")
    static var pointer: CGPoint?
    static var pressed = false
    static var dial = false
    static var state = ""
}

@MainActor
enum Fixture {
    static func make(_ name: String, _ width: Int, _ height: Int, _ scale: Int) throws -> NSView {
        func component<V: View>(_ content: V) -> NSView {
            NSHostingView(rootView: content.frame(width: CGFloat(width), height: CGFloat(height))
                .foregroundStyle(NWInk.text).background(NWInk.base)
                .environment(\.colorScheme, .dark).environment(\.displayScale, CGFloat(scale))
                .environment(\.locale, Locale(identifier: "zh_CN")))
        }
        PixelControl.state = name
        PixelControl.dial = name == "desktop-wheel"
        PixelControl.pressed = name == "launcher-pressed"
        PixelControl.pointer = (PixelControl.pressed || name == "launcher-hover") ? CGPoint(x: 38, y: 14) : nil
        switch name {
        case "edges":
            let edges = Color.black.frame(width: 1340, height: 824)
                .overlay(alignment: .leading) { Color.white.frame(width: 0.5) }
                .overlay(alignment: .trailing) { Color.white.frame(width: 0.5) }
                .overlay(alignment: .top) { Color.white.frame(height: 0.5) }
                .overlay(alignment: .bottom) { Color.white.frame(height: 0.5) }
                .background(Color.gray.frame(width: 1342, height: 826))
            return NSHostingView(rootView: edges)
        case "base": return component(NWInk.base)
        case "mark": return component(NullwaveMark())
        case "index": return component(Text("项目索引").font(.system(size: 13, weight: .semibold)))
        case "keycap": return component(StationKeycap(text: Action.palette.shortcut))
        case "signal", "signal-wide": return component(SignalDisplay(animate: false))
        case "signal-hover":
            return component(SignalDisplay.sample(phase: .pi / 4, pointer: CGSize(width: 0.25, height: -0.25)))
        case "launcher", "launcher-resized", "launcher-hover", "launcher-pressed":
            return component(OneTerminal.launcherSample())
        case "aurora", "aurora-resized":
            return component(OneBackdrop(scene: "光学极光", still: true))
        default:
            if name.hasPrefix("signal-tick-"), let tick = Int(name.dropFirst("signal-tick-".count)) {
                let phase = (Double(tick) / 12) * (.pi / 32)
                let pointer = CGSize(width: Double(tick % 3 - 1) / 4, height: Double(tick % 5 - 2) / 5)
                return component(SignalDisplay.sample(phase: phase, pointer: pointer))
            }
            guard name.hasPrefix("desktop") else { throw CocoaError(.fileReadCorruptFile) }
            return NSHostingView(rootView: referenceDesktop(name).environment(\.colorScheme, .dark))
        }
    }
}

#if GPUI_HOST
// Positive control only. Give GPUI a real view, never a reference bitmap.
@MainActor
@_cdecl("parity_make_host")
public func makeHost(_ name: UnsafePointer<CChar>, _ width: Int32, _ height: Int32) -> UnsafeMutableRawPointer? {
    guard PixelControl.live, UserDefaults.standard.string(forKey: "nullwave.appDataDirectory") != nil else { return nil }
    ThemeAppearance.shared.previewTheme = "Obsidian"
    guard let view = try? Fixture.make(String(cString: name), Int(width), Int(height), 2) else { return nil }
    return Unmanaged.passRetained(view).toOpaque()
}
#else
@main @MainActor
enum Reference {
    static let output = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)

    static func offscreen(_ host: NSView, _ destination: URL, _ width: Int, _ height: Int, _ scale: Int) throws {
        let rect = CGRect(x: 0, y: 0, width: width, height: height)
        let window = NSWindow(contentRect: rect, styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        // Even 1x output uses a Retina text backing store on this test host.
        guard window.backingScaleFactor == 2 else { throw CocoaError(.featureUnsupported) }
        window.colorSpace = .sRGB
        window.appearance = NSAppearance(named: .darkAqua)
        window.contentView = host
        window.setContentSize(rect.size)
        host.layoutSubtreeIfNeeded()
        host.displayIfNeeded()
        let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: width * scale, pixelsHigh: height * scale,
                                      bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                      colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 32)
        guard host.bounds.size == rect.size, let rep = bitmap?.retagging(with: .sRGB) else {
            throw CocoaError(.fileWriteUnknown)
        }
        rep.size = rect.size
        host.cacheDisplay(in: host.bounds, to: rep)
        guard let image = rep.cgImage, image.width == width * scale, image.height == height * scale,
              let writer = CGImageDestinationCreateWithURL(destination as CFURL, "public.png" as CFString, 1, nil)
        else { throw CocoaError(.fileWriteUnknown) }
        CGImageDestinationAddImage(writer, image, nil)
        guard CGImageDestinationFinalize(writer) else { throw CocoaError(.fileWriteUnknown) }
    }

    static func samples() async throws {
        let plain = UserDefaults.standard.string(forKey: "oneBackdrop") == "纯净深色"
        let table = try String(contentsOfFile: CommandLine.arguments[2], encoding: .utf8)
        for line in table.split(separator: "\n") {
            let fields = line.split(separator: "\t")
            guard fields.count == 4, let width = Int(fields[1]), let height = Int(fields[2]),
                  let scale = Int(fields[3]) else { throw CocoaError(.fileReadCorruptFile) }
            let name = String(fields[0])
            if let filter = ProcessInfo.processInfo.environment["SAMPLE"], !filter.isEmpty, name != "edges",
               !filter.split(separator: ",").contains(where: { name.hasPrefix($0) }) { continue }
            guard (name == "desktop-plain") == plain else { continue }
            if PixelControl.live ? scale != 2 : name == "edges" { continue }
            let destination = output.appendingPathComponent("\(name)@\(scale)x.swift.png")
            let host = try Fixture.make(name, width, height, scale)
            if PixelControl.live {
                guard #available(macOS 14.4, *) else { throw CocoaError(.featureUnsupported) }
                let size = NSSize(width: width, height: height)
                let rect = NSRect(origin: WindowCapture.captureOrigin(for: size), size: size)
                let window = NSWindow(contentRect: rect, styleMask: .borderless, backing: .buffered, defer: false)
                window.isReleasedWhenClosed = false
                window.contentView = host
                defer { window.close() }
                try await WindowCapture.record(window, width: width, height: height, destination: destination)
            } else {
                try offscreen(host, destination, width, height, scale)
            }
        }
    }

    static func main() {
        NSApplication.shared.setActivationPolicy(PixelControl.live ? .accessory : .prohibited)
        ThemeAppearance.shared.previewTheme = "Obsidian"
        Task { @MainActor in
            do {
                try await samples()
                exit(0)
            } catch {
                fputs("SwiftUI capture failed — \(error)\n", stderr)
                exit(1)
            }
        }
        NSApplication.shared.run()
    }
}
#endif
