import SwiftUI

struct TerminalAnswer: View {
    let source: String
    @Environment(\.nativeTerminalType) private var typography
    @State private var document: TranscriptMarkdownDocument?

    var body: some View {
        Group {
            if let document, document.source == source {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(document.blocks.indices, id: \.self) { index in
                        render(document.blocks[index])
                    }
                }
            } else { Text(verbatim: source) }
        }
        .textSelection(.enabled)
        .task(id: source) {
            // Give a burst of deltas time to settle while showing each update immediately.
            if document != nil { try? await Task.sleep(nanoseconds: 100_000_000) }
            guard !Task.isCancelled, let next = await TranscriptMarkdownDocument.load(source),
                  !Task.isCancelled else { return }
            document = next
        }
    }

    @ViewBuilder
    private func render(_ block: MarkdownBlock<AttributedString>) -> some View {
        switch block {
        case .text(let source):
            Text(source)
                .font(typography.font(size: typography.pointSize))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading).padding(.bottom, 2)
        case .heading(let level, let source):
            let size = typography.pointSize * (level == 1 ? 1.55 : level == 2 ? 1.28 : 1.08)
            Text(source).font(typography.font(size: size, weight: .semibold))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, level == 1 ? 8 : 5).padding(.bottom, 3)
        case .list(let marker, let indentation, let source):
            HStack(alignment: .firstTextBaseline, spacing: 7) {
                Text(verbatim: marker).foregroundStyle(TerminalInk.cyan)
                    .frame(minWidth: typography.pointSize, alignment: .trailing)
                Text(source).fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .font(typography.font(size: typography.pointSize))
            .padding(.leading, CGFloat(indentation) * typography.pointSize * 0.55)
            .padding(.bottom, 2)
        case .quote(let source):
            HStack(alignment: .top, spacing: 8) {
                Capsule().fill(TerminalInk.cyan.opacity(0.75)).frame(width: 2)
                Text(source).fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .font(typography.font(size: typography.pointSize))
            .padding(.vertical, 3)
        case .separator:
            Rectangle().fill(TerminalInk.line).frame(height: 1).padding(.vertical, 5)
        case .spacing:
            Color.clear.frame(height: max(4, typography.pointSize * 0.32))
        case .code(let language, let source):
            VStack(alignment: .leading, spacing: 4) {
                if !language.isEmpty {
                    Text(verbatim: language).font(typography.font(size: typography.pointSize * 0.72))
                        .foregroundStyle(TerminalInk.subtle)
                }
                Text(verbatim: source).foregroundStyle(TerminalInk.green)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .font(typography.font(size: typography.pointSize))
            .padding(.horizontal, 10).padding(.vertical, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(TerminalInk.prompt, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        case .table(let rows, let alignments):
            ScrollView(.horizontal) {
                Grid(alignment: .leading, horizontalSpacing: 1, verticalSpacing: 1) {
                    ForEach(rows.indices, id: \.self) { rowIndex in
                        GridRow {
                            ForEach(alignments.indices, id: \.self) { columnIndex in
                                let alignment = alignments[columnIndex]
                                Text(rows[rowIndex][columnIndex])
                                    .font(typography.font(size: typography.pointSize * 0.9, weight: rowIndex == 0 ? .semibold : .regular))
                                    .multilineTextAlignment(textAlignment(alignment))
                                    .frame(minWidth: 72, maxWidth: 260, alignment: frameAlignment(alignment))
                                    .padding(.horizontal, 9).padding(.vertical, 6)
                                    .background(rowIndex == 0 ? TerminalInk.prompt : TerminalInk.raised.opacity(rowIndex.isMultiple(of: 2) ? 0.32 : 0.12))
                            }
                        }
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
        }
    }

    private func textAlignment(_ alignment: TerminalMarkdownAlignment) -> TextAlignment {
        switch alignment {
        case .leading: return .leading
        case .center: return .center
        case .trailing: return .trailing
        }
    }

    private func frameAlignment(_ alignment: TerminalMarkdownAlignment) -> Alignment {
        switch alignment {
        case .leading: return .leading
        case .center: return .center
        case .trailing: return .trailing
        }
    }

}

private final class TranscriptMarkdownDocument {
    let source: String
    let blocks: [MarkdownBlock<AttributedString>]

    private init(source: String, blocks: [MarkdownBlock<AttributedString>]) {
        self.source = source
        self.blocks = blocks
    }

    private static let cache: NSCache<NSString, TranscriptMarkdownDocument> = {
        let cache = NSCache<NSString, TranscriptMarkdownDocument>()
        cache.countLimit = 256
        cache.totalCostLimit = 12 * 1024 * 1024
        return cache
    }()

    static func load(_ source: String) async -> TranscriptMarkdownDocument? {
        let key = source as NSString
        if let document = cache.object(forKey: key) { return document }
        var blocks = [MarkdownBlock<AttributedString>]()
        for block in TerminalMarkdownParser.parse(source) {
            guard !Task.isCancelled else { return nil }
            switch block {
            case .text(let text): blocks.append(.text(styled(text)))
            case .heading(let level, let text): blocks.append(.heading(level: level, text: styled(text)))
            case .list(let marker, let indent, let text):
                blocks.append(.list(marker: marker, indentation: indent, text: styled(text)))
            case .quote(let text): blocks.append(.quote(styled(text)))
            case .code(let language, let code): blocks.append(.code(language: language, source: code))
            case .table(let rows, let alignments):
                blocks.append(.table(rows: rows.map { $0.map(styled) }, alignments: alignments))
            case .separator: blocks.append(.separator)
            case .spacing: blocks.append(.spacing)
            }
        }
        let document = TranscriptMarkdownDocument(source: source, blocks: blocks)
        cache.setObject(document, forKey: key, cost: source.utf8.count * 4 + blocks.count * 128)
        return document
    }

    private static func styled(_ source: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        var parsed = (try? AttributedString(markdown: source, options: options)) ?? AttributedString(source)
        for run in Array(parsed.runs) {
            let intent = run.inlinePresentationIntent
            parsed[run.range].foregroundColor = TerminalInk.text.opacity(0.95)
            if run.link != nil { parsed[run.range].foregroundColor = TerminalInk.blue }
            else if intent?.contains(.stronglyEmphasized) == true { parsed[run.range].foregroundColor = TerminalInk.green }
            else if intent?.contains(.code) == true { parsed[run.range].foregroundColor = TerminalInk.cyan }
        }
        return parsed
    }
}
