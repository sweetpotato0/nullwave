import Foundation
import Combine

struct ChangedFile: Identifiable, Hashable {
    let nameBytes: Data
    let status: String
    let additions: Int?
    let deletions: Int?
    var id: String { nameBytes.base64EncodedString() }
    var path: String { String(decoding: nameBytes, as: UTF8.self) }

    init(nameBytes: Data, status: String, additions: Int? = nil, deletions: Int? = nil) {
        self.nameBytes = nameBytes
        self.status = status
        self.additions = additions
        self.deletions = deletions
    }
}

struct GitChangeSummary: Equatable {
    let count: Int
    let additions: Int
    let deletions: Int
    static let empty = Self(count: 0, additions: 0, deletions: 0)
}

struct GitCommit: Identifiable, Hashable {
    let hash: String
    let parents: [String]
    let author: String
    let timestamp: Int64
    let subject: String
    let refs: String
    var id: String { hash }
    var date: String {
        let formatter = DateFormatter(); formatter.locale = Locale(identifier: "zh_CN"); formatter.dateFormat = "yyyy-MM-dd HH:mm"
        return formatter.string(from: Date(timeIntervalSince1970: TimeInterval(timestamp)))
    }
}

struct GitLensBlame: Equatable {
    struct Line: Equatable { let hash: String; let author: String; let date: String; let summary: String }
    let lines: [Line?]

    init(encoded: Data) throws {
        guard !encoded.isEmpty else { lines = []; return }
        let payload = encoded.last == 0 ? encoded.dropLast() : encoded[...]
        let fields = payload.split(separator: 0, omittingEmptySubsequences: false)
        guard fields.count.isMultiple(of: 4) else { throw CocoaError(.fileReadCorruptFile) }
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "zh_CN")
        formatter.dateFormat = "yyyy-MM-dd"
        var lines: [Line?] = []
        lines.reserveCapacity(fields.count / 4)
        for index in stride(from: 0, to: fields.count, by: 4) {
            let hash = String(decoding: fields[index], as: UTF8.self)
            let author = String(decoding: fields[index + 1], as: UTF8.self)
            guard (hash.count == 40 || hash.count == 64), !author.isEmpty,
                  let timestamp = Int64(String(decoding: fields[index + 2], as: UTF8.self)) else {
                lines.append(nil)
                continue
            }
            let date = formatter.string(from: Date(timeIntervalSince1970: TimeInterval(timestamp)))
            lines.append(Line(hash: hash, author: author, date: date,
                              summary: String(decoding: fields[index + 3], as: UTF8.self)))
        }
        self.lines = lines
    }
}

struct DiffLineCounts {
    var added = 0
    var removed = 0
    var hunks = 0
    private var partial = false

    init(_ diff: String = "") {
        var inHunk = false
        for line in diff.split(separator: "\n", omittingEmptySubsequences: false) {
            if line.hasPrefix("diff --git ") { inHunk = false }
            else if line.hasPrefix("@@ ") { inHunk = true; hunks += 1 }
            else if inHunk && line.hasPrefix("+") { added += 1 }
            else if inHunk && line.hasPrefix("-") { removed += 1 }
            else if line == "… 差异较长，此处仅显示前 512 KiB。" { partial = true }
        }
    }
    var label: String {
        let prefix = partial ? "可见 Diff" : "Diff"
        return "\(prefix) · +\(added) −\(removed) · \(hunks) hunk" + (hunks == 1 ? "" : "s")
    }
}

@MainActor
final class GitChanges: ObservableObject {
    @Published private(set) var files: [ChangedFile] = []
    @Published private(set) var selected: ChangedFile?
    private(set) var diffCounts = DiffLineCounts()
    @Published private(set) var diff = "" { didSet { diffCounts = DiffLineCounts(diff) } }
    @Published private(set) var error: String?
    @Published private(set) var loading = false

    @Published private(set) var loadingDiff = false
    private var currentProject: URL?
    private var refreshingProjects: Set<URL> = []
    private var pendingRefresh: (project: URL, selectFirst: Bool, preferredID: ChangedFile.ID?)?
    private var diffRevision = 0

    func refreshIfActive(_ project: URL, selectFirst: Bool) {
        if currentProject == project { refresh(project, selectFirst: selectFirst) }
    }

    func refresh(_ project: URL, selectFirst: Bool = true, preferredID: ChangedFile.ID? = nil) {
        if currentProject != project {
            files = []
            selected = nil
            diff = ""
            loadingDiff = false
            currentProject = project
        }
        diffRevision += 1
        pendingRefresh = (project, selectFirst, preferredID)
        if error != nil { error = nil }
        if !loading { loading = true }
        guard refreshingProjects.insert(project).inserted else { return }
        Task {
            while let request = pendingRefresh, request.project == project {
                pendingRefresh = nil
                await loadStatus(request.project, selectFirst: request.selectFirst, preferredID: request.preferredID)
            }
            refreshingProjects.remove(project)
            if currentProject == project { loading = false }
        }
    }

    private func loadStatus(_ project: URL, selectFirst: Bool, preferredID: ChangedFile.ID?) async {
        do {
            let data = try await Self.invoke("git-status", project: project)
            guard currentProject == project, pendingRefresh == nil else { return }
            let fields = Self.fields(data)
            guard fields.count.isMultiple(of: 4) else { throw CocoaError(.fileReadCorruptFile) }
            var updated: [ChangedFile] = []
            var positions: [Data: Int] = [:]
            for index in stride(from: 0, to: fields.count, by: 4) {
                let name = fields[index + 1]
                let state = String(decoding: fields[index], as: UTF8.self)
                let additions = Int(String(decoding: fields[index + 2], as: UTF8.self))
                let deletions = Int(String(decoding: fields[index + 3], as: UTF8.self))
                if let i = positions[name] {
                    updated[i] = ChangedFile(nameBytes: name, status: updated[i].status + "/" + state,
                                             additions: updated[i].additions, deletions: updated[i].deletions)
                } else {
                    positions[name] = updated.count
                    updated.append(ChangedFile(nameBytes: name, status: state,
                                               additions: additions, deletions: deletions))
                }
            }
            files = updated
            let keepID = preferredID ?? selected?.id
            if let candidate = updated.first(where: { $0.id == keepID }) ?? (selectFirst ? updated.first : nil) {
                select(candidate, in: project)
            } else {
                selected = nil
                diff = ""
                loadingDiff = false
            }
        } catch {
            guard currentProject == project, pendingRefresh == nil else { return }
            self.error = error.localizedDescription
            files = []
            selected = nil
            diff = ""
            loadingDiff = false
        }
    }

    func select(_ file: ChangedFile, in project: URL) {
        guard project == currentProject else { return }
        selected = file
        diffRevision += 1
        let revision = diffRevision
        diff = ""
        error = nil
        loadingDiff = true
        Task {
            do {
                let data = try await Self.invoke("diff", project: project, input: file.nameBytes)
                guard revision == diffRevision else { return }
                diff = String(decoding: data, as: UTF8.self)
            } catch {
                guard revision == diffRevision else { return }
                self.error = error.localizedDescription
            }
            loadingDiff = false
        }
    }

    nonisolated static func summary(in project: URL) async throws -> GitChangeSummary {
        let bytes = try await invoke("git-summary", project: project)
        let counts = String(decoding: bytes, as: UTF8.self).split(separator: " ").compactMap { Int($0) }
        guard counts.count == 3 else { throw CocoaError(.fileReadCorruptFile) }
        return GitChangeSummary(count: counts[0], additions: counts[1], deletions: counts[2])
    }

    static func blame(_ path: String, in project: URL) async throws -> GitLensBlame {
        let data = try await invoke("git-blame", project: project, input: Data(path.utf8))
        return try GitLensBlame(encoded: data)
    }

    static func history(_ path: String, in project: URL) async throws -> Data {
        try await invoke("git-history", project: project, input: Data(path.utf8))
    }

    static func fileHistory(_ path: String, in project: URL) async throws -> [GitCommit] {
        let data = try await history(path, in: project)
        return parseCommits(data, stride: 4, hasRefs: false)
    }

    static func nestedRepository(_ path: String, in project: URL) async throws -> URL {
        let data = try await invoke("git-nested", project: project, input: Data(path.utf8))
        return URL(fileURLWithPath: String(decoding: data, as: UTF8.self), isDirectory: true)
    }

    static func graph(in project: URL) async throws -> [GitCommit] {
        let data = try await invoke("git-graph", project: project)
        return parseCommits(data, stride: 6, hasRefs: true)
    }

    private static func parseCommits(_ data: Data, stride step: Int, hasRefs: Bool) -> [GitCommit] {
        let bytes = [UInt8](data)
        var framed: [[UInt8]] = []
        var cursor = 0
        while cursor < bytes.count {
            let start = cursor
            while cursor < bytes.count && bytes[cursor] >= 48 && bytes[cursor] <= 57 { cursor += 1 }
            guard cursor > start, cursor < bytes.count, bytes[cursor] == 58,
                  let count = Int(String(decoding: bytes[start..<cursor], as: UTF8.self)) else { break }
            cursor += 1
            guard count <= bytes.count - cursor else { break }
            framed.append(Array(bytes[cursor..<(cursor + count)]))
            cursor += count
        }
        var commits: [GitCommit] = []
        for index in stride(from: 0, to: framed.count - framed.count % step, by: step) {
            let fields = Array(framed[index..<(index + step)])
            let hash = String(decoding: fields[0], as: UTF8.self)
            let authorIndex = hasRefs ? 2 : 1
            let timeIndex = authorIndex + 1
            let subjectIndex = timeIndex + 1
            guard hash.count == 40 || hash.count == 64,
                  let timestamp = Int64(String(decoding: fields[timeIndex], as: UTF8.self)) else { continue }
            let parents = hasRefs ? String(decoding: fields[1], as: UTF8.self).split(separator: " ").map(String.init) : []
            commits.append(GitCommit(hash: hash, parents: parents,
                                     author: String(decoding: fields[authorIndex], as: UTF8.self), timestamp: timestamp,
                                     subject: String(decoding: fields[subjectIndex], as: UTF8.self),
                                     refs: hasRefs ? String(decoding: fields[subjectIndex + 1], as: UTF8.self) : ""))
        }
        return commits
    }

    static func commitFiles(_ hash: String, in project: URL) async throws -> [ChangedFile] {
        let data = try await invoke("git-files", project: project, input: Data(hash.utf8))
        let fields = data.split(separator: 0, omittingEmptySubsequences: true)
        var result: [ChangedFile] = []
        var index = 0
        while index + 1 < fields.count {
            let status = String(decoding: fields[index], as: UTF8.self); index += 1
            result.append(ChangedFile(nameBytes: Data(fields[index]), status: status)); index += 1
        }
        return result
    }

    static func snapshot(_ hash: String, path: String, in project: URL) async throws -> String {
        var input = Data(hash.utf8); input.append(0); input.append(Data(path.utf8))
        return String(decoding: try await invoke("git-snapshot", project: project, input: input), as: UTF8.self)
    }

    static func compare(_ base: String, _ head: String, in project: URL) async throws -> String {
        String(decoding: try await invoke("git-compare", project: project,
                                         input: Data("\(base) \(head)".utf8)), as: UTF8.self)
    }

    static func commit(_ hash: String, in project: URL) async throws -> String {
        String(decoding: try await invoke("git-commit", project: project, input: Data(hash.utf8)), as: UTF8.self)
    }

    static func commit(_ hash: String, path: String, in project: URL) async throws -> String {
        var input = Data(hash.utf8); input.append(0); input.append(Data(path.utf8))
        return String(decoding: try await invoke("git-commit-file", project: project, input: input), as: UTF8.self)
    }

    static func searchFiles(_ query: String, in project: URL) async throws -> [String] {
        let data = try await invoke("file-search", project: project, input: Data(query.utf8))
        return Self.fields(data).map { String(decoding: $0, as: UTF8.self) }
    }

    static func searchContent(_ query: String, in project: URL) async throws -> [(String, Int, String)] {
        let fields = Self.fields(try await invoke("content-search", project: project, input: Data(query.utf8)))
        return stride(from: 0, to: fields.count - fields.count % 3, by: 3).compactMap { i in
            guard let line = Int(String(decoding: fields[i + 1], as: UTF8.self)) else { return nil }
            return (String(decoding: fields[i], as: UTF8.self), line, String(decoding: fields[i + 2], as: UTF8.self))
        }
    }

    private static func fields(_ data: Data) -> [Data] {
        var fields = [Data](), cursor = 0
        while cursor < data.count {
            guard let colon = data[cursor...].firstIndex(of: 58), colon > cursor,
                  let size = Int(String(decoding: data[cursor..<colon], as: UTF8.self)) else { break }
            let start = colon + 1
            guard size <= data.count - start else { break }
            fields.append(data[start..<(start + size)])
            cursor = start + size
        }
        return fields
    }

    private nonisolated static func invoke(_ command: String, project: URL, input: Data? = nil) async throws -> Data {
        try await Task.detached(priority: .userInitiated) {
            guard let binary = Bundle.main.executableURL?.deletingLastPathComponent().appendingPathComponent("workbench-core") else {
                throw CocoaError(.fileNoSuchFile)
            }
            let process = Process()
            process.executableURL = binary
            process.arguments = [command, "--project", project.path]
            let output = Pipe()
            let source = Pipe()
            process.standardOutput = output
            process.standardError = output
            process.standardInput = source
            try process.run()
            if let input { try source.fileHandleForWriting.write(contentsOf: input) }
            try source.fileHandleForWriting.close()
            let result = output.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()
            guard process.terminationStatus == 0 else {
                let message = String(decoding: result, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
                throw NSError(domain: "Workbench.Git", code: Int(process.terminationStatus),
                              userInfo: [NSLocalizedDescriptionKey: message.isEmpty ? "Git 进程意外退出。" : message])
            }
            return result
        }.value
    }
}
