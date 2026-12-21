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

    @MainActor
    static func main() async throws {
        let fileManager = FileManager.default
        let temporaryRoot = fileManager.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let repository = temporaryRoot.appendingPathComponent("project", isDirectory: true)
        let worktree = temporaryRoot.appendingPathComponent("project-worktree", isDirectory: true)
        let historyWorktree = temporaryRoot.appendingPathComponent("project-worktree-history", isDirectory: true)
        let codexManagedWorktree = temporaryRoot.appendingPathComponent("codex-managed-worktree", isDirectory: true)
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

        let liveCommand = "git worktree add -b feature/files ../project-worktree main"
        precondition(WorktreeDevelopment.directories(fromCommand: liveCommand, workingDirectory: repository)
                     == [worktree.standardizedFileURL],
                     "an executed git worktree add command should resolve its relative path")
        print("PASS resolves a worktree created by a live command")

        _ = try git(repository, "worktree", "add", "-b", "feature/history", historyWorktree.path)
        try "uncommitted\n".write(to: historyWorktree.appendingPathComponent("history.txt"), atomically: true,
                                    encoding: .utf8)
        _ = try git(repository, "worktree", "add", "-b", "feature/codex-managed", codexManagedWorktree.path)
        try "uncommitted\n".write(to: codexManagedWorktree.appendingPathComponent("codex-note.txt"), atomically: true,
                                    encoding: .utf8)
        let rolloutPath = temporaryRoot.appendingPathComponent("rollout.jsonl")
        let recordedToolCall = #"text(await tools.exec_command({cmd:"git worktree add -b feature/history ../project-worktree-history main"}))"#
        let rolloutEvent: [String: Any] = [
            "type": "response_item",
            "payload": ["type": "custom_tool_call", "name": "exec", "input": recordedToolCall]
        ]
        let rolloutData = try JSONSerialization.data(withJSONObject: rolloutEvent)
        try (rolloutData + Data([10])).write(to: rolloutPath)
        let recordedScript = "branch='feature/history'\nworktree='\(historyWorktree.path)'\ngit worktree add \"$worktree\" -b \"$branch\""
        let liveCommandDirectories = WorktreeDevelopment.directories(
            fromRecordedCommand: ["/bin/zsh", "-lc", recordedScript],
            workingDirectory: WorktreeDevelopment.directory(fromRecordedPath: repository.absoluteString)
        )
        let relativeRecordedScript = "worktree='../project-worktree-history'\ngit worktree add \"$worktree\""
        let relativeCommandDirectories = WorktreeDevelopment.directories(
            fromRecordedCommand: ["/bin/zsh", "-lc", relativeRecordedScript],
            workingDirectory: WorktreeDevelopment.directory(fromRecordedPath: repository.absoluteString)
        )
        precondition(liveCommandDirectories == [historyWorktree.standardizedFileURL],
                     "live Codex command arrays should resolve shell variables and file URL working directories: \(liveCommandDirectories.map(\.path))")
        precondition(relativeCommandDirectories == [historyWorktree.standardizedFileURL],
                     "file URL working directories should resolve relative worktree targets")
        print("PASS resolves live Codex command arrays and file URL working directories")
        let live = WorktreeDevelopment.Scanner()
        let command = ["/bin/zsh", "-lc", relativeRecordedScript]
        let livePaths = live.record(command: command, cwd: repository.absoluteString, changes: ["folder/file.txt"])
        precondition(livePaths?.map(\.standardizedFileURL) == [repository, historyWorktree, repository.appendingPathComponent("folder", isDirectory: true)].map(\.standardizedFileURL))
        precondition(live.record(command: command, cwd: repository.absoluteString, changes: ["folder/file.txt"]) == nil)
        let indices = try await ProjectCore.historyIndices(directories: [repository.path, worktree.path],
            candidates: [repository.path, nil, temporaryRoot.path, worktree.path, repository.resolvingSymlinksInPath().path, "relative"])
        precondition(indices == [0, 3, 4])
        print("PASS live directory hints deduplicate and history stays scoped to exact roots")
        let commandExecutionEvent: [String: Any] = [
            "type": "event_msg",
            "payload": [
                "type": "item_completed",
                "item": [
                    "type": "CommandExecution",
                    "command": ["/bin/zsh", "-lc", recordedScript],
                    "cwd": repository.absoluteString
                ]
            ]
        ]
        let commandExecutionData = try JSONSerialization.data(withJSONObject: commandExecutionEvent)
        let commandExecutionRolloutPath = temporaryRoot.appendingPathComponent("command-execution-rollout.jsonl")
        try (commandExecutionData + Data([10])).write(to: commandExecutionRolloutPath)
        let commandExecutionRoots = WorktreeDevelopment.directories(fromRolloutPath: commandExecutionRolloutPath.path,
                                                                     project: repository,
                                                                     defaultWorkingDirectory: repository)
        precondition(commandExecutionRoots == [historyWorktree.standardizedFileURL],
                     "Codex command execution events should recover a variable-based worktree path")
        print("PASS recovers a worktree from Codex CommandExecution history")

        let managedWorktreeEvent: [String: Any] = [
            "type": "event_msg",
            "payload": [
                "type": "item_completed",
                "item": [
                    "type": "CommandExecution",
                    "command": ["/bin/zsh", "-lc", "git switch -c codex-test-doc-20261213 && git status --short"],
                    "cwd": codexManagedWorktree.absoluteString
                ]
            ]
        ]
        let managedWorktreeData = try JSONSerialization.data(withJSONObject: managedWorktreeEvent)
        let managedWorktreeRolloutPath = temporaryRoot.appendingPathComponent("codex-managed-rollout.jsonl")
        try (managedWorktreeData + Data([10])).write(to: managedWorktreeRolloutPath)
        let managedWorktreeRoots = WorktreeDevelopment.directories(fromRolloutPath: managedWorktreeRolloutPath.path,
                                                                    project: repository,
                                                                    defaultWorkingDirectory: repository)
        precondition(managedWorktreeRoots == [codexManagedWorktree.standardizedFileURL],
                     "a CLI session should associate with its linked worktree from command cwd even without a worktree add command")
        print("PASS recovers a Codex CLI worktree from command working directories")

        let historyRoots = WorktreeDevelopment.directories(fromRolloutPath: rolloutPath.path, project: repository,
                                                            defaultWorkingDirectory: repository)
        precondition(historyRoots == [historyWorktree.standardizedFileURL],
                     "a historical session should recover the worktree it created while its cwd stayed at the project root")
        print("PASS recovers a worktree association from a historical tool call")

        let store = WorktreeDevelopmentStore()
        await store.refresh([WorktreeDevelopmentStore.ScanRequest(project: repository, sessions: [
            WorktreeDevelopmentStore.SessionDirectory(id: "history-session", directories: [repository],
                                                      rolloutPath: commandExecutionRolloutPath.path, revision: 0),
            WorktreeDevelopmentStore.SessionDirectory(id: "cli-session", directories: [repository],
                                                      rolloutPath: managedWorktreeRolloutPath.path, revision: 0)
        ])])
        precondition(store.snapshot(for: "history-session")?.root == historyWorktree.standardizedFileURL
                     && store.snapshot(for: "history-session")?.shouldShowFolder == true,
                     "a session at the project root should show the folder for its dirty worktree")
        print("PASS shows a dirty worktree beside its originating session")
        precondition(store.snapshot(for: "cli-session")?.root == codexManagedWorktree.standardizedFileURL
                     && store.snapshot(for: "cli-session")?.shouldShowFolder == true,
                     "a Codex CLI history row at the project root should show the folder for its active linked worktree")
        print("PASS shows a dirty Codex CLI worktree beside its originating session")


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
        let directRequests = [WorktreeDevelopmentStore.ScanRequest(project: repository, sessions: [
            .init(id: "new-worktree", directories: [directWorktree], rolloutPath: nil, revision: 0)
        ])]
        await store.refresh(directRequests)
        precondition(store.snapshot(for: "new-worktree") == nil)
        _ = try git(repository, "worktree", "add", "-b", "feature/direct-merge", directWorktree.path)
        await store.refresh(directRequests)
        precondition(store.snapshot(for: "new-worktree")?.root == directWorktree.standardizedFileURL)
        try "direct merge\n".write(to: directWorktree.appendingPathComponent("direct-merge.txt"), atomically: true, encoding: .utf8)
        _ = try git(directWorktree, "add", "direct-merge.txt")
        _ = try git(directWorktree, "commit", "-m", "direct merge change")
        await store.refresh(directRequests)
        precondition(store.snapshot(for: "new-worktree")?.pendingCommits == 1)
        _ = try git(repository, "merge", "--no-ff", "-m", "merge feature branch", "feature/direct-merge")
        let directMerge = try WorktreeDevelopment.snapshot(sessionDirectory: directWorktree, project: repository)
        precondition(directMerge?.mergeState == .merged && directMerge?.shouldShowFolder == false,
                     "a direct merge into main should hide a clean worktree")
        print("PASS hides a clean worktree after a direct merge into main")
        await store.refresh(directRequests)
        precondition(store.snapshot(for: "new-worktree")?.mergeState == .merged)
        _ = try git(repository, "worktree", "remove", directWorktree.path)
        await store.refresh(directRequests)
        precondition(store.snapshot(for: "new-worktree") == nil)
        print("PASS one scanner invalidates on worktree add, commit, main merge and removal")

        try fileManager.createDirectory(at: unrelated, withIntermediateDirectories: true)
        _ = try git(temporaryRoot, "init", "--initial-branch=main", unrelated.path)
        let other = try WorktreeDevelopment.snapshot(sessionDirectory: unrelated, project: repository)
        precondition(other == nil, "a directory in another repository is not this project's worktree")
        print("PASS ignores directories from another repository")
    }
}
