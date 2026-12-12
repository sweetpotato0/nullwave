import Foundation
import Combine
import CoreServices
import AppKit

enum WorktreeMergeState: Equatable {
    case merged
    case pending
    case unknown
}

struct WorktreeDevelopmentSnapshot: Equatable, Identifiable {
    let root: URL
    let branch: String?
    let changedFiles: Int?
    let pendingCommits: Int?
    let mergeState: WorktreeMergeState

    var id: String { root.path }
    var shouldShowFolder: Bool {
        (changedFiles ?? 0) > 0 || mergeState != .merged
    }

    var badge: String? {
        if let changedFiles, changedFiles > 0 { return String(changedFiles) }
        if let pendingCommits, pendingCommits > 0 { return "↑\(pendingCommits)" }
        return nil
    }

    var help: String {
        if let changedFiles, changedFiles > 0 {
            return "查看 Worktree 文件，\(changedFiles) 个未提交文件"
        }
        if let pendingCommits, pendingCommits > 0 {
            return "查看 Worktree 文件，\(pendingCommits) 个提交尚未进入 main"
        }
        if mergeState == .unknown {
            return "查看 Worktree 文件，暂时无法确认是否已合并到 main"
        }
        return "查看 Worktree 文件"
    }
}

enum WorktreeDevelopment {
    private struct CommandResult {
        let output: Data
        let status: Int32
    }

    static func worktreeRoots(in project: URL) throws -> [URL] {
        let projectRoot = try path(in: project, arguments: ["rev-parse", "--show-toplevel"])
        let repository = URL(fileURLWithPath: projectRoot, isDirectory: true)
        let data = try run(in: repository, arguments: ["worktree", "list", "--porcelain", "-z"])
        let commonDirectory = try path(in: repository, arguments: ["rev-parse", "--path-format=absolute", "--git-common-dir"])
        let common = canonical(URL(fileURLWithPath: commonDirectory))
        return data.split(separator: 0).compactMap { field -> URL? in
            guard field.starts(with: Data("worktree ".utf8)) else { return nil }
            let value = Data(field.dropFirst("worktree ".utf8.count))
            let url = canonical(URL(fileURLWithPath: String(decoding: value, as: UTF8.self), isDirectory: true))
            guard url != canonical(URL(fileURLWithPath: projectRoot)),
                  let candidateCommon = try? path(in: url, arguments: ["rev-parse", "--path-format=absolute", "--git-common-dir"]),
                  canonical(URL(fileURLWithPath: candidateCommon)) == common else { return nil }
            return url
        }
    }

    static func repositoryWatchRoots(in project: URL) throws -> [URL] {
        let top = try path(in: project, arguments: ["rev-parse", "--show-toplevel"])
        let common = try path(in: project, arguments: ["rev-parse", "--path-format=absolute", "--git-common-dir"])
        return Array(Set([top, common].map { canonical(URL(fileURLWithPath: $0, isDirectory: true)) }))
    }

    static func snapshot(sessionDirectory: URL, project: URL) throws -> WorktreeDevelopmentSnapshot? {
        try snapshots(sessionDirectories: [sessionDirectory], project: project).first
    }

    static func snapshots(sessionDirectories: [URL], project: URL) throws -> [WorktreeDevelopmentSnapshot] {
        let roots = try worktreeRoots(in: project)
        let directories = Set(sessionDirectories.map(canonical))
        let matching = roots.filter { root in
            directories.contains { isWithin($0, root: root) }
        }
        return matching.map { (try? inspect($0)) ?? unknownSnapshot($0) }
    }

    private static func unknownSnapshot(_ root: URL) -> WorktreeDevelopmentSnapshot {
        WorktreeDevelopmentSnapshot(root: root, branch: nil, changedFiles: nil, pendingCommits: nil, mergeState: .unknown)
    }

    private static func inspect(_ root: URL) throws -> WorktreeDevelopmentSnapshot {
        let branch = try? path(in: root, arguments: ["branch", "--show-current"])
        let status = try run(in: root, arguments: ["status", "--porcelain=v1", "-z", "--untracked-files=all"])
        let changedFiles = status.split(separator: 0).count
        let head = try path(in: root, arguments: ["rev-parse", "--verify", "HEAD"])
        let mainReferences = ["refs/heads/main", "refs/remotes/origin/main",
                              "refs/heads/master", "refs/remotes/origin/master"]
        let available = mainReferences.filter { referenceExists($0, in: root) }
        guard !available.isEmpty else {
            return WorktreeDevelopmentSnapshot(root: root, branch: branch, changedFiles: changedFiles,
                                               pendingCommits: nil, mergeState: .unknown)
        }

        var pendingCounts = [Int]()
        for reference in available {
            if isAncestor(head, of: reference, in: root) || hasSameBranchChanges(head, as: reference, in: root) {
                return WorktreeDevelopmentSnapshot(root: root, branch: branch, changedFiles: changedFiles,
                                                   pendingCommits: 0, mergeState: .merged)
            }
            if let count = try? path(in: root, arguments: ["rev-list", "--count", "\(reference)..\(head)"]),
               let value = Int(count) {
                pendingCounts.append(value)
            }
        }
        return WorktreeDevelopmentSnapshot(root: root, branch: branch, changedFiles: changedFiles,
                                           pendingCommits: pendingCounts.max(), mergeState: .pending)
    }

    private static func referenceExists(_ reference: String, in root: URL) -> Bool {
        guard let result = try? command(in: root, arguments: ["rev-parse", "--verify", "--quiet", "\(reference)^{commit}"]).get() else {
            return false
        }
        return result.status == 0
    }

    private static func isAncestor(_ commit: String, of reference: String, in root: URL) -> Bool {
        let result = command(in: root, arguments: ["merge-base", "--is-ancestor", commit, reference])
        return (try? result.get().status) == 0
    }

    private static func hasSameBranchChanges(_ head: String, as reference: String, in root: URL) -> Bool {
        guard let base = try? path(in: root, arguments: ["merge-base", reference, head]),
              let changed = try? run(in: root, arguments: ["diff", "--name-only", "-z", "--no-renames", base, head]),
              let headTree = try? treeEntries(head, in: root),
              let targetTree = try? treeEntries(reference, in: root) else { return false }
        let paths = changed.split(separator: 0)
        return paths.allSatisfy { headTree[$0] == targetTree[$0] }
    }

    private static func treeEntries(_ reference: String, in root: URL) throws -> [Data: Data] {
        let data = try run(in: root, arguments: ["ls-tree", "-r", "-z", "--full-tree", reference])
        var entries = [Data: Data]()
        for record in data.split(separator: 0) {
            guard let separator = record.firstIndex(of: 9) else { continue }
            entries[Data(record.suffix(from: record.index(after: separator)))] = Data(record.prefix(upTo: separator))
        }
        return entries
    }

    private static func isWithin(_ directory: URL, root: URL) -> Bool {
        let rootComponents = root.pathComponents
        return directory.pathComponents.count >= rootComponents.count
            && directory.pathComponents.prefix(rootComponents.count).elementsEqual(rootComponents)
    }

    private static func canonical(_ url: URL) -> URL {
        url.standardizedFileURL.resolvingSymlinksInPath()
    }

    private static func path(in directory: URL, arguments: [String]) throws -> String {
        String(decoding: try run(in: directory, arguments: arguments), as: UTF8.self)
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private static func run(in directory: URL, arguments: [String]) throws -> Data {
        let result = try command(in: directory, arguments: arguments).get()
        guard result.status == 0 else {
            throw NSError(domain: "WorktreeDevelopment", code: Int(result.status),
                          userInfo: [NSLocalizedDescriptionKey: String(decoding: result.output, as: UTF8.self)])
        }
        return result.output
    }

    private static func command(in directory: URL, arguments: [String]) -> Result<CommandResult, Error> {
        do {
            let process = Process()
            process.executableURL = URL(fileURLWithPath: "/usr/bin/git")
            process.arguments = ["--no-optional-locks", "-C", directory.path] + arguments
            var environment = ProcessInfo.processInfo.environment
            environment.removeValue(forKey: "GIT_DIR")
            environment.removeValue(forKey: "GIT_WORK_TREE")
            environment.removeValue(forKey: "GIT_INDEX_FILE")
            process.environment = environment
            let output = Pipe()
            let errors = Pipe()
            process.standardOutput = output
            process.standardError = errors

            var stdout = Data()
            var stderr = Data()
            let group = DispatchGroup()
            group.enter()
            DispatchQueue.global(qos: .utility).async {
                stdout = output.fileHandleForReading.readDataToEndOfFile()
                group.leave()
            }
            group.enter()
            DispatchQueue.global(qos: .utility).async {
                stderr = errors.fileHandleForReading.readDataToEndOfFile()
                group.leave()
            }
            try process.run()
            process.waitUntilExit()
            group.wait()
            let result = CommandResult(output: process.terminationStatus == 0 ? stdout : stderr,
                                       status: process.terminationStatus)
            return .success(result)
        } catch {
            return .failure(error)
        }
    }
}

private final class WorktreeFileEvents {
    let updates: AsyncStream<Void>
    private let continuation: AsyncStream<Void>.Continuation
    private var stream: FSEventStreamRef?

    init(_ root: URL) {
        var sink: AsyncStream<Void>.Continuation!
        updates = AsyncStream(bufferingPolicy: .bufferingNewest(1)) { sink = $0 }
        continuation = sink
        var context = FSEventStreamContext(version: 0, info: Unmanaged.passUnretained(self).toOpaque(),
                                           retain: nil, release: nil, copyDescription: nil)
        let callback: FSEventStreamCallback = { _, pointer, _, _, _, _ in
            guard let pointer else { return }
            Unmanaged<WorktreeFileEvents>.fromOpaque(pointer).takeUnretainedValue().continuation.yield(())
        }
        stream = FSEventStreamCreate(nil, callback, &context, [root.path] as CFArray,
                                     FSEventStreamEventId(kFSEventStreamEventIdSinceNow), 1.2, 0)
        guard let stream else { continuation.finish(); return }
        FSEventStreamSetDispatchQueue(stream, .main)
        if !FSEventStreamStart(stream) {
            FSEventStreamInvalidate(stream)
            FSEventStreamRelease(stream)
            self.stream = nil
            continuation.finish()
        }
    }

    deinit {
        if let stream {
            FSEventStreamStop(stream)
            FSEventStreamInvalidate(stream)
            FSEventStreamRelease(stream)
        }
        continuation.finish()
    }
}

@MainActor
final class WorktreeDevelopmentStore: ObservableObject {
    struct ScanRequest {
        let project: URL
        let directories: [URL]
    }

    @Published private(set) var snapshots: [String: WorktreeDevelopmentSnapshot] = [:]
    private var generation = 0
    private var latestRequests = [ScanRequest]()
    private var watchers: [String: WorktreeFileEvents] = [:]
    private var watchTasks: [String: Task<Void, Never>] = [:]
    private var refreshTask: Task<Void, Never>?

    func snapshot(for directory: URL?) -> WorktreeDevelopmentSnapshot? {
        guard let directory else { return nil }
        return snapshots.values.first { candidate in
            let root = candidate.root.pathComponents
            let path = directory.standardizedFileURL.pathComponents
            return path.count >= root.count && path.prefix(root.count).elementsEqual(root)
        }
    }

    func refresh(_ requests: [ScanRequest]) async {
        generation += 1
        let requestedGeneration = generation
        latestRequests = requests
        let values = await Task.detached(priority: .utility) {
            var result = [String: WorktreeDevelopmentSnapshot]()
            var watchRoots = Set<String>()
            for request in requests {
                for root in (try? WorktreeDevelopment.repositoryWatchRoots(in: request.project)) ?? [] {
                    watchRoots.insert(root.path)
                }
                guard let snapshots = try? WorktreeDevelopment.snapshots(
                    sessionDirectories: request.directories, project: request.project
                ) else { continue }
                for snapshot in snapshots { result[snapshot.root.path] = snapshot }
            }
            watchRoots.formUnion(result.keys)
            return (result, watchRoots)
        }.value
        guard generation == requestedGeneration else { return }
        snapshots = values.0
        updateWatchers(values.1)
    }

    private func updateWatchers(_ roots: Set<String>) {
        for path in watchers.keys where !roots.contains(path) {
            watchers[path] = nil
            watchTasks[path]?.cancel()
            watchTasks[path] = nil
        }
        for path in roots where watchers[path] == nil {
            let monitor = WorktreeFileEvents(URL(fileURLWithPath: path, isDirectory: true))
            watchers[path] = monitor
            watchTasks[path] = Task { [weak self, monitor] in
                for await _ in monitor.updates {
                    guard !Task.isCancelled, let self, NSApp.isActive else { continue }
                    self.scheduleRefresh()
                }
            }
        }
    }

    private func scheduleRefresh() {
        refreshTask?.cancel()
        refreshTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 350_000_000)
            guard !Task.isCancelled, let self else { return }
            await self.refresh(self.latestRequests)
        }
    }

    deinit {
        watchTasks.values.forEach { $0.cancel() }
        refreshTask?.cancel()
    }
}
