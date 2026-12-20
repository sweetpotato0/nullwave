import AppKit
import SwiftUI

extension FileDocumentRendering {
    @MainActor static func markdown(_ text: String, typography: TerminalTypography, size: CGFloat,
                                    palette: FileSyntaxPalette, cached: [FileCodeLine]? = nil,
                                    wrap: Bool = true) -> (NSAttributedString, FileDocumentLines) {
        let renderer = FileMarkdown(typography: typography, size: size, palette: palette, wrap: wrap)
        return renderer.render(text, tokens: cached ?? FileSourceSyntax.markdownLines(text))
    }
}

/// Keep at most one large Foundation parse in flight even when switching tabs rapidly.
actor FileMarkdownWorker {
    static let shared = FileMarkdownWorker()

    func render(_ text: String, cached: [FileCodeLine]?, using renderer: FileMarkdown) -> (NSAttributedString, FileDocumentLines) {
        guard !Task.isCancelled else { return (NSAttributedString(), FileDocumentLines("")) }
        return renderer.render(text, tokens: cached ?? FileSourceSyntax.markdownLines(text))
    }
}

/// Foundation parses the whole document, including reference definitions and nested blocks.
/// TextKit needs a paragraph per cell, even for empty cells which have no Foundation runs.
final class FileMarkdown {
    typealias Attributes = [NSAttributedString.Key: Any]
    private struct Fonts {
        let body, bold, italic, boldItalic: NSFont
        let paragraph: NSParagraphStyle
    }
    private let fonts: [Fonts]
    private let tracking: Double
    private let size: CGFloat
    private let palette: FileSyntaxPalette
    private let wrap: Bool
    private var syntax: FileDocumentRendering.SyntaxStyle
    private let output = NSMutableAttributedString()
    private var numbers: [Int] = []
    private var nextLine = 1
    private var styles: [Style: Attributes] = [:]
    private var listItems: Set<Int> = []

    // Resolve NSFontManager preferences on the main thread before transferring the renderer.
    @MainActor init(typography: TerminalTypography, size: CGFloat, palette: FileSyntaxPalette, wrap: Bool) {
        tracking = typography.tracking
        self.size = size
        self.palette = palette
        self.wrap = wrap
        fonts = [size, size * 1.86, size * 1.4, size * 1.13].map { points in
            let font = typography.nsFont(size: points)
            let manager = NSFontManager.shared
            return Fonts(body: font, bold: manager.convert(font, toHaveTrait: .boldFontMask),
                         italic: manager.convert(font, toHaveTrait: .italicFontMask),
                         boldItalic: manager.convert(font, toHaveTrait: [.boldFontMask, .italicFontMask]),
                         paragraph: typography.paragraphStyle(size: points))
        }
        syntax = .init(palette: palette, font: fonts[0].body)
    }

    fileprivate func render(_ source: String, tokens: [FileCodeLine]) -> (NSAttributedString, FileDocumentLines) {
        func plainText() -> (NSAttributedString, FileDocumentLines) {
            (NSAttributedString(string: source, attributes: attributes(Style())), FileDocumentLines(source as NSString))
        }
        // Match the reader's physical lines even for Unicode separators that Markdown treats as text.
        let normalized = source.replacingOccurrences(of: "\u{0085}", with: "\n")
            .replacingOccurrences(of: "\u{2028}", with: "\n").replacingOccurrences(of: "\u{2029}", with: "\n")
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .full, appliesSourcePositionAttributes: true)
        guard !Task.isCancelled, let parsed = try? AttributedString(markdown: normalized, options: options),
              !parsed.characters.isEmpty, parsed.runs.count <= 65_536 else { return plainText() }
        var table: Table?
        // Sparse rows still require a native text block for every column.
        var remainingCells = 8192
        func finishTable() -> Bool {
            guard var pending = table else { return true }
            table = nil
            // Foundation omits completely empty rows, including those at the end.
            var index = pending.firstLine + pending.rows
            while index < tokens.count, !Task.isCancelled {
                let text = tokens[index].spans.map(\.text).joined()
                guard text.contains("|"), text.allSatisfy({ $0 == "|" || $0.isWhitespace }) else { break }
                pending.rows += 1
                index += 1
            }
            remainingCells -= pending.rows * pending.columns.count
            guard remainingCells >= 0 else { return false }
            append(pending)
            nextLine = index + 1
            return true
        }
        func sourceLine(_ position: Int?) -> Int {
            var line = max(nextLine, position ?? 0)
            // Generated runs (e.g. an image without alt text) have no source position.
            while line <= tokens.count && tokens[line - 1].spans.allSatisfy({ $0.text.allSatisfy(\.isWhitespace) }) {
                line += 1
            }
            return line
        }
        for (intent, range) in parsed.runs[\.presentationIntent] {
            if Task.isCancelled { return (NSAttributedString(), FileDocumentLines("")) }
            let block = parsed[range]
            let parts = intent?.components ?? []
            let position = block.runs.first?.markdownSourcePosition
            if case .tableCell(let column) = parts.first?.kind, parts.count >= 3,
               case .table(let columns) = parts[2].kind {
                let row: Int
                if case .tableRow(let index) = parts[1].kind { row = index } else { row = 0 }
                if table?.id != parts[2].identity {
                    guard finishTable() else { return plainText() }
                    let line = (position?.startLine ?? 0) - (row == 0 ? 0 : row + 1)
                    table = Table(id: parts[2].identity, columns: columns, firstLine: sourceLine(line))
                }
                guard columns.count <= 64, columns.indices.contains(column), row >= 0,
                      row < remainingCells / columns.count else { return plainText() }
                table?.rows = row + 1
                table?.cells[row * columns.count + column] = block
                continue
            }
            guard finishTable() else { return plainText() }
            let line = sourceLine(position?.startLine)
            if case .codeBlock = parts.first?.kind {
                appendCode(block, line: line, tokens: tokens)
            } else if intent == nil {
                // Keep raw HTML inert, including multiline blocks.
                appendLiteral(String(block.characters), line: line, base: attributes(Style()))
            } else {
                appendParagraph(block, parts: parts, line: line)
            }
        }
        guard finishTable() else { return plainText() }
        if output.length > 0 {
            output.deleteCharacters(in: NSRange(location: output.length - 1, length: 1))
        }
        let content = NSAttributedString(attributedString: output)
        return (content, FileDocumentLines(content.string as NSString, sourceNumbers: numbers))
    }

    private func endLine(_ line: Int, _ base: Attributes) {
        numbers.append(line)
        nextLine = line + 1
        output.append(NSAttributedString(string: "\n", attributes: base))
    }

    private struct Style: Hashable {
        var heading = 0
        var quote = 0
        var list = 0
        var marker = false
        var code = false
        var rule = false
    }

    private func attributes(_ style: Style) -> Attributes {
        if let cached = styles[style] { return cached }
        let font = fonts[min(style.heading, 3)]
        let paragraph = font.paragraph.mutableCopy() as! NSMutableParagraphStyle
        paragraph.paragraphSpacing = style.code ? 0 : size * 0.3 + (style.heading == 1 ? 8 : 0)
        paragraph.headIndent = CGFloat(style.quote) * 12 + CGFloat(style.list) * size * 2.45 + (style.code ? 10 : 0)
        paragraph.firstLineHeadIndent = paragraph.headIndent - (style.marker ? size * 2.45 : 0)
        var result: Attributes = [
            .font: style.heading > 0 ? font.bold : font.body,
            .foregroundColor: NSColor(style.quote > 0 ? palette.muted : palette.text),
            .kern: tracking, .paragraphStyle: paragraph
        ]
        let key = FileDocumentRendering.blockDecoration
        if style.code { result[key] = "code" }
        else if style.rule { result[key] = "rule" }
        else if style.quote > 0 { result[key] = "quote" }
        else if style.heading == 1 { result[key] = "title" }
        styles[style] = result
        return result
    }

    private func appendParagraph(_ block: AttributedSubstring, parts: [PresentationIntent.IntentType], line: Int) {
        var style = Style()
        var marker = ""
        for (index, part) in parts.enumerated() {
            switch part.kind {
            case .header(let level): style.heading = level
            case .blockQuote: style.quote += 1
            case .thematicBreak: style.rule = true
            case .listItem(let number):
                style.list += 1
                if listItems.insert(part.identity).inserted && style.list == 1 && index + 1 < parts.count {
                    marker = parts[index + 1].kind == .orderedList ? "\(number).  " : "•   "
                }
            default: break
            }
        }
        style.marker = !marker.isEmpty
        let base = attributes(style)
        if style.rule {
            output.append(NSAttributedString(string: " ", attributes: base))
            endLine(line, base)
            return
        }
        var content = block
        if !marker.isEmpty {
            let prefix = String(block.characters.prefix(4)).lowercased()
            if prefix == "[x] " || prefix == "[ ] " {
                marker = prefix == "[x] " ? "☑  " : "☐  "
                content = block[block.characters.index(block.startIndex, offsetBy: 4)...]
            }
            output.append(NSAttributedString(string: marker, attributes: base))
        }
        appendInline(content, line: line, base: base, heading: style.heading, bold: style.heading > 0)
    }

    private func appendInline(_ content: AttributedSubstring, line: Int, base: Attributes, heading: Int = 0, bold: Bool) {
        let font = fonts[min(heading, 3)]
        var current = line
        for run in content.runs {
            if Task.isCancelled { return }
            let intent = run.inlinePresentationIntent ?? []
            if intent.contains(.softBreak) || intent.contains(.lineBreak) {
                endLine(current, base)
                current += 1
                continue
            }
            var value = String(content.characters[run.range])
            var attrs = base
            let strong = bold || intent.contains(.stronglyEmphasized)
            if intent.contains(.emphasized) { attrs[.font] = strong ? font.boldItalic : font.italic }
            else if strong { attrs[.font] = font.bold }
            if intent.contains(.strikethrough) { attrs[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
            if intent.contains(.code) {
                attrs[.foregroundColor] = NSColor(palette.green)
                attrs[.backgroundColor] = NSColor(palette.muted).withAlphaComponent(0.12)
            }
            if intent.contains(.inlineHTML), ["<br>", "<br/>", "<br />"].contains(value.lowercased()) {
                value = "\u{2028}"
                numbers.append(current)
            }
            if let image = run.imageURL, value == "\u{FFFC}" { value = image.lastPathComponent }
            if let link = run.link ?? run.imageURL {
                attrs[.link] = link
                attrs[.foregroundColor] = NSColor(palette.blue)
            }
            output.append(NSAttributedString(string: value, attributes: attrs))
        }
        endLine(current, base)
    }

    private func appendLiteral(_ text: String, line: Int, base: Attributes) {
        let body = text.hasSuffix("\n") ? text.dropLast() : text[...]
        for (offset, row) in body.split(separator: "\n", omittingEmptySubsequences: false).enumerated() {
            if Task.isCancelled { return }
            output.append(NSAttributedString(string: String(row), attributes: base))
            endLine(line + offset, base)
        }
    }

    private func appendCode(_ block: AttributedSubstring, line: Int, tokens: [FileCodeLine]) {
        let base = attributes(Style(code: true))
        let position = block.runs.first?.markdownSourcePosition
        // Nested fences start after their quote or list marker. Indented code has no opening fence.
        let opening = tokens.indices.contains(line - 1) ? tokens[line - 1].spans.map(\.text).joined() : ""
        let marker = opening.dropFirst(max(0, (position?.startColumn ?? 1) - 1))
        let fence = TerminalMarkdownParser.openingFence(in: marker)
        defer {
            if let fence, tokens.indices.contains(nextLine - 1) {
                let closing = tokens[nextLine - 1].spans.map(\.text).joined()
                let tail = closing.drop(while: { $0 == ">" || $0.isWhitespace })
                if TerminalMarkdownParser.closesFence(tail, with: fence) { nextLine += 1 }
            }
        }
        guard tokens.indices.contains(line - 1), tokens[line - 1].markdownKind == .fence,
              tokens.indices.contains(line), tokens[line].markdownKind == .code else {
            let literal = String(block.characters)
            let fenced = fence != nil && !literal.hasPrefix(marker + "\n")
            appendLiteral(literal, line: line + (fenced ? 1 : 0), base: base)
            return
        }
        // Keep source indentation so the cached highlighter's UTF-16 offsets stay valid.
        let end = min(tokens.count, max(line, position?.endLine ?? tokens.count))
        for index in line..<end {
            let entry = tokens[index]
            guard !Task.isCancelled, entry.markdownKind == .code else { break }
            let start = output.length
            output.append(NSAttributedString(string: entry.spans.map(\.text).joined(), attributes: base))
            syntax.apply(entry, to: output, at: start)
            endLine(index + 1, base)
        }
    }

    private struct Table {
        let id: Int
        let columns: [PresentationIntent.TableColumn]
        let firstLine: Int
        var rows = 0
        var cells: [Int: AttributedSubstring] = [:]
    }

    private func append(_ data: Table) {
        let table = NSTextTable()
        let count = data.columns.count
        table.numberOfColumns = count
        table.collapsesBorders = true
        table.setWidth(size * 0.5, type: .absolute, for: .margin, edge: .minY)
        table.setWidth(size * 0.5, type: .absolute, for: .margin, edge: .maxY)
        let base = attributes(Style())
        let border = NSColor(palette.muted).withAlphaComponent(0.45)
        var widths = Array(repeating: size * 4, count: count)
        for (index, cell) in data.cells {
            if Task.isCancelled { return }
            let font = index < count ? fonts[0].bold : fonts[0].body
            let width = (String(cell.characters) as NSString).size(withAttributes: [.font: font, .kern: tracking]).width + size
            widths[index % count] = max(widths[index % count], wrap ? min(width, size * 16) : ceil(width))
        }
        let total = widths.reduce(0, +)
        let rowCount = data.rows
        for row in 0..<rowCount {
            if Task.isCancelled { return }
            let line = data.firstLine + (row == 0 ? 0 : row + 1)
            for (column, spec) in data.columns.enumerated() {
                let cell = NSTextTableBlock(table: table, startingRow: row, rowSpan: 1, startingColumn: column, columnSpan: 1)
                cell.setWidth(1, type: .absolute, for: .border)
                cell.setBorderColor(border)
                cell.setWidth(max(4, size * 0.4), type: .absolute, for: .padding)
                // An unwrapped text container has effectively infinite width.
                if wrap { cell.setContentWidth(100 * widths[column] / total, type: .percentage) }
                else { cell.setContentWidth(widths[column], type: .absolute) }
                if row == 0 { cell.backgroundColor = NSColor(palette.blue).withAlphaComponent(0.13) }
                else if row.isMultiple(of: 2) { cell.backgroundColor = NSColor(palette.muted).withAlphaComponent(0.06) }
                let paragraph = fonts[0].paragraph.mutableCopy() as! NSMutableParagraphStyle
                paragraph.textBlocks = [cell]
                paragraph.paragraphSpacing = 0
                switch spec.alignment {
                case .center: paragraph.alignment = .center
                case .right: paragraph.alignment = .right
                default: paragraph.alignment = .left
                }
                var attrs = base
                attrs[.paragraphStyle] = paragraph
                if let content = data.cells[row * count + column] {
                    appendInline(content, line: line, base: attrs, bold: row == 0)
                } else {
                    // The last paragraph loses its terminating newline at EOF.
                    if row == rowCount - 1 && column == count - 1 {
                        output.append(NSAttributedString(string: " ", attributes: attrs))
                    }
                    endLine(line, attrs)
                }
            }
        }
    }
}
