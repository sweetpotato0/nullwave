import AppKit
import SwiftUI
import WebKit

@MainActor private struct PresentationWindow: View {
    @ObservedObject var shelf: ProjectShelf
    @ObservedObject var workspace: Workspace
    @StateObject private var changes = GitChanges()
    @StateObject private var inspector = StationInspectorState()
    @State private var draft = ""
    @State private var worktreeRoot: URL?
    var body: some View {
        HStack(spacing: 2) {
            OneSidebar(shelf: shelf, workspace: workspace, filesOpen: false, overviewOpen: false, usageOpen: false,
                       onOverview: { _ in }, onUsage: { _ in }, onFiles: {},
                       onWorktreeFiles: { _, root in worktreeRoot = root }, onOpen: {}, onNew: {},
                       onSelect: { workspace.selectSlot($0) }, onResume: { workspace.resumeThread($0) }, onStep: { _ in },
                       onWheel: { _, _ in }, onSessionMenu: { _, _, _ in }).frame(width: 258)
            if let worktreeRoot {
                StationInspector(workspace: workspace, changes: changes, state: inspector, projectOverride: worktreeRoot,
                                 onClose: { self.worktreeRoot = nil }, onReference: { _ in },
                                 onReferenceRange: { _, _, _ in })
            } else {
                OneTerminal(workspace: workspace, draft: $draft, onNew: { workspace.newThread() }, onOpen: {})
            }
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
        var rect: NSRect { (attribute("accessibilityFrame") as NSValue?)?.rectValue ?? .zero }
        var role: String { attribute("accessibilityRole") ?? "" }
        var identifier: String { attribute("accessibilityIdentifier") ?? "" }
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
    nonisolated private static func git(_ directory: URL, _ arguments: String...) throws {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/git")
        process.arguments = ["--no-optional-locks", "-C", directory.path] + arguments
        let output = Pipe(), errors = Pipe()
        process.standardOutput = output
        process.standardError = errors
        try process.run()
        let stdout = output.fileHandleForReading.readDataToEndOfFile()
        let stderr = errors.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else {
            throw Failure(description: String(decoding: stderr.isEmpty ? stdout : stderr, as: UTF8.self))
        }
    }
    static func run() async throws {
        let stage = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
        let project = stage.appendingPathComponent("demo-project", isDirectory: true)
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        try git(project, "init", "--initial-branch=main")
        try git(project, "config", "user.name", "Nullwave test")
        try git(project, "config", "user.email", "nullwave@example.test")
        try "base\n".write(to: project.appendingPathComponent("tracked.txt"), atomically: true, encoding: .utf8)
        try git(project, "add", "tracked.txt")
        try git(project, "commit", "-m", "base")
        let worktree = stage.appendingPathComponent("demo-worktree", isDirectory: true)
        try git(project, "worktree", "add", "-b", "feature/ui", worktree.path)
        try "uncommitted\n".write(to: worktree.appendingPathComponent("worktree-file.txt"), atomically: true, encoding: .utf8)
        try worktree.path.write(to: project.appendingPathComponent(".fixture-worktree-path"), atomically: true, encoding: .utf8)
        let worktreeSnapshot = try WorktreeDevelopment.snapshot(sessionDirectory: worktree, project: project)
        precondition(worktreeSnapshot?.shouldShowFolder == true,
                     "the Worktree fixture must be dirty and unmerged")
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
        let title = "同名验证"
        // SwiftUI virtualizes the project list. Hit-test the scroll area to retrieve each actual row button.
        func sidebarButton(containing expected: String, title: String? = nil) -> Element? {
            guard let area = tree().first(where: { $0.role == "AXScrollArea" && $0.rect.midX < win.frame.minX + 258 }) else { return nil }
            for y in stride(from: area.rect.maxY - 3, through: area.rect.minY + 3, by: -6) {
                let point = CGPoint(x: area.rect.midX, y: y)
                var item = (host.accessibilityHitTest(point) as? NSObject).map { Element(node: $0) }
                while let current = item {
                    if current.role == "AXButton", current.label.contains(expected), title.map({ current.label.contains($0) }) ?? true { return current }
                    guard let parent: NSObject = current.attribute("accessibilityParent"), parent !== current.node else { break }
                    item = Element(node: parent)
                }
            }
            return nil
        }
        func row(_ expected: String) -> Element? { sidebarButton(containing: expected, title: title) }
        func worktreeFolderPoint() -> CGPoint? {
            guard let area = tree().first(where: { $0.role == "AXScrollArea" && $0.rect.midX < win.frame.minX + 258 }) else { return nil }
            guard let session = sidebarButton(containing: "Fixture Worktree") else { return nil }
            return CGPoint(x: area.rect.maxX - 25, y: session.rect.midY)
        }
        func click(atScreenPoint point: CGPoint) {
            let location = win.convertPoint(fromScreen: point)
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                let event = NSEvent.mouseEvent(with: type, location: location, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: win.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)!
                NSApp.postEvent(event, atStart: false)
            }
        }
        func fileRowButton(_ expected: String) -> Element? {
            let areas = tree().filter {
                $0.role == "AXScrollArea" && $0.rect.minX > win.frame.minX + 258
                    && $0.rect.width < 380 && $0.rect.midX < win.frame.minX + 700
            }
            for area in areas {
                for y in stride(from: area.rect.maxY - 3, through: area.rect.minY + 3, by: -5) {
                    let point = CGPoint(x: area.rect.midX, y: y)
                    var item = (host.accessibilityHitTest(point) as? NSObject).map { Element(node: $0) }
                    while let current = item {
                        if current.role == "AXButton", current.label.contains(expected) { return current }
                        guard let parent: NSObject = current.attribute("accessibilityParent"), parent !== current.node else { break }
                        item = Element(node: parent)
                    }
                }
            }
            return nil
        }
        func mainAreaStartsAtTop(_ rect: CGRect) -> Bool {
            abs(rect.maxY - win.frame.maxY) < 2 && rect.minX >= win.frame.minX + 258 && rect.width > 200
        }
        func visibleWebView(in view: NSView) -> WKWebView? {
            if view.isHiddenOrHasHiddenAncestor { return nil }
            if let web = view as? WKWebView { return web }
            return view.subviews.lazy.compactMap { visibleWebView(in: $0) }.first
        }
        func terminalFillsPane() -> Bool {
            guard let web = visibleWebView(in: host) else { return false }
            return mainAreaStartsAtTop(win.convertToScreen(web.convert(web.bounds, to: nil)))
        }
        func nativeTranscriptFillsPane() -> Bool {
            tree().contains { $0.role == "AXScrollArea" && mainAreaStartsAtTop($0.rect) }
        }
        func bodyHasTitle() -> Bool {
            tree().contains { $0.role == "AXStaticText" && $0.label == title && $0.rect.midX > win.frame.minX + 258 }
        }
        func rename(_ id: UUID) async throws {
            let problem = await withCheckedContinuation { continuation in
                work.rename(slotID: id, nativeID: nil, to: title) { continuation.resume(returning: $0) }
            }
            if let problem { throw Failure(description: problem) }
        }
        try await wait("Project did not load") { work.canOpenThread }
        try await wait("Fixture app-server history did not return a Worktree thread") {
            work.history.contains { $0.id == "11234567-89ab-4cde-8fab-0123456789ab" }
        }
        work.newThread()
        try await wait("Native app-server did not start") { work.session.canSend }
        guard let native = work.selectedID else { throw Failure(description: "Native selection missing") }
        try await rename(native)
        try await wait("Native transcript must reach the top of the conversation") {
            nativeTranscriptFillsPane() && !bodyHasTitle()
        }
        if CodexDesktopThread.url(for: work.session.threadID ?? "") != nil {
            try await wait("Native Codex action missing from the footer") {
                tree().contains { $0.role == "AXButton" && $0.label.contains("在 Codex 中打开此会话") && $0.rect.midY < win.frame.midY }
            }
        }
        guard let cli = work.openTerminal(.codex), let cliTerminal = work.selectedSlot?.terminal else {
            throw Failure(description: "Failed to create CLI")
        }
        try await rename(cli)
        try await wait("CLI app did not receive PTY fixture output: " + cliTerminal.statusText) { cliTerminal.preview.contains("CLI window fixture ready") }
        try await wait("CLI viewport must reach the top of the conversation") { terminalFillsPane() && !bodyHasTitle() }
        try await wait("Same-title Codex rows must expose separate workbench and CLI labels") {
            row("Codex 工作台") != nil && row("Codex CLI") != nil
        }
        guard let nativeRow = row("Codex 工作台"), let cliRow = row("Codex CLI"), nativeRow.rect != cliRow.rect else {
            throw Failure(description: "Same-title sidebar buttons must be independently clickable")
        }
        print("PASS same-title Codex rows: " + nativeRow.label + " | " + cliRow.label)
        nativeRow.click(win)
        try await wait("Sidebar click did not restore the native transcript") {
            work.selectedID == native && nativeTranscriptFillsPane() && !bodyHasTitle()
        }
        guard let shell = work.openTerminal(.shell), let shellTerminal = work.selectedSlot?.terminal else { throw Failure(description: "Failed to create Shell") }
        try await wait("Shell viewport must reach the top") { work.selectedID == shell && terminalFillsPane() }
        guard let cliControl = row("Codex CLI") else { throw Failure(description: "Missing CLI sidebar control") }
        cliControl.click(win)
        try await wait("Sidebar click did not return to same CLI") {
            work.selectedID == cli && terminalFillsPane() && cliTerminal.isRunning && !bodyHasTitle()
        }
        cliTerminal.submit("fixture-input")
        try await wait("CLI input and output no longer work") { cliTerminal.preview.contains("echo: fixture-input") }
        print("PASS native, CLI and shell panes reach the top after switching; CLI input and output work")
        for width: CGFloat in [780, 650] {
            win.setContentSize(.init(width: width, height: 620))
            try await wait("CLI viewport at window width \(width)") {
                abs(win.frame.width - width) < 1 && terminalFillsPane() && !bodyHasTitle()
            }
        }
        print("PASS full-height CLI at 1080, 780 and 650 pt")
        func restartButton() -> Element? {
            tree().first { $0.role == "AXButton" && $0.label.contains("重新启动") && !$0.rect.isEmpty }
        }
        work.selectSlot(shell)
        try await wait("Shell must be interactive") { shellTerminal.isRunning && terminalFillsPane() }
        shellTerminal.submit("exit")
        try await wait("Exited shell must offer restart") { !shellTerminal.isRunning && restartButton() != nil }
        restartButton()?.click(win)
        try await wait("Restarted shell must regain the entire viewport") {
            shellTerminal.isRunning && terminalFillsPane() && restartButton() == nil
        }
        print("PASS exited shell offers restart and restores an interactive viewport")
        let previousSelection = work.selectedID
        try await wait("unmerged dirty worktree must expose an independent folder action") { worktreeFolderPoint() != nil }
        if let point = worktreeFolderPoint() { click(atScreenPoint: point) }
        try await wait("worktree folder action must open the linked file root") {
            tree().contains { $0.identifier == "worktree-files-read-only" }
        }
        try await wait("worktree file root must list the linked file") { fileRowButton("worktree-file.txt") != nil }
        guard work.selectedID == previousSelection,
              !tree().contains(where: { $0.role == "AXButton" && $0.label.contains("編輯文件") }) else {
            throw Failure(description: "Worktree browsing changed the conversation or enabled editing")
        }
        print("PASS worktree folder opens its file tree without switching chats and keeps editing disabled")
    }
    // The test bundle invokes itself as workbench-core. No personal history or provider credentials are used.
    nonisolated private static func serveProject() throws {
        typealias Packet = [String: Any]
        let path = CommandLine.arguments.last!
        let project = URL(fileURLWithPath: path, isDirectory: true)
        let worktreePath = (try? String(contentsOf: project.appendingPathComponent(".fixture-worktree-path"), encoding: .utf8)) ?? path
        let thread: Packet = ["id": "01234567-89ab-4cde-8fab-0123456789ab", "name": "Fixture", "cwd": path, "model": "fixture-model",
                              "turns": [], "status": ["type": "idle"]]
        let worktreeThread: Packet = ["id": "11234567-89ab-4cde-8fab-0123456789ab", "name": "Fixture Worktree", "cwd": worktreePath, "model": "fixture-model",
                                      "turns": [], "status": ["type": "idle"]]
        while let line = readLine(), let packet = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? Packet {
            guard let id = packet["id"], let method = packet["method"] as? String else { continue }
            var result: Packet = [:]
            switch method {
            case "thread/list":
                result["data"] = [worktreeThread]
                try? "list".write(to: project.appendingPathComponent(".fixture-list-seen"), atomically: true, encoding: .utf8)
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
