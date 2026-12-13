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

    private struct RecordedCommand {
        let command: String
        let workingDirectory: URL?
    }

    struct RolloutCacheEntry {
        let size: UInt64
        let modified: Date
        let offset: UInt64
        let directories: [URL]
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
        return matching.map { (try? inspect($0)) ?? unknownSnapshotForStore($0) }
    }

    static func directories(fromCommand command: String, workingDirectory: URL?) -> [URL] {
        var directories = [URL]()
        for words in commandWordLists(command) {
            var commandDirectory = workingDirectory
            var index = 0
            while index < words.count {
                guard URL(fileURLWithPath: words[index]).lastPathComponent == "git" else {
                    index += 1
                    continue
                }

                var gitIndex = index + 1
                var gitDirectory = commandDirectory
                while gitIndex < words.count {
                    if words[gitIndex] == "-C", gitIndex + 1 < words.count {
                        gitDirectory = resolve(words[gitIndex + 1], from: gitDirectory)
                        gitIndex += 2
                    } else if words[gitIndex].hasPrefix("-C"), words[gitIndex].count > 2 {
                        gitDirectory = resolve(String(words[gitIndex].dropFirst(2)), from: gitDirectory)
                        gitIndex += 1
                    } else if ["-c", "--config-env", "--git-dir", "--work-tree", "--namespace", "--exec-path"].contains(words[gitIndex]),
                              gitIndex + 1 < words.count {
                        gitIndex += 2
                    } else if words[gitIndex] == "--" {
                        gitIndex += 1
                        break
                    } else if words[gitIndex].hasPrefix("-") {
                        gitIndex += 1
                    } else {
                        break
                    }
                }

                guard gitIndex + 1 < words.count,
                      words[gitIndex] == "worktree", words[gitIndex + 1] == "add" else {
                    index += 1
                    continue
                }
                if let target = worktreeAddPath(Array(words.dropFirst(gitIndex + 2)), from: gitDirectory) {
                    directories.append(target)
                }
                commandDirectory = gitDirectory
                index = gitIndex + 2
            }

            for index in words.indices where words[index] == "-C" && index + 1 < words.count {
                if let directory = resolve(words[index + 1], from: workingDirectory) {
                    directories.append(directory)
                }
            }
        }
        return unique(directories)
    }

    static func directories(fromRecordedCommand command: Any?, workingDirectory: URL?) -> [URL] {
        unique(commandStrings(from: command).flatMap { directories(fromCommand: $0, workingDirectory: workingDirectory) })
    }

    static func directory(fromRecordedPath path: String) -> URL {
        directoryURL(from: path)
    }

    static func createsWorktree(fromCommand command: String) -> Bool {
        commandWordLists(command).contains { words in
            guard words.contains(where: { URL(fileURLWithPath: $0).lastPathComponent == "git" }) else { return false }
            return words.indices.contains { index in
                index + 1 < words.count && words[index] == "worktree" && words[index + 1] == "add"
            }
        }
    }

    static func directories(fromRolloutPath rolloutPath: String, project: URL,
                            defaultWorkingDirectory: URL?) -> [URL] {
        guard let roots = try? worktreeRoots(in: project) else { return [] }
        let directories = updatedRolloutDirectories(at: rolloutPath,
                                                    defaultWorkingDirectory: defaultWorkingDirectory,
                                                    previous: nil)?.directories ?? []
        return roots.filter { root in directories.contains { isWithin($0, root: root) } }
    }

    static func updatedRolloutDirectories(at rolloutPath: String, defaultWorkingDirectory: URL?,
                                          previous: RolloutCacheEntry?) -> RolloutCacheEntry? {
        guard let identity = rolloutIdentity(at: rolloutPath),
              let file = try? FileHandle(forReadingFrom: URL(fileURLWithPath: rolloutPath)) else { return nil }
        defer { try? file.close() }
        let isAppend = previous.map { identity.size > $0.size && identity.modified >= $0.modified } ?? false
        let start = isAppend ? (previous?.offset ?? 0) : 0
        try? file.seek(toOffset: start)
        guard let scan = recordedCommands(from: file, offset: start) else { return nil }
        let directories = scan.commands.flatMap { command in
            let workingDirectory = command.workingDirectory ?? defaultWorkingDirectory
            return (workingDirectory.map { [canonical($0)] } ?? [])
                + self.directories(fromCommand: command.command, workingDirectory: workingDirectory)
        }
        let earlier = isAppend ? previous?.directories ?? [] : []
        return RolloutCacheEntry(size: identity.size, modified: identity.modified, offset: scan.offset,
                                 directories: unique(earlier + directories))
    }

    static func rolloutIdentity(at path: String) -> (size: UInt64, modified: Date)? {
        guard let attributes = try? FileManager.default.attributesOfItem(atPath: path),
              let size = attributes[.size] as? NSNumber,
              let modified = attributes[.modificationDate] as? Date else { return nil }
        return (size.uint64Value, modified)
    }

    static func isWithin(_ directory: URL, root: URL) -> Bool {
        let rootComponents = root.pathComponents
        return directory.pathComponents.count >= rootComponents.count
            && directory.pathComponents.prefix(rootComponents.count).elementsEqual(rootComponents)
    }

    private static func worktreeAddPath(_ arguments: [String], from directory: URL?) -> URL? {
        var index = 0
        while index < arguments.count {
            let argument = arguments[index]
            if argument == "--" {
                index += 1
                break
            }
            if argument == "-b" || argument == "-B" || argument == "--branch" || argument == "--reason" {
                index += min(2, arguments.count - index)
            } else if argument.hasPrefix("-") {
                index += 1
            } else {
                break
            }
        }
        guard index < arguments.count else { return nil }
        return resolve(arguments[index], from: directory)
    }

    private static func resolve(_ path: String, from directory: URL?) -> URL? {
        guard !path.isEmpty, path != "-" else { return nil }
        if path.hasPrefix("/") { return canonical(URL(fileURLWithPath: path, isDirectory: true)) }
        guard let directory else { return nil }
        let candidate = URL(fileURLWithPath: path, relativeTo: directory).standardizedFileURL
        return canonical(candidate)
    }

    private static func commandWordLists(_ command: String) -> [[String]] {
        let words = expandedShellWords(shellWords(command))
        var results = [words]
        for index in words.indices where ["-c", "-lc", "-ilc"].contains(words[index]) {
            if index + 1 < words.count { results.append(contentsOf: commandWordLists(words[index + 1])) }
        }
        return results
    }

    private static func shellWords(_ value: String) -> [String] {
        var words = [String]()
        var word = ""
        var quote: Character?
        var escaped = false
        for character in value {
            if escaped {
                word.append(character)
                escaped = false
            } else if character == "\\", quote != "'" {
                escaped = true
            } else if let activeQuote = quote {
                if character == activeQuote { quote = nil } else { word.append(character) }
            } else if character == "'" || character == "\"" {
                quote = character
            } else if character.isWhitespace || [";", "|", "&"].contains(character) {
                if !word.isEmpty { words.append(word); word = "" }
            } else {
                word.append(character)
            }
        }
        if escaped { word.append("\\") }
        if !word.isEmpty { words.append(word) }
        return words
    }

    private static func expandedShellWords(_ words: [String]) -> [String] {
        var variables = [String: String]()
        return words.map { word in
            guard let separator = word.firstIndex(of: "=") else { return expandVariables(in: word, using: variables) }
            let name = String(word[..<separator])
            guard isShellIdentifier(name) else { return expandVariables(in: word, using: variables) }
            let value = expandVariables(in: String(word[word.index(after: separator)...]), using: variables)
            variables[name] = value
            return "\(name)=\(value)"
        }
    }

    private static func expandVariables(in value: String, using variables: [String: String]) -> String {
        let characters = Array(value)
        var expanded = ""
        var index = 0
        while index < characters.count {
            guard characters[index] == "$", index + 1 < characters.count else {
                expanded.append(characters[index])
                index += 1
                continue
            }

            let start = index
            index += 1
            let braced = characters[index] == "{"
            if braced { index += 1 }
            let nameStart = index
            while index < characters.count,
                  characters[index].isLetter || characters[index].isNumber || characters[index] == "_" {
                index += 1
            }
            let name = String(characters[nameStart..<index])
            if braced, index < characters.count, characters[index] == "}" { index += 1 }
            guard !name.isEmpty, let replacement = variables[name] else {
                expanded.append(contentsOf: characters[start..<index])
                continue
            }
            expanded.append(replacement)
        }
        return expanded
    }

    private static func isShellIdentifier(_ value: String) -> Bool {
        guard let first = value.first, first.isLetter || first == "_" else { return false }
        return value.dropFirst().allSatisfy { $0.isLetter || $0.isNumber || $0 == "_" }
    }

    private static func commandStrings(from value: Any?) -> [String] {
        if let command = value as? String, !command.isEmpty { return [command] }
        guard let arguments = value as? [String], !arguments.isEmpty else { return [] }
        let executable = URL(fileURLWithPath: arguments[0]).lastPathComponent.lowercased()
        if ["sh", "bash", "zsh", "dash", "ksh"].contains(executable), arguments.count > 2,
           let commandFlag = arguments.dropFirst().first(where: { ["-c", "-lc", "-ilc"].contains($0) }),
           let flagIndex = arguments.firstIndex(of: commandFlag), flagIndex + 1 < arguments.count {
            return [arguments[flagIndex + 1]]
        }
        return [arguments.map(quoteShellArgument).joined(separator: " ")]
    }

    private static func quoteShellArgument(_ value: String) -> String {
        "'" + value.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }

    private static func directoryURL(from value: String) -> URL {
        if let url = URL(string: value), url.isFileURL { return canonical(url) }
        return canonical(URL(fileURLWithPath: value, isDirectory: true))
    }

    private static func recordedCommands(from file: FileHandle, offset: UInt64) -> (commands: [RecordedCommand], offset: UInt64)? {
        try? file.seek(toOffset: offset)
        var buffer = Data()
        var completeOffset = offset
        var commands = [RecordedCommand]()
        func consume(_ line: Data) {
            guard line.range(of: Data("custom_tool_call".utf8)) != nil
                    || line.range(of: Data("item_started".utf8)) != nil
                    || line.range(of: Data("item_completed".utf8)) != nil
                    || line.range(of: Data("commandExecution".utf8)) != nil
                    || line.range(of: Data("fileChange".utf8)) != nil
                    || line.range(of: Data("CommandExecution".utf8)) != nil
                    || line.range(of: Data("FileChange".utf8)) != nil else { return }
            guard let value = try? JSONSerialization.jsonObject(with: line) as? [String: Any],
                  let payload = value["payload"] as? [String: Any] else { return }
            if let item = payload["item"] as? [String: Any],
               ["commandexecution", "filechange"].contains((item["type"] as? String ?? "").lowercased()) {
                let cwd = (item["cwd"] as? String).map(directoryURL(from:))
                for command in commandStrings(from: item["command"]) {
                    commands.append(RecordedCommand(command: command, workingDirectory: cwd))
                }
            }
            guard (payload["type"] as? String)?.lowercased() == "custom_tool_call",
                  let input = payload["input"] as? String else { return }
            for command in propertyValues(named: "cmd", in: input) {
                commands.append(RecordedCommand(command: command, workingDirectory: nil))
            }
        }

        while true {
            let nextChunk: Data?
            do {
                nextChunk = try file.read(upToCount: 64 * 1024)
            } catch {
                return nil
            }
            guard let chunk = nextChunk, !chunk.isEmpty else { break }
            buffer.append(chunk)
            while let newline = buffer.firstIndex(of: 10) {
                consume(Data(buffer[..<newline]))
                buffer.removeSubrange(...newline)
                completeOffset += UInt64(newline + 1)
            }
        }
        return (commands, completeOffset)
    }

    private static func propertyValues(named name: String, in source: String) -> [String] {
        let escapedName = NSRegularExpression.escapedPattern(for: name)
        let pattern = "[\\\"']?" + escapedName + "[\\\"']?\\s*:\\s*(?:\\\"((?:\\\\.|[^\\\"\\\\])*)\\\"|'((?:\\\\.|[^'\\\\])*)')"
        guard let expression = try? NSRegularExpression(pattern: pattern) else { return [] }
        let full = NSRange(source.startIndex..., in: source)
        return expression.matches(in: source, range: full).compactMap { match in
            if let range = Range(match.range(at: 1), in: source),
               let data = try? JSONSerialization.data(withJSONObject: String(source[range]), options: [.fragmentsAllowed]),
               let encoded = String(data: data, encoding: .utf8),
               let decoded = try? JSONSerialization.jsonObject(with: Data(encoded.utf8), options: [.fragmentsAllowed]) as? String {
                return decoded
            }
            if let range = Range(match.range(at: 2), in: source) {
                return String(source[range]).replacingOccurrences(of: "\\'", with: "'")
            }
            return nil
        }
    }

    static func unknownSnapshotForStore(_ root: URL) -> WorktreeDevelopmentSnapshot {
        WorktreeDevelopmentSnapshot(root: root, branch: nil, changedFiles: nil, pendingCommits: nil, mergeState: .unknown)
    }

    static func inspect(_ root: URL) throws -> WorktreeDevelopmentSnapshot {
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

    private static func unique(_ directories: [URL]) -> [URL] {
        var seen = Set<String>()
        return directories.filter { seen.insert($0.path).inserted }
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
    struct SessionDirectory {
        let id: String
        let directories: [URL]
        let rolloutPath: String?
        let revision: Int
    }

    struct ScanRequest {
        let project: URL
        let sessions: [SessionDirectory]
    }

    @Published private(set) var snapshots: [String: WorktreeDevelopmentSnapshot] = [:]
    @Published private(set) var sessionRoots: [String: String] = [:]
    private var generation = 0
    private var latestRequests = [ScanRequest]()
    private var rolloutCache = [String: WorktreeDevelopment.RolloutCacheEntry]()
    private var watchers: [String: WorktreeFileEvents] = [:]
    private var watchTasks: [String: Task<Void, Never>] = [:]
    private var refreshTask: Task<Void, Never>?

    func snapshot(for sessionID: String) -> WorktreeDevelopmentSnapshot? {
        guard let root = sessionRoots[sessionID] else { return nil }
        return snapshots[root]
    }

    func snapshot(for directory: URL?) -> WorktreeDevelopmentSnapshot? {
        guard let directory else { return nil }
        return snapshots.values.first { candidate in
            WorktreeDevelopment.isWithin(directory.standardizedFileURL, root: candidate.root)
        }
    }

    func refresh(_ requests: [ScanRequest]) async {
        generation += 1
        let requestedGeneration = generation
        latestRequests = requests
        let cachedRollouts = rolloutCache
        let values = await Task.detached(priority: .utility) {
            var result = [String: WorktreeDevelopmentSnapshot]()
            var sessionRoots = [String: String]()
            var watchRoots = Set<String>()
            var nextRolloutCache = cachedRollouts
            for request in requests {
                for root in (try? WorktreeDevelopment.repositoryWatchRoots(in: request.project)) ?? [] {
                    watchRoots.insert(root.path)
                }
                for session in request.sessions {
                    if let rolloutPath = session.rolloutPath {
                        watchRoots.insert(URL(fileURLWithPath: rolloutPath).deletingLastPathComponent().path)
                    }
                }
                guard let roots = try? WorktreeDevelopment.worktreeRoots(in: request.project) else { continue }
                var neededRoots = Set<String>()
                for session in request.sessions {
                    var directories = session.directories
                    if let rolloutPath = session.rolloutPath {
                        let identity = WorktreeDevelopment.rolloutIdentity(at: rolloutPath)
                        if let identity, let cached = cachedRollouts[rolloutPath], cached.size == identity.size,
                           cached.modified == identity.modified {
                            directories.append(contentsOf: cached.directories)
                        } else {
                            if let updated = WorktreeDevelopment.updatedRolloutDirectories(
                                at: rolloutPath,
                                defaultWorkingDirectory: session.directories.first,
                                previous: cachedRollouts[rolloutPath]
                            ) {
                                directories.append(contentsOf: updated.directories)
                                nextRolloutCache[rolloutPath] = updated
                            }
                        }
                    }
                    let matching = directories.reversed().compactMap { directory in
                        roots.first { WorktreeDevelopment.isWithin(directory.standardizedFileURL, root: $0) }
                    }
                    var uniqueRoots = [URL]()
                    var seenRoots = Set<String>()
                    for root in matching where seenRoots.insert(root.path).inserted { uniqueRoots.append(root) }
                    guard let root = uniqueRoots.first else { continue }
                    sessionRoots[session.id] = root.path
                    neededRoots.formUnion(uniqueRoots.map(\.path))
                }
                for root in roots where neededRoots.contains(root.path) {
                    result[root.path] = (try? WorktreeDevelopment.inspect(root))
                        ?? WorktreeDevelopment.unknownSnapshotForStore(root)
                }
            }
            watchRoots.formUnion(result.keys)
            return (result, sessionRoots, watchRoots, nextRolloutCache)
        }.value
        guard generation == requestedGeneration else { return }
        snapshots = values.0
        sessionRoots = values.1
        updateWatchers(values.2)
        rolloutCache = values.3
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
