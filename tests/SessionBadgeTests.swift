import AppKit
import SwiftUI

@MainActor private struct BadgeTestWindow: View {
    @ObservedObject var workspace: Workspace
    let actions: SessionBadgeActions

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Spacer()
                if let slot = workspace.selectedSlot { WorkspaceSessionBadge(slot: slot, actions: actions) }
                Spacer()
            }.frame(height: 49)
            Color.black
        }
        .oneUsageOverlay(enabled: true)
        .environment(\.accessibilityEnabled, true)
    }
}

/// Invoked as workbench-core by the temporary app bundle, or directly as the test runner.
@main @MainActor enum SessionBadgeTests {
    private struct Failure: Error, CustomStringConvertible { let description: String }

    private static func verifyOutputRate() {
        var tracker = OutputTPSTracker()
        let start = Date(timeIntervalSince1970: 100)
        tracker.begin(at: start)
        _ = tracker.record(String(repeating: "a", count: 40), at: start.addingTimeInterval(2))
        precondition(abs(tracker.rate(at: start.addingTimeInterval(2)) - 5) < 0.001,
                       "Estimated output rate must use the full turn duration")
        tracker.finish(at: start.addingTimeInterval(10), accurateTokenCount: 30)
        precondition(abs(tracker.rate(at: start.addingTimeInterval(20)) - 3) < 0.001,
                       "Completed turns must retain their final average rate")
        precondition(!tracker.estimated, "Reported output tokens must replace the text estimate")

        tracker.begin(at: start.addingTimeInterval(20))
        _ = tracker.record("你好", at: start.addingTimeInterval(22))
        precondition(abs(tracker.rate(at: start.addingTimeInterval(22)) - 1) < 0.001,
                       "A new turn must reset the previous turn's rate")
        precondition(tracker.estimated, "Text-only sources must be marked as estimated")
    }

    private static func verifyTranscriptTokens() async {
        let index = TranscriptTokenIndex()
        var rows = [SessionMessage(id: "1", role: "user", text: "ab"),
                    SessionMessage(id: "2", role: "assistant", text: "cd")]
        await index.refresh(rows)
        precondition(index.total == 2, "Round each message independently")
        let revision = index.revision
        for delta in ["e", "f", "中\u{200b}", "🌊\u{0}", " e\u{301}"] {
            rows[1].text += delta
            index.invalidate(from: 1, delta: delta)
            let reference = rows.reduce(0) { sum, message in
                let estimate = message.text.unicodeScalars.reduce(0.0) { count, scalar in
                    count + (CharacterSet.whitespacesAndNewlines.contains(scalar) ? 0 : scalar.isASCII ? 0.25 : 1)
                }
                return sum + Int(estimate.rounded())
            }
            precondition(index.total == reference && index.revision == revision, "Count only the new delta")
        }
        rows[1].text = "a"
        index.invalidate(from: 1)
        await index.refresh(rows)
        precondition(index.total == 1)
        rows.removeLast()
        index.invalidate(from: 1)
        await index.refresh(rows)
        precondition(index.total == 1)
        index.invalidate(from: 0)
        let cancelled = Task { await index.refresh(rows) }
        cancelled.cancel()
        await cancelled.value
        precondition(index.total == nil, "A cancelled snapshot cannot publish")
        await index.refresh([])
        precondition(index.total == 0)
        let reported = SessionBadgeMetrics(total: 50).withTokenFallback(1)
        precondition(reported.total == 50 && !reported.totalIsEstimated)
        print("PASS Rust token estimates, streamed fractions, replacement, cancellation and reported usage")
    }

    nonisolated private static func serveCodex() throws {
        typealias Packet = [String: Any]
        let project = CommandLine.arguments.last!
        let thread: Packet = ["id": "badge-thread", "name": "Badge fixture", "cwd": project,
                              "model": "codex-badge-model", "turns": [], "status": ["type": "idle"]]
        func emit(_ packet: Packet) throws {
            var data = try JSONSerialization.data(withJSONObject: packet)
            data.append(10)
            FileHandle.standardOutput.write(data)
        }
        var turns = 0
        while let line = readLine(), let packet = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? Packet {
            guard let method = packet["method"] as? String, let id = packet["id"] else { continue }
            var result: Packet = [:]
            switch method {
            case "thread/list": result["data"] = [thread]
            case "thread/start", "thread/resume", "thread/read":
                result = ["thread": thread, "model": "codex-badge-model", "reasoningEffort": "high"]
            case "turn/start":
                turns += 1
                result = ["turn": ["id": "badge-turn-\(turns)"]]
            default: break
            }
            try emit(["id": id, "result": result])
            if method == "turn/start" {
                let initial = ["totalTokens": 765, "inputTokens": 700, "outputTokens": 65, "cachedInputTokens": 50]
                let compacted = ["totalTokens": 150, "inputTokens": 130, "outputTokens": 20, "cachedInputTokens": 0]
                let cumulative = turns == 1 ? initial : initial.merging(compacted, uniquingKeysWith: +)
                try emit(["method": "thread/tokenUsage/updated", "params": ["threadId": "badge-thread",
                          "tokenUsage": ["total": cumulative, "last": turns == 1 ? initial : compacted, "modelContextWindow": 1000]]])
                try emit(["method": "turn/completed", "params": ["threadId": "badge-thread", "turn":
                          ["id": "badge-turn-\(turns)", "status": "completed", "items": []] as Packet]])
            }
        }
    }

    private static func wait(_ condition: String, until ready: () -> Bool) async throws {
        let deadline = ProcessInfo.processInfo.systemUptime + 5
        while !ready() {
            if ProcessInfo.processInfo.systemUptime >= deadline { throw Failure(description: condition) }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
    }

    // SwiftUI's native accessibility nodes expose the AppKit selectors through Objective-C
    // without adopting NSAccessibilityProtocol. Reading the window's own tree needs no AX permission.
    private struct Element {
        let object: NSObject
        func attribute<T>(_ name: String) -> T? {
            guard object.responds(to: NSSelectorFromString(name)) else { return nil }
            return object.value(forKey: name) as? T
        }
        var id: String { attribute("accessibilityIdentifier") ?? "" }
        var text: String {
            ["accessibilityLabel", "accessibilityTitle", "accessibilityValue", "accessibilityValueDescription"].compactMap {
                if let plain: String = attribute($0) { return plain }
                return (attribute($0) as NSAttributedString?)?.string
            }
                .joined(separator: " ")
        }
        var frame: CGRect { (attribute("accessibilityFrame") as NSValue?)?.rectValue ?? .zero }
        @MainActor func click(in window: NSWindow) {
            let rect = frame
            precondition(!rect.isEmpty)
            let point = window.convertPoint(fromScreen: CGPoint(x: rect.midX, y: rect.midY))
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                let event = NSEvent.mouseEvent(with: type, location: point, modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                    context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)!
                NSApp.postEvent(event, atStart: false)
            }
        }
        var tree: [Element] {
            let children: [NSObject] = attribute("accessibilityChildren") ?? []
            return [self] + children.flatMap { Element(object: $0).tree }
        }
    }

    private static func checkWindow(stage: URL) async throws {
        let project = stage.appendingPathComponent("badge-project", isDirectory: true).resolvingSymlinksInPath()
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        let workspace = Workspace()
        var actions: [String] = []
        let host = NSHostingView(rootView: BadgeTestWindow(workspace: workspace, actions: .init(
            onDashboard: { actions.append("dashboard") }, onPrompts: { actions.append("prompts") },
            onHandoff: { actions.append("handoff") })))
        let window = NSWindow(contentRect: .init(x: 20, y: 30, width: 850, height: 540),
                              styleMask: .borderless, backing: .buffered, defer: false)
        window.contentView = host
        window.isReleasedWhenClosed = false
        window.level = .init(rawValue: Int(CGWindowLevelForKey(.desktopWindow)) - 1)
        window.orderBack(nil)
        defer {
            workspace.browser.close()
            for slot in workspace.slots { slot.session.close(); slot.claude?.close(); slot.terminal?.close() }
            window.orderOut(nil)
        }
        func element(_ id: String) -> Element? { Element(object: host).tree.first { $0.id == id } }
        func badge() -> Element? { element("session-status-badge") }
        func card() -> Element? { element("session-status-details") }
        func click(_ element: Element) { element.click(in: window) }
        func openCard(containing title: String) async throws -> Element {
            try await wait("Missing \(title) badge") { badge()?.text.contains(title) == true && card() == nil }
            click(badge()!)
            try await wait("Could not open details for \(title)") { card()?.tree.contains { $0.text.contains(title) } == true }
            return card()!
        }

        workspace.openProject(project)
        try await wait("Project fixture did not initialize") { workspace.canOpenThread }
        workspace.newThread()
        try await wait("Native Codex did not connect") { workspace.session.canSend }
        _ = try await openCard(containing: "codex-badge-model")
        workspace.session.send("Fixture input")
        try await wait("Codex usage did not update while details were open") {
            workspace.session.canSend && badge()?.text.contains("765") == true && badge()?.text.contains("77%") == true
                && badge()?.text.contains("会话 Tokens 765") == true
                && card()?.tree.contains { $0.text.contains("77%") } == true
        }
        workspace.session.send("After compaction")
        try await wait("Context bar must shrink when current context falls, even while cumulative usage increases") {
            badge()?.text.contains("915") == true && badge()?.text.contains("上下文已占用 15%") == true
                && card()?.tree.contains { $0.text.contains("15%") } == true
        }
        print("PASS context usage drops from 77% to 15% while cumulative tokens rise from 765 to 915")
        let native = workspace.selectedID!
        window.setContentSize(.init(width: 440, height: 520))
        try await wait("Card does not fit the narrow window") {
            guard let frame = card()?.frame, !frame.isEmpty else { return false }
            return window.frame.contains(frame)
        }
        click(badge()!)
        try await wait("Clicking the same badge must close its details") { card() == nil }
        print("PASS native Codex opens, updates live, fits a narrow window and dismisses on a second click")

        let claudeID = UUID().uuidString
        let logs = URL(fileURLWithPath: ProcessInfo.processInfo.environment["CLAUDE_CONFIG_DIR"]!, isDirectory: true)
            .appendingPathComponent("projects").appendingPathComponent("badge-fixture")
        try FileManager.default.createDirectory(at: logs, withIntermediateDirectories: true)
        let assistant: [String: Any] = ["type": "assistant", "cwd": project.path, "sessionId": claudeID,
            "uuid": UUID().uuidString, "timestamp": "2026-01-01T00:00:00.000Z",
            "message": ["id": "badge-message", "model": "claude-badge-model", "role": "assistant",
                        "usage": ["input_tokens": 200, "output_tokens": 21, "cache_read_input_tokens": 0,
                                  "cache_creation_input_tokens": 0], "content": [["type": "text", "text": "A fixture"]]]]
        try JSONSerialization.data(withJSONObject: assistant).write(to: logs.appendingPathComponent(claudeID + ".jsonl"))
        let restored = SavedTerminal(id: UUID(), tool: .claude, name: nil, sessionID: claudeID, presentation: .transcript)
        workspace.prepareRestoration(.init(path: project.path, threads: [], selectedThread: nil,
                                           terminals: [restored], selectedTerminal: restored.id), stamp: nil)
        let claude = try await openCard(containing: "claude-badge-model")
        precondition(claude.tree.contains { $0.text.contains("221") })
        print("PASS restored Claude transcript displays its own model and token count")

        for tool in WorkbenchTool.allCases {
            let id = workspace.openTerminal(tool, restoring: true)!
            workspace.selectSlot(id)
            let terminal = workspace.selectedSlot!.terminal!
            let title = tool == .shell ? terminal.shellName : tool.title
            let details = try await openCard(containing: title)
            let labels = details.tree.map(\.text)
            precondition(badge()?.text.contains("上下文已占用") == false, "Unknown context must hide the meter")
            precondition(!labels.contains { $0.contains("badge-model") || $0.contains("915") || $0.contains("221") },
                         "Usage leaked into \(tool.title)")
            if tool == .shell {
                guard labels.contains(where: { $0.contains(terminal.projectURL.path) }) else {
                    throw Failure(description: "Missing Shell directory \(terminal.projectURL.path). Fields \(labels)")
                }
                precondition(!labels.contains { $0.contains("Tokens") || $0.contains("花费") })
                guard let handoff = details.tree.first(where: { $0.text == "交接" }) else { throw Failure(description: "Missing Shell handoff") }
                click(handoff)
                try await wait("Shell handoff did not route and dismiss") { actions == ["handoff"] && card() == nil }
                _ = try await openCard(containing: title)
            }
            terminal.close()
            try await wait("Terminal status did not update while its card was open") {
                badge()?.text.contains(terminal.statusText) == true && card()?.tree.contains { $0.text.contains(terminal.statusText) } == true
            }
            print("PASS \(tool.title) CLI opens, updates and stays isolated from previous sessions")
        }
        workspace.selectSlot(native)
        let again = try await openCard(containing: "codex-badge-model")
        precondition(again.tree.contains { $0.text.contains("915") } && badge()?.text.contains("15%") == true)
        window.makeKey()
        let escape = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)!
        NSApp.postEvent(escape, atStart: false)
        try await wait("Escape did not dismiss session details") { card() == nil }
        print("PASS switching back restores the correct usage and Escape dismisses")
    }

    private static func checkResourcePanel(stage: URL) async throws {
        let shelf = ProjectShelf()
        let project = stage.appendingPathComponent("network-toolbar-project", isDirectory: true)
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        shelf.open(project)
        let workspace = shelf.current
        defer { workspace.browser.close(); workspace.session.close() }
        try await wait("Toolbar project fixture did not initialize") { workspace.canOpenThread }
        workspace.newThread()
        try await wait("Toolbar Codex fixture did not connect") { workspace.session.canSend }
        workspace.session.send("Populate the centered usage badge")
        let top = OneTopBar(shelf: shelf, workspace: workspace, sidebar: true, overviewOpen: false,
                            usageOpen: false,
                            onPrompts: {}, onHandoff: {}, onDashboard: {}, run: { _ in })
        let host = NSHostingView(rootView: VStack(spacing: 0) { top; Color.black }
            .oneUsageOverlay(enabled: true).environment(\.accessibilityEnabled, true))
        let window = NSWindow(contentRect: .init(x: 30, y: 40, width: 800, height: 510),
                              styleMask: [.titled, .miniaturizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.level = .floating
        if #available(macOS 14, *) { NSApp.activate() }
        else { NSApp.activate(ignoringOtherApps: true) }
        window.makeKeyAndOrderFront(nil)
        window.orderFrontRegardless()
        defer { window.close() }

        func element(_ id: String) -> Element? { Element(object: host).tree.first { $0.id == id } }
        func card() -> Element? { element("system-resource-details") }
        func rows() -> [Element] {
            (card()?.tree ?? []).filter { $0.id.hasPrefix("resource-process-") }.sorted { $0.frame.minY > $1.frame.minY }
        }
        func click(_ id: String) throws {
            guard let button = element(id) else { throw Failure(description: "Missing " + id) }
            button.click(in: window)
        }
        func hasNetworkRates(_ text: String) -> Bool {
            ["上传", "下载"].allSatisfy { direction in
                text.range(of: direction + #"\s*[0-9]+(?:[.,][0-9]+)?\s*[KMGTP]?B/s"#, options: .regularExpression) != nil
            }
        }
        try await wait("Closed resource badge must show measured upload and download rates") {
            hasNetworkRates(element("system-resource-badge")?.text ?? "") && card() == nil
                && element("session-status-badge")?.text.contains("765") == true
        }
        for width: CGFloat in [1200, 800] {
            window.setContentSize(.init(width: width, height: 510))
            try await wait("Network badge overlaps the selected session or clips at \(width) pt") {
                guard let status = element("system-resource-badge"), let session = element("session-status-badge") else { return false }
                let bounds = window.convertToScreen(host.convert(host.bounds, to: nil))
                return abs(bounds.width - width) < 1 && !status.frame.isEmpty && !session.frame.isEmpty
                    && bounds.contains(status.frame) && bounds.contains(session.frame)
                    && session.frame.maxX < status.frame.minX && abs(bounds.midX - session.frame.midX) <= 1
                    && hasNetworkRates(status.text) && session.text.contains("codex-badge-model")
            }
            let status = element("system-resource-badge")!
            let session = element("session-status-badge")!
            print("PASS \(Int(width)) pt toolbar, centered session, gap \(Int(status.frame.minX - session.frame.maxX)) pt, \(status.text)")
        }
        try click("system-resource-badge")
        try await wait("Resource panel did not receive ten live processes and bandwidth") {
            rows().count == 10 && rows().first?.text.contains("%") == true
                && element("resource-network-upload")?.text.contains("/s") == true
                && element("resource-network-download")?.text.contains("/s") == true
        }
        try await wait("Missing startup disk usage or thermal readings") {
            element("resource-hardware-disk")?.text.contains("GB") == true
                && element("resource-hardware-temperature").map { !$0.text.contains("测量中") } == true
                && element("resource-hardware-fans").map { !$0.text.contains("测量中") } == true
        }
        for id in ["temperature", "fans", "disk"] {
            print("PASS hardware", element("resource-hardware-" + id)!.text)
        }
        let panel = try requiredFrame(card())
        let anchor = try requiredFrame(element("system-resource-badge"))
        let content = window.convertToScreen(host.convert(host.bounds, to: nil))
        guard content.contains(panel), panel.maxY <= anchor.minY + 1,
              rows().allSatisfy({ panel.contains($0.frame) }),
              element("resource-cpu-history")?.text.contains("%") == true,
              element("resource-memory-history")?.text.contains("GiB") == true else {
            throw Failure(description: "Resource panel, rows, anchor or live curves missing at 800 × 510")
        }
        func values(byMemory: Bool) -> [Double] {
            rows().compactMap { row in
                let fields = row.text.components(separatedBy: byMemory ? "内存 " : "CPU ")
                guard fields.count == 2, let token = fields.last else { return nil }
                if !byMemory { return Double(token.prefix(while: { $0 != "%" })) }
                let memory = token.split(separator: " ")
                guard memory.count >= 2, let value = Double(memory[0]) else { return nil }
                let scale: [String: Double] = ["B": 1, "KiB": 1024, "MiB": 1_048_576, "GiB": 1_073_741_824]
                return scale[String(memory[1])].map { value * $0 }
            }
        }
        func sortedRows(byMemory: Bool) -> Bool {
            let numbers = values(byMemory: byMemory)
            return numbers.count == 10 && numbers == numbers.sorted(by: >)
        }
        try await wait("Initial CPU rank is not descending") { sortedRows(byMemory: false) }
        try click("resource-sort-memory")
        try await wait("Memory rank control did not reorder the live rows") {
            element("resource-sort-memory")?.text.contains("降序") == true && sortedRows(byMemory: true)
        }
        try click("resource-sort-cpu")
        try await wait("CPU rank control did not restore descending order") {
            element("resource-sort-cpu")?.text.contains("降序") == true && sortedRows(byMemory: false)
        }
        try click("system-resource-badge")
        try await wait("Second click did not close system resources") { card() == nil }
        let closedAt = Date()
        try await wait("Bandwidth sampling stopped after closing the popover") {
            guard let reading = SystemResourceMeter.shared.latest, reading.timestamp > closedAt,
                  let upload = reading.uploadBytesPerSecond, let download = reading.downloadBytesPerSecond,
                  let status = element("system-resource-badge") else { return false }
            return card() == nil && status.text.contains("上传 " + NetworkRateFormat.string(upload))
                && status.text.contains("下载 " + NetworkRateFormat.string(download))
        }
        try click("system-resource-badge")
        try await wait("Could not reopen system resources") { card() != nil }
        let escape = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
            windowNumber: window.windowNumber, context: nil, characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}",
            isARepeat: false, keyCode: 53)!
        NSApp.postEvent(escape, atStart: false)
        try await wait("Escape did not close system resources") { card() == nil }
        print("PASS real resource button, constrained card with ten visible processes, live system metrics, both rankings, toggle and Escape")

        window.identifier = NSUserInterfaceItemIdentifier(WorkbenchApp.stationWindowID)
        window.miniaturize(nil)
        try await wait("Station did not minimize") { window.isMiniaturized }
        MenuBarNetworkStatus().showResources()
        try await wait("Menu bar action did not restore the station and open its resource panel") {
            !window.isMiniaturized && card() != nil
        }
        print("PASS menu bar action restores the minimized station and opens system resources")
    }

    private static func requiredFrame(_ element: Element?) throws -> CGRect {
        guard let frame = element?.frame, !frame.isEmpty else { throw Failure(description: "Missing accessibility frame") }
        return frame
    }

    static func main() throws {
        verifyOutputRate()
        if CommandLine.arguments.dropFirst().first == "codex" {
            if CommandLine.arguments.last?.hasSuffix("/native-turn-fixture") == true {
                try NativeTurnBadgeTests.serveCodex()
            } else {
                try serveCodex()
            }
            return
        }
        setbuf(stdout, nil)
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        Task { @MainActor in
            do {
                let stage = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
                await verifyTranscriptTokens()
                try TerminalBadgeTests.isolateLaunchers(in: stage)
                try await DashboardIndexBadgeTests.run(in: stage)
                try await SessionAnimationTests.run()
                try await NativeTurnBadgeTests.run()
                try await ClaudeBadgeTests.run()
                try AntigravityBadgeTests.run()
                try await TerminalBadgeTests.run()
                try await checkWindow(stage: stage)
                try await checkResourcePanel(stage: stage)
                exit(0)
            } catch {
                print("FAIL", error)
                exit(1)
            }
        }
        app.run()
    }
}
