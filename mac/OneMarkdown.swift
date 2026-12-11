import Foundation

enum TerminalMarkdownAlignment: Equatable {
    case leading
    case center
    case trailing
}

typealias TerminalMarkdownBlock = MarkdownBlock<String>

enum MarkdownBlock<Inline: Equatable>: Equatable {
    case text(Inline)
    case heading(level: Int, text: Inline)
    case list(marker: String, indentation: Int, text: Inline)
    case quote(Inline)
    case separator
    case spacing
    case code(language: String, source: String)
    case table(rows: [[Inline]], alignments: [TerminalMarkdownAlignment])
}

enum TerminalMarkdownParser {
    private struct Fence {
        let marker: Character
        let length: Int
        let language: String
        let indentation: Int
    }

    static func parse(_ source: String) -> [TerminalMarkdownBlock] {
        let lines = source.split(omittingEmptySubsequences: false) {
            $0 == "\n" || $0 == "\r\n" || $0 == "\r"
        }
        var blocks = [TerminalMarkdownBlock]()
        var prose = [Substring]()
        var code = [Substring]()
        var fence: Fence?

        func flushProse() {
            guard !prose.isEmpty else { return }
            blocks.append(.text(prose.joined(separator: "\n")))
            prose.removeAll(keepingCapacity: true)
        }

        var index = 0
        while index < lines.count {
            let line = lines[index]

            if let openFence = fence {
                if closesFence(line, with: openFence) {
                    blocks.append(.code(language: openFence.language, source: code.joined(separator: "\n")))
                    code.removeAll(keepingCapacity: true)
                    fence = nil
                } else {
                    let indentation = line.prefix { $0 == " " }.count
                    code.append(line.dropFirst(min(indentation, openFence.indentation)))
                }
                index += 1
                continue
            }

            if let opening = openingFence(in: line) {
                flushProse()
                fence = opening
                index += 1
                continue
            }

            if let block = lineBlock(line) {
                flushProse()
                if block != .spacing || (!blocks.isEmpty && blocks.last != .spacing) {
                    blocks.append(block)
                }
                index += 1
                continue
            }

            if index + 1 < lines.count,
               let header = tableCells(in: line),
               let delimiter = tableCells(in: lines[index + 1]),
               let alignments = tableAlignments(from: delimiter),
               header.count == alignments.count {
                flushProse()
                var rows = [header]
                index += 2
                while index < lines.count, lineBlock(lines[index]) == nil,
                      openingFence(in: lines[index]) == nil, let cells = tableCells(in: lines[index]) {
                    rows.append(normalized(cells, columnCount: alignments.count))
                    index += 1
                }
                blocks.append(.table(rows: rows, alignments: alignments))
                continue
            }

            prose.append(line)
            index += 1
        }

        flushProse()
        if let openFence = fence {
            blocks.append(.code(language: openFence.language, source: code.joined(separator: "\n")))
        }
        while case .spacing? = blocks.last { blocks.removeLast() }
        return blocks
    }

    private static func lineBlock(_ line: Substring) -> TerminalMarkdownBlock? {
        let indentation = line.prefix { $0 == " " }.count
        let content = line.dropFirst(indentation)
        guard !content.trimmingCharacters(in: .whitespaces).isEmpty else {
            return .spacing
        }

        let hashes = content.prefix { $0 == "#" }.count
        if (1...6).contains(hashes), content.dropFirst(hashes).first?.isWhitespace == true {
            let heading = content.dropFirst(hashes).drop(while: \.isWhitespace)
            return .heading(level: hashes, text: String(heading))
        }

        if isHorizontalRule(content) {
            return .separator
        }

        if content.first == ">" {
            let quote = content.dropFirst().drop(while: \.isWhitespace)
            return .quote(String(quote))
        }

        if let item = listItem(content) {
            return .list(marker: item.marker, indentation: indentation, text: item.text)
        }

        return nil
    }

    private static func listItem(_ content: Substring) -> (marker: String, text: String)? {
        if let marker = content.first, ["-", "*", "+"].contains(marker),
           content.dropFirst().first?.isWhitespace == true {
            return ("•", String(content.dropFirst().drop(while: \.isWhitespace)))
        }

        let digits = content.prefix(while: \.isNumber)
        guard !digits.isEmpty else { return nil }
        let suffix = content.dropFirst(digits.count)
        guard let punctuation = suffix.first, punctuation == "." || punctuation == ")",
              suffix.dropFirst().first?.isWhitespace == true else { return nil }
        return (String(digits) + String(punctuation), String(suffix.dropFirst().drop(while: \.isWhitespace)))
    }

    private static func isHorizontalRule(_ content: Substring) -> Bool {
        let marks = content.filter { !$0.isWhitespace }
        guard let marker = marks.first, ["-", "*", "_"].contains(marker) else { return false }
        return marks.count >= 3 && marks.allSatisfy { $0 == marker }
    }

    private static func openingFence(in line: Substring) -> Fence? {
        let indentation = line.prefix { $0 == " " }.count
        guard indentation <= 3 else { return nil }
        let contents = line.dropFirst(indentation)
        guard let marker = contents.first, marker == "`" || marker == "~" else { return nil }
        let length = contents.prefix { $0 == marker }.count
        guard length >= 3 else { return nil }
        let language = String(contents.dropFirst(length)).trimmingCharacters(in: .whitespaces)
        guard marker != "`" || !language.contains("`") else { return nil }
        return Fence(marker: marker, length: length, language: language, indentation: indentation)
    }

    private static func closesFence(_ line: Substring, with fence: Fence) -> Bool {
        let indentation = line.prefix { $0 == " " }.count
        guard indentation <= 3 else { return false }
        let contents = line.dropFirst(indentation)
        let length = contents.prefix { $0 == fence.marker }.count
        return length >= fence.length && contents.dropFirst(length).allSatisfy(\.isWhitespace)
    }

    private static func tableCells(in line: Substring) -> [String]? {
        let indent = line.prefix { $0 == " " }.count
        guard indent <= 3, line.dropFirst(indent).first != "\t", line.contains("|") else { return nil }

        let trimmed = line.trimmingCharacters(in: .whitespaces)
        var cells = [String]()
        var cell = ""
        for (offset, character) in trimmed.enumerated() {
            if character != "|" {
                cell.append(character)
            } else if cell.last == "\\" {
                // GFM unescapes pipes before inline parsing, including inside code spans.
                cell.removeLast()
                cell.append(character)
            } else if offset != 0 {
                cells.append(cell.trimmingCharacters(in: .whitespaces))
                cell = ""
            }
        }
        guard trimmed.first == "|" || !cells.isEmpty else { return nil }
        if trimmed.last != "|" || !cell.isEmpty {
            cells.append(cell.trimmingCharacters(in: .whitespaces))
        }
        return cells.isEmpty ? nil : cells
    }

    private static func tableAlignments(from cells: [String]) -> [TerminalMarkdownAlignment]? {
        let alignments = cells.compactMap { cell -> TerminalMarkdownAlignment? in
            let left = cell.first == ":"
            let right = cell.last == ":"
            var dashes = cell[...]
            if left { dashes = dashes.dropFirst() }
            if right { dashes = dashes.dropLast() }
            guard !dashes.isEmpty, dashes.allSatisfy({ $0 == "-" }) else { return nil }
            if left && right { return .center }
            return right ? .trailing : .leading
        }
        return alignments.count == cells.count ? alignments : nil
    }

    private static func normalized(_ cells: [String], columnCount: Int) -> [String] {
        var result = Array(cells.prefix(columnCount))
        if result.count < columnCount {
            result.append(contentsOf: repeatElement("", count: columnCount - result.count))
        }
        return result
    }
}
