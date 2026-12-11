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

    struct Snapshot {
        let source: String
        let blocks: [TerminalMarkdownBlock]
        let reusedBlockCount: Int
        fileprivate let restartByte: Int
        fileprivate let stableBlockCount: Int
    }

    static func parse(_ source: String) -> [TerminalMarkdownBlock] {
        snapshot(source).blocks
    }

    static func snapshot(_ source: String, reusing previous: Snapshot? = nil) -> Snapshot {
        let prefix = previous.flatMap { old -> Snapshot? in
            guard startsWithBytes(source, prefix: old.source) else { return nil }
            return old
        }
        let reused = prefix?.stableBlockCount ?? 0
        var blocks = prefix.map { Array($0.blocks.prefix(reused)) } ?? []
        let start = source.utf8.index(source.startIndex, offsetBy: prefix?.restartByte ?? 0)
        let suffix = source[start...]
        let lines: [Substring]
        if suffix.utf8.contains(13) {
            lines = suffix.split(omittingEmptySubsequences: false) { $0 == "\n" || $0 == "\r\n" || $0 == "\r" }
        } else {
            lines = suffix.utf8.split(separator: 10, omittingEmptySubsequences: false).map {
                suffix[$0.startIndex..<$0.endIndex]
            }
        }

        var restart = start
        var stable = reused
        // Reparse from a block boundary confirmed by a complete line. The final line
        // (and a table's delimiter) may still change meaning when bytes arrive.
        func checkpoint(at index: Int, confirmedThrough end: Int) {
            guard end + 1 < lines.count, blocks.last != .spacing else { return }
            restart = lines[index].startIndex
            stable = blocks.count
        }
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
                checkpoint(at: index, confirmedThrough: index)
                fence = opening
                index += 1
                continue
            }

            if let block = lineBlock(line) {
                flushProse()
                checkpoint(at: index, confirmedThrough: index)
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
                checkpoint(at: index, confirmedThrough: index + 1)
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

            if prose.isEmpty { checkpoint(at: index, confirmedThrough: index) }
            prose.append(line)
            index += 1
        }

        flushProse()
        if let openFence = fence {
            blocks.append(.code(language: openFence.language, source: code.joined(separator: "\n")))
        }
        while case .spacing? = blocks.last { blocks.removeLast() }
        return Snapshot(source: source, blocks: blocks, reusedBlockCount: reused,
                        restartByte: source.utf8.distance(from: source.startIndex, to: restart), stableBlockCount: stable)
    }

    // Stream revisions share a long unchanged prefix. Comparing contiguous UTF-8
    // avoids advancing two Swift iterators over every previous byte per delta.
    private static func startsWithBytes(_ source: String, prefix: String) -> Bool {
        if prefix.isEmpty { return true }
        guard source.utf8.count >= prefix.utf8.count else { return false }
        let match = source.utf8.withContiguousStorageIfAvailable { bytes in
            prefix.utf8.withContiguousStorageIfAvailable { prior in
                memcmp(bytes.baseAddress!, prior.baseAddress!, prior.count) == 0
            }
        }
        if let match, let result = match { return result }
        return source.utf8.starts(with: prefix.utf8)
    }

    private static func lineBlock(_ line: Substring) -> TerminalMarkdownBlock? {
        let indentation = line.prefix { $0 == " " }.count
        let content = line.dropFirst(indentation)
        guard let first = content.first else { return .spacing }
        if first.isWhitespace && content.trimmingCharacters(in: .whitespaces).isEmpty {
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
        let marks = content.drop(while: \.isWhitespace)
        guard let marker = marks.first, marker == "-" || marker == "*" || marker == "_" else { return false }
        var count = 0
        for value in marks {
            if value == marker { count += 1 }
            else if !value.isWhitespace { return false }
        }
        return count >= 3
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
        guard indent <= 3, line.dropFirst(indent).first != "\t", line.utf8.contains(124) else { return nil }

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
