import Foundation

// Run from the repository root:
// swiftc mac/OneMarkdown.swift tests/TerminalMarkdownTests.swift -o /tmp/terminal-markdown-tests
// /tmp/terminal-markdown-tests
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

        guard failures == 0 else { exit(1) }
        print("Terminal Markdown parser regression tests passed")
    }
}
