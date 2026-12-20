import Foundation

enum DashboardIndexBadgeTests {
    private struct Failure: Error, CustomStringConvertible {
        let description: String
    }

    private actor Scanner {
        var calls = 0
        private var failNext = false
        private var paused = false

        func failOnce() { failNext = true }
        func setPaused(_ value: Bool) { paused = value }

        func waitForStart(_ count: Int) async throws {
            let deadline = ProcessInfo.processInfo.systemUptime + 3
            while calls < count {
                guard ProcessInfo.processInfo.systemUptime < deadline else {
                    throw Failure(description: "Timed out waiting for a new scan")
                }
                try await Task.sleep(nanoseconds: 1_000_000)
            }
        }

        func read(_ threads: [SessionThread]) async throws -> Data {
            calls += 1
            let deadline = ProcessInfo.processInfo.systemUptime + 3
            while paused {
                guard ProcessInfo.processInfo.systemUptime < deadline else { throw CocoaError(.fileReadUnknown) }
                try await Task.sleep(nanoseconds: 1_000_000)
            }
            if failNext {
                failNext = false
                throw CocoaError(.fileReadUnknown)
            }
            return try JSONSerialization.data(withJSONObject: threads.map { thread -> [String: Any] in
                ["id": thread.id, "latestTotal": calls, "activity": [], "usage": [], "quota": [], "hasGap": false]
            })
        }
    }

    static func run(in stage: URL) async throws {
        let scanner = Scanner()
        let index = DashboardIndex(scanRollouts: scanner.read)
        let file = stage.appendingPathComponent("usage:fixture.jsonl")
        try Data("1".utf8).write(to: file)
        let thread = SessionThread(id: "shared", title: "", updatedAt: nil, rolloutPath: file.path)
        let other = SessionThread(id: "other", title: "", updatedAt: nil, rolloutPath: file.path)

        await scanner.setPaused(true)
        let original = Task { await index.read([thread]) }
        try await scanner.waitForStart(1)
        try await withThrowingTaskGroup(of: Void.self) { group in
            for _ in 0..<32 {
                group.addTask {
                    let entries = await index.read([thread])
                    guard entries[thread.id]?.latestTotal == 1 else {
                        throw Failure(description: "Concurrent readers did not share one scan")
                    }
                }
            }
            original.cancel()
            await scanner.setPaused(false)
            try await group.waitForAll()
        }
        guard await original.value.isEmpty, await scanner.calls == 1 else {
            throw Failure(description: "Cancelled reader interfered with shared scan")
        }

        await scanner.failOnce()
        let partial = await index.read([thread, other])
        guard partial[thread.id]?.latestTotal == 1, partial[other.id] == nil else {
            throw Failure(description: "Scan failure discarded cached usage")
        }
        let retry = await index.read([other])
        guard retry[other.id]?.latestTotal == 3 else { throw Failure(description: "Failed scan blocked retry") }

        try Data("22".utf8).write(to: file, options: .atomic)
        await scanner.setPaused(true)
        let pending = Task { await index.read([thread]) }
        try await scanner.waitForStart(4)
        try Data("33".utf8).write(to: file, options: .atomic)
        await scanner.setPaused(false)
        let replacement = await index.read([thread])
        guard await pending.value.isEmpty, replacement[thread.id]?.latestTotal == 5 else {
            throw Failure(description: "Usage for a replaced file reached the new revision")
        }
        let link = stage.appendingPathComponent("usage-link.jsonl")
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: file)
        var linked = thread
        linked.rolloutPath = link.path
        guard await index.read([linked]).isEmpty, await scanner.calls == 5 else {
            throw Failure(description: "Symbolic link was scanned")
        }
        print("PASS concurrent usage, cancellation, failed scan retry, replacement and symlink rejection")
    }
}
