import Foundation

/// Explicit Markdown links are already resolved by Foundation. Recognize the path
/// forms used by the composer and CLI in text that has no link of its own.
enum TranscriptFileReferences {
    private static let references = try! NSRegularExpression(pattern: ##"""
    (?x)
    (?<![\p{L}\p{N}_@./:\\-])
    (?:
        @"((?:\\.|[^"\\\r\n])+)"(\#L[0-9]+(?:-L?[0-9]+)?)?
      | (
          @(?:\.{1,2}/|/)?(?:[\p{L}\p{N}_.-]+/)*[\p{L}\p{N}_.-]+\.[\p{L}\p{N}_-]+
          (?::[0-9]+(?::[0-9]+)?|\#L[0-9]+(?:-L?[0-9]+)?)?
        |
          @?(?:\.{1,2}/|/)?(?:[\p{L}\p{N}_.-]+/)*
          (?:[\p{L}\p{N}_.-]+\.(?i:
              swift|rs|py|go|c|cc|cpp|h|hpp|m|mm|jsx?|tsx?|css|scss|html?|jsonl?|ya?ml|
              toml|md|sh|rb|java|kt|sql|xml|txt|png|jpe?g|gif|webp|svg|pdf|lock|plist|
              xcconfig|cs|lua|dart|vue|svelte|bash|zsh|ipynb|gradle|zig|exs?|php|proto|
              conf|cfg|ini|log|csv|resolved
          ) | README | Dockerfile | Makefile | \.gitignore)
          (?::[0-9]+(?::[0-9]+)?|\#L[0-9]+(?:-L?[0-9]+)?)?
        )
    )
    (?![\p{L}\p{N}_@/.-]*[\p{L}\p{N}_@/-])
    """##)

    static func addLinks(to text: inout AttributedString) {
        let runs = Array(text.runs)
        for run in runs where run.link == nil && run.imageURL == nil {
            let part = String(text[run.range].characters)
            guard part.contains(".") || part.contains("@") || part.contains("/") || run.inlinePresentationIntent?.contains(.code) == true else { continue }
            let raw = part as NSString
            var cursor = part.startIndex
            var position = run.range.lowerBound
            for match in references.matches(in: part, range: NSRange(location: 0, length: raw.length)) {
                var name: String
                if match.range(at: 1).location != NSNotFound {
                    name = raw.substring(with: match.range(at: 1))
                        .replacingOccurrences(of: #"\""#, with: "\"")
                        .replacingOccurrences(of: #"\\"#, with: #"\"#)
                    if match.range(at: 2).location != NSNotFound { name += raw.substring(with: match.range(at: 2)) }
                } else {
                    name = raw.substring(with: match.range(at: 3))
                    if name.hasPrefix("@") { name.removeFirst() }
                    // An inline code expression can contain file-looking arguments.
                    if run.inlinePresentationIntent?.contains(.code) == true && raw.length != match.range.length { continue }
                }
                guard !name.contains("://"), let url = destination(for: name),
                      let range = Range(match.range, in: part) else { continue }
                let characters = text.characters
                let start = characters.index(position, offsetBy: part.distance(from: cursor, to: range.lowerBound))
                let end = characters.index(start, offsetBy: part.distance(from: range.lowerBound, to: range.upperBound))
                text[start..<end].link = url
                cursor = range.upperBound
                position = end
            }
        }
    }

    private static func destination(for path: String) -> URL? {
        var path = path[...]
        var parts = URLComponents()
        if let location = path.range(of: #"#L[0-9]+(?:-L?[0-9]+)?$"#, options: .regularExpression) {
            parts.fragment = String(path[location].dropFirst())
            path = path[..<location.lowerBound]
        }
        // A relative path with a colon in the first component is otherwise a URI scheme.
        parts.path = path.hasPrefix("/") ? String(path) : "./" + path
        return parts.url
    }
}
