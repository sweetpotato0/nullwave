import AppKit
import SwiftUI

/// The controls use the same environment actions as links in a parent transcript.
private struct InspectorTestLinks: View {
    @Environment(\.openChildThread) private var child
    @Environment(\.openURL) private var openURL

    var body: some View {
        VStack {
            ForEach(["Alpha", "Beta"], id: \.self) { name in
                Button(name) { child?(name, "/root/" + name) }.accessibilityIdentifier("open-" + name)
            }
            ForEach(["First.swift#L2", "Second.swift#L3", "First.swift#L8"], id: \.self) { target in
                Button(target) { openURL(URL(string: target)!) }.accessibilityIdentifier("open-" + target)
            }
        }
    }
}

@main @MainActor
enum ConversationInspectorTests {
    typealias Packet = [String: Any]
    struct Failure: Error, CustomStringConvertible { let description: String }

    static func git(_ directory: URL, _ arguments: String...) throws {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/git")
        process.arguments = ["--no-optional-locks", "-C", directory.path] + arguments
        let output = Pipe()
        let errors = Pipe()
        process.standardOutput = output
        process.standardError = errors
        try process.run()
        let result = output.fileHandleForReading.readDataToEndOfFile()
        let problem = errors.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else {
            throw Failure(description: String(decoding: problem.isEmpty ? result : problem, as: UTF8.self))
        }
    }

    /// An isolated app-server provides a distinct transcript for each real reader.
    static func serve(_ command: String) throws {
        guard command == "codex" else {
            if command == "git-summary" { print("0 0 0") }
            return
        }
        while let line = readLine() {
            guard let request = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? Packet,
                  let id = request["id"] else { continue }
            let params = request["params"] as? Packet ?? [:]
            let thread = params["threadId"] as? String ?? "parent"
            let result: Packet
            switch request["method"] as? String {
            case "thread/list": result = ["data": []]
            case "thread/read":
                result = ["thread": ["id": thread, "name": thread, "cwd": CommandLine.arguments.last ?? ""]]
            case "thread/turns/list":
                let item = ["id": "reply", "type": "agentMessage", "text": "Transcript marker for " + thread]
                result = ["data": [["id": "turn", "items": [item]]]]
            default: result = [:]
            }
            var response = try JSONSerialization.data(withJSONObject: ["id": id, "result": result])
            response.append(10)
            try FileHandle.standardOutput.write(contentsOf: response)
        }
    }

    static func nodes(_ root: AnyObject) -> [AnyObject] {
        let children = root.accessibilityChildren?() ?? nil
        return [root] + (children ?? []).flatMap { nodes($0 as AnyObject) }
    }

    static func wait(_ message: String, _ test: () -> Bool) async throws {
        let deadline = ProcessInfo.processInfo.systemUptime + 5
        while !test() {
            if ProcessInfo.processInfo.systemUptime > deadline { throw Failure(description: message) }
            try await Task.sleep(nanoseconds: 25_000_000)
        }
    }

    static func main() throws {
        if let command = CommandLine.arguments.dropFirst().first {
            try serve(command)
            return
        }
        setbuf(stdout, nil)
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        Task { @MainActor in
            do {
                try await runWindowTests()
                print("PASS conversation inspector window suite")
                exit(EXIT_SUCCESS)
            } catch {
                print("FAIL", error)
                exit(EXIT_FAILURE)
            }
        }
        app.run()
    }

    static func runWindowTests() async throws {
        let app = NSApplication.shared
        let project = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: project) }
        for name in ["First", "Second"] {
            try (1...12).map { "// \(name) \($0)" }.joined(separator: "\n")
                .write(to: project.appendingPathComponent(name + ".swift"), atomically: true, encoding: .utf8)
        }
        let worktree = project.deletingLastPathComponent().appendingPathComponent(project.lastPathComponent + "-worktree",
                                                                                  isDirectory: true)
        try git(project, "init", "--initial-branch=main")
        try git(project, "config", "user.name", "Inspector Test")
        try git(project, "config", "user.email", "inspector@example.test")
        try git(project, "add", "First.swift", "Second.swift")
        try git(project, "commit", "-m", "base")
        try git(project, "worktree", "add", "-b", "feature/files", worktree.path)
        defer { try? git(project, "worktree", "remove", "--force", worktree.path) }
        try "worktree file\n".write(to: worktree.appendingPathComponent("outside.txt"), atomically: true,
                                       encoding: .utf8)

        let identities = ConversationTabs(project: project)
        identities.openThread("", path: "/root/named")
        identities.openThread("named-id", path: "/root/named")
        guard identities.items.count == 1 else { throw Failure(description: "Resolved child opened twice") }
        identities.openThread("different-id", path: "/root/named")
        guard identities.items.count == 2 else { throw Failure(description: "Distinct child IDs were merged") }
        for folder in ["Lib", "Tests"] {
            identities.openFile(TranscriptFileLink(url: URL(string: folder + "/Common.swift")!)!)
        }
        let fileIDs = identities.items.suffix(2).map(\.id)
        guard fileIDs == ["file:Lib/Common.swift", "file:Tests/Common.swift"] else {
            throw Failure(description: "Identically named files shared a tab")
        }
        print("PASS late child IDs, distinct same-name children and same-name files")

        let worktreeTabs = ConversationTabs(project: project)
        worktreeTabs.openFile(TranscriptFileLink(fileURL: worktree.appendingPathComponent("outside.txt")))
        try await wait("A file link inside a linked worktree was rejected") {
            worktreeTabs.selected?.root == worktree.standardizedFileURL
                && worktreeTabs.selected?.path == "outside.txt"
        }
        print("PASS opens linked-worktree file references from the conversation")

        let domain = "local.nullwave.tests.inspector." + UUID().uuidString
        let defaults = UserDefaults(suiteName: domain)!
        defer { defaults.removePersistentDomain(forName: domain) }

        let workspace = Workspace()
        workspace.openProject(project)
        defer { workspace.browser.close() }
        try await wait("Fixture app-server did not connect") { workspace.browser.canReadHistory }
        let inspectorState = StationInspectorState()
        let markdownBrowser = FileBrowserState()
        markdownBrowser.selection = "docs/README.md"
        var openedMarkdownLink: TranscriptFileLink?
        let markdownLinks = projectFileOpenURLAction(relativeToDocument: { markdownBrowser.selection }) {
            openedMarkdownLink = $0
        }
        markdownLinks(URL(string: "examples/service")!)
        guard let openedMarkdownLink,
              try openedMarkdownLink.relativePath(in: project) == "docs/examples/service" else {
            throw Failure(description: "A relative Markdown link was not routed to the project file browser")
        }
        print("PASS relative Markdown links route to the project file browser")

        let panel = ConversationInspector(workspace: workspace, files: inspectorState,
                                          onReference: { _ in }, onReferenceRange: { _, _, _ in }) {
            InspectorTestLinks()
        }
        let host = NSHostingView(rootView: panel.defaultAppStorage(defaults).environment(\.accessibilityEnabled, true))
        let window = NSWindow(contentRect: NSRect(x: 80, y: 60, width: 1200, height: 650),
                              styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.makeKeyAndOrderFront(nil)
        app.activate(ignoringOtherApps: true)
        defer { window.close() }

        func identifier(_ node: AnyObject) -> String { node.accessibilityIdentifier?() ?? "" }
        // AppKit's horizontal scroll view exposes individual SwiftUI buttons through AX hit testing.
        func stripControls() -> [AnyObject] {
            guard let panel = nodes(host).first(where: { identifier($0) == "conversation-inspector" }),
                  let frame = panel.accessibilityFrame?() else { return [] }
            var found = Set<String>()
            return stride(from: frame.minX + 2, to: frame.maxX, by: 8).compactMap { x in
                guard let hit = host.accessibilityHitTest(NSPoint(x: x, y: frame.maxY - 16)) as AnyObject? else { return nil }
                let id = identifier(hit)
                return id.hasPrefix("inspector-") && found.insert(id).inserted ? hit : nil
            }
        }
        func find(_ id: String) -> AnyObject? {
            if id.hasPrefix("inspector-") { return stripControls().first { identifier($0) == id } }
            return nodes(host).first { identifier($0) == id }
        }
        func press(_ id: String) async throws {
            try await wait("Missing button \(id)") { find(id) != nil }
            guard find(id)?.accessibilityPerformPress?() == true else { throw Failure(description: "Could not press \(id)") }
            try await Task.sleep(nanoseconds: 25_000_000)
        }
        func tabs() -> [String] { stripControls().map(identifier).filter { $0.hasPrefix("inspector-tab-") } }
        func pressLabel(_ label: String, root: AnyObject) async throws {
            func button() -> AnyObject? {
                nodes(root).first { ($0.accessibilityLabel?() == label || $0.accessibilityTitle?() == label)
                    && $0.accessibilityRole?() == .button }
            }
            try await wait("Missing action " + label) { button() != nil }
            if let native = button() as? NSButton ?? (button() as? NSButtonCell)?.controlView as? NSButton {
                native.performClick(nil)
            } else if button()?.accessibilityPerformPress?() != true {
                throw Failure(description: "Could not press " + label)
            }
        }
        func marker(_ name: String) -> Bool {
            nodes(host).contains { element in
                let value = (element as? NSObject).flatMap { $0.responds(to: NSSelectorFromString("accessibilityValue")) ? $0.value(forKey: "accessibilityValue") as? String : nil }
                let text = value ?? element.accessibilityLabel?() ?? ""
                return text.contains("Transcript marker for " + name)
            }
        }
        func document(_ name: String, _ view: NSView) -> NSTextView? {
            if let text = view as? NSTextView, text.string.hasPrefix("// " + name + " ") { return text }
            return view.subviews.lazy.compactMap { document(name, $0) }.first
        }
        func highlighted(_ name: String, line: Int) -> Bool {
            guard let text = document(name, host), let layout = text.layoutManager else { return false }
            let target = (text.string as NSString).range(of: "// \(name) \(line)")
            return target.location != NSNotFound && layout.temporaryAttribute(.backgroundColor,
                atCharacterIndex: target.location, effectiveRange: nil) != nil
        }
        func divider() -> NSRect { find("conversation-split-divider")?.accessibilityFrame?() ?? .zero }
        func rightWidth() -> CGFloat { window.frame.maxX - divider().maxX }
        let alpha = "inspector-tab-thread:Alpha", beta = "inspector-tab-thread:Beta"
        let first = "inspector-tab-file:First.swift", second = "inspector-tab-file:Second.swift"

        try await press("open-Alpha")
        try await wait("Alpha transcript and divider") { marker("Alpha") && divider().width > 0 }
        let initialWidth = rightWidth()
        guard abs(initialWidth - (host.bounds.width - 8) * 0.45) < 3 else {
            throw Failure(description: "Initial right width \(initialWidth) at \(host.bounds.width)")
        }
        try await press("open-Beta")
        try await wait("Beta transcript") { marker("Beta") && !marker("Alpha") }
        try await press("open-First.swift#L2")
        try await wait("First.swift preview") { find("conversation-file-preview-open") != nil }
        try await press("conversation-file-preview-open")
        try await wait("First.swift line 2") { highlighted("First", line: 2) }
        try await press("open-Second.swift#L3")
        try await wait("Second.swift preview") { find("conversation-file-preview-open") != nil }
        try await press("conversation-file-preview-open")
        try await wait("Second.swift line 3") { highlighted("Second", line: 3) }
        try await press("open-First.swift#L8")
        try await wait("First.swift line 8 preview") { find("conversation-file-preview-open") != nil }
        try await press("conversation-file-preview-open")
        try await wait("First.swift line 8 in existing tab") { highlighted("First", line: 8) }
        try await press("open-Alpha")
        try await wait("Repeated child activates its existing tab") { marker("Alpha") }
        guard tabs() == [alpha, beta, first, second] else { throw Failure(description: "Unexpected tabs \(tabs())") }
        print("PASS two independent child transcripts and two file tabs, stable order, repeated line targets")

        try await press(beta)
        try await wait("Select Beta from the tab bar") { marker("Beta") && !marker("Alpha") }
        try await press("inspector-close-thread:Beta")
        try await wait("Closing Beta returns to Alpha") { marker("Alpha") && tabs() == [alpha, first, second] }

        try await press(second)
        try await pressLabel("编辑文件", root: host)
        try await wait("Second.swift editor") { document("Second", host)?.isEditable == true }
        let editor = document("Second", host)!
        editor.insertText("\n// unsaved sample", replacementRange: NSRange(location: (editor.string as NSString).length, length: 0))
        let tabState = inspectorState.tabs(for: workspace)
        guard case .file(let editedFile, _)? = tabState.selected?.content else { throw Failure(description: "Missing file tab") }
        try await wait("Changed draft") { editedFile.hasUnsavedChanges }
        try await press(first)
        try await press("inspector-close-file:Second.swift")
        try await wait("Discard dialog") { window.attachedSheet != nil }
        try await pressLabel("继续编辑", root: window.attachedSheet!)
        try await wait("Cancel preserves the same draft") {
            window.attachedSheet == nil && editedFile.hasUnsavedChanges && document("Second", host)?.string.contains("unsaved sample") == true
        }
        try await pressLabel("保存", root: host)
        try await wait("Only the edited file was saved") {
            let text = try? String(contentsOf: project.appendingPathComponent("Second.swift"), encoding: .utf8)
            return !editedFile.saving && text?.hasSuffix("// unsaved sample") == true
        }
        print("PASS switching an edited file, cancelling a background tab close and saving the retained draft")

        func dragDivider(by delta: CGFloat) {
            let app = NSApplication.shared
            let start = window.convertPoint(fromScreen: NSPoint(x: divider().midX, y: divider().midY))
            func post(_ type: NSEvent.EventType, _ progress: CGFloat) {
                let event = NSEvent.mouseEvent(with: type, location: NSPoint(x: start.x + delta * progress, y: start.y),
                                               modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime + progress * 0.15,
                                               windowNumber: window.windowNumber, context: nil, eventNumber: 0,
                                               clickCount: 1, pressure: 1)!
                app.postEvent(event, atStart: false)
            }
            post(.leftMouseDown, 0)
            for step in 1...6 { post(.leftMouseDragged, CGFloat(step) / 6) }
            post(.leftMouseUp, 1)

        }
        dragDivider(by: -96)
        try await wait("Dragging the divider expands the inspector") { rightWidth() > initialWidth + 70 }
        let draggedWidth = rightWidth()
        try await press("inspector-close-file:Second.swift")
        try await press("inspector-close-thread:Alpha")
        try await wait("First file survives both closes") { tabs() == [first] && highlighted("First", line: 8) }
        try await press("inspector-close-file:First.swift")
        try await wait("Closing the last tab frees the parent conversation width") { tabs().isEmpty && find("conversation-split-divider") == nil }
        try await press("open-Beta")
        try await wait("Dragged width is retained on reopen") { marker("Beta") && abs(rightWidth() - draggedWidth) < 3 }
        print("PASS tab selection, adjacent close behavior, closing last tab and reopening; right width \(Int(initialWidth)) → \(Int(draggedWidth)) pt")
    }
}
