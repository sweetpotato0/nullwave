import AppKit
import SwiftUI

/// A real AppKit event loop delivers occlusion and miniaturization notifications to the pane.
@main @MainActor
enum ChildPollingTests {
    private struct Failure: Error, CustomStringConvertible { let description: String }

    static func main() {
        if CommandLine.arguments.dropFirst().first == "codex" {
            do { try serve() } catch { exit(1) }
            return
        }
        let app = NSApplication.shared
        app.setActivationPolicy(.regular)
        Task {
            do { try await check(); exit(0) }
            catch { FileHandle.standardError.write(Data("\(error)\n".utf8)); exit(1) }
        }
        app.run()
    }

    nonisolated private static func serve() throws {
        typealias Packet = [String: Any]
        let directory = URL(fileURLWithPath: CommandLine.arguments.last!, isDirectory: true)
        var reads = 0
        while let line = readLine() {
            guard let packet = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? Packet,
                  let method = packet["method"] as? String, let id = packet["id"] else { continue }
            let result: Packet
            switch method {
            case "thread/list":
                result = ["data": []]
            case "thread/read":
                result = ["thread": ["id": "child", "cwd": directory.path]]
            case "thread/turns/list":
                reads += 1
                try String(reads).write(to: directory.appendingPathComponent("reads"), atomically: true, encoding: .utf8)
                result = ["data": [["id": "turn", "items": [["id": "item", "type": "agentMessage", "text": "Update \(reads)"]]]]]
            default: result = [:]
            }
            var response = try JSONSerialization.data(withJSONObject: ["id": id, "result": result])
            response.append(10)
            try FileHandle.standardOutput.write(contentsOf: response)
        }
    }

    private static func wait(_ label: String, _ condition: () -> Bool) async throws {
        let deadline = ProcessInfo.processInfo.systemUptime + 8
        while !condition() {
            if ProcessInfo.processInfo.systemUptime > deadline { throw Failure(description: label) }
            try await Task.sleep(nanoseconds: 30_000_000)
        }
    }

    private static func check() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let workspace = Workspace()
        workspace.openProject(directory)
        defer { workspace.browser.close() }
        try await wait("Parent did not connect") { workspace.browser.canReadHistory }
        let pane = ChildTranscriptView(session: workspace.browser, agentID: "child", path: "/root/child", onClose: {})
        let host = NSHostingView(rootView: pane)
        let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 360, height: 180),
                              styleMask: [.titled, .miniaturizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.level = .floating
        window.orderFrontRegardless()
        defer { window.close() }

        func reads() -> Int {
            let text = try? String(contentsOf: directory.appendingPathComponent("reads"), encoding: .utf8)
            return text.flatMap(Int.init) ?? 0
        }
        try await wait("Visible child did not receive updates") { reads() >= 2 }
        window.miniaturize(nil)
        try await wait("Window did not minimize") { window.isMiniaturized && !window.occlusionState.contains(.visible) }
        let hiddenAt = reads()
        try await Task.sleep(nanoseconds: 2_500_000_000)
        let hiddenReads = reads() - hiddenAt
        window.deminiaturize(nil)
        window.orderFrontRegardless()
        let shownAt = reads()
        try await wait("Restored child did not receive updates") { reads() > shownAt }
        guard hiddenReads == 0 else { throw Failure(description: "Minimized child sent \(hiddenReads) additional history requests") }
        print("PASS visible child follows, minimized child sent zero history requests for 2.5 seconds, and restore resumes updates")
    }
}
