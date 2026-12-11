import Foundation

/// A change in the local Codex store invalidates a previously saved RPC result.
/// File metadata is used only to reject a snapshot. The app-server supplies the rows.
struct CodexHistoryStamp: Codable, Equatable {
    private struct FileStamp: Codable, Equatable {
        let inode: UInt64
        let size: UInt64
        let modified: Date
    }
    private let files: [String: FileStamp]

    static let home = (ProcessInfo.processInfo.environment["CODEX_HOME"].map { URL(fileURLWithPath: $0) }
        ?? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".codex"))
        .standardizedFileURL.resolvingSymlinksInPath()

    static func current() -> Self? {
        let fs = FileManager.default
        guard let names = try? fs.contentsOfDirectory(atPath: home.path) else { return nil }
        let stateFiles = names.filter {
            $0.hasPrefix("state_") && ($0.hasSuffix(".sqlite") || $0.hasSuffix(".sqlite-wal"))
        }
        // Older stores can discover threads by walking rollout files. Their top-level
        // directory timestamp cannot establish that a nested day directory is unchanged.
        if names.contains("sessions") && stateFiles.isEmpty { return nil }
        let markers = ["session_index.jsonl", "sessions", "archived_sessions", "config.toml"]
        var files = [String: FileStamp]()
        for name in stateFiles + markers.filter(names.contains) {
            guard let attributes = try? fs.attributesOfItem(atPath: home.appendingPathComponent(name).path),
                  let inode = attributes[.systemFileNumber] as? NSNumber,
                  let size = attributes[.size] as? NSNumber,
                  let modified = attributes[.modificationDate] as? Date else { return nil }
            files[name] = FileStamp(inode: inode.uint64Value, size: size.uint64Value, modified: modified)
        }
        return Self(files: files)
    }
}
