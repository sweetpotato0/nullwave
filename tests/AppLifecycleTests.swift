import AppKit
import SwiftUI

@MainActor
private struct LifecycleDraftProbe: NSViewRepresentable {
    @Binding var draft: String
    let capture: (Binding<String>) -> Void

    func makeNSView(context: Context) -> NSView {
        capture($draft)
        return NSView()
    }

    func updateNSView(_ nsView: NSView, context: Context) { capture($draft) }
}

@MainActor
private struct LifecycleDraftView: View {
    @State private var draft = "未发送草稿"
    let capture: (Binding<String>) -> Void

    var body: some View {
        TextField("草稿", text: $draft)
            .background(LifecycleDraftProbe(draft: $draft, capture: capture))
    }
}

@MainActor
private final class LifecycleForwardedDelegate: NSObject, NSWindowDelegate {
    var didClose = false
    var zoomRequests = 0

    func windowWillClose(_ notification: Notification) { didClose = true }

    func windowShouldZoom(_ window: NSWindow, toFrame newFrame: NSRect) -> Bool {
        zoomRequests += 1
        return false
    }
}

@main @MainActor
enum AppLifecycleTests {
    private typealias Packet = [String: Any]
    private struct Failure: Error, CustomStringConvertible { let description: String }
    private enum QuitAction { case continueRunning, quit, escape, enter }

    static func main() {
        setbuf(stdout, nil)
        if CommandLine.arguments.dropFirst().first == "codex" {
            do { try serveBackend() }
            catch { exit(EXIT_FAILURE) }
            return
        }
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        Task { @MainActor in
            do {
                try await verifyWindowLifecycle()
                try verifyQuitConfirmation()
                try await verifyActiveWorkDetection()
                print("PASS application lifecycle suite")
                exit(EXIT_SUCCESS)
            } catch {
                print("FAIL", error)
                exit(EXIT_FAILURE)
            }
        }
        app.run()
    }

    nonisolated private static func serveBackend() throws {
        let threadID = "lifecycle-" + UUID().uuidString
        var turnID: String?
        func emit(_ packet: Packet) throws {
            var data = try JSONSerialization.data(withJSONObject: packet)
            data.append(10)
            try FileHandle.standardOutput.write(contentsOf: data)
        }
        func event(_ method: String, _ params: Packet) throws {
            try emit(["method": method, "params": params.merging(["threadId": threadID]) { original, _ in original }])
        }
        while let line = readLine(),
              let packet = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? Packet {
            guard let id = packet["id"], let method = packet["method"] as? String else { continue }
            var result: Packet = [:]
            switch method {
            case "thread/list": result = ["data": []]
            case "thread/start":
                result = ["thread": ["id": threadID, "cwd": CommandLine.arguments.last!,
                                     "turns": [], "status": ["type": "idle"]]]
            case "turn/start":
                turnID = UUID().uuidString
                result = ["turn": ["id": turnID!, "status": "inProgress", "items": []]]
            case "turn/interrupt":
                Thread.sleep(forTimeInterval: 0.2)
            default: break
            }
            try emit(["id": id, "result": result])
            if method == "turn/start", let turnID {
                try event("turn/started", ["turn": ["id": turnID, "status": "inProgress"]])
            } else if method == "turn/interrupt", let activeTurn = turnID {
                try event("turn/completed", ["turn": ["id": activeTurn, "status": "interrupted", "items": []]])
                turnID = nil
            }
        }
    }

    private static func require(_ condition: Bool, _ message: String) throws {
        guard condition else { throw Failure(description: message) }
    }

    private static func wait(_ message: String, until ready: () -> Bool) async throws {
        let deadline = ProcessInfo.processInfo.systemUptime + 5
        while !ready() {
            guard ProcessInfo.processInfo.systemUptime < deadline else { throw Failure(description: message) }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
    }

    private static func verifyWindowLifecycle() async throws {
        let appDelegate = AppDelegate()
        try require(!appDelegate.applicationShouldTerminateAfterLastWindowClosed(NSApp),
                    "Closing the last window must keep the application running")

        var draft: Binding<String>?
        let host = NSHostingView(rootView: LifecycleDraftView { draft = $0 })
        let window = NSWindow(contentRect: NSRect(x: 20, y: 30, width: 640, height: 400),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable],
                              backing: .buffered, defer: false)
        let forwarded = LifecycleForwardedDelegate()
        let stationDelegate = StationWindowDelegate(forwarding: forwarded)
        window.identifier = NSUserInterfaceItemIdentifier(WorkbenchApp.stationWindowID)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.delegate = stationDelegate
        window.orderFront(nil)
        defer {
            window.delegate = nil
            window.close()
        }
        try await wait("The draft view did not initialize") { draft != nil }
        draft?.wrappedValue = "保留未发送内容"

        let shouldZoom = window.delegate?.windowShouldZoom?(window, toFrame: window.frame)
        try require(shouldZoom == false && forwarded.zoomRequests == 1,
                    "The station delegate must forward existing window callbacks")

        window.performClose(nil)
        try require(!window.isVisible && !forwarded.didClose,
                    "The standard close action must hide the station without closing it")
        try require(window.contentView === host && draft?.wrappedValue == "保留未发送内容",
                    "Closing the station must preserve its view and unsent draft")
        _ = appDelegate.applicationShouldHandleReopen(NSApp, hasVisibleWindows: false)
        try await wait("Dock reopen did not restore the hidden station") { window.isVisible }
        try require(window.contentView === host && draft?.wrappedValue == "保留未发送内容",
                    "Dock reopen must preserve the same station and draft")

        guard let closeButton = window.standardWindowButton(.closeButton) else {
            throw Failure(description: "The station has no standard close button")
        }
        closeButton.performClick(nil)
        try require(!window.isVisible && !forwarded.didClose,
                    "The red close button must hide the station without closing it")
        _ = appDelegate.applicationShouldHandleReopen(NSApp, hasVisibleWindows: false)
        try await wait("The station could not reopen after the red close button") { window.isVisible }
        window.miniaturize(nil)
        try await wait("The station did not minimize") { window.isMiniaturized }
        _ = appDelegate.applicationShouldHandleReopen(NSApp, hasVisibleWindows: false)
        try await wait("Dock reopen did not restore the minimized station") {
            window.isVisible && !window.isMiniaturized
        }
        print("PASS close action, close button, preserved draft, forwarded callbacks and Dock reopen")
    }

    private static func allSubviews(of view: NSView) -> [NSView] {
        [view] + view.subviews.flatMap { allSubviews(of: $0) }
    }

    private static func requestQuit(_ delegate: AppDelegate, action: QuitAction,
                                    repeatRequest: Bool = false) throws -> NSApplication.TerminateReply {
        var failure: Failure?
        var submitted = false
        var makingRepeatedRequest = false
        let deadline = ProcessInfo.processInfo.systemUptime + 5
        let timer = Timer(timeInterval: 0.02, repeats: true) { _ in
            MainActor.assumeIsolated {
                guard ProcessInfo.processInfo.systemUptime < deadline else {
                    failure = Failure(description: "The quit confirmation did not finish for \(action)")
                    NSApp.abortModal()
                    return
                }
                if makingRepeatedRequest {
                    failure = Failure(description: "A repeated quit request opened another confirmation")
                    NSApp.abortModal()
                    return
                }
                guard !submitted, let modal = NSApp.modalWindow, let content = modal.contentView else { return }
                let views = allSubviews(of: content)
                guard views.compactMap({ $0 as? NSTextField }).contains(where: { $0.stringValue == "仍有会话正在执行" }),
                      let continueButton = views.compactMap({ $0 as? NSButton }).first(where: { $0.title == "继续运行" }),
                      let quitButton = views.compactMap({ $0 as? NSButton }).first(where: { $0.title == "退出" }) else {
                    failure = Failure(description: "The quit confirmation is missing its message or actions")
                    NSApp.abortModal()
                    return
                }
                if repeatRequest {
                    makingRepeatedRequest = true
                    let nestedReply = delegate.applicationShouldTerminate(NSApp)
                    makingRepeatedRequest = false
                    if nestedReply != .terminateCancel {
                        failure = Failure(description: "A repeated quit request must remain cancelled while confirming")
                    }
                }
                submitted = true
                switch action {
                case .continueRunning: continueButton.performClick(nil)
                case .quit: quitButton.performClick(nil)
                case .escape, .enter:
                    let character = action == .escape ? "\u{1b}" : "\r"
                    let code: UInt16 = action == .escape ? 53 : 36
                    guard let event = NSEvent.keyEvent(with: .keyDown, location: .zero,
                        modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                        windowNumber: modal.windowNumber, context: nil, characters: character,
                        charactersIgnoringModifiers: character, isARepeat: false, keyCode: code) else {
                        failure = Failure(description: "Unable to create confirmation keyboard event")
                        NSApp.abortModal()
                        return
                    }
                    NSApp.postEvent(event, atStart: false)
                }
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        RunLoop.main.add(timer, forMode: .modalPanel)
        defer { timer.invalidate() }
        let reply = delegate.applicationShouldTerminate(NSApp)
        if let failure { throw failure }
        try require(submitted, "Executing work must show a quit confirmation")
        return reply
    }

    private static func verifyQuitConfirmation() throws {
        let delegate = AppDelegate()
        try require(delegate.applicationShouldTerminate(NSApp) == .terminateNow,
                    "An idle application must quit without a confirmation")
        delegate.hasActiveWork = { true }
        try require(try requestQuit(delegate, action: .continueRunning, repeatRequest: true) == .terminateCancel,
                    "Continue running must cancel quitting")
        try require(try requestQuit(delegate, action: .escape) == .terminateCancel,
                    "Escape must cancel quitting")
        try require(try requestQuit(delegate, action: .enter) == .terminateCancel,
                    "Return must default to continuing active work")
        try require(try requestQuit(delegate, action: .quit) == .terminateNow,
                    "Explicitly confirming quit must allow termination")
        delegate.hasActiveWork = { false }
        try require(delegate.applicationShouldTerminate(NSApp) == .terminateNow,
                    "Finishing work must restore direct quitting")
        print("PASS idle quit, active-work confirmation, cancel, Escape, Return, repeated quit and explicit quit")
    }

    private static func verifyActiveWorkDetection() async throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent("lifecycle-models-" + UUID().uuidString)
        let firstProject = root.appendingPathComponent("first-project", isDirectory: true)
        let secondProject = root.appendingPathComponent("second-project", isDirectory: true)
        try fm.createDirectory(at: firstProject, withIntermediateDirectories: true)
        try fm.createDirectory(at: secondProject, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }

        let backend = Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/workbench-core")
        guard let executable = Bundle.main.executableURL else {
            throw Failure(description: "The lifecycle fixture has no executable")
        }
        try fm.createSymbolicLink(at: backend, withDestinationURL: executable)
        defer { try? fm.removeItem(at: backend) }

        let script = root.appendingPathComponent("claude-fixture")
        let source = """
        #!/bin/sh
        trap 'exit 0' INT TERM
        IFS= read -r prompt || exit 1
        printf '%s\\n' '{"type":"control_request","request_id":"lifecycle-approval","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{}}}'
        IFS= read -r reply || exit 2
        while [ ! -f finish ]; do sleep 0.02; done
        printf '%s\\n' '{"type":"result","subtype":"success","result":"done"}'
        while [ ! -f exit ]; do sleep 0.02; done
        """
        try source.write(to: script, atomically: true, encoding: .utf8)
        try fm.setAttributes([.posixPermissions: 0o700], ofItemAtPath: script.path)
        let previousClaude = ProcessInfo.processInfo.environment["WORKBENCH_CLAUDE_BIN"]
        setenv("WORKBENCH_CLAUDE_BIN", script.path, 1)
        defer {
            if let previousClaude { setenv("WORKBENCH_CLAUDE_BIN", previousClaude, 1) }
            else { unsetenv("WORKBENCH_CLAUDE_BIN") }
        }

        let defaults = UserDefaults.standard
        let previousRestore = defaults.object(forKey: "oneRestore")
        let previousTasks = defaults.object(forKey: ScheduledTaskPersistence.saveKey)
        let previousDataDirectory = defaults.object(forKey: AppDataDirectory.preferenceKey)
        let testDataDirectory = root.appendingPathComponent("application-data", isDirectory: true)
        defaults.set(testDataDirectory.path, forKey: AppDataDirectory.preferenceKey)
        defaults.set(false, forKey: "oneRestore")
        defaults.removeObject(forKey: ScheduledTaskPersistence.saveKey)
        defer {
            defaults.set(previousRestore, forKey: "oneRestore")
            defaults.set(previousTasks, forKey: ScheduledTaskPersistence.saveKey)
            defaults.set(previousDataDirectory, forKey: AppDataDirectory.preferenceKey)
            try? fm.removeItem(at: testDataDirectory)
        }
        let shared = SharedWorkbenchState()
        defer {
            shared.scheduledTasks.shutdown()
            for workspace in shared.shelf.projects {
                workspace.closeForArchiving()
                workspace.browser.close(force: true)
            }
        }
        shared.shelf.open(firstProject)
        let first = shared.shelf.current
        shared.shelf.open(secondProject)
        let second = shared.shelf.current
        try require(first !== second && !shared.hasActiveWork,
                    "Idle projects must not count as executing work")

        let task = ScheduledTask(projectPath: firstProject.path, name: "阶段测试", prompt: "run",
                                 agent: .claude, notification: .never)
        guard let slot = first.scheduledTaskSlot(for: task), let claude = slot.claude else {
            throw Failure(description: "Could not create a Claude lifecycle fixture")
        }
        try require(claude.phase == .ready && !first.hasExecutingSessions,
                    "A ready conversation must not count as executing work")
        claude.send("run")
        try require(claude.phase == .running && first.hasExecutingSessions && shared.hasActiveWork,
                    "Running conversations must count across all projects")
        try await wait("The lifecycle fixture did not request approval") { claude.phase == .waiting }
        try require(shared.shelf.sessionStatusCounts.needsAttention == 1
                    && shared.shelf.sessionStatusCounts.actionable == 1,
                    "A conversation waiting for approval must produce an actionable session indicator")
        try require(shared.shelf.current === second && first.hasExecutingSessions && shared.hasActiveWork,
                    "An inactive project's approval wait must prevent silent quitting")
        let delegate = AppDelegate()
        delegate.hasActiveWork = { shared.hasActiveWork }
        delegate.sessionStatusProvider = { shared.shelf.sessionStatusCounts }
        try require(try requestQuit(delegate, action: .continueRunning) == .terminateCancel,
                    "A real background conversation must show the quit confirmation")
        claude.respondToApproval(allow: true, id: "lifecycle-approval")
        try require(claude.phase == .running && shared.hasActiveWork,
                    "Resolving approval must keep the executing conversation active")
        try require(shared.shelf.sessionStatusCounts.needsAttention == 0,
                    "Resolving approval must clear the pending-action indicator")
        try Data().write(to: firstProject.appendingPathComponent("finish"))
        try await wait("The lifecycle fixture did not finish its turn") { claude.phase == .ready }
        try require(claude.isRunning && !first.hasExecutingSessions && !shared.hasActiveWork,
                    "A finished turn with a live process must permit direct quitting")
        try require(shared.shelf.sessionStatusCounts.unreadCompleted == 1
                    && shared.shelf.sessionStatusCounts.actionable == 1,
                    "A newly completed background session must raise one actionable badge")
        delegate.refreshSessionStatus()
        try await wait("The Dock badge did not show the new completed session") {
            NSApp.dockTile.badgeLabel == "1"
        }
        shared.shelf.markCompletionSeen(slot, in: first)
        try require(shared.shelf.sessionStatusCounts.unreadCompleted == 0
                    && shared.shelf.sessionStatusCounts.actionable == 0,
                    "Opening the completed session must clear its unread badge")
        delegate.refreshSessionStatus()
        try await wait("The Dock badge remained after the completed session was opened") {
            NSApp.dockTile.badgeLabel == nil
        }
        try require(delegate.applicationShouldTerminate(NSApp) == .terminateNow,
                    "Completed background work must remove the quit confirmation")
        try Data().write(to: firstProject.appendingPathComponent("exit"))
        try await wait("The lifecycle fixture process did not exit") { !claude.isRunning }
        first.requestClose(slot.id)

        first.newThread()
        guard let native = first.selectedSlot else {
            throw Failure(description: "Could not create a native lifecycle fixture")
        }
        try await wait("The native lifecycle fixture did not connect") { native.session.canSend }
        native.session.send("hold until interrupted")
        try await wait("The native lifecycle fixture did not start") { native.session.canSteer }
        first.requestClose(native.id)
        try require(!first.slots.contains(where: { $0.id == native.id })
                    && first.hasExecutingSessions && shared.hasActiveWork,
                    "A removed conversation awaiting interruption must still count as active")
        try await wait("The retired conversation remained active after interruption") { !first.hasExecutingSessions }
        try require(!shared.hasActiveWork, "A released retired conversation must stop preventing quitting")
        try verifyQueuedTasks(shared, project: secondProject)
        print("PASS ready, running, waiting, background projects, completed live process, retired conversation and queued task detection")
    }

    private static func verifyQueuedTasks(_ shared: SharedWorkbenchState, project: URL) throws {
        let tasks = (1...3).map {
            ScheduledTask(projectPath: project.path, name: "排队测试 \($0)", prompt: "run",
                          notification: .never)
        }
        for task in tasks {
            try require(shared.scheduledTasks.save(task), "Could not save a scheduled lifecycle fixture")
            shared.scheduledTasks.runNow(task.id)
        }
        try require(shared.scheduledTasks.hasActiveExecutions && shared.hasActiveWork,
                    "Connecting and queued scheduled tasks must prevent silent quitting")
        try require(shared.shelf.projects.allSatisfy { !$0.hasExecutingSessions },
                    "Queued task detection must work before any conversation is executing")
        let slots = shared.shelf.projects.flatMap(\.slots)
        try require(tasks.allSatisfy { shared.scheduledTasks.isRunning($0.id) }
                    && slots.filter { $0.scheduledTaskID != nil }.count == 2
                    && !slots.contains(where: { $0.scheduledTaskID == tasks[2].id }),
                    "The third scheduled task must count while waiting for an execution slot")
        shared.scheduledTasks.shutdown()
        try require(!shared.scheduledTasks.hasActiveExecutions && !shared.hasActiveWork,
                    "Stopping queued executions must clear the active-work check")
    }
}
