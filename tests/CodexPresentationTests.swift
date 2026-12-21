import AppKit
import SwiftUI
import WebKit

@MainActor private struct PresentationWindow: View {
    @ObservedObject var shelf: ProjectShelf
    @ObservedObject var workspace: Workspace
    @StateObject private var scheduledTasks: ScheduledTaskStore
    @StateObject private var changes = GitChanges()
    @StateObject private var inspector = StationInspectorState()
    @State private var draft = ""
    @State private var worktreeRoot: URL?
    let onSessionMenu: (SidebarEntry) -> Void

    private static let scheduledTaskDefaults = UserDefaults(suiteName: "CodexPresentationTests-\(UUID().uuidString)")!

    init(shelf: ProjectShelf, workspace: Workspace, onSessionMenu: @escaping (SidebarEntry) -> Void) {
        self.onSessionMenu = onSessionMenu
        _shelf = ObservedObject(wrappedValue: shelf)
        _workspace = ObservedObject(wrappedValue: workspace)
        _scheduledTasks = StateObject(wrappedValue: ScheduledTaskStore(
            shelf: shelf,
            persistence: ScheduledTaskPersistence(defaults: Self.scheduledTaskDefaults,
                                                   key: "codex-presentation-tasks")
        ))
    }

    var body: some View {
        HStack(spacing: 2) {
            OneSidebar(shelf: shelf, workspace: workspace, scheduledTasks: scheduledTasks, filesOpen: false,
                       overviewOpen: false, usageOpen: false, collaborationOpen: false,
                       scheduledTasksOpen: false, archivesOpen: false,
                       onOverview: { _ in }, onUsage: { _ in }, onCollaboration: { _ in }, onFiles: {},
                       onWorktreeFiles: { _, root in worktreeRoot = root }, onOpen: {}, onNew: {},
                       onArchives: {},
                       onSelect: { workspace.selectSlot($0) }, onResume: { workspace.resumeThread($0) }, onStep: { _ in },
                       onWheel: { _, _ in }, onSessionMenu: { _, entry, _ in onSessionMenu(entry) }).frame(width: 258)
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
        @MainActor func click(_ window: NSWindow, secondary: Bool = false) {
            let point = window.convertPoint(fromScreen: NSPoint(x: rect.midX, y: rect.midY))
            let down: NSEvent.EventType = secondary ? .rightMouseDown : .leftMouseDown
            let up: NSEvent.EventType = secondary ? .rightMouseUp : .leftMouseUp
            for type in [down, up] {
                let event = NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: type == up ? 0 : 1)!
                NSApp.postEvent(event, atStart: false)
            }
        }
        @MainActor func drag(_ window: NSWindow, to point: CGPoint) {
            let start = window.convertPoint(fromScreen: CGPoint(x: rect.midX, y: rect.midY))
            let end = window.convertPoint(fromScreen: point)
            let time = ProcessInfo.processInfo.systemUptime
            func post(_ type: NSEvent.EventType, _ fraction: CGFloat) {
                let position = CGPoint(x: start.x + (end.x - start.x) * fraction, y: start.y + (end.y - start.y) * fraction)
                let event = NSEvent.mouseEvent(with: type, location: position, modifierFlags: [], timestamp: time + fraction * 0.15,
                    windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)!
                NSApp.postEvent(event, atStart: false)
            }
            post(.leftMouseDown, 0)
            for step in 1...6 { post(.leftMouseDragged, CGFloat(step) / 6) }
            post(.leftMouseUp, 1)
        }
        @MainActor func press(_ window: NSWindow) {
            let action = NSSelectorFromString("accessibilityPerformPress")
            guard node.responds(to: action) else { click(window); return }
            _ = node.perform(action)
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
        let userInputTriggerURL = project.appendingPathComponent("trigger-user-input")
        let userInputResponseURL = project.appendingPathComponent("user-input-response.json")
        let userInputTurnRequestURL = project.appendingPathComponent("user-input-turn-request.json")
        let threadLifecycleRequestsURL = project.appendingPathComponent("thread-lifecycle-requests.jsonl")
        let mcpRequestsURL = project.appendingPathComponent("mcp-requests.jsonl")
        let featureRequestsURL = project.appendingPathComponent("feature-requests.jsonl")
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
        var menuSessionID: String?
        let host = NSHostingView(rootView: PresentationWindow(shelf: shelf, workspace: work) { menuSessionID = $0.id })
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
        func tree() -> [Element] {
            host.layoutSubtreeIfNeeded()
            host.displayIfNeeded()
            NSApp.updateWindows()
            return Element(node: host).tree
        }
        guard let overview = tree().first(where: { $0.identifier == "sidebar-insight-overview" }),
              let usage = tree().first(where: { $0.identifier == "sidebar-insight-usage" }),
              let signal = tree().first(where: { $0.identifier == "sidebar-execution-signal" }),
              !signal.rect.isEmpty, !overview.rect.isEmpty, !usage.rect.isEmpty,
              signal.rect.maxY < overview.rect.minY, signal.rect.maxY < usage.rect.minY,
              !signal.rect.intersects(overview.rect), !signal.rect.intersects(usage.rect) else {
            throw Failure(description: "The session execution indicator must remain visible beneath the separate overview and usage entrances")
        }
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
        guard work.session.model == "fixture-model", work.session.effort == "medium",
              work.session.serviceTier == "priority", work.session.permissions == "fixture-profile",
              work.session.approvalPolicy as? String == "on-request", work.session.sandboxMode == "workspace-write",
              work.session.sandboxPolicy != nil, work.session.collaborationMode?["mode"] as? String == "default",
              work.session.modelProviderID == "fixture-provider" else {
            throw Failure(description: "New thread did not restore the full Codex settings from app-server")
        }
        print("PASS new thread reads model, effort, service tier, permissions, approval, sandbox and collaboration mode")
        var routedTUICommand: String?
        work.session.onOpenCodexTUI = { routedTUICommand = $0 }
        let argumentEditor = NativeComposerInput()
        argumentEditor.isEditable = true
        argumentEditor.string = "/model --reasoning=high"
        argumentEditor.setSelectedRange(NSRange(location: (argumentEditor.string as NSString).length, length: 0))
        let argumentCompletion = TerminalSkillCompletion()
        argumentCompletion.update(editor: argumentEditor, session: work.session)
        guard argumentCompletion.submitCommand(argumentEditor.string, session: work.session),
              routedTUICommand == "/model --reasoning=high", argumentEditor.string.isEmpty else {
            throw Failure(description: "Parameterized slash command handoff failed: parsed=\(String(describing: CodexTUICommandCatalog.parse(argumentEditor.string))), routed=\(String(describing: routedTUICommand)), editor=\(argumentEditor.string.debugDescription)")
        }
        let nativeOnlyEditor = NativeComposerInput()
        nativeOnlyEditor.isEditable = true
        nativeOnlyEditor.string = "/theme"
        nativeOnlyEditor.setSelectedRange(NSRange(location: (nativeOnlyEditor.string as NSString).length, length: 0))
        let nativeOnlyCompletion = TerminalSkillCompletion()
        nativeOnlyCompletion.update(editor: nativeOnlyEditor, session: work.session)
        guard nativeOnlyCompletion.submitCommand(nativeOnlyEditor.string, session: work.session),
              routedTUICommand == "/theme", nativeOnlyEditor.string.isEmpty else {
            throw Failure(description: "Known slash commands without a native workbench flow should hand off unchanged")
        }
        work.session.onOpenCodexTUI = nil
        let unavailableEditor = NativeComposerInput()
        unavailableEditor.isEditable = true
        unavailableEditor.string = "/theme"
        unavailableEditor.setSelectedRange(NSRange(location: (unavailableEditor.string as NSString).length, length: 0))
        let unavailableCompletion = TerminalSkillCompletion()
        unavailableCompletion.update(editor: unavailableEditor, session: work.session)
        guard unavailableCompletion.submitCommand(unavailableEditor.string, session: work.session),
              unavailableEditor.string == "/theme",
              unavailableCompletion.notice == "此工作台视图暂时无法切换到 Codex CLI。" else {
            throw Failure(description: "An unavailable CLI handoff must keep the slash command in the composer")
        }
        print("PASS slash commands hand off unchanged when available and remain editable when unavailable")
        let settingsRequestsURL = project.appendingPathComponent("settings-requests.jsonl")
        let configRequestURL = project.appendingPathComponent("config-requests.jsonl")
        func recordedSettingsRequests() throws -> [[String: Any]] {
            guard let contents = try? String(contentsOf: settingsRequestsURL, encoding: .utf8) else { return [] }
            return try contents.split(whereSeparator: { $0.isNewline }).map { line in
                guard let record = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any] else {
                    throw Failure(description: "Invalid recorded thread/settings/update request")
                }
                return record
            }
        }
        func assertLastSettingsRequest(_ expected: [String: Any], _ description: String) throws {
            guard let request = try recordedSettingsRequests().last,
                  request["method"] as? String == "thread/settings/update",
                  let params = request["params"] as? [String: Any],
                  NSDictionary(dictionary: params).isEqual(to: expected) else {
                let actual = try recordedSettingsRequests().last?["params"] as? [String: Any] ?? [:]
                throw Failure(description: "app-server request parameters did not match schema for \(description): expected=\(expected), actual=\(actual)")
            }
        }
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
        guard let tabHooks = input as? CodexComposerInputBehavior else {
            throw Failure(description: "Codex composer input did not expose its keyboard behavior")
        }
        var tabSubmitted = false
        var tabQueued = false
        var suggestionSelected = false
        tabHooks.send = { tabSubmitted = true }
        tabHooks.enqueue = { tabQueued = true }
        tabHooks.steerActive = true
        tabHooks.commandKey = { code in
            guard code == 48 else { return false }
            suggestionSelected = true
            return true
        }
        let tab = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                                   windowNumber: win.windowNumber, context: nil, characters: "\t",
                                   charactersIgnoringModifiers: "\t", isARepeat: false, keyCode: 48)!
        input.keyDown(with: tab)
        guard suggestionSelected, !tabSubmitted else {
            throw Failure(description: "Tab should select an open completion before it can submit the draft")
        }
        tabHooks.commandKey = { _ in false }
        input.keyDown(with: tab)
        guard tabQueued, !tabSubmitted else { throw Failure(description: "Tab should queue after completion menus decline it") }
        let oldCommandReturn = UserDefaults.standard.object(forKey: "oneComposerCommandReturn")
        UserDefaults.standard.set(false, forKey: "oneComposerCommandReturn")
        defer {
            if let oldCommandReturn { UserDefaults.standard.set(oldCommandReturn, forKey: "oneComposerCommandReturn") }
            else { UserDefaults.standard.removeObject(forKey: "oneComposerCommandReturn") }
        }
        let enter = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                                     windowNumber: win.windowNumber, context: nil, characters: "\r",
                                     charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36)!
        input.keyDown(with: enter)
        guard tabSubmitted else { throw Failure(description: "Enter should directly steer the active turn") }
        print("PASS Tab preserves completion priority and queues; Enter steers the active turn")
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
        let modelCompletion = TerminalSkillCompletion()
        let modelEditor = NativeComposerInput()
        modelEditor.isEditable = true
        modelEditor.string = "/model"
        modelEditor.setSelectedRange(NSRange(location: (modelEditor.string as NSString).length, length: 0))
        modelCompletion.update(editor: modelEditor, session: work.session)
        guard let modelCommand = modelCompletion.matches.first(where: { $0.id == "/model" }) else {
            throw Failure(description: "Missing /model command entry")
        }
        modelCompletion.choose(modelCommand, session: work.session)
        try await wait("/model should load models with advertised reasoning options") {
            modelCompletion.matches.contains { $0.id == "model:fixture-model-2" }
        }
        guard let modelChoice = modelCompletion.matches.first(where: { $0.id == "model:fixture-model-2" }) else {
            throw Failure(description: "Missing model choice")
        }
        modelCompletion.choose(modelChoice, session: work.session)
        guard modelCompletion.menu == "Reasoning effort · Fixture Model",
              modelCompletion.matches.contains(where: { $0.id == "effort:high" }),
              modelCompletion.matches.first(where: { $0.id == "effort:xhigh" })?.name == "Extra high",
              !modelCompletion.matches.contains(where: { $0.id == "effort:max" || $0.id == "effort:ultra" }),
              let moreReasoning = modelCompletion.matches.first(where: { $0.id == "effort:more-reasoning" }) else {
            throw Failure(description: "Choosing a model should show standard reasoning choices and a More reasoning entry for Max and Ultra")
        }
        modelCompletion.choose(moreReasoning, session: work.session)
        guard modelCompletion.menu == "More reasoning",
              Set(modelCompletion.matches.map(\.id)) == Set(["effort:max", "effort:ultra"]),
              Set(modelCompletion.matches.map(\.name)) == Set(["Max", "Ultra"]) else {
            throw Failure(description: "More reasoning should expose only the advertised Max and Ultra choices")
        }
        let standardCompletion = TerminalSkillCompletion()
        standardCompletion.update(editor: modelEditor, session: work.session)
        guard let standardModelCommand = standardCompletion.matches.first(where: { $0.id == "/model" }) else {
            throw Failure(description: "The /model command should remain available after closing More reasoning")
        }
        standardCompletion.choose(standardModelCommand, session: work.session)
        try await wait("A fresh /model command should reload models after the advanced menu closes") {
            standardCompletion.matches.contains { $0.id == "model:fixture-model-2" }
        }
        guard let modelChoiceAgain = standardCompletion.matches.first(where: { $0.id == "model:fixture-model-2" }) else {
            throw Failure(description: "Running /model again should restore model choices after the advanced menu")
        }
        standardCompletion.choose(modelChoiceAgain, session: work.session)
        guard standardCompletion.menu == "Reasoning effort · Fixture Model",
              standardCompletion.matches.contains(where: { $0.id == "effort:high" }) else {
            throw Failure(description: "Choosing a model did not open its reasoning-effort choices")
        }
        modelEditor.setSelectedRange(NSRange(location: 0, length: 0))
        standardCompletion.update(editor: modelEditor, session: work.session)
        guard standardCompletion.menu == "Reasoning effort · Fixture Model",
              let effortChoice = standardCompletion.matches.first(where: { $0.id == "effort:high" }) else {
            throw Failure(description: "Moving the editor focus closed the reasoning-effort choices")
        }
        standardCompletion.choose(effortChoice, session: work.session)
        guard standardCompletion.menu == "Apply reasoning change",
              standardCompletion.matches.contains(where: { $0.id == "model-scope:defaults" }),
              standardCompletion.matches.contains(where: { $0.id == "model-scope:session" }) else {
            throw Failure(description: "Model reasoning choice must offer default and session scopes")
        }
        guard let sessionScope = standardCompletion.matches.first(where: { $0.id == "model-scope:session" }) else {
            throw Failure(description: "Missing session-only model scope")
        }
        standardCompletion.choose(sessionScope, session: work.session)
        try await wait("The selected model and reasoning effort should reach app-server") {
            work.session.model == "fixture-model-2" && work.session.effort == "high"
                && ((try? recordedSettingsRequests().count) ?? 0) == 1
        }
        try assertLastSettingsRequest(["threadId": work.session.threadID!, "model": "fixture-model-2", "effort": "high"], "model and reasoning effort")
        print("PASS /model preserves its effort menu through focus changes and applies the selection")
        guard let visibleComposer = composer(in: host) else {
            throw Failure(description: "Missing visible composer after applying model settings")
        }
        win.makeFirstResponder(visibleComposer)
        visibleComposer.insertText("/model", replacementRange: visibleComposer.selectedRange())
        visibleComposer.didChangeText()
        func completion(for editor: NSTextView) -> TerminalSkillCompletion? {
            guard let delegate = editor.delegate else { return nil }
            let coordinator = Mirror(reflecting: delegate)
            guard let owner = coordinator.children.first(where: { $0.label == "owner" })?.value else { return nil }
            return Mirror(reflecting: owner).children.first(where: { $0.label == "completion" })?.value as? TerminalSkillCompletion
        }
        guard let visibleCompletion = completion(for: visibleComposer) else {
            throw Failure(description: "Visible composer is missing its Codex suggestions controller")
        }
        try await wait("The visible composer should populate the model command") {
            visibleCompletion.mention?.kind == .command
                && visibleCompletion.matches.contains { $0.id == "/model" }
        }
        guard let visibleModelCommand = visibleCompletion.matches.first(where: { $0.id == "/model" }) else {
            throw Failure(description: "Missing visible /model command")
        }
        visibleCompletion.choose(visibleModelCommand, session: work.session)
        try await wait("The visible composer should load model options") {
            visibleCompletion.matches.contains { $0.id == "model:fixture-model-2" }
        }
        guard let visibleModel = visibleCompletion.matches.first(where: { $0.id == "model:fixture-model-2" }) else {
            throw Failure(description: "Missing visible model option")
        }
        visibleCompletion.choose(visibleModel, session: work.session)
        try await wait("The visible model menu should replace models with reasoning-effort choices") {
            visibleCompletion.menu == "Reasoning effort · Fixture Model"
                && visibleCompletion.matches.contains { $0.id == "effort:high" }
        }
        guard let visibleMoreReasoning = visibleCompletion.matches.first(where: { $0.id == "effort:more-reasoning" }) else {
            throw Failure(description: "The visible reasoning menu should expose the More reasoning entry")
        }
        visibleCompletion.choose(visibleMoreReasoning, session: work.session)
        try await wait("The visible More reasoning menu should expose Max and Ultra") {
            visibleCompletion.menu == "More reasoning"
                && visibleCompletion.matches.contains { $0.id == "effort:max" }
                && visibleCompletion.matches.contains { $0.id == "effort:ultra" }
        }
        guard let visibleMaxEffort = visibleCompletion.matches.first(where: { $0.id == "effort:max" }) else {
            throw Failure(description: "The visible More reasoning menu should allow selecting Max")
        }
        visibleCompletion.choose(visibleMaxEffort, session: work.session)
        try await wait("Selecting visible Max should offer its application scope") {
            visibleCompletion.menu == "Apply reasoning change"
                && visibleCompletion.matches.contains { $0.id == "model-scope:defaults" }
        }
        guard !visibleCompletion.matches.contains(where: { $0.id == "model:fixture-model-2" }) else {
            throw Failure(description: "The visible reasoning-effort menu still contains stale model rows")
        }
        input.selectAll(nil)
        input.deleteBackward(nil)
        try await wait("The visible model menu should close after clearing the draft") {
            !tree().contains { $0.identifier.hasPrefix("composer-choice-") }
        }
        print("PASS visible /model picker replaces model rows with reasoning-effort rows")
        let serviceTierCompletion = TerminalSkillCompletion()
        let serviceTierEditor = NativeComposerInput()
        serviceTierEditor.isEditable = true
        serviceTierEditor.string = "/"
        serviceTierEditor.setSelectedRange(NSRange(location: (serviceTierEditor.string as NSString).length, length: 0))
        serviceTierCompletion.update(editor: serviceTierEditor, session: work.session)
        try await wait("Slash menu should load service tier commands from the selected model") {
            serviceTierCompletion.matches.contains { $0.id == "service-tier:priority" }
        }
        guard let serviceTierChoice = serviceTierCompletion.matches.first(where: { $0.id == "service-tier:priority" }) else {
            throw Failure(description: "Missing dynamic model service tier command")
        }
        serviceTierCompletion.choose(serviceTierChoice, session: work.session)
        try await wait("Dynamic service tier command should update the selected tier") {
            work.session.serviceTier == "priority"
                && ((try? recordedSettingsRequests().count) ?? 0) == 2
        }
        try assertLastSettingsRequest(["threadId": work.session.threadID!, "serviceTier": "priority"], "service tier")
        print("PASS slash menu loads and applies the selected model service tier")
        let permissionsCompletion = TerminalSkillCompletion()
        let permissionsEditor = NativeComposerInput()
        permissionsEditor.isEditable = true
        permissionsEditor.string = "/permissions"
        permissionsEditor.setSelectedRange(NSRange(location: (permissionsEditor.string as NSString).length, length: 0))
        permissionsCompletion.update(editor: permissionsEditor, session: work.session)
        guard let permissionsCommand = permissionsCompletion.matches.first(where: { $0.id == "/permissions" }) else {
            throw Failure(description: "Missing /permissions command entry")
        }
        permissionsCompletion.choose(permissionsCommand, session: work.session)
        try await wait("/permissions should load available profiles") {
            permissionsCompletion.matches.contains { $0.name == "fixture-profile" }
        }
        guard let permissionsChoice = permissionsCompletion.matches.first(where: { $0.name == "fixture-profile" }) else {
            throw Failure(description: "Missing permissions profile choice")
        }
        permissionsCompletion.choose(permissionsChoice, session: work.session)
        try await wait("/permissions should apply the selected profile") {
            work.session.permissions == "fixture-profile"
                && ((try? recordedSettingsRequests().count) ?? 0) == 3
        }
        try assertLastSettingsRequest(["threadId": work.session.threadID!, "permissions": "fixture-profile"], "permissions profile")
        print("PASS /permissions loads and applies an app-server permission profile")
        let mcpCompletion = TerminalSkillCompletion()
        let mcpEditor = NativeComposerInput()
        mcpEditor.isEditable = true
        mcpEditor.string = "/mcp"
        mcpEditor.setSelectedRange(NSRange(location: (mcpEditor.string as NSString).length, length: 0))
        var openedMcpURL: URL?
        mcpCompletion.openMcpAuthorizationURL = { openedMcpURL = $0; return true }
        mcpCompletion.update(editor: mcpEditor, session: work.session)
        guard mcpCompletion.submitCommand("/mcp", session: work.session) else {
            throw Failure(description: "/mcp should open its workbench-native server list")
        }
        try await wait("/mcp should load configured servers") {
            mcpCompletion.menu == "/mcp" && mcpCompletion.matches.contains { $0.id == "mcp-server:0" }
                && mcpCompletion.matches.contains { $0.id == "mcp-server:1" }
        }
        guard let secureServer = mcpCompletion.matches.first(where: { $0.id == "mcp-server:0" }),
              secureServer.detail.contains("未登录") else {
            throw Failure(description: "/mcp should show authentication state from the current app-server session")
        }
        mcpCompletion.choose(secureServer, session: work.session)
        try await wait("MCP login should open its authorization URL and complete in the current session") {
            openedMcpURL?.host == "example.test" && mcpCompletion.notice == "secure 已完成登录"
                && mcpCompletion.matches.first?.detail.contains("OAuth 已授权") == true
        }
        let mcpRequests = try String(contentsOf: mcpRequestsURL, encoding: .utf8)
            .split(whereSeparator: { $0.isNewline })
            .compactMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
        guard mcpRequests.count >= 3,
              let loginRequest = mcpRequests.first(where: { $0["method"] as? String == "mcpServer/oauth/login" }),
              let loginParams = loginRequest["params"] as? [String: Any],
              loginParams["name"] as? String == "secure",
              loginParams["threadId"] as? String == work.session.threadID,
              loginParams["environmentId"] as? String == "fixture-env",
              let docsServer = mcpCompletion.matches.first(where: { $0.id == "mcp-server:1" }) else {
            throw Failure(description: "/mcp login must use the selected server registration and thread")
        }
        mcpCompletion.choose(docsServer, session: work.session)
        guard mcpCompletion.menu == "/mcp · docs",
              mcpCompletion.matches.contains(where: { $0.name == "search" && $0.detail == "Search the documentation" }) else {
            throw Failure(description: "/mcp should show tools for an authenticated server")
        }
        print("PASS /mcp lists current-session servers, authenticates in place and shows server tools")
        let experimentalCompletion = TerminalSkillCompletion()
        let experimentalEditor = NativeComposerInput()
        experimentalEditor.isEditable = true
        experimentalEditor.string = "/experimental"
        experimentalEditor.setSelectedRange(NSRange(location: (experimentalEditor.string as NSString).length, length: 0))
        experimentalCompletion.update(editor: experimentalEditor, session: work.session)
        guard let experimentalCommand = experimentalCompletion.matches.first(where: { $0.id == "/experimental" }) else {
            throw Failure(description: "Missing /experimental command entry")
        }
        experimentalCompletion.choose(experimentalCommand, session: work.session)
        try await wait("/experimental should load selectable beta features") {
            experimentalCompletion.menu == "/experimental"
                && experimentalCompletion.matches.contains { $0.id == "feature-a" }
                && experimentalCompletion.matches.contains { $0.id == "feature-b" }
        }
        guard experimentalCompletion.key(125, session: work.session),
              experimentalCompletion.selected == 1,
              experimentalCompletion.key(49, session: work.session) else {
            throw Failure(description: "Arrow Down and Space should select and toggle an experimental feature")
        }
        try await wait("Space should toggle the selected experimental feature in the current session") {
            !experimentalCompletion.loading
                && experimentalCompletion.selected == 1
                && experimentalCompletion.matches.first(where: { $0.id == "feature-b" })?.name.hasPrefix("[x]") == true
        }
        let featureRequests = try String(contentsOf: featureRequestsURL, encoding: .utf8)
            .split(whereSeparator: { $0.isNewline })
            .compactMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
        guard let featureRequest = featureRequests.last,
              let featureParams = featureRequest["params"] as? [String: Any],
              let enablement = featureParams["enablement"] as? [String: Bool], enablement == ["feature-b": true] else {
            throw Failure(description: "Space should enable only the selected feature and preserve its selection")
        }
        print("PASS Space toggles the selected /experimental feature and retains the selection")
        visibleComposer.setSelectedRange(NSRange(location: (visibleComposer.string as NSString).length, length: 0))
        visibleComposer.insertText("/experimental", replacementRange: visibleComposer.selectedRange())
        visibleComposer.didChangeText()
        try await wait("The visible composer should expose /experimental") {
            visibleCompletion.matches.contains { $0.id == "/experimental" }
        }
        guard let visibleExperimentalCommand = visibleCompletion.matches.first(where: { $0.id == "/experimental" }) else {
            throw Failure(description: "Missing visible /experimental command")
        }
        visibleCompletion.choose(visibleExperimentalCommand, session: work.session)
        try await wait("The visible /experimental menu should load feature rows") {
            visibleCompletion.menu == "/experimental"
                && visibleCompletion.matches.contains { $0.id == "feature-b" }
                && !visibleCompletion.loading
        }
        win.makeFirstResponder(visibleComposer)
        let downArrow = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                                         windowNumber: win.windowNumber, context: nil, characters: "\u{F701}",
                                         charactersIgnoringModifiers: "\u{F701}", isARepeat: false, keyCode: 125)!
        let space = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                                     windowNumber: win.windowNumber, context: nil, characters: " ",
                                     charactersIgnoringModifiers: " ", isARepeat: false, keyCode: 49)!
        visibleComposer.keyDown(with: downArrow)
        guard visibleCompletion.selected == 1 else {
            throw Failure(description: "The visible composer should route Arrow Down to its completion menu")
        }
        visibleComposer.keyDown(with: space)
        try await wait("A Space key event should toggle the selected visible experimental feature") {
            !visibleCompletion.loading
                && visibleCompletion.matches.first(where: { $0.id == "feature-b" })?.name.hasPrefix("[x]") == true
        }
        guard visibleComposer.string == "/experimental" else {
            throw Failure(description: "The Space key should toggle a feature without inserting a space")
        }
        print("PASS NativeComposerInput Space event toggles the selected /experimental feature")
        let planPicker = TerminalSkillCompletion()
        let planPickerEditor = NativeComposerInput()
        planPickerEditor.isEditable = true
        planPickerEditor.string = "/plan"
        planPickerEditor.setSelectedRange(NSRange(location: (planPickerEditor.string as NSString).length, length: 0))
        planPicker.update(editor: planPickerEditor, session: work.session)
        guard let planCommand = planPicker.matches.first(where: { $0.id == "/plan" }) else {
            throw Failure(description: "Missing /plan command entry")
        }
        planPicker.choose(planCommand, session: work.session)
        try await wait("/plan should load collaboration modes") {
            planPicker.matches.contains { $0.id == "collaboration-mode:plan" }
        }
        guard let planChoice = planPicker.matches.first(where: { $0.id == "collaboration-mode:plan" }) else {
            throw Failure(description: "Missing Plan collaboration mode choice")
        }
        planPicker.choose(planChoice, session: work.session)
        try await wait("/plan should apply Plan collaboration mode") {
            work.session.collaborationMode?["mode"] as? String == "plan"
        }
        try assertLastSettingsRequest(["threadId": work.session.threadID!, "collaborationMode": [
            "mode": "plan", "settings": [
                "model": work.session.model ?? "fixture-model",
                "reasoning_effort": work.session.effort ?? "medium"
            ]
        ]], "Plan collaboration mode")
        print("PASS /plan loads and applies collaboration mode with its required model and effort")
        let planModeSettings: [String: Any] = [
            "mode": "plan",
            "settings": ["model": work.session.model ?? "fixture-model-2", "reasoning_effort": "high"]
        ]
        await withCheckedContinuation { continuation in
            work.session.updateComposerSettings(["collaborationMode": planModeSettings]) { error in
                if let error { print("FAIL could not prepare Plan mode scope verification: \(error)") }
                continuation.resume()
            }
        }
        try await wait("Fixture session should enter Plan mode for model scope verification") {
            work.session.collaborationMode?["mode"] as? String == "plan"
        }
        let planCompletion = TerminalSkillCompletion()
        let planEditor = NativeComposerInput()
        planEditor.isEditable = true
        planEditor.string = "/model"
        planEditor.setSelectedRange(NSRange(location: (planEditor.string as NSString).length, length: 0))
        planCompletion.update(editor: planEditor, session: work.session)
        guard let planCommand = planCompletion.matches.first(where: { $0.id == "/model" }) else {
            throw Failure(description: "Missing model command for Plan mode scope verification")
        }
        planCompletion.choose(planCommand, session: work.session)
        try await wait("Plan mode model catalog should load") {
            planCompletion.matches.contains { $0.id == "model:" + (work.session.model ?? "") }
        }
        guard let planModel = planCompletion.matches.first(where: { $0.id == "model:" + (work.session.model ?? "") }) else {
            throw Failure(description: "Missing current model for Plan mode scope verification")
        }
        planCompletion.choose(planModel, session: work.session)
        guard let planEffort = planCompletion.matches.first(where: { $0.id == "effort:low" }) else {
            throw Failure(description: "Missing Plan mode effort option")
        }
        planCompletion.choose(planEffort, session: work.session)
        guard planCompletion.matches.contains(where: { $0.id == "model-scope:plan" }),
              planCompletion.matches.contains(where: { $0.id == "model-scope:all" }) else {
            throw Failure(description: "Plan mode must offer Plan-only and all-modes application scopes")
        }
        guard let planScope = planCompletion.matches.first(where: { $0.id == "model-scope:plan" }) else {
            throw Failure(description: "Missing Plan-only application scope")
        }
        planCompletion.choose(planScope, session: work.session)
        try await wait("Plan-only selection should persist its override") {
            work.session.collaborationMode?["mode"] as? String == "plan"
                && ((try? recordedSettingsRequests().count) ?? 0) == 6
                && FileManager.default.fileExists(atPath: configRequestURL.path)
        }
        let planConfigRequests = try String(contentsOf: configRequestURL, encoding: .utf8)
            .split(whereSeparator: { $0.isNewline })
            .compactMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
        guard let planRequest = planConfigRequests.last,
              let params = planRequest["params"] as? [String: Any],
              let edits = params["edits"] as? [[String: Any]],
              edits.count == 1, edits.first?["keyPath"] as? String == "plan_mode_reasoning_effort" else {
            throw Failure(description: "Plan-only scope must only persist the Plan reasoning override")
        }
        print("PASS /model Plan mode scope supports Plan-only and persists its override")
        await withCheckedContinuation { continuation in
            work.session.updateComposerSettings(["collaborationMode": ["mode": "default", "settings": ["model": work.session.model ?? "fixture-model-2"]]]) { _ in
                continuation.resume()
            }
        }

        let defaultCompletion = TerminalSkillCompletion()
        let defaultEditor = NativeComposerInput()
        defaultEditor.isEditable = true
        defaultEditor.string = "/model"
        defaultEditor.setSelectedRange(NSRange(location: (defaultEditor.string as NSString).length, length: 0))
        defaultCompletion.update(editor: defaultEditor, session: work.session)
        guard let defaultCommand = defaultCompletion.matches.first(where: { $0.id == "/model" }) else {
            throw Failure(description: "Missing model command for default scope verification")
        }
        defaultCompletion.choose(defaultCommand, session: work.session)
        try await wait("Default model catalog should load") {
            defaultCompletion.matches.contains { $0.id == "model:fixture-model-2" }
        }
        guard let defaultModel = defaultCompletion.matches.first(where: { $0.id == "model:fixture-model-2" }) else {
            throw Failure(description: "Missing model for default scope verification")
        }
        defaultCompletion.choose(defaultModel, session: work.session)
        guard let defaultEffort = defaultCompletion.matches.first(where: { $0.id == "effort:high" }) else {
            throw Failure(description: "Missing reasoning effort for default scope verification")
        }
        defaultCompletion.choose(defaultEffort, session: work.session)
        guard let globalScope = defaultCompletion.matches.first(where: { $0.id == "model-scope:defaults" }) else {
            throw Failure(description: "Missing global default scope")
        }
        defaultCompletion.choose(globalScope, session: work.session)
        try await wait("Default model selection should update the session and config") {
            work.session.model == "fixture-model-2" && work.session.effort == "high"
                && ((try? recordedSettingsRequests().count) ?? 0) == 8
                && FileManager.default.fileExists(atPath: configRequestURL.path)
        }
        let configRequests = try String(contentsOf: configRequestURL, encoding: .utf8)
            .split(whereSeparator: { $0.isNewline })
            .compactMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
        guard let defaultRequest = configRequests.last,
              defaultRequest["method"] as? String == "config/batchWrite",
              let defaultParams = defaultRequest["params"] as? [String: Any],
              let edits = defaultParams["edits"] as? [[String: Any]],
              defaultParams["reloadUserConfig"] as? Bool == true,
              Set(edits.compactMap { $0["keyPath"] as? String }) == ["model", "model_reasoning_effort"] else {
            throw Failure(description: "Default model scope must persist the model and reasoning effort")
        }
        print("PASS /model applies global defaults and current-session settings with app-server config writes")
        func appServerError(_ method: String, _ params: [String: Any]) async -> String? {
            await withCheckedContinuation { continuation in
                work.session.composerRequest(method, params) { _, problem in continuation.resume(returning: problem) }
            }
        }
        guard await appServerError("thread/settings/update", ["model": "invalid-without-thread-id"]) == "Invalid params",
              await appServerError("thread/settings/update", ["threadId": work.session.threadID!, "unknown": true]) == "Invalid params",
              await appServerError("unrecognized/test-method", [:]) == "Method not found" else {
            throw Failure(description: "The fixture app-server must reject missing threadId, unknown settings fields and unknown methods")
        }
        let recordedErrors = try String(contentsOf: project.appendingPathComponent("rpc-errors.jsonl"), encoding: .utf8)
            .split(whereSeparator: { $0.isNewline }).compactMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
        let errorCodes = recordedErrors.compactMap { $0["code"] as? Int }
        guard errorCodes.suffix(3).elementsEqual([-32602, -32602, -32601]),
              try recordedSettingsRequests().count == 8 else {
            throw Failure(description: "The fixture app-server returned incorrect JSON-RPC error codes or recorded rejected settings")
        }
        print("PASS app-server fixture enforces experimental thread settings schema and JSON-RPC errors")
        try Data().write(to: userInputTriggerURL)
        work.session.send("request fixture input")
        do {
            try await wait("Codex user-input request should appear in the composer panel") {
                work.session.userInputPrompt?.questions.count == 2
                    && tree().contains { $0.identifier == "codex-user-input-submit" }
            }
        } catch {
            print("User-input fixture diagnostics", work.session.phase, work.session.errorMessage ?? "",
                  work.session.threadID ?? "", work.session.userInputPrompt?.questions.count ?? -1,
                  tree().filter { $0.identifier.contains("user-input") || $0.label.localizedCaseInsensitiveContains("回答") }
                      .map { "\($0.identifier) \($0.label)" },
                  work.session.messages.map(\.text), FileManager.default.fileExists(atPath: userInputTurnRequestURL.path))
            throw error
        }
        guard let previewOption = tree().first(where: { $0.identifier == "codex-user-input-option-environment-0" }) else {
            throw Failure(description: "The app-server question option is missing from the interactive prompt")
        }
        previewOption.click(win)
        try await wait("Selecting an app-server answer should update the prompt") {
            work.session.userInputAnswers["environment"]?.selectedOptions == ["Preview"]
        }
        work.session.setUserInputText(questionID: "token", value: "fixture-secret-value")
        guard work.session.canSubmitUserInput else {
            throw Failure(description: "A selected option and secret answer should enable user-input submission")
        }
        work.session.submitUserInput()
        try await wait("Codex user-input answer should return to app-server") {
            FileManager.default.fileExists(atPath: userInputResponseURL.path)
        }
        let responseRecords = try String(contentsOf: userInputResponseURL, encoding: .utf8)
            .split(whereSeparator: { $0.isNewline })
            .compactMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
        guard let userInputResult = responseRecords.last?["result"] as? [String: Any],
              let answers = userInputResult["answers"] as? [String: [String: [String]]],
              answers["environment"]?["answers"] == ["Preview"],
              answers["token"]?["answers"] == ["fixture-secret-value"],
              !work.session.messages.contains(where: { $0.text.contains("fixture-secret-value") }) else {
            throw Failure(description: "User-input answers must follow the Codex schema and secret text must stay out of the transcript")
        }
        try await wait("Fixture turn should complete after accepting answers") { work.session.canSend }
        print("PASS item/tool/requestUserInput renders selectable and secret fields and returns schema-compatible answers")
        try FileManager.default.removeItem(at: userInputTriggerURL)
        try await checkMcpRequests(work.session, project: project, window: win, tree: tree)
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
        guard let originalOrder = work.savedProject?.sidebarOrder,
              let nativeSlot = work.slots.first(where: { $0.id == native }),
              let threadID = nativeSlot.nativeID else { throw Failure(description: "Missing session order") }
        let lowerHalf = cliRow.rect.midY - cliRow.rect.height / 4
        nativeRow.drag(win, to: CGPoint(x: win.frame.midX, y: lowerHalf))
        nativeRow.click(win, secondary: true)
        try await wait("Right-click after dragging outside the sidebar must target the original session") {
            menuSessionID == nativeSlot.sidebarID
        }
        guard work.savedProject?.sidebarOrder == originalOrder, work.selectedID == cli else {
            throw Failure(description: "Dragging outside the list or opening the menu changed order or selection")
        }
        print("PASS dropping outside the sidebar cancels the drag and right-click still opens the session menu")
        // AppKit screen coordinates increase upwards.
        nativeRow.drag(win, to: CGPoint(x: cliRow.rect.midX, y: lowerHalf))
        try await wait("Dragging the session body below the CLI must update the visible and saved order") {
            guard let source = row("Codex 工作台"), let target = row("Codex CLI") else { return false }
            return source.rect.midY < target.rect.midY && work.selectedID == cli
                && work.savedProject?.sidebarOrder?.suffix(2).elementsEqual([cli.uuidString, threadID]) == true
        }
        guard let moved = row("Codex 工作台"), let target = row("Codex CLI") else {
            throw Failure(description: "Reordering must keep both rows visible")
        }
        moved.drag(win, to: CGPoint(x: target.rect.midX, y: target.rect.midY + target.rect.height / 4))
        try await wait("Dragging back above the CLI must restore order without changing selection") {
            guard let source = row("Codex 工作台"), let target = row("Codex CLI") else { return false }
            return source.rect.midY > target.rect.midY && work.savedProject?.sidebarOrder == originalOrder && work.selectedID == cli
        }
        print("PASS dragging session rows in both directions saves the order and preserves selection")
        row("Codex 工作台")?.click(win)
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
        guard let card = worktreeCard() else { throw Failure(description: "Missing Worktree session row") }
        // The full row is exposed as one accessibility element. The file action is centered
        // in the trailing 42 pt accessory after the session button.
        click(atScreenPoint: CGPoint(x: card.rect.maxX + 21, y: card.rect.midY))
        try await wait("Worktree folder click did not open its file view") {
            tree().contains { $0.identifier == "worktree-files-read-only" }
        }
        try await wait("Worktree file tree did not load") { fileRowButton("worktree-file.txt") != nil }
        guard work.selectedID == previousSelection,
              !tree().contains(where: { $0.role == "AXButton" && $0.label.contains("編輯文件") }) else {
            throw Failure(description: "Worktree browsing switched conversations or enabled editing")
        }
        print("PASS worktree folder opens a read-only file tree and preserves the selected conversation")

        let archiveObserver = NotificationCenter.default.addObserver(
            forName: Notification.Name("local.codexworkbench.archiveThread"), object: nil, queue: .main
        ) { note in
            guard let id = note.object as? String else { return }
            Task { @MainActor in work.archiveThread(id) }
        }
        defer { NotificationCenter.default.removeObserver(archiveObserver) }
        work.selectSlot(native)
        try await wait("The Codex transcript must be active before archive verification") {
            work.selectedID == native && work.session.canSend && work.session.threadID != nil
        }
        guard let archivedThreadID = work.session.threadID else {
            throw Failure(description: "The active Codex thread is missing before archive")
        }
        let archiveCompletion = TerminalSkillCompletion()
        let archiveEditor = NativeComposerInput()
        archiveEditor.isEditable = true
        archiveEditor.string = "/archive"
        archiveEditor.setSelectedRange(NSRange(location: (archiveEditor.string as NSString).length, length: 0))
        archiveCompletion.update(editor: archiveEditor, session: work.session)
        guard let archiveCommand = archiveCompletion.matches.first(where: { $0.id == "/archive" }) else {
            throw Failure(description: "Missing /archive command entry")
        }
        archiveCompletion.choose(archiveCommand, session: work.session)
        try await wait("/archive did not call app-server or remove the thread") {
            work.sidebarEntries?.contains(where: { $0.id == archivedThreadID }) == false
                && FileManager.default.fileExists(atPath: threadLifecycleRequestsURL.path)
        }
        let lifecycleRecords = try String(contentsOf: threadLifecycleRequestsURL, encoding: .utf8)
            .split(whereSeparator: { $0.isNewline })
            .compactMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
        guard let archiveRequest = lifecycleRecords.first,
              archiveRequest["method"] as? String == "thread/archive",
              NSDictionary(dictionary: archiveRequest["params"] as? [String: Any] ?? [:])
                .isEqual(to: ["threadId": archivedThreadID]) else {
            throw Failure(description: "/archive must send the selected thread ID to app-server")
        }
        print("PASS /archive sends the selected thread ID and removes the session from the active sidebar")

        let deleteObserver = NotificationCenter.default.addObserver(
            forName: Notification.Name("local.codexworkbench.deleteThread"), object: nil, queue: .main
        ) { note in
            guard let id = note.object as? String else { return }
            Task { @MainActor in work.deleteThread(id) }
        }
        defer { NotificationCenter.default.removeObserver(deleteObserver) }
        work.newThread()
        try await wait("A second Codex thread did not start for delete verification") {
            work.session.canSend && work.session.threadID != archivedThreadID
        }
        guard let deletedThreadID = work.session.threadID else {
            throw Failure(description: "The active Codex thread is missing before delete")
        }
        let deleteCompletion = TerminalSkillCompletion()
        let deleteEditor = NativeComposerInput()
        deleteEditor.isEditable = true
        deleteEditor.string = "/delete"
        deleteEditor.setSelectedRange(NSRange(location: (deleteEditor.string as NSString).length, length: 0))
        deleteCompletion.update(editor: deleteEditor, session: work.session)
        guard let deleteCommand = deleteCompletion.matches.first(where: { $0.id == "/delete" }) else {
            throw Failure(description: "Missing /delete command entry")
        }
        deleteCompletion.choose(deleteCommand, session: work.session)
        guard let confirmDelete = deleteCompletion.matches.first(where: { $0.id == "delete-current-thread" }) else {
            throw Failure(description: "/delete must require an explicit confirmation action")
        }
        deleteCompletion.choose(confirmDelete, session: work.session)
        try await wait("/delete did not call app-server or remove the thread") {
            work.sidebarEntries?.contains(where: { $0.id == deletedThreadID }) == false
                && ((try? String(contentsOf: threadLifecycleRequestsURL, encoding: .utf8))?
                    .split(whereSeparator: { $0.isNewline }).count ?? 0) >= 2
        }
        let deleteRecords = try String(contentsOf: threadLifecycleRequestsURL, encoding: .utf8)
            .split(whereSeparator: { $0.isNewline })
            .compactMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
        guard let deleteRequest = deleteRecords.last,
              deleteRequest["method"] as? String == "thread/delete",
              NSDictionary(dictionary: deleteRequest["params"] as? [String: Any] ?? [:])
                .isEqual(to: ["threadId": deletedThreadID]) else {
            throw Failure(description: "/delete must send the confirmed thread ID to app-server")
        }
        print("PASS /delete confirms before sending the selected thread ID and removes the session from the sidebar")
    }
    private static func checkMcpRequests(_ session: Session, project: URL, window: NSWindow,
                                         tree: () -> [Element]) async throws {
        let trigger = project.appendingPathComponent("trigger-mcp")
        let records = project.appendingPathComponent("mcp-replies.jsonl")
        try Data().write(to: trigger)
        defer { try? FileManager.default.removeItem(at: trigger) }
        session.send("request MCP fixture")
        try await wait("A standalone MCP form must appear even without turnId") {
            session.mcpElicitationPrompt?.id == "s:fixture-mcp-form"
                && tree().contains { $0.identifier == "codex-mcp-elicitation-boolean-confirm-false" }
        }
        guard let form = session.mcpElicitationPrompt,
              form.fields.first(where: { $0.name == "tags" })?.options.first?.title == "United States",
              session.mcpElicitationAnswers["tags"]?.selectedOptions == ["US,CA"],
              !session.canSubmitMcpElicitation,
              let no = tree().first(where: { $0.identifier == "codex-mcp-elicitation-boolean-confirm-false" }) else {
            throw Failure(description: "MCP form must preserve titled array defaults and require an explicit boolean answer")
        }
        no.press(window)
        try await wait("A required boolean must allow an explicit false") { session.canSubmitMcpElicitation }
        session.setMcpElicitationText(field: "count", value: "9")
        session.respondToMcpElicitation(action: "accept", for: form.id)
        guard !session.canSubmitMcpElicitation, session.mcpElicitationPrompt?.id == form.id else {
            throw Failure(description: "Invalid MCP integer must block submission even when invoked directly")
        }
        session.setMcpElicitationText(field: "count", value: "3")
        session.toggleMcpElicitationOption(field: "tags", value: "EU")
        session.respondToMcpElicitation(action: "accept", for: form.id)
        try await wait("The next unresolved MCP URL request should display its browser action") {
            session.mcpElicitationPrompt?.url?.host == "example.test"
                && tree().contains { $0.identifier == "codex-mcp-elicitation-url" }
        }
        session.respondToMcpElicitation(action: "accept", for: form.id)
        guard session.mcpElicitationPrompt?.id == "s:fixture-mcp-url",
              let decline = tree().first(where: { $0.identifier == "codex-mcp-elicitation-decline" }) else {
            throw Failure(description: "A stale MCP action must never accept the next request")
        }
        decline.click(window)
        try await wait("A queued MCP request should remain actionable after URL rejection") {
            session.mcpElicitationPrompt?.id == "s:fixture-mcp-cancel"
        }
        session.respondToMcpElicitation(action: "cancel", for: "s:fixture-mcp-cancel")
        try await wait("User verification should present a dedicated confirmation") {
            session.mcpElicitationPrompt?.mode == "openai/userVerification"
        }
        session.respondToMcpElicitation(action: "accept", for: "s:fixture-mcp-verification")
        try await wait("MCP interactions must finish with an empty queue and a writable session") {
            session.canSend && session.mcpElicitationPrompt == nil && session.approval == nil
        }
        let packets = try String(contentsOf: records, encoding: .utf8).split(whereSeparator: { $0.isNewline })
            .compactMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
        let replies = Dictionary(grouping: packets) { $0["id"] as? String ?? "" }
        func result(_ id: String) -> [String: Any]? { replies["fixture-mcp-" + id]?.first?["result"] as? [String: Any] }
        guard packets.count == 7, replies.count == 7, result("form")?["action"] as? String == "accept",
              let content = result("form")?["content"] as? [String: Any],
              let flag = content["confirm"] as? NSNumber, CFGetTypeID(flag) == CFBooleanGetTypeID(), !flag.boolValue,
              content["count"] as? Int == 3, content["region"] as? String == "west",
              content["tags"] as? [String] == ["US,CA", "EU"],
              result("url")?["action"] as? String == "decline", result("url")?["content"] is NSNull,
              result("cancel")?["action"] as? String == "cancel", result("cancel")?["content"] is NSNull,
              result("verification")?["action"] as? String == "accept",
              (result("verification")?["content"] as? [String: String])?["signature"] == "fixture-signature",
              !session.messages.contains(where: { $0.text.contains("fixture-signature") }) else {
            throw Failure(description: "MCP answers must be typed, correctly routed and sent exactly once")
        }
        for (id, message) in ["patch": "Legacy patch approval requests are not available in TUI yet.",
                              "exec": "Legacy command approval requests are not available in TUI yet.",
                              "attestation": "Attestation generation is not available in TUI."] {
            guard let error = replies["fixture-mcp-" + id]?.first?["error"] as? [String: Any],
                  error["code"] as? Int == -32000, error["message"] as? String == message else {
                throw Failure(description: "Unsupported request \(id) must return the exact CLI error without modern thread/turn fields")
            }
        }
        print("PASS MCP standalone form, typed defaults, URL decline, cancellation, resolution, verification and legacy errors")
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
        let secondNewThread: Packet = ["id": "31234567-89ab-4cde-8fab-0123456789ab", "name": "Second fixture", "cwd": path, "model": "fixture-model",
                                       "turns": [], "status": ["type": "idle"]]
        let settingsRequestURL = project.appendingPathComponent("settings-requests.jsonl")
        let configRequestURL = project.appendingPathComponent("config-requests.jsonl")
        let rpcErrorsURL = project.appendingPathComponent("rpc-errors.jsonl")
        let userInputTriggerURL = project.appendingPathComponent("trigger-user-input")
        let userInputResponseURL = project.appendingPathComponent("user-input-response.json")
        let userInputTurnRequestURL = project.appendingPathComponent("user-input-turn-request.json")
        let threadLifecycleRequestsURL = project.appendingPathComponent("thread-lifecycle-requests.jsonl")
        let threadStartCountURL = project.appendingPathComponent("thread-start-count.txt")
        let mcpTriggerURL = project.appendingPathComponent("trigger-mcp")
        let mcpRepliesURL = project.appendingPathComponent("mcp-replies.jsonl")
        let mcpRequestsURL = project.appendingPathComponent("mcp-requests.jsonl")
        let featureRequestsURL = project.appendingPathComponent("feature-requests.jsonl")
        let mcpTurn = "fixture-turn-mcp"
        func emit(_ packet: Packet) throws {
            var encoded = try JSONSerialization.data(withJSONObject: packet)
            encoded.append(10)
            FileHandle.standardOutput.write(encoded)
        }
        func emitMcpRequests(_ threadID: String) throws {
            func request(_ id: String, _ fields: Packet) throws {
                var params = fields
                params["threadId"] = threadID
                params["serverName"] = "Test MCP"
                try emit(["id": "fixture-mcp-" + id, "method": "mcpServer/elicitation/request", "params": params])
            }
            let options = [["const": "US,CA", "title": "United States"], ["const": "EU", "title": "Europe"]]
            let properties: Packet = [
                "confirm": ["type": "boolean"],
                "count": ["type": "integer", "minimum": 1, "maximum": 4, "default": 2],
                "region": ["type": "string", "oneOf": [["const": "west", "title": "West"]], "default": "west"],
                "tags": ["type": "array", "items": ["anyOf": options], "minItems": 1, "default": ["US,CA"]]
            ]
            try request("form", ["mode": "form", "message": "Configure environment",
                                 "requestedSchema": ["type": "object", "properties": properties, "required": Array(properties.keys)]])
            let emptyForm: Packet = ["mode": "openai/form", "message": "Confirm",
                                     "requestedSchema": ["type": "object", "properties": Packet()], "turnId": mcpTurn]
            try request("resolved", emptyForm)
            try emit(["method": "serverRequest/resolved", "params": ["threadId": threadID, "requestId": "fixture-mcp-resolved"]])
            try request("url", ["mode": "url", "message": "Open link", "url": "https://example.test/auth",
                                "elicitationId": "url-id", "turnId": NSNull()])
            try request("cancel", emptyForm)
            try request("verification", ["mode": "openai/userVerification", "title": "Verify identity",
                                         "description": "Fixture prompt", "challenge": "YWJj"])
            for (id, method) in [("patch", "applyPatchApproval"), ("exec", "execCommandApproval"), ("attestation", "attestation/generate")] {
                try emit(["id": "fixture-mcp-" + id, "method": method, "params": Packet()])
            }
        }
        var experimentalAPINegotiated = false
        var mcpLoggedIn = false
        // Mirrors the experimental ThreadSettingsUpdateParams generated by codex-cli 0.177.3.
        let acceptedSettingsFields: Set<String> = [
            "threadId", "disabledPluginIds", "cwd", "environments", "approvalPolicy", "approvalsReviewer",
            "sandboxPolicy", "permissions", "model", "serviceTier", "effort", "summary", "collaborationMode",
            "multiAgentMode", "personality"
        ]
        func nullable(_ value: Any?, matches predicate: (Any) -> Bool) -> Bool {
            guard let value else { return true }
            return value is NSNull || predicate(value)
        }
        func validCollaborationMode(_ value: Any?) -> Bool {
            guard let mode = value as? Packet else { return value == nil || value is NSNull }
            guard let name = mode["mode"] as? String, !name.isEmpty,
                  let settings = mode["settings"] as? Packet,
                  let model = settings["model"] as? String, !model.isEmpty else { return false }
            return nullable(settings["reasoning_effort"], matches: { $0 is String })
        }
        func validSettingsParams(_ params: Packet) -> Bool {
            guard let threadID = params["threadId"] as? String, !threadID.isEmpty,
                  Set(params.keys).isSubset(of: acceptedSettingsFields),
                  nullable(params["disabledPluginIds"], matches: { $0 is [String] }),
                  nullable(params["cwd"], matches: { $0 is String }),
                  nullable(params["environments"], matches: { $0 is [Any] }),
                  nullable(params["approvalPolicy"], matches: { $0 is String }),
                  nullable(params["approvalsReviewer"], matches: { $0 is String }),
                  nullable(params["sandboxPolicy"], matches: { $0 is Packet }),
                  nullable(params["permissions"], matches: { $0 is String }),
                  nullable(params["model"], matches: { $0 is String }),
                  nullable(params["serviceTier"], matches: { $0 is String }),
                  nullable(params["effort"], matches: { $0 is String }),
                  nullable(params["summary"], matches: { $0 is String }),
                  validCollaborationMode(params["collaborationMode"]),
                  nullable(params["multiAgentMode"], matches: { $0 is Packet }),
                  nullable(params["personality"], matches: { $0 is String }) else { return false }
            return !(params["permissions"] != nil && params["sandboxPolicy"] != nil)
        }
        func appendRecord(_ record: Packet, to url: URL) throws {
            var data = (try? Data(contentsOf: url)) ?? Data()
            data.append(try JSONSerialization.data(withJSONObject: record, options: [.sortedKeys]))
            data.append(10)
            try data.write(to: url, options: .atomic)
        }
        while let line = readLine(), let packet = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? Packet {
            guard let id = packet["id"] else { continue }
            guard let method = packet["method"] as? String else {
                if let requestID = id as? String, requestID.hasPrefix("fixture-mcp-") {
                    try appendRecord(packet, to: mcpRepliesURL)
                    if requestID == "fixture-mcp-verification" {
                        let turn: Packet = ["id": mcpTurn, "status": "completed", "items": []]
                        try emit(["method": "turn/completed", "params": ["threadId": newThread["id"] as? String ?? "", "turn": turn]])
                    }
                    continue
                }
                if String(describing: id) == "fixture-user-input" {
                    try appendRecord(packet, to: userInputResponseURL)
                    let completed: Packet = ["method": "turn/completed",
                                             "params": ["threadId": "21234567-89ab-4cde-8fab-0123456789ab",
                                                         "turn": ["id": "fixture-turn-user-input",
                                                                  "status": "completed", "items": []]]]
                    var encodedCompletion = try JSONSerialization.data(withJSONObject: completed)
                    encodedCompletion.append(10)
                    FileHandle.standardOutput.write(encodedCompletion)
                }
                continue
            }
            let params = packet["params"] as? Packet ?? [:]
            var result: Packet = [:]
            var rpcError: Packet?
            switch method {
            case "initialize":
                let capabilities = params["capabilities"] as? Packet
                experimentalAPINegotiated = capabilities?["experimentalApi"] as? Bool == true
                if !experimentalAPINegotiated {
                    rpcError = ["code": -32602, "message": "Invalid params"]
                } else {
                    result = [
                        "userAgent": "codex-cli 0.177.3",
                        "codexHome": ProcessInfo.processInfo.environment["CODEX_HOME"] ?? project.path,
                        "platformFamily": "unix",
                        "platformOs": "macos"
                    ]
                }
            case "thread/list": result["data"] = [thread, worktreeThread]
            case "thread/name/set", "thread/read", "thread/turns/list", "thread/items/list", "thread/unsubscribe": break
            case "thread/archive", "thread/delete":
                guard let threadID = params["threadId"] as? String, !threadID.isEmpty else {
                    rpcError = ["code": -32602, "message": "Invalid params"]
                    break
                }
                try appendRecord(["method": method, "params": params], to: threadLifecycleRequestsURL)
            case "thread/start", "thread/resume":
                let record: Packet
                if method == "thread/start" {
                    let startCount = (try? String(contentsOf: threadStartCountURL, encoding: .utf8))
                        .flatMap(Int.init) ?? 0
                    let nextCount = startCount + 1
                    try String(nextCount).write(to: threadStartCountURL, atomically: true, encoding: .utf8)
                    record = nextCount == 1 ? newThread : secondNewThread
                } else {
                    record = thread
                }
                result = [
                    "thread": record,
                    "model": "fixture-model",
                    "modelProvider": "fixture-provider",
                    "reasoningEffort": "medium",
                    "serviceTier": "priority",
                    "activePermissionProfile": ["id": "fixture-profile"],
                    "approvalPolicy": "on-request",
                    "sandbox": "workspace-write",
                    "sandboxPolicy": ["type": "workspaceWrite"],
                    "collaborationMode": ["mode": "default", "settings": ["model": "fixture-model"]]
                ]
            case "modelProvider/list":
                result = ["canChangeDefault": true, "defaultProviderId": "fixture-provider", "data": []]
            case "model/list":
                result["data"] = [
                    [
                        "model": "fixture-model-2",
                        "displayName": "Fixture Model",
                        "description": "Fixture model for the composer test",
                        "hidden": false,
                        "supportedReasoningEfforts": [
                            ["reasoningEffort": "low", "description": "Fast response"],
                            ["reasoningEffort": "medium", "description": "Balanced response"],
                            ["reasoningEffort": "high", "description": "Deeper reasoning"],
                            ["reasoningEffort": "xhigh", "description": "Highest standard reasoning"],
                            ["reasoningEffort": "max", "description": "Maximum reasoning"],
                            ["reasoningEffort": "ultra", "description": "Ultra reasoning"]
                        ],
                        "defaultReasoningEffort": "low",
                        "serviceTiers": [["id": "priority", "name": "Priority", "description": "Prioritized processing"]]
                    ],
                    [
                        "model": "fixture-model",
                        "displayName": "Fixture Current",
                        "description": "Current model for Plan mode checks",
                        "hidden": false,
                        "supportedReasoningEfforts": [
                            ["reasoningEffort": "medium", "description": "Balanced"],
                            ["reasoningEffort": "low", "description": "Fast response"]
                        ],
                        "defaultReasoningEffort": "medium",
                        "serviceTiers": []
                    ]
                ]
            case "permissionProfile/list":
                result["data"] = [["id": "fixture-profile", "allowed": true, "description": "Fixture profile"]]
            case "collaborationMode/list":
                result["data"] = [["mode": "default", "name": "Default", "description": "Standard execution"],
                                    ["mode": "plan", "name": "Plan", "description": "Plan before execution"]]
            case "mcpServerStatus/list":
                try appendRecord(["method": method, "params": params], to: mcpRequestsURL)
                result = [
                    "data": [
                        ["name": "secure", "environmentId": "fixture-env",
                         "authStatus": mcpLoggedIn ? "oAuth" : "notLoggedIn",
                         "runtimeStatus": mcpLoggedIn ? "connected" : "authenticationRequired",
                         "tools": [:], "resources": []],
                        ["name": "docs", "authStatus": "oAuth", "runtimeStatus": "connected",
                         "tools": ["search": ["description": "Search the documentation"]], "resources": []]
                    ],
                    "nextCursor": NSNull()
                ]
            case "mcpServer/oauth/login":
                guard params["name"] as? String == "secure",
                      params["threadId"] as? String == newThread["id"] as? String,
                      params["environmentId"] as? String == "fixture-env" else {
                    rpcError = ["code": -32602, "message": "Invalid MCP login parameters"]
                    break
                }
                try appendRecord(["method": method, "params": params], to: mcpRequestsURL)
                mcpLoggedIn = true
                result = ["authorizationUrl": "https://example.test/oauth", "loginId": "fixture-login"]
            case "config/batchWrite":
                guard let edits = params["edits"] as? [[String: Any]], !edits.isEmpty,
                      edits.allSatisfy({ $0["keyPath"] is String && $0["mergeStrategy"] as? String == "replace" && $0.keys.contains("value") }) else {
                    rpcError = ["code": -32602, "message": "Invalid params"]
                    break
                }
                try appendRecord(["method": method, "params": params], to: configRequestURL)
            case "turn/start":
                try appendRecord(["method": method, "params": params], to: userInputTurnRequestURL)
                let turnID = FileManager.default.fileExists(atPath: mcpTriggerURL.path) ? mcpTurn : "fixture-turn-user-input"
                result = ["turn": ["id": turnID, "status": "inProgress"]]
            case "userVerification/verify":
                guard params as? [String: String] == ["title": "Verify identity", "description": "Fixture prompt", "challenge": "YWJj"] else {
                    rpcError = ["code": -32602, "message": "Invalid params"]
                    break
                }
                result = ["proof": ["credentialId": "fixture-credential", "signature": "fixture-signature"]]
            case "thread/settings/update":
                guard experimentalAPINegotiated else {
                    rpcError = ["code": -32601, "message": "Method not found"]
                    break
                }
                guard validSettingsParams(params) else {
                    rpcError = ["code": -32602, "message": "Invalid params"]
                    break
                }
                try appendRecord(["method": method, "params": params], to: settingsRequestURL)
            case "experimentalFeature/list":
                result = ["data": [
                    ["name": "feature-a", "displayName": "Feature A", "description": "First fixture feature",
                     "stage": "beta", "enabled": false],
                    ["name": "feature-b", "displayName": "Feature B", "description": "Second fixture feature",
                     "stage": "beta", "enabled": false]
                ], "nextCursor": NSNull()]
            case "experimentalFeature/enablement/set":
                guard let enablement = params["enablement"] as? [String: Bool], enablement.count == 1 else {
                    rpcError = ["code": -32602, "message": "Invalid feature enablement"]
                    break
                }
                result = ["enablement": enablement]
                try appendRecord(["method": method, "params": params], to: featureRequestsURL)
            default:
                rpcError = ["code": -32601, "message": "Method not found"]
            }
            if method == "thread/resume", rpcError == nil {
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
            if let rpcError {
                try appendRecord(["method": method, "code": rpcError["code"] ?? 0], to: rpcErrorsURL)
            }
            var response: Packet = ["id": id]
            if let rpcError {
                response["error"] = rpcError
            } else {
                response["result"] = result
            }
            var answer = try JSONSerialization.data(withJSONObject: response)
            answer.append(10)
            FileHandle.standardOutput.write(answer)
            if method == "mcpServer/oauth/login", rpcError == nil {
                try emit(["method": "mcpServer/oauthLogin/completed",
                          "params": ["name": "secure", "threadId": params["threadId"] ?? NSNull(),
                                     "loginId": "fixture-login", "success": true]])
            } else if method == "turn/start", FileManager.default.fileExists(atPath: mcpTriggerURL.path) {
                try emitMcpRequests(params["threadId"] as? String ?? "")
            } else if method == "turn/start", FileManager.default.fileExists(atPath: userInputTriggerURL.path) {
                let request: Packet = [
                    "id": "fixture-user-input",
                    "method": "item/tool/requestUserInput",
                    "params": [
                        "threadId": newThread["id"] as? String ?? "",
                        "turnId": "fixture-turn-user-input",
                        "itemId": "fixture-user-input-item",
                        "isBlocking": true,
                        "questions": [
                            ["id": "environment", "header": "Target", "question": "Choose an environment",
                             "isOther": false, "isSecret": false,
                             "options": [["label": "Preview", "description": "Temporary environment"],
                                         ["label": "Production", "description": "Live environment"]]],
                            ["id": "token", "header": "Credential", "question": "Enter the token",
                             "isOther": false, "isSecret": true, "options": []]
                        ]
                    ]
                ]
                var encodedRequest = try JSONSerialization.data(withJSONObject: request)
                encodedRequest.append(10)
                FileHandle.standardOutput.write(encodedRequest)
            }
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
        // The helper symlink also receives file-inspector commands. Never
        // treat the command name as a directory for another UI test run.
        if CommandLine.arguments.dropFirst().dropFirst().first == "--project" {
            switch CommandLine.arguments[1] {
            case "codex": try serveProject()
            case "git-status": break
            case "git-summary": print("0 0 0")
            default: exit(2)
            }
            return
        }
        let modelArgs = CodexTUICommandCatalog.parse("/MODEL --reasoning=high --speed=priority")
        guard modelArgs == CodexTUICommandCatalog.ParsedCommand(name: "model", arguments: "--reasoning=high --speed=priority", normalizedName: "model", isKnown: true),
              CodexTUICommandCatalog.parse("/clean")?.normalizedName == "stop",
              CodexTUICommandCatalog.parse("/remote")?.normalizedName == "rc",
              CodexTUICommandCatalog.parse("/priority")?.isKnown == false,
              CodexTUICommandCatalog.parse("/not-a-command")?.isKnown == false,
              ComposerCatalog.commands.count == 60 else {
            throw Failure(description: "Codex CLI slash command parsing and release catalog must match 0.177.4")
        }
        print("PASS Codex CLI 0.177.4 slash commands parse arguments, aliases and all 60 popup entries")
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
