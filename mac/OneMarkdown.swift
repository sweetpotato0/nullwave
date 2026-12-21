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
    struct Fence {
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
        // Ordinary prose needs no row index. Only tables span multiple layout rows.
        fileprivate let tables: [TablePosition]
        var rowCount: Int { blocks.count + (tables.last?.extraRows ?? 0) }
        var hasTables: Bool { !tables.isEmpty }

        func row(at index: Int) -> (block: Int, offset: Int) {
            var lower = 0, upper = tables.count
            while lower < upper {
                let mid = (lower + upper) / 2
                let table = tables[mid]
                if index < table.first { upper = mid }
                else if index >= table.end { lower = mid + 1 }
                else { return (table.block, index - table.first) }
            }
            return (index - (lower == 0 ? 0 : tables[lower - 1].extraRows), 0)
        }
    }

    fileprivate struct TablePosition {
        let block: Int
        let first: Int
        let end: Int
        var extraRows: Int { end - block - 1 }
    }

    private struct Builder {
        var blocks: [TerminalMarkdownBlock]
        var tables: [TablePosition]
        var alignments: [TerminalMarkdownAlignment] = []
        var rows: [[String]] = []

        mutating func finishTable() {
            guard !alignments.isEmpty else { return }
            let first = blocks.count + (tables.last?.extraRows ?? 0)
            tables.append(TablePosition(block: blocks.count, first: first, end: first + rows.count))
            blocks.append(.table(rows: rows, alignments: alignments))
            alignments = []
            rows = []
        }

        mutating func receive(_ kind: NWBlockKind, _ detail: Int, _ fields: UnsafeBufferPointer<NWMarkdownField>) {
            func text(_ index: Int) -> String {
                let field = fields[index]
                return String(decoding: UnsafeBufferPointer(start: field.data, count: field.len), as: UTF8.self)
            }
            if kind != NWBlockRow { finishTable() }
            switch kind {
            case NWBlockText: blocks.append(.text(text(0)))
            case NWBlockHeading: blocks.append(.heading(level: detail, text: text(0)))
            case NWBlockList: blocks.append(.list(marker: text(1), indentation: detail, text: text(0)))
            case NWBlockQuote: blocks.append(.quote(text(0)))
            case NWBlockSeparator: blocks.append(.separator)
            case NWBlockSpacing: blocks.append(.spacing)
            case NWBlockCode: blocks.append(.code(language: text(1), source: text(0)))
            case NWBlockTable:
                alignments = fields.indices.map {
                    switch text($0) {
                    case "C": return .center
                    case "R": return .trailing
                    default: return .leading
                    }
                }
            case NWBlockRow:
                rows.append((0..<detail).map { $0 < fields.count ? text($0) : "" })
            default: assertionFailure("Unknown Markdown block")
            }
        }
    }

    static func parse(_ source: String) -> [TerminalMarkdownBlock] {
        snapshot(source).blocks
    }

    static func snapshot(_ source: String, reusing previous: Snapshot? = nil) -> Snapshot {
        let prefix = previous.flatMap { startsWithBytes(source, prefix: $0.source) ? $0 : nil }
        let reused = prefix?.stableBlockCount ?? 0
        let start = prefix?.restartByte ?? 0
        var builder = Builder(blocks: prefix.map { Array($0.blocks.prefix(reused)) } ?? [],
                              tables: prefix?.tables ?? [])
        while let table = builder.tables.last, table.block >= reused { builder.tables.removeLast() }

        // Rust only borrows the changed suffix. Copy fields during the callback
        // so neither side owns memory allocated by the other.
        var input = source
        let checkpoint = input.withUTF8 { bytes in
            withUnsafeMutablePointer(to: &builder) { pointer in
                nw_markdown_parse(bytes.baseAddress?.advanced(by: start), bytes.count - start, reused > 0, pointer) {
                    context, kind, detail, fields, count in
                    context!.assumingMemoryBound(to: Builder.self).pointee.receive(
                        kind, detail, UnsafeBufferPointer(start: fields, count: count))
                }
            }
        }
        builder.finishTable()
        return Snapshot(source: source, blocks: builder.blocks, reusedBlockCount: reused,
                        restartByte: start + checkpoint.restart_byte, stableBlockCount: reused + checkpoint.stable_blocks,
                        tables: builder.tables)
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

    // File preview and syntax highlighting inspect isolated fence lines.
    static func openingFence(in line: Substring) -> Fence? {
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

    static func closesFence(_ line: Substring, with fence: Fence) -> Bool {
        let indentation = line.prefix { $0 == " " }.count
        guard indentation <= 3 else { return false }
        let contents = line.dropFirst(indentation)
        let length = contents.prefix { $0 == fence.marker }.count
        return length >= fence.length && contents.dropFirst(length).allSatisfy(\.isWhitespace)
    }
}
