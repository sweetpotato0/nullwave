import AppKit
import Combine
import CoreText

extension Notification.Name {
    static let showSystemResources = Notification.Name("local.nullwave.showSystemResources")
}

/// The native menu bar keeps its own subscription while the workspace is hidden.
@MainActor
final class MenuBarNetworkStatus: NSObject {
    static let preference = "showMenuBarNetworkSpeed"
    private let subscriber = UUID()
    private var item: NSStatusItem?
    private var observation: AnyCancellable?
    private var displayedValue: String?

    func setEnabled(_ enabled: Bool) {
        guard enabled != (item != nil) else { return }
        let meter = SystemResourceMeter.shared
        if !enabled {
            observation = nil
            meter.stop(subscriber)
            if let item { NSStatusBar.system.removeStatusItem(item) }
            item = nil
            displayedValue = nil
            return
        }

        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        item.autosaveName = "NullwaveNetworkSpeed"
        item.isVisible = true
        self.item = item
        if let button = item.button {
            button.imagePosition = .imageOnly
            button.target = self
            button.action = #selector(showResources)
            button.setAccessibilityIdentifier("nullwave-menubar-network")
            button.setAccessibilityLabel("Nullwave 系统资源")
        }
        observation = meter.$latest.sink { [weak self] reading in self?.update(reading) }
        meter.start(subscriber)
    }

    private func update(_ reading: SystemResourceReading?) {
        let cpu = reading?.cpuPercent.map { "\($0)%" } ?? "—"
        let memory = reading?.memoryGiB.map(Self.memoryText) ?? "—"
        let up = NetworkRateFormat.string(reading?.uploadBytesPerSecond, compact: true)
        let down = NetworkRateFormat.string(reading?.downloadBytesPerSecond, compact: true)
        let value = "CPU " + cpu + "，内存 " + memory + "，上传 " + up + "，下载 " + down
        guard let button = item?.button, displayedValue != value else { return }
        displayedValue = value
        button.image = Self.image(cpu: cpu, memory: memory, upload: up, download: down)
        button.toolTip = "Nullwave · " + value
        button.setAccessibilityValue(value)
    }

    private static let font = NSFont.monospacedDigitSystemFont(ofSize: 9.5, weight: .semibold)
    private static func memoryText(_ gib: Double) -> String {
        String(format: "%.1f GiB", gib)
    }

    private static func width(_ text: String) -> CGFloat {
        ceil((text as NSString).size(withAttributes: [.font: font]).width)
    }

    // Size once for this Mac's physical memory and the widest rate. Samples never move neighboring items.
    private static let valueX = 1 + max(width("CPU"), width("MEM")) + 3
    private static let totalGiB = Double(ProcessInfo.processInfo.physicalMemory) / 1_073_741_824
    private static let networkX = valueX + max(width("100%"), width(memoryText(totalGiB))) + 7
    private static let imageWidth = networkX + width("↓ 999.9 M/s") + 1

    private static func image(cpu: String, memory: String, upload: String, download: String) -> NSImage {
        let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor.black]
        let fields: [(String, CGFloat, CGFloat)] = [
            ("CPU", 1, 12), (cpu, valueX, 12), ("↑ " + upload, networkX, 12),
            ("MEM", 1, 2), (memory, valueX, 2), ("↓ " + download, networkX, 2)
        ]
        let lines = fields.map { text, x, y in
            (CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: attributes)), CGPoint(x: x, y: y))
        }
        let image = NSImage(size: NSSize(width: imageWidth, height: 21), flipped: false) { _ in
            guard let context = NSGraphicsContext.current?.cgContext else { return false }
            context.saveGState()
            defer { context.restoreGState() }
            context.textMatrix = .identity
            for (line, position) in lines {
                context.textPosition = position
                CTLineDraw(line, context)
            }
            return true
        }
        image.isTemplate = true
        return image
    }

    @objc func showResources() {
        // A minimized station may not be the main window when the status item receives the click.
        guard let window = NSApp.windows.first(where: { $0.identifier?.rawValue == WorkbenchApp.stationWindowID }) else { return }
        if NSApp.isHidden { NSApp.unhide(nil) }
        if window.isMiniaturized { window.deminiaturize(nil) }
        if #available(macOS 14, *) { NSApp.activate() }
        else { NSApp.activate(ignoringOtherApps: true) }
        window.makeKeyAndOrderFront(nil)
        NotificationCenter.default.post(name: .showSystemResources, object: nil)
    }
}

/// Shows sessions that need attention or have just completed work in the macOS menu bar.
@MainActor
final class MenuBarSessionStatus: NSObject {
    private var item: NSStatusItem?
    private var counts = SessionStatusCounts()

    func setCounts(_ counts: SessionStatusCounts) {
        guard self.counts != counts else { return }
        self.counts = counts
        let visible = counts.needsAttention > 0 || counts.completed > 0
        if !visible {
            if let item { NSStatusBar.system.removeStatusItem(item) }
            item = nil
            return
        }
        let item = self.item ?? NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        self.item = item
        item.autosaveName = "NullwaveSessionStatus"
        item.isVisible = true
        if let button = item.button {
            button.title = Self.title(counts)
            button.font = NSFont.monospacedDigitSystemFont(ofSize: 11, weight: .semibold)
            button.target = self
            button.action = #selector(showWorkbench)
            button.setAccessibilityIdentifier("nullwave-menubar-sessions")
            button.setAccessibilityLabel("会话状态")
            button.setAccessibilityValue(counts.accessibilityText)
            button.toolTip = counts.accessibilityText
        }
    }

    private static func title(_ counts: SessionStatusCounts) -> String {
        var parts: [String] = []
        if counts.needsAttention > 0 { parts.append("待 \(counts.needsAttention)") }
        if counts.completed > 0 { parts.append("完 \(counts.completed)") }
        return parts.joined(separator: " · ")
    }

    @objc private func showWorkbench() {
        guard let window = NSApp.windows.first(where: { $0.identifier?.rawValue == WorkbenchApp.stationWindowID }) else { return }
        if NSApp.isHidden { NSApp.unhide(nil) }
        if window.isMiniaturized { window.deminiaturize(nil) }
        if #available(macOS 14, *) { NSApp.activate() }
        else { NSApp.activate(ignoringOtherApps: true) }
        window.makeKeyAndOrderFront(nil)
    }
}
