import Foundation

// tests/run-macos-tests.sh markdown-parser [--benchmark-stream]
@main
struct TerminalMarkdownTests {
    static func main() {
        var failures = 0

        func expect(_ name: String, _ source: String, _ expected: [TerminalMarkdownBlock]) {
            let actual = TerminalMarkdownParser.parse(source)
            guard actual != expected else { return }
            print("FAIL \(name)")
            print("  expected: \(expected)")
            print("  actual:   \(actual)")
            failures += 1
        }

        expect("soft breaks inside emphasis and link labels", """
            Opening **bold
            continued** and [linked
            text](https://example.com)

            Second paragraph
            """, [
            .text("Opening **bold\ncontinued** and [linked\ntext](https://example.com)"),
            .spacing, .text("Second paragraph")
        ])
        expect("Windows and classic Mac line endings", "# Heading\r\nFirst\r\nSecond\r\n\rThird", [
            .heading(level: 1, text: "Heading"), .text("First\nSecond"), .spacing, .text("Third")
        ])
        expect("quote indentation, embedded NUL and UTF-8", ">  \t继续\0🌊\n---", [
            .quote("继续\0🌊"), .separator
        ])
        expect("ordered and nested unordered list markers", "3. First\n   - Nested\n4. Second", [
            .list(marker: "3.", indentation: 0, text: "First"),
            .list(marker: "•", indentation: 3, text: "Nested"),
            .list(marker: "4.", indentation: 0, text: "Second")
        ])
        expect("short and opposite code fences are literal", "````swift\nlet x = 1\n```\n~~~\n````\nAfter", [
            .code(language: "swift", source: "let x = 1\n```\n~~~"), .text("After")
        ])
        expect("inline backtick runs cannot open a fence", "```inline```\nStill prose", [
            .text("```inline```\nStill prose")
        ])
        expect("indented streaming fence strips only opening indentation", "  ~~~text\n   example\n a", [
            .code(language: "text", source: " example\na")
        ])
        expect("Markdown tables support aligned and empty cells", """
            | Name | | Status |
            | :--- | :-: | --: |
            | API | | **Normal** |
            | UI | Waiting |
            """, [
            .table(rows: [["Name", "", "Status"], ["API", "", "**Normal**"], ["UI", "Waiting", ""]],
                   alignments: [.leading, .center, .trailing])
        ])
        expect("escaped pipes survive as literals in text and code", #"""
            | Label | Example |
            | --- | --- |
            | A\|B | `a\|b` |
            Tail
            """#, [
            .table(rows: [["Label", "Example"], ["A|B", "`a|b`"]], alignments: [.leading, .leading]),
            .text("Tail")
        ])
        expect("middle colons and empty delimiter columns invalidate a table", """
            | A | B |
            | -:-- | --- |

            | A | B |
            | --- | |
            """, [
            .text("| A | B |\n| -:-- | --- |"), .spacing, .text("| A | B |\n| --- | |")
        ])
        expect("one-column blank table headers retain their cell", "||\n| --- |\n| value |", [
            .table(rows: [[""], ["value"]], alignments: [.leading])
        ])
        expect("mixed blocks preserve order and table boundaries", """
            # Summary
            Here are
            two lines.

            Key | Value
            --- | ---
            A | B
            - Read | Write

            ~~~sh
            printf 'A | B'
            ~~~

            > Ready
            """, [
            .heading(level: 1, text: "Summary"), .text("Here are\ntwo lines."), .spacing,
            .table(rows: [["Key", "Value"], ["A", "B"]], alignments: [.leading, .leading]),
            .list(marker: "•", indentation: 0, text: "Read | Write"), .spacing,
            .code(language: "sh", source: "printf 'A | B'"), .spacing, .quote("Ready")
        ])

        // Compare every incremental result with cold parsing. The last header or
        // delimiter can turn back into prose; likewise an apparently closed fence
        // can reopen if its closing line receives another character.
        var snapshot = TerminalMarkdownParser.snapshot("## Intro\n\nStable paragraph\n\n")
        let chunks = [
            "A | B", "\n--- | ---", "x", "\r", "\n", "\nName | Value", "\r", "\n--- | ---",
            "\r", "\nA | 1", "\n", "\n```swift", "\nlet number = 1\n```", "not finished",
            "\n```\n", "- row 1\n- row 2", "\n", "\n**inline", " emphasis**", "\n", "😀",
            "\n\n", "表格 | 字段\n--- | ---\na | b\n", "c | d\n", "\nEnd\n", "\nA | B\n-- | --\nE | F"
        ]
        for chunk in chunks {
            let source = snapshot.source + chunk
            let next = TerminalMarkdownParser.snapshot(source, reusing: snapshot)
            var row = 0
            for (block, item) in next.blocks.enumerated() {
                let count: Int
                if case .table(let rows, _) = item { count = rows.count } else { count = 1 }
                for offset in 0..<count {
                    precondition(next.row(at: row) == (block, offset))
                    row += 1
                }
            }
            precondition(next.rowCount == row)
            guard next.reusedBlockCount > 0,
                  next.blocks.prefix(next.reusedBlockCount).elementsEqual(snapshot.blocks.prefix(next.reusedBlockCount)),
                  next.blocks == TerminalMarkdownParser.parse(source) else {
                print("FAIL appended chunk: \(String(reflecting: chunk))")
                failures += 1
                break
            }
            snapshot = next
        }
        for replacement in ["短", "Different transcript with a much longer prefix " + snapshot.source] {
            let replaced = TerminalMarkdownParser.snapshot(replacement, reusing: snapshot)
            if replaced.reusedBlockCount != 0 || replaced.blocks != TerminalMarkdownParser.parse(replacement) {
                failures += 1
                print("FAIL replaced source")
            }
        }

        guard failures == 0 else { exit(1) }
        print("Terminal Markdown parser regression tests passed")
        if CommandLine.arguments.contains("--benchmark-stream") { benchmarkStream() }
    }

    private static func benchmarkStream() {
        let section = (1...200).map { "## Section \($0)\n\n\($0). 文件路径和说明 `src/Test.swift` and some text\n\n" }.joined()
        for copies in [1, 8, 24] {
            var text = String(repeating: section, count: copies)
            let bytes = text.utf8.count
            var snapshot = TerminalMarkdownParser.snapshot(text)
            var samples = [Double]()
            for step in 0..<240 {
                text += " 增量" + String(step) + (step.isMultiple(of: 8) ? "\n\n" : "")
                let start = ProcessInfo.processInfo.systemUptime
                snapshot = TerminalMarkdownParser.snapshot(text, reusing: snapshot)
                samples.append(1000 * (ProcessInfo.processInfo.systemUptime - start))
            }
            precondition(snapshot.blocks == TerminalMarkdownParser.parse(text))
            print(String(format: "%d bytes, 240 updates, parse P95 %.3f ms", bytes, samples.sorted()[228]))
        }
    }
}
