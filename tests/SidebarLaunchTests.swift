import Combine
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

    private static func overviewMatches(_ workspace: Workspace, _ expected: [String]) -> Bool {
        guard let group = MatrixProject(workspace) else { return expected.isEmpty }
        let cards = group.slots.map(\.sidebarID) + group.history.map(\.id)
        return !expected.isEmpty && group.count == expected.count && Set(cards) == Set(expected)
    }

    static func main() async throws {
        check(OneStyle.themeForSystemAppearance(preferred: "Dracula", isDark: true) == "Dracula",
              "system dark appearance keeps the selected dark theme")
        check(OneStyle.themeForSystemAppearance(preferred: "Dracula", isDark: false) == "Alabaster",
              "system light appearance switches a dark selection to the default light theme")
        check(OneStyle.themeForSystemAppearance(preferred: "纸白", isDark: false) == "纸白",
              "system light appearance keeps the selected light theme")
        check(OneStyle.themeForSystemAppearance(preferred: "纸白", isDark: true) == "Obsidian",
              "system dark appearance switches a light selection to the default dark theme")

        check(Workspace.reorderedSidebarOrder(["one", "two", "three"], moving: "three",
                                              relativeTo: "one", before: true) == ["three", "one", "two"],
              "dragging a session above another preserves the relative order of the remaining rows")
        check(Workspace.reorderedSidebarOrder(["one", "two", "three"], moving: "one",
                                              relativeTo: "three", before: false) == ["two", "three", "one"],
              "dragging a session below another inserts it after the target")

        let movedThread = SessionThread(id: "moved-thread", title: "Moved session", updatedAt: nil, cwd: "/original/project")
        let transferSource = Workspace()
        transferSource.acceptMovedThread(movedThread, relativeTo: nil, before: false)
        let extractedThread = transferSource.removeSavedThreadForMove(movedThread.id)
        check(extractedThread == movedThread && (ids(transferSource)?.isEmpty ?? true),
              "moving a saved session removes its source row and retains its original thread details")
        let transferDestination = Workspace()
        transferDestination.acceptMovedThread(movedThread, relativeTo: nil, before: false)
        check(ids(transferDestination) == [movedThread.id],
              "a project accepts and displays a moved session before its history index loads")
        let transferSnapshot = SavedProject(path: "/target/project", threads: [], selectedThread: nil,
                                            assignedThreads: [movedThread])
        let restoredTransfer = try JSONDecoder().decode(SavedProject.self, from: JSONEncoder().encode(transferSnapshot))
        check(restoredTransfer.assignedThreads == [movedThread],
              "a moved session's project assignment survives snapshot serialization")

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
        func git(_ directory: URL, _ arguments: String...) throws {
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
                throw Failure(description: "git \(arguments.joined(separator: " ")) failed: \(String(decoding: problem.isEmpty ? result : problem, as: UTF8.self))")
            }
        }
        func rpcEvents() throws -> [[String: Any]] {
            guard let data = try? Data(contentsOf: project.appendingPathComponent("rpc-events")),
                  let text = String(data: data, encoding: .utf8) else { return [] }
            return text.split(whereSeparator: \.isNewline).compactMap {
                try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any]
            }
        }
        func resetPages(count: Int = 112) throws {
            for marker in ["request-1", "request-2", "release-1", "release-2", "fail", "reverse-order",
                           "hold-start", "request-start", "release-start", "hold-resume", "request-resume",
                           "release-resume", "fail-resume", "request-stale-history", "release-stale-history",
                           "writer-busy", "rpc-events"] where present(marker) {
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
        let historyIDs = ["first:question", "first:intro", "first:start", "first:one", "first:two",
                          "first:three", "first:done", "first:answer", "second:question", "second:answer"]
        func checkPendingHistory(_ session: Session, _ thread: String) async throws {
            var firstIDs: [String] = []
            let observation = session.$messages.first(where: { !$0.isEmpty }).sink { firstIDs = $0.map(\.id) }
            defer { observation.cancel() }
            try await wait("readable history before resume for \(thread)") {
                present("request-resume") && !firstIDs.isEmpty
            }
            check(firstIDs == historyIDs && session.messages.first?.text == thread,
                  "\(thread) first nonempty transcript contains both turns in order (\(firstIDs.count)/\(historyIDs.count) items)")
            check(session.transcriptRows.map(\.messageCount) == [1, 1, 5, 1, 1, 1],
                  "\(thread) groups agent activity with the three adjacent commands before resume")
            check(session.threadID == nil && !session.canSend, "\(thread) stays non-writable while resume is pending")
        }
        func releaseHistory(_ session: Session, _ thread: String) async throws {
            var publishedIDs: [[String]] = []
            let observation = session.$messages.dropFirst().sink { publishedIDs.append($0.map(\.id)) }
            defer { observation.cancel() }
            try write("release-resume")
            try await wait("writer ready for \(thread)") { session.threadID == thread && session.canSend }
            try await wait("history settles after writer is ready for \(thread)") {
                session.messages.map(\.id) == historyIDs
                    && (thread == "sidebar-2" || session.messages.last?.text == "Updated during resume")
            }
            check(session.messages.map(\.id) == historyIDs && session.messages.first?.text == thread,
                  "\(thread) keeps both turns in order without duplicates after resume")
            check(publishedIDs == (thread == "sidebar-2" ? [] : [historyIDs]),
                  "\(thread) publishes only changed content without clearing or replaying partial history")
            if thread == "sidebar-2" {
                let redundantRead = try rpcEvents().contains {
                    ($0["params"] as? [String: Any])?["cursor"] as? String == "redundant-0"
                }
                check(!redundantRead, "a complete resume with a backwards cursor skips a redundant history scan")
            }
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
        try await wait("saved session slots restored") {
            guard let dormant = first.slots.first(where: { $0.nativeID == "sidebar-2" }) else { return false }
            return first.slots.filter(\.isNativeCodex).count == 2
                && dormant.session.messages.isEmpty
                && dormant.session.isRestoredTab
                && first.selectedSlot?.session.canSend == true
        }
        guard let dormant = first.slots.first(where: { $0.nativeID == "sidebar-2" }) else {
            throw Failure(description: "Missing restored tab")
        }
        check(dormant.session.isRestoredTab && dormant.session.threadID == nil && dormant.session.messages.isEmpty,
              "startup leaves inactive saved sessions untouched until the user selects one")
        check(!dormant.session.canSend
              && first.selectedSlot?.session.threadID == "sidebar-4" && first.selectedSlot?.session.canSend == true,
              "startup restores only the saved selection and keeps inactive sessions unavailable for reply")
        let startupInitializations = try rpcEvents().filter {
            $0["kind"] as? String == "request" && $0["method"] as? String == "initialize"
        }
        check((1...2).contains(startupInitializations.count),
              "startup initializes the project history connection and the selected writer only")
        let inactivePreviewReads = try rpcEvents().filter {
            $0["kind"] as? String == "request" && $0["method"] as? String == "thread/items/list"
                && ($0["params"] as? [String: Any])?["threadId"] as? String == "sidebar-2"
        }
        check(inactivePreviewReads.isEmpty, "startup sends no background transcript preview requests")
        let completeSnapshot = cold.snapshot
        let dormantID = dormant.id
        first.selectSlot(dormantID)
        first.selectSlot(dormantID)
        try await wait("selected restored session becomes writable") {
            first.selectedSlot?.id == dormantID && first.selectedSlot?.session.canSend == true
        }
        let resumesAfterSelecting = try rpcEvents().filter {
            $0["kind"] as? String == "request" && $0["method"] as? String == "thread/resume"
                && ($0["params"] as? [String: Any])?["threadId"] as? String == "sidebar-2"
        }
        check(first.selectedSlot?.session.threadID == "sidebar-2" && first.selectedSlot?.session.canSend == true
              && resumesAfterSelecting.count == 1,
              "selecting a dormant saved session starts one writable restore")
        try await stop(first)

        try resetPages()
        try write("writer-busy")
        let occupiedShelf = launch(), occupied = occupiedShelf.current
        func selectedReferenceSlot() -> WorkspaceSlot? {
            switch occupied.fileReferenceTarget() {
            case .connecting(let slot), .occupied(let slot), .ready(let slot): slot
            case .restoring: nil
            }
        }
        try await wait("selected cached session begins automatic restore") {
            selectedReferenceSlot()?.nativeID == "sidebar-4"
        }
        guard let original = selectedReferenceSlot() else {
            throw Failure(description: "A file reference should target the saved selected session during automatic restore")
        }
        try await secondPage()
        try write("release-2")
        try await wait("occupied session") { original.session.phase == .readOnly }
        guard case .occupied(let locked) = occupied.fileReferenceTarget() else {
            throw Failure(description: "Read-only references must ask before creating another session")
        }
        check(locked.id == original.id && locked.nativeID == "sidebar-4", "a reference targets the occupied selection")
        locked.session.retryWriting()
        try await wait("still occupied after retry") { locked.session.phase == .readOnly }
        guard case .occupied(let retried) = occupied.fileReferenceTarget(), retried.id == original.id else {
            throw Failure(description: "Retry while occupied should prompt again for the original session")
        }
        try fm.removeItem(at: project.appendingPathComponent("writer-busy"))
        retried.session.retryWriting()
        try await wait("writer released") { retried.session.canSend }
        guard case .ready(let writable) = occupied.fileReferenceTarget() else {
            throw Failure(description: "A released session should accept the pending reference")
        }
        let requests = try rpcEvents().filter { $0["kind"] as? String == "request" }.compactMap { $0["method"] as? String }
        check(writable.id == original.id && writable.nativeID == "sidebar-4" && requests.filter { $0 == "thread/resume" }.count == 3
              && !requests.contains("thread/start") && !requests.contains("turn/start"),
              "automatic restores and file reference retries reuse native sessions without starting a new turn")
        try await stop(occupied)

        try resetPages()
        try write("hold-resume")
        let warm = launch(), second = warm.current
        check(ids(second) == expected, "all 114 rows appear in the first synchronous observation after relaunch (rows \(ids(second)?.count.description ?? "loading"))")
        check(second.sidebarSelectedID == "sidebar-4", "selected Codex session survives relaunch before RPC")
        second.resumeThread("sidebar-2")
        second.resumeThread("sidebar-2")
        check(second.sidebarSelectedID == "sidebar-2" && second.slots.filter { $0.nativeID == "sidebar-2" }.count == 1,
              "two clicks on a cached session before initialization open and select one live slot")
        guard let early = second.selectedSlot else { throw Failure(description: "Missing selected cached session") }
        try await checkPendingHistory(early.session, "sidebar-2")
        try await releaseHistory(early.session, "sidebar-2")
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

        defaults.set(try JSONEncoder().encode(completeSnapshot), forKey: "oneWorkspace.v1")
        try resetPages()
        let creatorShelf = launch(), creator = creatorShelf.current
        try await secondPage()
        try write("release-2")
        try await wait("creator ready") { creator.selectedSlot?.session.threadID == "sidebar-4" }
        creator.newThread()
        let provisional = creator.selectedSlot!.sidebarID
        let extraShell = UUID()
        _ = creator.openTerminal(.shell, id: extraShell, select: false, restoring: true)
        let appended = expected + [provisional, extraShell.uuidString]
        check(ids(creator) == appended, "a pending new thread and shell append in creation order")
        try await wait("new native identity") { creator.selectedSlot?.session.threadID == "sidebar-112" }
        creator.refreshHistory()
        try await wait("new thread indexed") { creator.history.count == 113 }
        check(ids(creator) == appended, "thread/start and later indexing keep the same row identity and position")
        creatorShelf.save(enabled: true, defaults: defaults)
        if let selected = creator.selectedID { creator.requestClose(selected) }
        check(ids(creator) == expected + [extraShell.uuidString] && creator.selectedID == extraShell,
              "closing a newly assigned native thread removes the provisional row and selects its neighbor")
        creator.resumeThread("sidebar-112")
        check(ids(creator) == expected + ["sidebar-112", extraShell.uuidString],
              "explicitly reopening a newly assigned native thread reuses its original position")
        try await stop(creator)
        try resetPages(count: 113)
        let createdAgain = launch().current
        let durable = expected + ["sidebar-112", extraShell.uuidString]
        check(ids(createdAgain) == durable, "the durable native ID restores in the original position between older rows and the shell")
        try await secondPage()
        try write("release-2")
        try await wait("restored new thread attached") { createdAgain.selectedSlot?.session.threadID == "sidebar-112" }
        check(ids(createdAgain) == durable, "attaching the restored new thread keeps its neighbors")
        try write("hold-start")
        createdAgain.newThread()
        guard let pending = createdAgain.selectedSlot, let trailingShell = createdAgain.openTerminal(.shell, select: false) else {
            throw Failure(description: "Could not create the pending native/Shell pair")
        }
        try await wait("thread/start sent with its response held") { present("request-start") }
        check(pending.nativeID == nil && ids(createdAgain) == durable + [pending.sidebarID, trailingShell.uuidString],
              "the in-flight thread is visible before its younger shell while Codex has not yet returned an ID")
        createdAgain.requestClose(pending.id)
        let whileClosed = durable + [trailingShell.uuidString]
        check(ids(createdAgain) == whileClosed && createdAgain.selectedID == trailingShell,
              "an in-flight close removes the provisional row and selects its visible shell neighbor immediately")
        try write("reverse-order")
        createdAgain.refreshHistory()
        try await wait("fresh native index while thread/start is blocked") { createdAgain.history.first?.id == "sidebar-112" }
        check(ids(createdAgain) == whileClosed, "history refresh keeps the closed provisional row hidden")
        try write("release-start")
        try await wait("late native ID indexed") { createdAgain.history.contains { $0.id == "sidebar-113" } }
        check(ids(createdAgain) == whileClosed, "the native ID arriving after close stays hidden in the sidebar")
        createdAgain.resumeThread("sidebar-113")
        check(ids(createdAgain) == durable + ["sidebar-113", trailingShell.uuidString]
              && createdAgain.sidebarSelectedID == "sidebar-113",
              "explicitly reopening a thread first identified after close restores its original position before the shell")
        try await stop(createdAgain)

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
        check(!closeDuringLoad.slots.contains { $0.nativeID == "sidebar-2" }
              && ids(closeDuringLoad) == expected.filter { $0 != "sidebar-2" }
              && closeDuringLoad.history.contains { $0.id == "sidebar-2" },
              "a tab closed during startup stays out of the reconciled sidebar and remains in native history")
        try await stop(closeDuringLoad)

        defaults.set(try JSONEncoder().encode(completeSnapshot), forKey: "oneWorkspace.v1")
        try resetPages()
        let cachedSelection = launch().current
        guard let highlighted = cachedSelection.selectedSlot,
              let highlightedNativeID = highlighted.nativeID,
              highlightedNativeID == cachedSelection.sidebarSelectedID,
              let rows = cachedSelection.sidebarEntries,
              let highlightedIndex = rows.firstIndex(where: { $0.id == highlighted.sidebarID }) else {
            throw Failure(description: "Expected the saved selection to restore before history refresh completes")
        }
        let neighborIndex = highlightedIndex + 1 < rows.count ? highlightedIndex + 1 : highlightedIndex - 1
        let expectedNeighbor = rows[neighborIndex].id
        cachedSelection.requestClose(highlighted.id)
        let survivingCache = expected.filter { $0 != highlightedNativeID }
        check(ids(cachedSelection) == survivingCache && cachedSelection.sidebarSelectedID == expectedNeighbor,
              "closing the highlighted restored row before RPC immediately selects its visible neighbor")
        try await secondPage()
        try write("release-2")
        try await wait("history refresh completes after cached close") { cachedSelection.browser.canPromoteHistoryTransport }
        check(ids(cachedSelection) == survivingCache && cachedSelection.sidebarSelectedID == expectedNeighbor,
              "startup reconciliation preserves the neighbor selected by the cached close")
        try await stop(cachedSelection)

        defaults.set(try JSONEncoder().encode(completeSnapshot), forKey: "oneWorkspace.v1")
        try resetPages()
        let mixedShelf = launch(), mixed = mixedShelf.current
        try await secondPage()
        try write("release-2")
        try await wait("mixed sidebar restored") { mixed.selectedSlot?.session.threadID == "sidebar-4" }
        mixed.resumeThread("sidebar-59")
        mixed.resumeThread("sidebar-59")
        try await wait("history row attached") { mixed.selectedSlot?.session.threadID == "sidebar-59" }
        check(ids(mixed) == expected && mixed.slots.filter { $0.nativeID == "sidebar-59" }.count == 1,
              "opening and reselecting a history row preserves all sidebar positions")
        guard let active = mixed.selectedID,
              let savedRow = mixed.sidebarEntries?.first(where: { $0.id == "sidebar-14" }) else {
            throw Failure(description: "Missing rows for close tests")
        }
        mixed.requestClose(savedRow)
        check(ids(mixed) == expected.filter { $0 != "sidebar-14" } && mixed.selectedID == active,
              "closing an unopened history row removes only that row and preserves focus")
        mixed.requestClose(shell)
        mixed.requestClose(claude)
        let hidden = Set(["sidebar-14", "sidebar-59", shell.uuidString, claude.uuidString])
        let visible = expected.filter { !hidden.contains($0) }
        check(mixed.selectedID == active && !mixed.slots.contains { $0.id == shell || $0.id == claude },
              "closing unselected Shell and Claude tabs preserves the selected Codex session")
        mixed.requestClose(active)
        try await wait("active session disappears") { !mixed.slots.contains { $0.id == active } }
        check(ids(mixed) == visible && mixed.sidebarSelectedID == "sidebar-60",
              "closing the selected row focuses the next visible row in displayed order")
        check(overviewMatches(mixed, visible), "overview drops closed live and history cards and updates its count immediately")
        try write("reverse-order")
        try write("count", "113")
        mixed.refreshHistory()
        try await wait("RPC history reversed and grew") { mixed.history.first?.id == "sidebar-112" && mixed.history.count == 113 }
        let refreshed = visible + ["sidebar-112"]
        check(ids(mixed) == refreshed && mixed.history.contains { $0.id == "sidebar-59" }
              && mixed.history.contains { $0.id == "sidebar-14" },
              "a reversed native index preserves every existing sidebar position, appends new rows and keeps closed history")
        check(overviewMatches(mixed, refreshed), "refresh adds new cards without resurrecting closed history")
        mixedShelf.save(enabled: true, defaults: defaults)
        try await stop(mixed)

        try resetPages(count: 113)
        let reopened = launch().current
        check(ids(reopened) == refreshed && reopened.sidebarSelectedID == "sidebar-60",
              "project-scoped closures, mixed order and selection survive relaunch before RPC")
        check(overviewMatches(reopened, refreshed), "the cached overview excludes closed cards on relaunch")
        try await secondPage()
        try write("release-2")
        try await wait("relaunch reads native order") { reopened.history.first?.id == "sidebar-0" }
        check(ids(reopened) == refreshed && reopened.sidebarSelectedID == "sidebar-60",
              "full reconciliation after relaunch preserves closures and row positions")
        check(overviewMatches(reopened, refreshed), "the reconciled overview still excludes closed cards")
        for marker in ["request-1", "request-2", "release-1", "release-2"] where present(marker) {
            try fm.removeItem(at: project.appendingPathComponent(marker))
        }
        reopened.browser.refreshThreads()
        try await wait("history refresh begins") { present("request-1") }
        check(!reopened.browser.canPromoteHistoryTransport,
              "history refresh blocks transport promotion until every page returns")
        try write("release-1")
        try await wait("history refresh requests its final page") { present("request-2") }
        try write("release-2")
        try await wait("replacement browser is ready to resume another history") {
            reopened.browser.canPromoteHistoryTransport
        }
        check(reopened.browser.canPromoteHistoryTransport,
              "completed history refresh makes the transport promotable again")
        let historyTransport = reopened.browser
        let historyPID = try rpcEvents().last(where: {
            $0["kind"] as? String == "response" && $0["method"] as? String == "thread/list"
        })?["pid"] as? Int
        try write("hold-resume")
        let clickStartedAt = ProcessInfo.processInfo.systemUptime
        reopened.resumeThread("sidebar-14")
        guard let promoted = reopened.selectedSlot else { throw Failure(description: "History click did not create a slot") }
        check(promoted.session === historyTransport && reopened.browser !== historyTransport,
              "history click transfers the initialized transport and starts a replacement browser")
        try await wait("delayed resume request") { present("request-resume") }
        reopened.resumeThread("sidebar-14")
        try await checkPendingHistory(promoted.session, "sidebar-14")
        check(promoted.session.messages.last?.text == "All done", "the last answer is readable while resume is held")
        let resumeCalls = try rpcEvents().filter {
            $0["kind"] as? String == "request"
                && $0["method"] as? String == "thread/resume"
                && ($0["params"] as? [String: Any])?["threadId"] as? String == "sidebar-14"
        }
        let browserInitializations = try rpcEvents().filter {
            $0["kind"] as? String == "request" && $0["method"] as? String == "initialize"
                && ($0["pid"] as? Int) == historyPID
        }
        check(resumeCalls.count == 1 && historyPID == resumeCalls.first?["pid"] as? Int
              && browserInitializations.count == 1,
              "duplicate clicks send one resume on the initialized app-server")
        let clickToRequest = ((promoted.session.lastResumeRequestAtUptime ?? clickStartedAt) - clickStartedAt) * 1_000
        try await releaseHistory(promoted.session, "sidebar-14")
        check(promoted.session.messages.last?.text == "Updated during resume",
              "the authoritative response updates an answer with the same message ID")
        check(promoted.session.model == "model-during-pagination",
              "a live settings change arriving before the earlier page survives resume")
        let clickToResponse = ((promoted.session.lastResumeResponseAtUptime ?? ProcessInfo.processInfo.systemUptime) - clickStartedAt) * 1_000
        let clickToReady = (ProcessInfo.processInfo.systemUptime - clickStartedAt) * 1_000
        print(String(format: "TIMING warmed history click → resume request %.2f ms; → response %.2f ms; → ready %.2f ms",
                     clickToRequest, clickToResponse, clickToReady))
        try write("fail-resume")
        reopened.resumeThread("sidebar-15")
        guard let retrySlotID = reopened.selectedID else { throw Failure(description: "Failed history click did not create a slot") }
        try await wait("first history resume fails") {
            reopened.slots.first(where: { $0.id == retrySlotID })?.session.phase == .failed
        }
        try await wait("retry browser becomes promotable") { reopened.browser.canPromoteHistoryTransport }
        let retryBrowserPID = try rpcEvents().last(where: {
            $0["kind"] as? String == "response" && $0["method"] as? String == "thread/list"
        })?["pid"] as? Int
        reopened.resumeThread("sidebar-15")
        let retrySession = reopened.session
        var retryPublications = [[String]]()
        let retryObservation = retrySession.$messages.filter { !$0.isEmpty }.sink { retryPublications.append($0.map(\.id)) }
        try await wait("retry resumes the existing slot") {
            let session = reopened.slots.first(where: { $0.id == retrySlotID })?.session
            return present("request-stale-history") && session?.threadID == "sidebar-15" && session?.phase == .ready
        }
        try write("release-stale-history")
        try await wait("late history reply processed") { retrySession.model == "after-stale-history" }
        retryObservation.cancel()
        check(retryPublications.last == historyIDs && retrySession.messages.last?.text == "Updated during resume"
              && retryPublications.allSatisfy { Set($0).isSubset(of: Set(historyIDs)) },
              "resume publishes the recent turn first, completes history in the background, and ignores stale prefetch")
        let retryCalls = try rpcEvents().filter {
            $0["kind"] as? String == "request"
                && $0["method"] as? String == "thread/resume"
                && ($0["params"] as? [String: Any])?["threadId"] as? String == "sidebar-15"
        }
        check(retryCalls.count == 2 && retryCalls.last?["pid"] as? Int == retryBrowserPID
              && reopened.slots.filter { $0.nativeID == "sidebar-15" }.count == 1,
              "failed history retry reuses the ready browser connection and original slot")
        reopened.resumeThread("sidebar-59")
        reopened.resumeThread("sidebar-59")
        let recovered = expected.filter { $0 != shell.uuidString && $0 != claude.uuidString } + ["sidebar-112"]
        check(ids(reopened) == recovered && reopened.sidebarSelectedID == "sidebar-59"
              && reopened.slots.filter { $0.nativeID == "sidebar-59" }.count == 1,
              "explicit history reopen restores both hidden rows to their original positions exactly once")
        check(overviewMatches(reopened, recovered), "explicit reopen restores each overview card once")
        reopened.resumeThread("sidebar-112")
        try await wait("last row attached") { reopened.selectedSlot?.session.threadID == "sidebar-112" }
        if let last = reopened.selectedID { reopened.requestClose(last) }
        check(ids(reopened) == Array(recovered.dropLast()) && reopened.sidebarSelectedID == "sidebar-111",
              "closing the final row focuses its visible predecessor")
        try await stop(reopened)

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
        try write("hold-resume")
        externalChange.resumeThread("sidebar-16")
        let interruptedRead = externalChange.session
        try await checkPendingHistory(interruptedRead, "sidebar-16")
        let command = interruptedRead.messages.first { $0.id == "first:one" }
        check(command?.activity?.command?.raw == "ls" && command?.activity?.output == "README",
              "a command completion with the same ID preserves the command and adds its output")
        try await releaseHistory(interruptedRead, "sidebar-16")
        check(interruptedRead.errorMessage?.contains("older page unavailable") == true
              && interruptedRead.messages.last?.text == "Updated during resume",
              "an older-page error keeps the readable prefix and applies the latest answer")
        try await stop(externalChange)

        try git(project, "init", "--initial-branch=main")
        try git(project, "config", "user.name", "Nullwave test")
        try git(project, "config", "user.email", "nullwave@example.test")
        try write("worktree-seed", "base\n")
        try git(project, "add", "worktree-seed")
        try git(project, "commit", "-m", "base")
        let worktree = root.appendingPathComponent("feature-worktree", isDirectory: true)
        try git(project, "worktree", "add", "-b", "feature/worktree-files", worktree.path)
        try write("worktree-path", worktree.path)
        try write("include-worktree")
        try resetPages(count: 1)
        let emptyHistory = SavedProject(path: project.path, threads: [], selectedThread: nil)
        defaults.set(try JSONEncoder().encode(SavedShelf(projects: [emptyHistory], selectedProject: project.path)),
                     forKey: "oneWorkspace.v1")
        let worktreeHistory = launch().current
        try await wait("multi-cwd history query") { present("request-1") }
        try write("release-1")
        try await wait("worktree session indexed or history error") {
            worktreeHistory.history.contains { $0.id == "90000000-0000-4000-8000-000000009000" }
                || worktreeHistory.sidebarLoadError != nil
        }
        let worktreeSessionID = "90000000-0000-4000-8000-000000009000"
        let worktreeRow = worktreeHistory.history.first { $0.id == worktreeSessionID }
        let resolvedRowRoot = worktreeRow?.cwd.flatMap {
            try? WorktreeDevelopment.snapshot(sessionDirectory: URL(fileURLWithPath: $0), project: project)?.root
        }
        let resolvedWorktreeRoot = try? WorktreeDevelopment.snapshot(sessionDirectory: worktree, project: project)?.root
        check(worktreeHistory.sidebarLoadError == nil && worktreeRow?.cwd != nil && resolvedRowRoot == resolvedWorktreeRoot
              && ids(worktreeHistory)?.contains(worktreeSessionID) == true,
              "history lookup includes a linked worktree and preserves its session cwd")
        let terminalID = worktreeHistory.openTerminal(.codex, codexSessionID: worktreeSessionID,
                                                       select: false, restoring: true)
        let terminalEntries = ids(worktreeHistory) ?? []
        check(terminalID.map { terminalEntries.contains($0.uuidString) } == true
              && !terminalEntries.contains(worktreeSessionID),
              "a Codex CLI terminal and its indexed conversation share one sidebar row")
        check(worktreeHistory.savedProject?.terminals?.first(where: { $0.id == terminalID })?.codexSessionID == worktreeSessionID,
              "Codex CLI session identity is included in saved terminal state")
        guard let terminalID, let terminal = worktreeHistory.slots.first(where: { $0.id == terminalID }),
              let saved = worktreeHistory.sidebarEntries?.first(where: { $0.id == "sidebar-0" }) else {
            throw Failure(description: "Expected a CLI tab and one saved conversation")
        }
        check(overviewMatches(worktreeHistory, terminalEntries), "the overview shows one card for the CLI and its indexed thread")
        worktreeHistory.archive(.live(terminal))
        worktreeHistory.archive(saved)
        check(overviewMatches(worktreeHistory, []), "a project with only archived CLI and saved conversations has no overview group")
        guard let archived = worktreeHistory.savedProject?.archivedTerminals?.first else {
            throw Failure(description: "Expected an archived CLI terminal")
        }
        worktreeHistory.restoreArchivedTerminal(archived)
        check(overviewMatches(worktreeHistory, [terminalID.uuidString]), "restoring a CLI tab adds exactly one card")
        worktreeHistory.requestClose(terminalID)
        check(overviewMatches(worktreeHistory, []) && ids(worktreeHistory) == []
              && worktreeHistory.savedProject?.dismissedThreads?.contains(worktreeSessionID) == true,
              "closing a CLI tab hides its indexed history in both lists and saves the thread ID")
        try await stop(worktreeHistory)
        if !failures.isEmpty { exit(1) }
    }
}
