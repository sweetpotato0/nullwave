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
                                 onClose: { self.worktreeRoot = nil }, onReference: { _ in }, onReferenceRange: { _, _, _ in })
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
    static func run() async throws {
        UserDefaults.standard.register(defaults: [
            TerminalTypography.familyKey: "Monaco", TerminalTypography.sizeKey: 14.0, TerminalTypography.heightKey: 1.5
        ])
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
        precondition(worktreeSnapshot?.shouldShowFolder == true, "Worktree fixture must be dirty and unmerged")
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
        func sidebarButton(containing expected: String) -> Element? {
            guard let area = tree().first(where: { $0.role == "AXScrollArea" && $0.rect.midX < win.frame.minX + 258 }) else { return nil }
            for y in stride(from: area.rect.maxY - 3, through: area.rect.minY + 3, by: -6) {
                var item = (host.accessibilityHitTest(CGPoint(x: area.rect.midX, y: y)) as? NSObject).map { Element(node: $0) }
                while let current = item {
                    if current.role == "AXButton", current.label.contains(expected) { return current }
                    guard let parent: NSObject = current.attribute("accessibilityParent"), parent !== current.node else { break }
                    item = Element(node: parent)
                }
            }
            return nil
        }
        func worktreeCard() -> Element? {
            sidebarButton(containing: "Fixture Worktree")
        }
        func worktreeFolderButton() -> Element? {
            let identifier = "sidebar-worktree-11234567-89ab-4cde-8fab-0123456789ab"
            if let button = tree().first(where: { $0.identifier == identifier }) { return button }
            guard let card = worktreeCard(),
                  let area = tree().first(where: { $0.role == "AXScrollArea" && $0.rect.midX < win.frame.minX + 258 }) else { return nil }
            for x in stride(from: card.rect.maxX + 2, through: min(area.rect.maxX - 2, card.rect.maxX + 48), by: 2) {
                for y in stride(from: card.rect.maxY - 2, through: card.rect.minY + 2, by: -2) {
                    var item = (host.accessibilityHitTest(CGPoint(x: x, y: y)) as? NSObject).map { Element(node: $0) }
                    while let current = item {
                        if current.role == "AXButton", current.identifier == identifier { return current }
                        guard let parent: NSObject = current.attribute("accessibilityParent"), parent !== current.node else { break }
                        item = Element(node: parent)
                    }
                }
            }
            return nil
        }
        func scrollSidebarToTop() {
            func scroll(_ view: NSView) {
                if let area = view as? NSScrollView, area.frame.width < 258,
                   let document = area.documentView {
                    area.contentView.scroll(to: NSPoint(x: 0, y: document.isFlipped ? document.bounds.minY : document.bounds.maxY))
                    area.reflectScrolledClipView(area.contentView)
                }
                view.subviews.forEach(scroll)
            }
            scroll(host)
        }
        func worktreeFolderPoint() -> CGPoint? {
            guard let folder = worktreeFolderButton(), !folder.rect.isEmpty else { return nil }
            return CGPoint(x: folder.rect.midX, y: folder.rect.midY)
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
            let areas = tree().filter { $0.role == "AXScrollArea" && $0.rect.minX > win.frame.minX + 258 && $0.rect.width < 380 }
            for area in areas {
                for y in stride(from: area.rect.maxY - 3, through: area.rect.minY + 3, by: -5) {
                    var item = (host.accessibilityHitTest(CGPoint(x: area.rect.midX, y: y)) as? NSObject).map { Element(node: $0) }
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
        func newConversationHeroVisible() -> Bool {
            tree().contains { $0.role == "AXStaticText" && $0.label == "新建对话" }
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
        let historyID = "01234567-89ab-4cde-8fab-0123456789ab"
        try await wait("History fixture did not load") { work.history.contains { $0.id == historyID } }
        let holdResume = project.appendingPathComponent("hold-resume")
        let resumeRequest = project.appendingPathComponent("resume-request")
        try Data().write(to: holdResume)
        work.resumeThread(historyID)
        try await wait("History resume RPC was not held") { FileManager.default.fileExists(atPath: resumeRequest.path) }
        try await Task.sleep(nanoseconds: 250_000_000)
        guard work.session.isResumingHistory, work.session.messages.isEmpty, !newConversationHeroVisible() else {
            throw Failure(description: "History loading must show a stable restore state instead of the new conversation hero")
        }
        try FileManager.default.removeItem(at: holdResume)
        try await wait("History session did not finish restoring") { work.session.canSend }
        try? FileManager.default.removeItem(at: resumeRequest)
        print("PASS history restoration stays in a stable loading state without flashing the new conversation hero")
        work.newThread()
        try await wait("Native app-server did not start") { work.session.canSend }
        guard let native = work.selectedID else { throw Failure(description: "Native selection missing") }
        try await rename(native)
        try await wait("Native transcript must reach the top of the conversation") {
            nativeTranscriptFillsPane() && !bodyHasTitle()
        }
        func composer(in view: NSView) -> NativeComposerInput? {
            if view.isHiddenOrHasHiddenAncestor { return nil }
            if let input = view as? NativeComposerInput { return input }
            return view.subviews.lazy.compactMap { composer(in: $0) }.first
        }
        guard let input = composer(in: host), let scroll = input.enclosingScrollView else {
            throw Failure(description: "Missing native composer")
        }
        win.makeFirstResponder(input)
        func checkAlignment(_ state: String) throws {
            host.layoutSubtreeIfNeeded()
            guard let prompt = tree().first(where: { $0.label == "❯" }) else {
                throw Failure(description: "Missing composer prompt")
            }
            let caret = input.firstRect(forCharacterRange: input.selectedRange(), actualRange: nil)
            let delta = caret.midY - prompt.rect.midY
            guard abs(delta) <= 1.5 else {
                throw Failure(description: "Composer \(state) is off center by \(delta) pt")
            }
            print("PASS composer \(state) center offset \(delta) pt")
        }
        input.insertText("1111111111", replacementRange: input.selectedRange())
        try await wait("Expected a send button after typing") { tree().contains { $0.label == "发送消息" } }
        try checkAlignment("digits")
        let singleLineHeight = scroll.bounds.height
        let newline = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: .shift, timestamp: 0,
                                       windowNumber: win.windowNumber, context: nil, characters: "\r",
                                       charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36)!
        input.keyDown(with: newline)
        try await wait("Shift-Return should grow the composer") {
            input.string.hasSuffix("\n") && scroll.bounds.height > singleLineHeight
        }
        let viewport = win.convertToScreen(scroll.convert(scroll.bounds, to: nil))
        let first = input.firstRect(forCharacterRange: NSRange(location: 0, length: 1), actualRange: nil)
        let last = input.firstRect(forCharacterRange: input.selectedRange(), actualRange: nil)
        guard first.midY > last.midY, viewport.contains(first), viewport.contains(last.origin) else {
            throw Failure(description: "Shift-Return must keep both lines visible")
        }
        input.insertText(String(repeating: "换行", count: 300), replacementRange: input.selectedRange())
        try await wait("Long drafts should wrap and scroll") {
            scroll.bounds.height == 165 && input.frame.height > scroll.bounds.height
        }
        input.insertText("中文测试", replacementRange: NSRange(location: 0, length: input.string.utf16.count))
        try await wait("Expected the original height after replacing a long draft") {
            scroll.bounds.height == singleLineHeight
        }
        try checkAlignment("Chinese after wrapping")
        input.selectAll(nil)
        input.deleteBackward(nil)
        try await wait("Expected the empty composer") { tree().contains { $0.label.hasPrefix("输入消息，") } }
        try checkAlignment("empty caret")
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
        win.setContentSize(.init(width: 1080, height: 620))
        scrollSidebarToTop()
        let previousSelection = work.selectedID
        try await wait("Worktree session did not appear") { worktreeCard() != nil }
        try await wait("Worktree folder action did not appear") { worktreeFolderButton() != nil }
        guard let folder = worktreeFolderButton(),
              folder.rect.width >= 28, folder.rect.width <= 36,
              folder.rect.height >= 17, folder.rect.height <= 23,
              let card = worktreeCard(), folder.rect.minX >= card.rect.maxX - 2 else {
            throw Failure(description: "Worktree folder should be a compact target beside the session content")
        }
        if let point = worktreeFolderPoint() {
            click(atScreenPoint: point)
        }
        do {
            try await wait("Worktree file view did not open") { tree().contains { $0.identifier == "worktree-files-read-only" } }
        } catch {
            throw error
        }
        try await wait("Worktree file tree did not load") { fileRowButton("worktree-file.txt") != nil }
        guard work.selectedID == previousSelection,
              !tree().contains(where: { $0.role == "AXButton" && $0.label.contains("編輯文件") }) else {
            throw Failure(description: "Worktree browsing switched conversations or enabled editing")
        }
        print("PASS worktree folder opens a read-only file tree and preserves the selected conversation")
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
                                      "updatedAt": Date().timeIntervalSince1970, "turns": [], "status": ["type": "idle"]]
        let newThread: Packet = ["id": "21234567-89ab-4cde-8fab-0123456789ab", "name": "New fixture", "cwd": path, "model": "fixture-model",
                                 "turns": [], "status": ["type": "idle"]]
        while let line = readLine(), let packet = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? Packet {
            guard let id = packet["id"], let method = packet["method"] as? String else { continue }
            var result: Packet = [:]
            switch method {
            case "thread/list": result["data"] = [thread, worktreeThread]
            case "thread/start": result = ["thread": newThread, "model": "fixture-model"]
            case "thread/read", "thread/resume": result = ["thread": thread, "model": "fixture-model"]
            default: break
            }
            if method == "thread/resume" {
                let project = URL(fileURLWithPath: path, isDirectory: true)
                let hold = project.appendingPathComponent("hold-resume")
                if FileManager.default.fileExists(atPath: hold.path) {
                    FileManager.default.createFile(atPath: project.appendingPathComponent("resume-request").path,
                                                   contents: Data())
                    let deadline = Date().addingTimeInterval(10)
                    while FileManager.default.fileExists(atPath: hold.path), Date() < deadline {
                        Thread.sleep(forTimeInterval: 0.01)
                    }
                }
            }
            var answer = try JSONSerialization.data(withJSONObject: ["id": id, "result": result])
            answer.append(10)
            FileHandle.standardOutput.write(answer)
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
