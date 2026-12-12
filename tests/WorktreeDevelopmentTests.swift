import Foundation

@main
struct WorktreeDevelopmentTests {
    static func git(_ directory: URL, _ arguments: String...) throws -> String {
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
            throw NSError(domain: "WorktreeDevelopmentTests", code: Int(process.terminationStatus),
                          userInfo: [NSLocalizedDescriptionKey: String(decoding: problem, as: UTF8.self)])
        }
        return String(decoding: result, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
    }

    static func main() throws {
        let fileManager = FileManager.default
        let temporaryRoot = fileManager.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let repository = temporaryRoot.appendingPathComponent("project", isDirectory: true)
        let worktree = temporaryRoot.appendingPathComponent("project-worktree", isDirectory: true)
        let unrelated = temporaryRoot.appendingPathComponent("unrelated", isDirectory: true)
        try fileManager.createDirectory(at: temporaryRoot, withIntermediateDirectories: true)
        defer { try? fileManager.removeItem(at: temporaryRoot) }

        _ = try git(temporaryRoot, "init", "--initial-branch=main", repository.path)
        _ = try git(repository, "config", "user.name", "Worktree Test")
        _ = try git(repository, "config", "user.email", "worktree@example.test")
        try "base\n".write(to: repository.appendingPathComponent("tracked.txt"), atomically: true, encoding: .utf8)
        _ = try git(repository, "add", "tracked.txt")
        _ = try git(repository, "commit", "-m", "base")
        _ = try git(repository, "worktree", "add", "-b", "feature/files", worktree.path)

        let roots = try WorktreeDevelopment.worktreeRoots(in: repository)
        precondition(roots == [worktree.standardizedFileURL], "only the linked worktree should be listed")
        print("PASS discovers linked worktree roots for the project")

        let nested = worktree.appendingPathComponent("nested", isDirectory: true)
        try fileManager.createDirectory(at: nested, withIntermediateDirectories: true)
        var snapshot = try WorktreeDevelopment.snapshot(sessionDirectory: nested, project: repository)
        precondition(snapshot?.root == worktree.standardizedFileURL && snapshot?.changedFiles == 0
                     && snapshot?.mergeState == .merged && snapshot?.shouldShowFolder == false,
                     "a clean worktree at the main commit should not show the folder action")
        print("PASS resolves session subdirectories to their worktree root")

        try "changed\n".write(to: worktree.appendingPathComponent("tracked.txt"), atomically: true, encoding: .utf8)
        try "new\n".write(to: worktree.appendingPathComponent("untracked.txt"), atomically: true, encoding: .utf8)
        snapshot = try WorktreeDevelopment.snapshot(sessionDirectory: worktree, project: repository)
        precondition(snapshot?.changedFiles == 2 && snapshot?.shouldShowFolder == true,
                     "modified and untracked files should be counted")
        print("PASS shows staged, unstaged and untracked worktree changes")

        _ = try git(worktree, "add", "tracked.txt", "untracked.txt")
        _ = try git(worktree, "commit", "-m", "worktree implementation")
        snapshot = try WorktreeDevelopment.snapshot(sessionDirectory: worktree, project: repository)
        precondition(snapshot?.changedFiles == 0 && snapshot?.pendingCommits == 1
                     && snapshot?.mergeState == .pending && snapshot?.shouldShowFolder == true,
                     "a clean but unmerged commit should remain available")
        print("PASS keeps the folder visible for a committed worktree branch")

        _ = try git(repository, "merge", "--squash", "feature/files")
        _ = try git(repository, "commit", "-m", "squash merge feature")
        snapshot = try WorktreeDevelopment.snapshot(sessionDirectory: worktree, project: repository)
        precondition(snapshot?.changedFiles == 0 && snapshot?.mergeState == .merged
                     && snapshot?.pendingCommits == 0 && snapshot?.shouldShowFolder == false,
                     "a squash merge with the same changed files should hide the folder")
        print("PASS hides the folder after a squash merge into main")

        try "post-merge edit\n".write(to: worktree.appendingPathComponent("tracked.txt"), atomically: true, encoding: .utf8)
        snapshot = try WorktreeDevelopment.snapshot(sessionDirectory: worktree, project: repository)
        precondition(snapshot?.changedFiles == 1 && snapshot?.shouldShowFolder == true,
                     "new uncommitted work remains visible after an earlier merge")
        print("PASS shows new uncommitted work after merge")

        let directWorktree = temporaryRoot.appendingPathComponent("project-direct-worktree", isDirectory: true)
        _ = try git(repository, "worktree", "add", "-b", "feature/direct-merge", directWorktree.path)
        try "direct merge\n".write(to: directWorktree.appendingPathComponent("direct-merge.txt"), atomically: true, encoding: .utf8)
        _ = try git(directWorktree, "add", "direct-merge.txt")
        _ = try git(directWorktree, "commit", "-m", "direct merge change")
        _ = try git(repository, "merge", "--no-ff", "-m", "merge feature branch", "feature/direct-merge")
        let directMerge = try WorktreeDevelopment.snapshot(sessionDirectory: directWorktree, project: repository)
        precondition(directMerge?.mergeState == .merged && directMerge?.shouldShowFolder == false,
                     "a direct merge into main should hide a clean worktree")
        print("PASS hides a clean worktree after a direct merge into main")

        try fileManager.createDirectory(at: unrelated, withIntermediateDirectories: true)
        _ = try git(temporaryRoot, "init", "--initial-branch=main", unrelated.path)
        let other = try WorktreeDevelopment.snapshot(sessionDirectory: unrelated, project: repository)
        precondition(other == nil, "a directory in another repository is not this project's worktree")
        print("PASS ignores directories from another repository")
    }
}
