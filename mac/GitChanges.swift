import Foundation
import Combine

struct ChangedFile: Identifiable, Hashable {
    let nameBytes: Data
    let status: String
    var id: String { nameBytes.base64EncodedString() }
    var path: String { String(decoding: nameBytes, as: UTF8.self) }
}

struct GitChangeSummary: Equatable {
    let count: Int
    let additions: Int
    let deletions: Int
    static let empty = Self(count: 0, additions: 0, deletions: 0)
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
            let data = try await Self.invoke("status", project: project)
            guard currentProject == project, pendingRefresh == nil else { return }
            var updated: [ChangedFile] = []
            var positions: [Data: Int] = [:]
            for row in data.split(separator: 0) where row.count > 3 {
                let name = Data(row.dropFirst(3))
                let state = String(decoding: row.prefix(2), as: UTF8.self)
                if let i = positions[name] {
                    updated[i] = ChangedFile(nameBytes: name, status: updated[i].status + "/" + state)
                } else {
                    positions[name] = updated.count
                    updated.append(ChangedFile(nameBytes: name, status: state))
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
