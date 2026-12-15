import Foundation

/// Image references supplied by Codex. The original bytes are only loaded when a tile becomes visible.
enum TranscriptImage: Equatable, Hashable {
    case local(url: URL)
    case url(String)
    case generated(path: URL?, result: String)
    case fileID(String)

    // A Quick Look gallery and a SwiftUI view both need stable keys. Avoid scanning multi-megabyte
    // base64 on the main thread when computing a view identity; equality still checks the entire source.
    func hash(into hasher: inout Hasher) {
        let value: String
        switch self {
        case .local(let url): hasher.combine(0); hasher.combine(url); return
        case .url(let source): hasher.combine(1); value = source
        case .generated(let path, let result): hasher.combine(2); hasher.combine(path); value = result
        case .fileID(let id): hasher.combine(3); hasher.combine(id); return
        }
        hasher.combine(value.prefix(64))
        hasher.combine(value.suffix(64))
    }

    private static func path(_ raw: String?, directory: URL?) -> URL? {
        guard let raw, !raw.isEmpty else { return nil }
        if raw.hasPrefix("/") { return URL(fileURLWithPath: raw) }
        guard let directory else { return nil }
        return directory.appendingPathComponent(raw).standardizedFileURL
    }

    static func markdown(_ url: URL, directory: URL?) -> Self? {
        if url.isFileURL {
            guard url.host == nil || url.host == "" || url.host?.lowercased() == "localhost" else { return nil }
            return .local(url: url)
        }
        if url.scheme == nil {
            guard url.host == nil, let source = path(url.path, directory: directory) else { return nil }
            return .local(url: source)
        }
        guard ["https", "http", "data"].contains(url.scheme?.lowercased() ?? "") else { return nil }
        return .url(url.absoluteString)
    }

    /// Desktop history can include both the attachment manifest and text tags around the
    /// image parts. Strip only that framing from the display copy of a message with images.
    static func requestText(_ body: String) -> String {
        var text = body
        if body.range(of: #"\A\s*# Files mentioned by the user:[ \t]*\R"#, options: .regularExpression) != nil,
           let request = body.range(of: #"(?m)^## My request:[ \t]*(?:\R|\z)"#, options: .regularExpression),
           body[..<request.lowerBound].range(of: #"(?m)^Image attachment: true[ \t]*$"#, options: .regularExpression) != nil {
            text = String(body[request.upperBound...])
        }
        if text.contains("<image name=[Image #") {
            text = text.replacingOccurrences(
                of: #"(?m)^<image name=\[Image #\d+\](?: path="[^"\r\n]*")?>\s*</image>[ \t]*$"#,
                with: "", options: .regularExpression)
        }
        return text == body ? body : text.trimmingCharacters(in: .newlines)
    }

    static func attachments(in item: [String: Any], directory: URL?) -> [Self] {
        let parts: [[String: Any]]
        switch item["type"] as? String {
        case "userMessage": parts = item["content"] as? [[String: Any]] ?? []
        case "mcpToolCall": parts = (item["result"] as? [String: Any])?["content"] as? [[String: Any]] ?? []
        case "dynamicToolCall": parts = item["contentItems"] as? [[String: Any]] ?? []
        case "functionCallOutput": parts = item["output"] as? [[String: Any]] ?? []
        case "imageView":
            return path(item["path"] as? String, directory: directory).map { [.local(url: $0)] } ?? []
        case "imageGeneration":
            let saved = path(item["savedPath"] as? String, directory: directory)
            if let result = item["result"] as? String, !result.isEmpty {
                return [.generated(path: saved, result: result)]
            }
            if let saved { return [.local(url: saved)] }
            if let id = item["fileId"] as? String { return [.fileID(id)] }
            return []
        default: return []
        }
        return parts.compactMap { part in
            switch part["type"] as? String {
            case "localImage":
                return path(part["path"] as? String, directory: directory).map { .local(url: $0) }
            case "image", "inputImage", "input_image":
                if let uri = (part["url"] ?? part["imageUrl"] ?? part["image_url"]) as? String { return .url(uri) }
                if let data = part["data"] as? String, let mime = part["mimeType"] as? String,
                   mime.lowercased().hasPrefix("image/") { return .url("data:" + mime + ";base64," + data) }
                return ((part["fileId"] ?? part["file_id"]) as? String).map(Self.fileID)
            default: return nil
            }
        }
    }

    var remote: Bool {
        if case .url(let value) = self {
            return value.prefix(8).lowercased().hasPrefix("http://") || value.prefix(8).lowercased() == "https://"
        }
        return false
    }
}
