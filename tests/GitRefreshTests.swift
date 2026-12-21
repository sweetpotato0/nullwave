import Foundation
import Combine

@main
struct GitRefreshTests {
    // The same executable serves as a controllable helper. Independent marker files count processes.
    static func serve(_ command: String, _ path: String) throws {
        let project = URL(fileURLWithPath: path, isDirectory: true)
        let name = command + "-" + UUID().uuidString
        try Data().write(to: project.appendingPathComponent(name))
        if command == "diff" {
            FileHandle.standardOutput.write(FileHandle.standardInput.readDataToEndOfFile())
            return
        }
        let blocked = project.appendingPathComponent("blocked")
        if FileManager.default.fileExists(atPath: blocked.path) {
            let deadline = Date().addingTimeInterval(8)
            while FileManager.default.fileExists(atPath: blocked.path), Date() < deadline {
                Thread.sleep(forTimeInterval: 0.01)
            }
            exit(1)
        }
        guard command == "git-status" else { exit(2) }
        var output = Data()
        for field in ["??", "\(project.lastPathComponent)-first", "1", "0", " M", "last", "0", "1"] {
            let bytes = Data(field.utf8)
            output.append(contentsOf: String(bytes.count).utf8)
            output.append(58)
            output.append(bytes)
        }
        FileHandle.standardOutput.write(output)
    }

    @MainActor static func wait(_ condition: () -> Bool) async throws {
        let deadline = ProcessInfo.processInfo.systemUptime + 6
        while !condition() {
            precondition(ProcessInfo.processInfo.systemUptime < deadline, "Git state did not converge")
            try await Task.sleep(nanoseconds: 10_000_000)
        }
    }

    @MainActor static func main() async throws {
        let args = CommandLine.arguments
        if args.count == 4 {
            try serve(args[1], args[3])
            return
        }
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let a = root.appendingPathComponent("a"), b = root.appendingPathComponent("b")
        for p in [a, b] { try fm.createDirectory(at: p, withIntermediateDirectories: true) }
        defer { try? fm.removeItem(at: root) }
        let search = root.appendingPathComponent("search")
        try fm.createDirectory(at: search, withIntermediateDirectories: true)
        try "Test\nTEST\n".write(to: search.appendingPathComponent("a.txt"), atomically: true, encoding: .utf8)
        try "test\n".write(to: search.appendingPathComponent("b.txt"), atomically: true, encoding: .utf8)
        let matched = try await GitChanges.searchFiles("txt", in: search)
        let results = try await GitChanges.searchContent("test", in: search)
        precondition(matched == ["a.txt", "b.txt"] && results.count == 3 && results.groups.map(\.path) == matched)
        precondition(results.groups[0].hits.map(\.line) == [1, 2] && results.groups[1].hits[0].text == "test")
        let counts = DiffLineCounts("diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-old\n+new\n… 差异较长，此处仅显示前 512 KiB。\n")
        precondition(counts.added == 1 && counts.removed == 1 && counts.hunks == 1 && counts.label.hasPrefix("可见"))
        print("PASS in-process search groups hits by path and Rust counts only the visible diff hunks")
        func count(_ p: URL) -> Int {
            (try! fm.contentsOfDirectory(atPath: p.path)).filter { $0.hasPrefix("git-status-") }.count
        }
        let block = a.appendingPathComponent("blocked")
        try Data().write(to: block)
        let changes = GitChanges()
        var errors: [String] = []
        let subscription = changes.$error.compactMap { $0 }.sink { errors.append($0) }
        defer { subscription.cancel() }
        changes.refresh(a)
        try await wait { count(a) == 1 }
        changes.refresh(b, selectFirst: false)
        try await wait { !changes.loading }
        precondition(changes.files.map(\.path) == ["b-first", "last"] && changes.selected == nil)
        for _ in 0..<20 {
            changes.refresh(a)
            changes.refresh(b)
        }
        let preferred = Data("last".utf8).base64EncodedString()
        changes.refresh(a, selectFirst: false, preferredID: preferred)
        try fm.removeItem(at: block)
        try await wait { !changes.loading && !changes.loadingDiff }
        precondition(count(a) == 2 && count(b) == 1)
        precondition(errors.isEmpty && changes.files.map(\.path) == ["a-first", "last"])
        precondition(changes.selected?.path == "last" && changes.diff == "last")
        print("PASS 20 alternating refreshes merge, slow old project allows immediate switch, latest selection survives stale failure")
    }
}
