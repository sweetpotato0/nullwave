import Foundation
import Combine
import CoreServices
import AppKit

enum WorktreeMergeState: String, Decodable {
    case merged
    case pending
    case unknown
}

struct WorktreeDevelopmentSnapshot: Equatable, Identifiable, Decodable {
    enum CodingKeys: CodingKey { case root, branch, changedFiles, pendingCommits, mergeState }

    init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decode(String.self, forKey: .root)
        root = URL(fileURLWithPath: id, isDirectory: true).standardizedFileURL
        branch = try values.decodeIfPresent(String.self, forKey: .branch)
        changedFiles = try values.decodeIfPresent(Int.self, forKey: .changedFiles)
        pendingCommits = try values.decodeIfPresent(Int.self, forKey: .pendingCommits)
        mergeState = try values.decode(WorktreeMergeState.self, forKey: .mergeState)
    }

    let root: URL
    let branch: String?
    let changedFiles: Int?
    let pendingCommits: Int?
    let mergeState: WorktreeMergeState

    let id: String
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

enum ProjectCore {
    static func request<T: Decodable>(_ data: Data, scanner: WorktreeDevelopment.Scanner? = nil) throws -> T {
        try Task.checkCancellation()
        var reply = Data()
        defer { withExtendedLifetime(scanner) {} }
        let success = withUnsafeMutablePointer(to: &reply) { pointer in
            data.withUnsafeBytes { buffer in
                nw_project_query(scanner?.handle, buffer.bindMemory(to: UInt8.self).baseAddress, data.count,
                            { Task.isCancelled }, pointer) { context, bytes, count in
                    guard let context, let bytes else { return }
                    context.assumingMemoryBound(to: Data.self).pointee = Data(bytes: bytes, count: count)
                }
            }
        }
        try Task.checkCancellation()
        guard success else {
            guard !reply.isEmpty else { throw CocoaError(.fileReadUnknown) }
            throw NSError(domain: "Workbench.Core", code: 1,
                          userInfo: [NSLocalizedDescriptionKey: String(decoding: reply, as: UTF8.self)])
        }
        return try JSONDecoder().decode(T.self, from: reply)
    }

    // The nonisolated async boundary keeps encoding, storage access and
    // decoding off the main actor, preserving cancellation of the caller.
    static func query<Q: Encodable, T: Decodable>(_ parameters: Q) async throws -> T {
        try Task.checkCancellation()
        return try request(JSONEncoder().encode(parameters))
    }

    static func historyIndices(directories: [String], candidates: [String?]) async throws -> [Int] {
        struct Page: Encodable {
            let operation = "historyDirectories"
            let directories: [String]
            let candidates: [String?]
        }
        return try await query(Page(directories: directories, candidates: candidates))
    }
}

enum WorktreeDevelopment {
    // Owned by a sidebar or session. Workers retain the handle through a scan. Rust
    // serializes access when a cancelled scan is still unwinding.
    final class Scanner: @unchecked Sendable {
        let handle = nw_scanner_create()
        deinit { nw_scanner_free(handle) }

        func record(command: Any?, cwd: String?, changes: [String]) -> [URL]? {
            var args: [String: Any] = ["operation": "liveDirectories", "changes": changes]
            args["cwd"] = cwd
            if command is String || command is [String] { args["command"] = command }
            guard let data = try? JSONSerialization.data(withJSONObject: args),
                  let paths: [String] = try? ProjectCore.request(data, scanner: self) as [String]? else { return nil }
            return paths.map { URL(fileURLWithPath: $0, isDirectory: true) }
        }
    }

    struct Results: Decodable {
        let snapshots: [WorktreeDevelopmentSnapshot]
        let sessionRoots: [String: String]
        let watchRoots: Set<String>
    }

    static func worktreeRoots(in project: URL) throws -> [URL] {
        let paths: [String] = try ProjectCore.request(JSONEncoder().encode(["operation": "roots", "project": project.path]))
        return paths.map { URL(fileURLWithPath: $0, isDirectory: true).standardizedFileURL }
    }

    static func branch(in project: URL) throws -> String {
        try ProjectCore.request(JSONEncoder().encode(["operation": "branch", "project": project.path]))
    }

    static func scan(_ projects: [WorktreeDevelopmentStore.ScanRequest], scanner: Scanner,
                     events: Set<String>? = nil) throws -> Results {
        struct Batch: Encodable {
            let operation = "scan"
            let projects: [WorktreeDevelopmentStore.ScanRequest]
            let events: Set<String>?
        }
        return try ProjectCore.request(JSONEncoder().encode(Batch(projects: projects, events: events)), scanner: scanner)
    }

    static func snapshot(sessionDirectory: URL, project: URL) throws -> WorktreeDevelopmentSnapshot? {
        let session = WorktreeDevelopmentStore.SessionDirectory(id: "single", directories: [sessionDirectory],
                                                               rolloutPath: nil, revision: 0)
        return try scan([.init(project: project, sessions: [session])], scanner: Scanner()).snapshots.first
    }

    static func directories(fromCommand command: String, workingDirectory: URL?) -> [URL] {
        directories(fromRecordedCommand: command, workingDirectory: workingDirectory)
    }

    static func directories(fromRecordedCommand command: Any?, workingDirectory: URL?) -> [URL] {
        guard let command, command is String || command is [String] else { return [] }
        var args: [String: Any] = ["operation": "directories", "command": command]
        args["cwd"] = workingDirectory?.path
        guard let data = try? JSONSerialization.data(withJSONObject: args),
              let paths: [String] = try? ProjectCore.request(data) else { return [] }
        return paths.map { URL(fileURLWithPath: $0, isDirectory: true).standardizedFileURL }
    }

    static func directory(fromRecordedPath path: String) -> URL {
        if let url = URL(string: path), url.isFileURL { return url.standardizedFileURL }
        return URL(fileURLWithPath: path, isDirectory: true).standardizedFileURL
    }

    static func directories(fromRolloutPath path: String, project: URL, defaultWorkingDirectory: URL?) -> [URL] {
        let session = WorktreeDevelopmentStore.SessionDirectory(id: "history", directories: [defaultWorkingDirectory].compactMap { $0 },
                                                               rolloutPath: path, revision: 0)
        return (try? scan([.init(project: project, sessions: [session])], scanner: Scanner()).snapshots.map(\.root)) ?? []
    }

    static func isWithin(_ directory: URL, root: URL) -> Bool {
        directory.pathComponents.starts(with: root.pathComponents)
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
    struct SessionDirectory: Equatable, Encodable {
        let id: String
        let directories: [URL]
        let rolloutPath: String?
        let revision: Int

        enum CodingKeys: CodingKey { case id, directories, rolloutPath }
        func encode(to encoder: Encoder) throws {
            var values = encoder.container(keyedBy: CodingKeys.self)
            try values.encode(id, forKey: .id)
            try values.encode(directories.map(\.path), forKey: .directories)
            try values.encodeIfPresent(rolloutPath, forKey: .rolloutPath)
        }
    }

    struct ScanRequest: Equatable, Encodable {
        let project: URL
        let sessions: [SessionDirectory]

        enum CodingKeys: CodingKey { case project, sessions }
        func encode(to encoder: Encoder) throws {
            var values = encoder.container(keyedBy: CodingKeys.self)
            try values.encode(project.path, forKey: .project)
            try values.encode(sessions, forKey: .sessions)
        }
    }

    @Published private(set) var snapshots: [String: WorktreeDevelopmentSnapshot] = [:]
    @Published private(set) var sessionRoots: [String: String] = [:]
    private let scanner = WorktreeDevelopment.Scanner()
    private var generation = 0
    private var latestRequests = [ScanRequest]()
    private var pendingEvents = Set<String>()
    private var watchers: [String: WorktreeFileEvents] = [:]
    private var watchTasks: [String: Task<Void, Never>] = [:]
    private var refreshTask: Task<Void, Never>?
    private var scanTask: Task<WorktreeDevelopment.Results?, Never>?

    func snapshot(for sessionID: String) -> WorktreeDevelopmentSnapshot? {
        guard let root = sessionRoots[sessionID] else { return nil }
        return snapshots[root]
    }

    func refresh(_ requests: [ScanRequest]) async {
        guard !Task.isCancelled else { return }
        refreshTask?.cancel()
        refreshTask = nil
        latestRequests = requests
        await scan(requests, events: nil)
    }

    private func scan(_ requests: [ScanRequest], events: Set<String>?) async {
        scanTask?.cancel()
        generation += 1
        let requestedGeneration = generation
        // New events arriving during this scan are retained for the next one.
        let consumed = pendingEvents
        pendingEvents.removeAll(keepingCapacity: true)
        let task = Task.detached(priority: .utility) { [scanner] in
            try? WorktreeDevelopment.scan(requests, scanner: scanner, events: events)
        }
        scanTask = task
        let values = await withTaskCancellationHandler {
            await task.value
        } onCancel: { task.cancel() }
        guard generation == requestedGeneration else { return }
        scanTask = nil
        guard let values, !Task.isCancelled else {
            pendingEvents.formUnion(consumed)
            return
        }
        let updated = Dictionary(uniqueKeysWithValues: values.snapshots.map { ($0.id, $0) })
        if snapshots != updated { snapshots = updated }
        if sessionRoots != values.sessionRoots { sessionRoots = values.sessionRoots }
        updateWatchers(values.watchRoots)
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
                    guard !Task.isCancelled, let self else { return }
                    self.pendingEvents.insert(path)
                    if NSApp?.isActive == true { self.scheduleRefresh() }
                }
            }
        }
    }

    private func scheduleRefresh() {
        guard refreshTask == nil else { return }
        refreshTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 350_000_000)
            guard !Task.isCancelled, let self else { return }
            // Never interrupt a full refresh just for a rollout append.
            if let scanTask = self.scanTask { _ = await scanTask.value }
            guard !Task.isCancelled else { return }
            self.refreshTask = nil
            if !self.pendingEvents.isEmpty {
                await self.scan(self.latestRequests, events: self.pendingEvents)
            }
        }
    }

    deinit {
        watchTasks.values.forEach { $0.cancel() }
        refreshTask?.cancel()
        scanTask?.cancel()
    }
}
