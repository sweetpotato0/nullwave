import AppKit
import ImageIO
import ScreenCaptureKit

// Test instrumentation shared by both processes. No screen capture permission
// is needed for the calling process's own explicitly selected window.
@available(macOS 14.4, *)
@MainActor
enum WindowCapture {
    enum Failure: Error {
        case missingWindow, unexpectedSize, unexpectedFormat, writeFailed, pointerEntered
    }

    // SwiftUI can update continuous hover when a window appears, even with
    // ignoresMouseEvents. Keep both renderers away from the physical pointer
    // without moving it or changing the user's active window.
    static func captureOrigin(for size: NSSize) -> NSPoint {
        guard let screen = NSScreen.main else { return NSPoint(x: 100, y: 200) }
        let area = screen.visibleFrame
        let pointer = NSEvent.mouseLocation
        let right = pointer.x < area.midX
        let x = right ? max(pointer.x + 32, area.maxX - size.width) : min(pointer.x - size.width - 32, area.minX)
        return NSPoint(x: round(x), y: round(area.midY - size.height / 2))
    }

    private static func registered(_ window: NSWindow) async throws -> SCWindow {
        // A newly ordered window may not yet be in ScreenCaptureKit's
        // registry. Never substitute a different window or a display.
        for attempt in 0...10 {
            if attempt > 0 { try await Task.sleep(nanoseconds: 150_000_000) }
            let content = try await SCShareableContent.currentProcess
            if let id = CGWindowID(exactly: window.windowNumber),
               let item = content.windows.first(where: { $0.windowID == id && $0.isOnScreen }) {
                return item
            }
        }
        throw Failure.missingWindow
    }

    static func record(_ window: NSWindow, width: Int, height: Int, destination: URL) async throws {
        let points = NSSize(width: width, height: height)
        window.styleMask = .borderless
        window.animationBehavior = .none
        window.hasShadow = false
        window.ignoresMouseEvents = true
        window.colorSpace = .sRGB
        window.appearance = NSAppearance(named: .darkAqua)
        // Some gradients extend beyond the host by one point on each side.
        // Keep both surfaces exactly the size of the requested content.
        window.contentView?.clipsToBounds = true
        window.setContentSize(points)
        window.setFrameOrigin(captureOrigin(for: points))
        window.orderBack(nil)
        defer { window.orderOut(nil) }
        window.displayIfNeeded()
        try await Task.sleep(nanoseconds: 850_000_000)
        let item = try await registered(window)
        let filter = SCContentFilter(desktopIndependentWindow: item)
        // ScreenCaptureKit can report an extra point of framing on either
        // edge. With ignoreShadowsSingleWindow the sampled area is the
        // borderless NSWindow. Check its actual content, not the decoration.
        guard window.frame.size == points, filter.pointPixelScale == 2,
              window.backingScaleFactor == 2, window.contentView?.bounds.size == points else {
            print(destination.lastPathComponent, "requested", points, "window", item.frame, window.contentView?.bounds as Any,
                  "filter", filter.contentRect, "scale", window.backingScaleFactor, filter.pointPixelScale)
            throw Failure.unexpectedSize
        }
        let config = SCStreamConfiguration()
        config.scalesToFit = false
        config.showsCursor = false
        config.ignoreShadowsSingleWindow = true
        config.includeChildWindows = false
        config.captureResolution = .best
        config.width = width * 2
        config.height = height * 2
        config.colorSpaceName = CGColorSpace.sRGB
        for repeatCapture in [false, true] {
            if repeatCapture { try await Task.sleep(nanoseconds: 100_000_000) }
            guard !window.frame.contains(NSEvent.mouseLocation) else { throw Failure.pointerEntered }
            let image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
            guard image.width == width * 2, image.height == height * 2, image.bitsPerComponent == 8,
                  image.colorSpace?.name == CGColorSpace.sRGB else { throw Failure.unexpectedFormat }
            let url = repeatCapture ? destination.deletingLastPathComponent().appendingPathComponent("repeat")
                .appendingPathComponent(destination.lastPathComponent) : destination
            guard let writer = CGImageDestinationCreateWithURL(url as CFURL, "public.png" as CFString, 1, nil) else {
                throw Failure.writeFailed
            }
            CGImageDestinationAddImage(writer, image, nil)
            guard CGImageDestinationFinalize(writer) else { throw Failure.writeFailed }
        }
    }
}

#if GPUI_CAPTURE
// The Rust test runner passes the NSView of the new GPUI window on the main
// thread. Copy the path and retain the window before returning to the caller.
@MainActor
@_cdecl("parity_record_window")
public func recordWindow(_ view: UnsafeMutableRawPointer, _ width: Int32, _ height: Int32,
                         _ path: UnsafePointer<CChar>, _ token: UnsafeMutableRawPointer,
                         _ done: @escaping @convention(c) (UnsafeMutableRawPointer, Bool) -> Void) {
    let destination = URL(fileURLWithPath: String(cString: path))
    let window = Unmanaged<NSView>.fromOpaque(view).takeUnretainedValue().window
    Task { @MainActor in
        do {
            guard #available(macOS 14.4, *), let window else { throw CocoaError(.featureUnsupported) }
            try await WindowCapture.record(window, width: Int(width), height: Int(height), destination: destination)
            done(token, true)
        } catch {
            fputs("GPUI capture failed for \(destination.lastPathComponent) — \(error)\n", stderr)
            done(token, false)
        }
    }
}

// The optional positive control is only shipped inside the temporary test
// bundle assembled by reference.sh --host. Keep Swift metadata loaded until exit.
@MainActor
@_cdecl("parity_load_host")
public func loadHost(_ name: UnsafePointer<CChar>, _ width: Int32, _ height: Int32) -> UnsafeMutableRawPointer? {
    typealias Factory = @convention(c) (UnsafePointer<CChar>, Int32, Int32) -> UnsafeMutableRawPointer?
    guard let directory = Bundle.main.executableURL?.deletingLastPathComponent(),
          Bundle.main.bundleIdentifier == "local.nullwave.tests.pixel-reference",
          let library = dlopen(directory.appendingPathComponent("libParityHost.dylib").path, RTLD_NOW | RTLD_LOCAL),
          let entry = dlsym(library, "parity_make_host") else {
        if let error = dlerror() { fputs(error, stderr) }
        return nil
    }
    return unsafeBitCast(entry, to: Factory.self)(name, width, height)
}
#endif
