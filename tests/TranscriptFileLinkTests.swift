import Foundation

/// swiftc mac/TranscriptFileLink.swift tests/TranscriptFileLinkTests.swift -o /tmp/test-file-links
@main
struct TranscriptFileLinkTests {
    static func main() throws {
        let root = URL(fileURLWithPath: "/Users/sample/project", isDirectory: true)
        func resolve(_ href: String) throws -> (String, TranscriptFileLink.Location?) {
            let markdown = try AttributedString(markdown: "[Open](<" + href + ">)",
                                                options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))
            let link = try unwrap(markdown.runs.first?.link.flatMap(TranscriptFileLink.init(url:)))
            return (try link.relativePath(in: root), link.location)
        }
        for (href, relative, line, column, end) in [
            ("Full.swift:21", "Full.swift", 21, nil, 21),
            ("/Users/sample/project/Full.swift:21", "Full.swift", 21, nil, 21),
            ("file:///Users/sample/project/folder/Space%20Name.py:42:5", "folder/Space Name.py", 42, 5, 42),
            ("./folder/../test.txt#L3-L5", "test.txt", 3, nil, 5),
            ("integrated/Code.swift#L13C4", "integrated/Code.swift", 13, 4, 13),
            ("file://localhost/Users/sample/project/data%23tag.txt#L1", "data#tag.txt", 1, nil, 1)
        ] {
            let (path, loc) = try resolve(href)
            precondition(path == relative && loc == .init(line: line, column: column, endLine: end), href)
        }
        let (directory, location) = try resolve("integrated/")
        precondition(directory == "integrated" && location == nil)
        for href in ["../project-extra/file", "/Users/sample/project-old/file", "file://server/Users/sample/project/Full.swift"] {
            do {
                _ = try resolve(href)
                fatalError("Out-of-project destination: " + href)
            } catch { }
        }
        for href in ["https://example.com/docs:21#L1", "mailto:someone@example.com", "tel:1234"] {
            precondition(TranscriptFileLink(url: URL(string: href)!) == nil, href)
        }
        for (href, expected) in [("Child.swift#L3", "docs/Child.swift"), ("../Main.swift#L3", "Main.swift"),
                                 ("#L3", "docs/README.md")] {
            let link = try unwrap(TranscriptFileLink(url: URL(string: href)!, relativeToDocument: "docs/README.md"))
            let path = try link.relativePath(in: root)
            precondition(path == expected && link.location?.line == 3, href)
        }
        let source = "α\r\n😀bc\nlast"
        let range = TranscriptFileLink.Location(line: 2, column: nil, endLine: 3).range(in: source)
        precondition((source as NSString).substring(with: range) == "😀bc\nlast")
        let caret = TranscriptFileLink.Location(line: 2, column: 3, endLine: 2).range(in: source)
        precondition(caret.location == 5 && caret.length == 0)
        print("Transcript file links passed")
    }

    private static func unwrap<T>(_ value: T?) throws -> T {
        guard let value else { throw CocoaError(.fileReadUnknown) }
        return value
    }
}
