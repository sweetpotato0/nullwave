import Foundation

/// These are references supplied by the user. Assistant replies and tool output
/// (including paths from commands) must never become conversation sources.
struct ConversationSource: Identifiable {
    enum Target {
        case image(TranscriptImage)
        case file(TranscriptFileLink)
        case web(URL)
    }

    let id: String
    let title: String
    let detail: String
    let target: Target

    /// Keep attachment metadata separate from the text shown in the transcript.
    static func request(_ body: String, content: [[String: Any]], hasImages: Bool)
        -> (text: String, files: [String], imagePaths: [String]) {
        var files = content.compactMap { part -> String? in
            guard let type = part["type"] as? String, ["file", "input_file", "mention", "skill"].contains(type),
                  let path = part["path"] as? String, !path.isEmpty, !path.contains("://") else { return nil }
            return path
        }
        var imagePaths = [String]()
        var text = body
        if body.contains("# Files mentioned by the user:"),
           body.range(of: #"\A\s*# Files mentioned by the user:[ \t]*\R"#, options: .regularExpression) != nil,
           let request = body.range(of: #"(?m)^## My request:[ \t]*(?:\R|\z)"#, options: .regularExpression) {
            let manifest = body[..<request.lowerBound].replacingOccurrences(of: "\r\n", with: "\n")
                .components(separatedBy: "\n## ")
            for entry in manifest.dropFirst() {
                guard let header = entry.split(whereSeparator: \.isNewline).first,
                      let separator = header.range(of: ": ") else { continue }
                let path = header[separator.upperBound...].trimmingCharacters(in: .whitespaces)
                guard !path.isEmpty else { continue }
                if hasImages && entry.contains("Image attachment: true") { imagePaths.append(path) }
                else { files.append(path) }
            }
            if !imagePaths.isEmpty || !files.isEmpty {
                text = String(body[request.upperBound...]).trimmingCharacters(in: .newlines)
            }
        }
        return (hasImages ? TranscriptImage.requestText(text) : text, files, imagePaths)
    }

    // Parse off the UI actor. A compact summary can stop at the newest few prompts.
    static func load(_ messages: [SessionMessage], project: URL, limit: Int? = nil) async -> [Self] {
        var result = [Self]()
        var seen = Set<String>()
        for message in messages.reversed() where message.role == "user" {
            if let limit, result.count >= limit { break }
            if Task.isCancelled { break }
            for (index, image) in message.images.enumerated() {
                var path = message.imagePaths.indices.contains(index) ? message.imagePaths[index] : ""
                if case .local(let url) = image { path = url.path }
                if case .url(let value) = image, image.remote, path.isEmpty { path = value }
                let id = message.id + ":image:\(index)"
                guard seen.insert(path.hasPrefix("/") || image.remote ? path : id).inserted else { continue }
                let name = (path as NSString).lastPathComponent
                result.append(Self(id: id, title: name.isEmpty ? "图片 \(index + 1)" : name,
                                   detail: path == name ? "" : path, target: .image(image)))
            }
            func appendFile(_ link: TranscriptFileLink) {
                let file = link.absolute(in: project)
                guard seen.insert(file.path).inserted else { return }
                result.append(Self(id: file.path, title: file.displayLabel, detail: file.path, target: .file(file)))
            }
            for path in message.sourceFiles {
                let url = path.hasPrefix("/") ? URL(fileURLWithPath: path) : project.appendingPathComponent(path)
                appendFile(TranscriptFileLink(fileURL: url))
            }
            for url in destinations(in: message.text) {
                if let file = TranscriptFileLink(url: url) {
                    appendFile(file)
                } else if let host = url.host, !host.isEmpty, url.user == nil, url.password == nil,
                          ["http", "https"].contains(url.scheme?.lowercased() ?? ""),
                          seen.insert(url.absoluteString).inserted {
                    result.append(Self(id: url.absoluteString, title: host, detail: url.absoluteString, target: .web(url)))
                }
            }
        }
        return limit.map { Array(result.prefix($0)) } ?? result
    }

    private static let addresses = try! NSRegularExpression(
        pattern: #"(?i)(?:https?://|file:///|www\.)[^\s<>"，。！？；、）】]+"#)

    private static func destinations(in text: String) -> [URL] {
        guard text.contains(".") || text.contains("/") || text.contains("@") else { return [] }
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        // Plain prompts may contain escaped quotes in paths and Chinese
        // punctuation adjacent to URLs. Markdown auto-linking loses both.
        var parsed = AttributedString(text)
        if text.contains("]("), let markdown = try? AttributedString(markdown: text, options: options) {
            parsed = markdown
        }
        // Mark bare URLs first, so the path of a URL ending in e.g. .swift
        // cannot also be interpreted as a local file reference.
        for run in Array(parsed.runs).reversed() where run.link == nil && run.imageURL == nil {
            let part = String(parsed[run.range].characters)
            for match in addresses.matches(in: part, range: NSRange(part.startIndex..., in: part)).reversed() {
                guard let range = Range(match.range, in: part) else { continue }
                let value = part[range].trimmingCharacters(in: CharacterSet(charactersIn: ".,;:!?)]}'"))
                let address = value.lowercased().hasPrefix("www.") ? "https://" + value : value
                guard let url = URL(string: address) else { continue }
                let start = parsed.characters.index(run.range.lowerBound, offsetBy: part.distance(from: part.startIndex, to: range.lowerBound))
                let end = parsed.characters.index(start, offsetBy: value.count)
                parsed[start..<end].link = url
            }
        }
        TranscriptFileReferences.addLinks(to: &parsed)
        return parsed.runs.compactMap { $0.link ?? $0.imageURL }
    }
}
