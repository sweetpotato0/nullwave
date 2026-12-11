import Foundation

/// Run with tests/run-macos-tests.sh sidebar-launch.
@main @MainActor
enum SidebarLaunchTests {
    private struct Failure: Error, CustomStringConvertible { let description: String }
    private static var failures = [String]()

    private static func check(_ passed: Bool, _ message: String) {
        print("\(passed ? "PASS" : "FAIL") \(message)")
        if !passed { failures.append(message) }
    }

    private static func wait(_ label: String, until ready: () -> Bool) async throws {
        let deadline = ProcessInfo.processInfo.systemUptime + 8
        while !ready() {
            guard ProcessInfo.processInfo.systemUptime < deadline else { throw Failure(description: "Timed out waiting for \(label)") }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
    }

    private static func ids(_ workspace: Workspace) -> [String]? { workspace.sidebarEntries?.map(\.id) }

    static func main() async throws {
        let root = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true).resolvingSymlinksInPath()
        let project = root.appendingPathComponent("project", isDirectory: true)
        let fm = FileManager.default
        try fm.createDirectory(at: project, withIntermediateDirectories: true)
        let sessionIndex = root.appendingPathComponent("codex/session_index.jsonl")
        let initialIndex = #"{"id":"sidebar-0","thread_name":"Session 0","updated_at":"2026-01-01T00:00:00Z"}"# + "\n"
        try initialIndex.write(to: sessionIndex, atomically: true, encoding: .utf8)
        let domain = "local.nullwave.tests.sidebar.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: domain)!
        defer { defaults.removePersistentDomain(forName: domain) }

        let claude = UUID(), shell = UUID()
        let order = ["sidebar-2", claude.uuidString, shell.uuidString, "sidebar-4"]
        let saved = SavedProject(path: project.path, threads: ["sidebar-2", "sidebar-4"], selectedThread: "sidebar-4",
                                 terminals: [SavedTerminal(id: shell, tool: .shell, name: "Shell"),
                                             SavedTerminal(id: claude, tool: .claude, name: "Claude", sessionID: UUID().uuidString, presentation: .transcript)],
                                 tabOrder: order)
        func seedLegacyShelf() throws {
            let data = try JSONEncoder().encode(SavedShelf(projects: [saved], selectedProject: project.path))
            defaults.set(data, forKey: "oneWorkspace.v1")
        }
        func write(_ name: String, _ contents: String = "") throws {
            try contents.write(to: project.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        func present(_ name: String) -> Bool { fm.fileExists(atPath: project.appendingPathComponent(name).path) }
        func resetPages(count: Int = 112) throws {
            for marker in ["request-1", "request-2", "release-1", "release-2", "fail"] where present(marker) {
                try fm.removeItem(at: project.appendingPathComponent(marker))
            }
            try write("count", String(count))
        }
        func launch() -> ProjectShelf {
            let shelf = ProjectShelf()
            shelf.launch(explicitDirectory: nil, restoreEnabled: true, defaults: defaults)
            return shelf
        }
        func stop(_ workspace: Workspace) async throws {
            try await wait("connections to settle before shutdown") {
                workspace.browser.canNavigate && workspace.slots.allSatisfy { $0.session.canNavigate }
            }
            workspace.browser.close()
            for slot in workspace.slots {
                slot.session.close()
                slot.terminal?.close()
                slot.claude?.close()
            }
        }
        func secondPage() async throws {
            try await wait("first page request") { present("request-1") }
            try write("release-1")
            try await wait("second page request") { present("request-2") }
        }
        let expected = order + (0..<112).filter { $0 != 2 && $0 != 4 }.map { "sidebar-\($0)" }

        try seedLegacyShelf()
        try resetPages()
        let cold = launch(), first = cold.current
        check(ids(first) == nil, "legacy shelf with no index never displays a partial list at launch (rows \(ids(first)?.count.description ?? "loading"))")
        try await secondPage()
        check(ids(first) == nil, "no partial rows while page two is pending")
        try write("release-2")
        try await wait("112 native sessions") { first.history.count == 112 && first.selectedSlot?.nativeID == "sidebar-4" }
        check(ids(first) == expected, "first complete list has all 114 ordered, unique rows and the saved selection")
        cold.save(enabled: true, defaults: defaults)
        try await wait("selected writer") { first.selectedSlot?.session.threadID == "sidebar-4" }
        guard let dormant = first.slots.first(where: { $0.nativeID == "sidebar-2" }) else {
            throw Failure(description: "Missing restored tab")
        }
        check(dormant.session.isRestoredTab && dormant.session.threadID == nil, "offscreen restored tab has no writer")
        dormant.session.loadRestoredPreview()
        try await wait("read-only overview preview") { dormant.session.messages.first?.text == "Preview sidebar-2" }
        check(dormant.session.threadID == nil, "overview preview uses the shared project connection")
        let completeSnapshot = cold.snapshot
        first.selectSlot(dormant.id)
        first.selectSlot(dormant.id)
        try await wait("selected dormant writer") { dormant.session.threadID == "sidebar-2" }
        check(!dormant.session.isRestoredTab && first.selectedID == dormant.id, "click opens the restored tab at its original identity")
        try await stop(first)

        try resetPages()
        let warm = launch(), second = warm.current
        check(ids(second) == expected, "all 114 rows appear in the first synchronous observation after relaunch (rows \(ids(second)?.count.description ?? "loading"))")
        check(second.sidebarSelectedID == "sidebar-4", "selected Codex session survives relaunch before RPC")
        second.resumeThread("sidebar-2")
        second.resumeThread("sidebar-2")
        check(second.sidebarSelectedID == "sidebar-2" && second.slots.filter { $0.nativeID == "sidebar-2" }.count == 1,
              "two clicks on a cached session before initialization open and select one live slot")
        try await secondPage()
        check(ids(second) == expected, "cached list and order remain stable during pagination")
        try write("fail")
        try write("release-2")
        try await wait("failed refresh") { second.sidebarLoadError?.contains("fixture history unavailable") == true }
        check(ids(second) == expected, "failure on the last page preserves the complete cached list")
        try resetPages(count: 113)
        second.refreshHistory()
        try await secondPage()
        check(ids(second) == expected, "retry keeps the complete cached list until its final page")
        try write("release-2")
        try await wait("one new session") { second.history.count == 113 }
        check(ids(second) == expected + ["sidebar-112"], "a genuinely new external session appears once after complete reconciliation")
        check(second.sidebarSelectedID == "sidebar-2", "refresh preserves a selection made before the browser connected")
        try await stop(second)

        try seedLegacyShelf()
        try resetPages()
        let failedShelf = launch(), failed = failedShelf.current
        try await secondPage()
        try write("fail")
        try write("release-2")
        try await wait("first launch failure") { failed.sidebarLoadError?.contains("fixture history unavailable") == true }
        check(Set(ids(failed) ?? []) == [shell.uuidString, claude.uuidString],
              "cold failure exposes the local tools with an error, never the incomplete native history")
        failed.selectSlot(claude)
        check(failed.selectedID == claude, "local Claude row can be selected during a cold history failure")
        try resetPages()
        failed.refreshHistory()
        try await secondPage()
        check(ids(failed) == nil, "retry on cold failure again waits for the complete list")
        try write("release-2")
        try await wait("cold retry complete") { failed.history.count == 112 }
        check(ids(failed) == expected && failed.selectedID == claude, "successful retry publishes the full list and preserves the new selection")
        try await stop(failed)

        try seedLegacyShelf()
        try resetPages(count: 0)
        let empty = launch(), emptyWorkspace = empty.current
        try await wait("empty project request") { present("request-1") }
        try write("release-1")
        try await wait("authoritative empty native index") { ids(emptyWorkspace)?.count == 2 }
        empty.save(enabled: true, defaults: defaults)
        try await stop(emptyWorkspace)
        try resetPages(count: 0)
        let emptyAgain = launch(), restoredEmpty = emptyAgain.current
        check(Set(ids(restoredEmpty) ?? []) == [claude.uuidString, shell.uuidString], "known empty native history is ready immediately on relaunch")
        try await stop(restoredEmpty)

        var foreign = completeSnapshot
        foreign.projects[0].historyHome = root.appendingPathComponent("other-codex").path
        defaults.set(try JSONEncoder().encode(foreign), forKey: "oneWorkspace.v1")
        try resetPages()
        let differentHome = launch()
        check(ids(differentHome.current) == nil, "switching Codex data directories rejects the previous directory's index")
        differentHome.save(enabled: true, defaults: defaults)
        try await stop(differentHome.current)
        let interrupted = launch()
        check(ids(interrupted.current) == nil, "quitting during the first refresh cannot revalidate an index from another Codex directory")
        try await stop(interrupted.current)

        var missing = completeSnapshot
        missing.projects[0].threads.append("sidebar-112")
        missing.projects[0].tabOrder?.append("sidebar-112")
        missing.projects[0].selectedThread = "sidebar-112"
        defaults.set(try JSONEncoder().encode(missing), forKey: "oneWorkspace.v1")
        try resetPages(count: 113)
        let newTab = launch().current
        check(ids(newTab) == nil, "a saved open tab absent from the cached index prevents a short first list")
        try await secondPage()
        check(ids(newTab) == nil, "a tab found only on the final page cannot reveal an early subset")
        try write("release-2")
        try await wait("saved new tab") { newTab.history.count == 113 }
        check(ids(newTab)?.count == 115 && newTab.selectedSlot?.nativeID == "sidebar-112", "saved new tab is restored and selected from the complete index")
        try await stop(newTab)

        var archived = completeSnapshot
        archived.projects[0].threads = ["sidebar-removed"]
        archived.projects[0].tabOrder = [shell.uuidString, claude.uuidString, "sidebar-removed"]
        archived.projects[0].selectedThread = "sidebar-removed"
        defaults.set(try JSONEncoder().encode(archived), forKey: "oneWorkspace.v1")
        try resetPages()
        let removedTab = launch().current
        try await secondPage()
        try write("release-2")
        try await wait("archived tab reconciliation") { removedTab.history.count == 112 }
        check(removedTab.selectedID == nil, "an archived selected Codex tab does not switch to an unrelated local terminal")
        try await stop(removedTab)

        defaults.set(try JSONEncoder().encode(completeSnapshot), forKey: "oneWorkspace.v1")
        try resetPages()
        let closeDuringLoad = launch().current
        closeDuringLoad.resumeThread("sidebar-2")
        guard let clicked = closeDuringLoad.selectedID else { throw Failure(description: "Cached thread did not open") }
        closeDuringLoad.requestClose(clicked)
        try await wait("cached tab closed") { !closeDuringLoad.slots.contains { $0.id == clicked } }
        try await secondPage()
        try write("release-2")
        try await wait("restoration reconciled after user close") { closeDuringLoad.slots.contains { $0.nativeID == "sidebar-4" } }
        check(!closeDuringLoad.slots.contains { $0.nativeID == "sidebar-2" } && ids(closeDuringLoad)?.contains("sidebar-2") == true,
              "a cached tab closed during startup stays closed and appears only in history")
        try await stop(closeDuringLoad)

        defaults.set(try JSONEncoder().encode(completeSnapshot), forKey: "oneWorkspace.v1")
        let updatedIndex = initialIndex + #"{"id":"sidebar-112","thread_name":"Session 112","updated_at":"2026-01-02T00:00:00Z"}"# + "\n"
        try updatedIndex.write(to: sessionIndex, atomically: true, encoding: .utf8)
        try resetPages(count: 113)
        let externalChange = launch().current
        check(ids(externalChange) == nil, "a CLI change while the app was closed invalidates the old count at launch")
        try await secondPage()
        check(ids(externalChange) == nil, "external storage invalidation waits for every page")
        try write("release-2")
        try await wait("external change included") { externalChange.history.count == 113 }
        check(ids(externalChange) == expected + ["sidebar-112"], "the first complete list includes the externally created tab")
        try await stop(externalChange)
        if !failures.isEmpty { exit(1) }
    }
}
