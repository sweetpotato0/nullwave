import AppKit
import SwiftUI

// The optional adapter draws one live system symbol into a borrowed Quartz
// context. The client supplies layout, backdrop, shadow and composition.
@MainActor
@_cdecl("parity_paint_symbol")
public func paintSymbol(_ context: UnsafeMutableRawPointer, _ name: UnsafePointer<CChar>,
                        _ size: Double, _ weight: Int32, _ rgb: UInt32) -> Bool {
    let ink = Color(.sRGB, red: Double(rgb >> 16) / 255, green: Double((rgb >> 8) & 255) / 255,
                    blue: Double(rgb & 255) / 255)
    let fontWeight: Font.Weight
    switch weight {
    case 0: fontWeight = .medium
    case 1: fontWeight = .semibold
    case 2: fontWeight = .bold
    default: return false
    }
    let symbol = Image(systemName: String(cString: name))
        .font(.system(size: size, weight: fontWeight))
        .foregroundStyle(ink)
        .frame(width: 32, height: 32)
        .environment(\.displayScale, 2)
        .environment(\.colorScheme, .dark)
    let rect = CGRect(x: 0, y: 0, width: 32, height: 32)
    let window = NSWindow(contentRect: rect, styleMask: .borderless, backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.isOpaque = false
    window.backgroundColor = .clear
    window.colorSpace = .sRGB
    window.appearance = NSAppearance(named: .darkAqua)
    let host = NSHostingView(rootView: symbol)
    window.contentView = host
    window.setContentSize(rect.size)
    host.layoutSubtreeIfNeeded()
    host.displayIfNeeded()
    guard window.backingScaleFactor == 2, let layer = host.layer,
          let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { return false }
    host.cacheDisplay(in: host.bounds, to: rep)
    let target = Unmanaged<CGContext>.fromOpaque(context).takeUnretainedValue()
    layer.render(in: target)
    return true
}
