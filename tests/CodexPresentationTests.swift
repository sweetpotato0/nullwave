import AppKit
import SwiftUI

@MainActor private struct PresentationWindow: View {
    @ObservedObject var shelf: ProjectShelf
    @ObservedObject var workspace: Workspace
    @State private var draft = ""
    var body: some View {
        HStack(spacing: 2) {
            OneSidebar(shelf: shelf, workspace: workspace, filesOpen: false, overviewOpen: false, usageOpen: false,
                       onOverview: { _ in }, onUsage: { _ in }, onFiles: {}, onOpen: {}, onNew: {},
                       onSelect: { workspace.selectSlot($0) }, onResume: { workspace.resumeThread($0) }, onStep: { _ in },
                       onWheel: { _, _ in }, onSessionMenu: { _, _, _ in }).frame(width: 258)
            OneTerminal(workspace: workspace, draft: $draft, onNew: { workspace.newThread() }, onOpen: {})
        }.background(NWInk.base).environment(\.accessibilityEnabled, true).environment(\.colorScheme, .dark)
    }
}

@main @MainActor enum CodexPresentationTests {
    struct Failure: Error, CustomStringConvertible { let description: String }
    struct Element {
        let node: NSObject
        func attribute<T>(_ key: String) -> T? {
            guard node.responds(to: NSSelectorFromString(key)) else { return nil }
            return node.value(forKey: key) as? T
        }
        var id: String { attribute("accessibilityIdentifier") ?? "" }
        var rect: NSRect { (attribute("accessibilityFrame") as NSValue?)?.rectValue ?? .zero }
        var role: String { attribute("accessibilityRole") ?? "" }
        var label: String {
            ["accessibilityLabel", "accessibilityTitle", "accessibilityValue"].compactMap {
                if let str: String = attribute($0) { return str }
                return (attribute($0) as NSAttributedString?)?.string
            }.joined(separator: " ")
        }
        var tree: [Element] {
            let children: [NSObject] = attribute("accessibilityChildren") ?? []
            return [self] + children.flatMap { Element(node: $0).tree }
        }
        @MainActor func click(_ window: NSWindow) {
            let point = window.convertPoint(fromScreen: NSPoint(x: rect.midX, y: rect.midY))
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                let event = NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)!
                NSApp.postEvent(event, atStart: false)
            }
        }
    }
    static func wait(_ reason: String, _ condition: () -> Bool) async throws {
        let limit = ProcessInfo.processInfo.systemUptime + 10
        while !condition() {
            guard ProcessInfo.processInfo.systemUptime < limit else { throw Failure(description: reason) }
            try await Task.sleep(nanoseconds: 40_000_000)
        }
    }
    static func run() async throws {
        let stage = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
        let project = stage.appendingPathComponent("demo-project", isDirectory: true)
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        let shelf = ProjectShelf()
        shelf.open(project)
        let work = shelf.current
        let host = NSHostingView(rootView: PresentationWindow(shelf: shelf, workspace: work))
        let win = NSWindow(contentRect: NSRect(x: 40, y: 80, width: 1080, height: 620),
                           styleMask: [.borderless], backing: .buffered, defer: false)
        win.contentView = host
        win.isReleasedWhenClosed = false
        win.appearance = NSAppearance(named: .darkAqua)
        win.makeKeyAndOrderFront(nil)
        defer {
            for slot in work.slots {
                slot.session.close()
                slot.terminal?.close()
            }
            work.browser.close()
            win.close()
        }
        func tree() -> [Element] { Element(node: host).tree }
        func mode(_ label: String) -> Element? { tree().first { $0.id == "codex-mode-" + label && !$0.rect.isEmpty } }
        let title = "同名验证"
        // SwiftUI virtualizes the project list. Hit-test the scroll area to retrieve each actual row button.
        func row(_ expected: String) -> Element? {
            guard let area = tree().first(where: { $0.role == "AXScrollArea" && $0.rect.midX < win.frame.minX + 258 }) else { return nil }
            for y in stride(from: area.rect.maxY - 3, through: area.rect.minY + 3, by: -6) {
                let point = CGPoint(x: area.rect.midX, y: y)
                var item = (host.accessibilityHitTest(point) as? NSObject).map { Element(node: $0) }
                while let current = item {
                    if current.role == "AXButton", current.label.contains(title), current.label.contains(expected) { return current }
                    guard let parent: NSObject = current.attribute("accessibilityParent"), parent !== current.node else { break }
                    item = Element(node: parent)
                }
            }
            return nil
        }
        func headerHasTitle() -> Bool {
            tree().contains { $0.role == "AXStaticText" && $0.label == title && $0.rect.midX > win.frame.minX + 258 }
        }
        func rename(_ id: UUID) async throws {
            let problem = await withCheckedContinuation { continuation in
                work.rename(slotID: id, nativeID: nil, to: title) { continuation.resume(returning: $0) }
            }
            if let problem { throw Failure(description: problem) }
        }
        try await wait("Project did not load") { work.canOpenThread }
        work.newThread()
        try await wait("Native app-server did not start") { work.session.canSend }
        guard let native = work.selectedID else { throw Failure(description: "Native selection missing") }
        try await rename(native)
        try await wait("Workbench label does not match") { mode("workbench")?.label.contains("Codex 工作台") == true }
        guard let cli = work.openTerminal(.codex), let cliTerminal = work.selectedSlot?.terminal else {
            throw Failure(description: "Failed to create CLI")
        }
        try await rename(cli)
        try await wait("CLI app did not receive PTY fixture output: " + cliTerminal.statusText) { cliTerminal.preview.contains("CLI window fixture ready") }
        try await wait("CLI label does not match") { mode("cli")?.label.contains("Codex CLI") == true }
        try await wait("Same-title Codex rows must expose separate workbench and CLI labels") {
            headerHasTitle() && row("Codex 工作台") != nil && row("Codex CLI") != nil
        }
        guard let nativeRow = row("Codex 工作台"), let cliRow = row("Codex CLI"), nativeRow.rect != cliRow.rect else {
            throw Failure(description: "Same-title sidebar buttons must be independently clickable")
        }
        print("PASS same-title Codex rows: " + nativeRow.label + " | " + cliRow.label)
        nativeRow.click(win)
        try await wait("Sidebar click did not restore the native header and custom title") {
            work.selectedID == native && mode("workbench") != nil && mode("cli") == nil && headerHasTitle()
        }
        guard let shell = work.openTerminal(.shell) else { throw Failure(description: "Failed to create Shell") }
        try await wait("Shell retains a Codex mode label") { work.selectedID == shell && mode("workbench") == nil && mode("cli") == nil }
        guard let cliControl = row("Codex CLI") else { throw Failure(description: "Missing CLI sidebar control") }
        cliControl.click(win)
        try await wait("Sidebar click did not return to same CLI") { work.selectedID == cli && mode("cli") != nil && mode("workbench") == nil && cliTerminal.isRunning && headerHasTitle() }
        cliTerminal.submit("fixture-input")
        try await wait("CLI input and output no longer work") { cliTerminal.preview.contains("echo: fixture-input") }
        print("PASS live window, native → CLI → native → shell → CLI, terminal accepted input, rendered reply, no stale mode label")
        for width: CGFloat in [780, 650] {
            win.setContentSize(.init(width: width, height: 620))
            try await wait("CLI label clipped at \(width)") {
                guard let button = mode("cli") else { return false }
                return abs(win.frame.width - width) < 1 && win.frame.contains(button.rect) && button.rect.minX >= win.frame.minX + 258
            }
        }
        print("PASS Codex CLI remains visible at 780 and 650 pt window widths")
    }
    // The test bundle invokes itself as workbench-core. No personal history or provider credentials are used.
    nonisolated private static func serveProject() throws {
        typealias Packet = [String: Any]
        let path = CommandLine.arguments.last!
        let thread: Packet = ["id": "presentation-native", "name": "Fixture", "cwd": path, "model": "fixture-model",
                              "turns": [], "status": ["type": "idle"]]
        while let line = readLine(), let packet = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? Packet {
            guard let id = packet["id"], let method = packet["method"] as? String else { continue }
            var result: Packet = [:]
            switch method {
            case "thread/list": result["data"] = [thread]
            case "thread/start", "thread/read", "thread/resume": result = ["thread": thread, "model": "fixture-model"]
            default: break
            }
            var answer = try JSONSerialization.data(withJSONObject: ["id": id, "result": result])
            answer.append(10)
            FileHandle.standardOutput.write(answer)
        }
    }
    static func main() throws {
        if CommandLine.arguments.dropFirst().first == "codex" { try serveProject(); return }
        setbuf(stdout, nil)
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        Task { @MainActor in
            do { try await run(); exit(0) }
            catch { print("FAIL", error); exit(1) }
        }
        app.run()
    }
}
