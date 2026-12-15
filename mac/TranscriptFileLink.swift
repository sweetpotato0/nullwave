import Foundation

/// A local Markdown destination. Its source location is metadata, not part of the filesystem path.
struct TranscriptFileLink: Equatable {
    struct Location: Equatable {
        let line: Int
        let column: Int?
        let endLine: Int
    }

    let path: String
    let location: Location?
    private let isLocal: Bool

    var displayName: String {
        let name = (path as NSString).lastPathComponent
        return name.isEmpty ? path : name
    }

    var displayLabel: String {
        guard let location else { return displayName }
        let suffix = location.line == location.endLine
            ? "L\(location.line)"
            : "L\(location.line)–\(location.endLine)"
        return displayName + " · " + suffix
    }

    // Real file entries can contain a literal colon or "#L" in their name.
    init(fileURL: URL, location: Location? = nil) {
        path = fileURL.path
        self.location = location
        isLocal = fileURL.isFileURL
    }

    func absolute(in root: URL) -> Self {
        let url = path.hasPrefix("/") ? URL(fileURLWithPath: path) : root.appendingPathComponent(path)
        return Self(fileURL: url.standardizedFileURL, location: location)
    }

    init?(url: URL) {
        self.init(url: url, relativeToDocument: nil)
    }

    init?(url: URL, relativeToDocument document: String?) {
        guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return nil }
        let scheme = parts.scheme?.lowercased()
        var encodedPath = parts.percentEncodedPath
        if let scheme, scheme != "file" {
            // Foundation interprets "Full.swift:21" as a URL with the scheme "Full.swift".
            guard let name = parts.scheme, parts.host == nil,
                  (name.contains(".") || ["readme", "makefile", "dockerfile", "license"].contains(scheme)),
                  Self.colonLocation(name + ":" + encodedPath) != nil else { return nil }
            encodedPath = name + ":" + encodedPath
        }
        if scheme == nil, parts.host != nil { return nil }
        let fragmentLocation = Self.fragmentLocation(parts.fragment)
        guard !encodedPath.isEmpty || scheme == "file" || (document != nil && fragmentLocation != nil) else { return nil }
        isLocal = (parts.host?.isEmpty != false || parts.host?.lowercased() == "localhost")
            && parts.user == nil && parts.password == nil && parts.port == nil
        guard isLocal else { return nil }
        let suffix = Self.colonLocation(encodedPath)
        let filePart = suffix.map { String(encodedPath[..<$0.start]) } ?? encodedPath
        let decoded = filePart.removingPercentEncoding ?? filePart
        if let document, decoded.isEmpty, fragmentLocation != nil {
            path = document
        } else if let document, !decoded.hasPrefix("/"), !decoded.isEmpty {
            let folder = (document as NSString).deletingLastPathComponent
            path = folder.isEmpty ? decoded : (folder as NSString).appendingPathComponent(decoded)
        } else {
            path = decoded
        }
        location = fragmentLocation ?? suffix?.location
    }

    func relativePath(in root: URL) throws -> String {
        guard isLocal, !path.isEmpty, !path.contains("\0") else { throw CocoaError(.fileReadNoPermission) }
        let candidate: URL
        if path.hasPrefix("/") {
            candidate = URL(fileURLWithPath: path)
        } else {
            candidate = root.appendingPathComponent(path)
        }
        let base = root.standardizedFileURL.pathComponents
        let components = candidate.standardizedFileURL.pathComponents
        guard components.starts(with: base) else {
            throw NSError(domain: "Nullwave.Files", code: 1, userInfo: [NSLocalizedDescriptionKey: "引用的文件位于当前项目之外。"])
        }
        return components.dropFirst(base.count).joined(separator: "/")
    }

    private static func positive(_ s: Substring) -> Int? {
        guard !s.isEmpty, s.utf8.allSatisfy({ (48...57).contains($0) }), let n = Int(s), n > 0 else { return nil }
        return n
    }

    private static func colonLocation(_ path: String) -> (start: String.Index, location: Location)? {
        guard let last = path.lastIndex(of: ":"), let number = positive(path[path.index(after: last)...]) else { return nil }
        if let first = path[..<last].lastIndex(of: ":"), let line = positive(path[path.index(after: first)..<last]) {
            return (first, Location(line: line, column: number, endLine: line))
        }
        return (last, Location(line: number, column: nil, endLine: number))
    }

    private static func fragmentLocation(_ fragment: String?) -> Location? {
        guard let fragment, fragment.first == "L" else { return nil }
        let lines = fragment.dropFirst().split(separator: "-", maxSplits: 1, omittingEmptySubsequences: false)
        guard let start = lines.first else { return nil }
        let parts = start.split(separator: "C", maxSplits: 1, omittingEmptySubsequences: false)
        guard let first = parts.first, let line = positive(first) else { return nil }
        let column = parts.count == 2 ? positive(parts[1]) : nil
        var endLine = line
        if lines.count == 2 {
            let end = lines[1].drop(while: { $0 == "L" }).prefix(while: { $0 != "C" })
            if let last = positive(end) { endLine = max(line, last) }
        }
        return Location(line: line, column: column, endLine: endLine)
    }
}

struct TranscriptFileRequest: Identifiable, Equatable {
    let id = UUID()
    let link: TranscriptFileLink
}

extension TranscriptFileLink.Location {
    /// AppKit selections are UTF-16 ranges. Line and column references are one-based.
    func range(in text: String) -> NSRange {
        let source = text as NSString
        var offset = 0
        var number = 1
        while number < line, offset < source.length {
            offset = NSMaxRange(source.lineRange(for: NSRange(location: offset, length: 0)))
            number += 1
        }
        var contentEnd = 0
        source.getLineStart(nil, end: nil, contentsEnd: &contentEnd, for: NSRange(location: offset, length: 0))
        if let column { return NSRange(location: offset + min(column - 1, contentEnd - offset), length: 0) }
        var end = contentEnd
        while number < endLine, end < source.length {
            let next = NSMaxRange(source.lineRange(for: NSRange(location: end, length: 0)))
            if next <= end { break }
            source.getLineStart(nil, end: nil, contentsEnd: &end, for: NSRange(location: next, length: 0))
            number += 1
        }
        return NSRange(location: offset, length: end - offset)
    }
}
