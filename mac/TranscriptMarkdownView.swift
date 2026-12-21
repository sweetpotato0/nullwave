import SwiftUI
import AppKit

struct TerminalAnswer: View {
    let source: String
    @Environment(\.nativeTerminalType) private var typography
    @ObservedObject private var themeAppearance = ThemeAppearance.shared
    @State private var cursor = TranscriptMarkdownCursor()

    var body: some View {
        let document = cursor.document(for: source)
        Group {
            // Large answers may contain hundreds of rows. Only lay out visible rows in the transcript.
            if document.needsLazyLayout {
                // Measure the final line even if the history stack overestimates its height.
                let last = document.rowCount - 1
                VStack(alignment: .leading, spacing: 0) {
                    LazyVStack(alignment: .leading, spacing: 0) { rows(document, 0..<last) }
                    rows(document, last..<document.rowCount)
                }
            } else {
                VStack(alignment: .leading, spacing: 0) { rows(document, 0..<document.rowCount) }
            }
        }
        .textSelection(.enabled)
        .onDisappear { cursor.remember() }
    }

    private func rows(_ document: TranscriptMarkdownDocument, _ range: Range<Int>) -> some View {
        ForEach(range, id: \.self) { index in
            let row = document.snapshot.row(at: index)
            render(document.blocks[row.block], tableRow: row.offset)
        }
    }

    @ViewBuilder
    private func render(_ block: TerminalMarkdownBlock, tableRow: Int) -> some View {
        switch block {
        case .text(let source):
            inline(source)
                .font(typography.font(size: typography.pointSize))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading).padding(.bottom, 2)
        case .heading(let level, let source):
            let size = typography.pointSize * (level == 1 ? 1.55 : level == 2 ? 1.28 : 1.08)
            inline(source).font(typography.font(size: size, weight: .semibold))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, level == 1 ? 8 : 5).padding(.bottom, 3)
        case .list(let marker, let indentation, let source):
            HStack(alignment: .firstTextBaseline, spacing: 7) {
                Text(verbatim: marker).foregroundStyle(TerminalInk.cyan)
                    .frame(minWidth: typography.pointSize, alignment: .trailing)
                inline(source).fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .font(typography.font(size: typography.pointSize))
            .padding(.leading, CGFloat(indentation) * typography.pointSize * 0.55)
            .padding(.bottom, 2)
        case .quote(let source):
            HStack(alignment: .top, spacing: 8) {
                Capsule().fill(TerminalInk.cyan.opacity(0.75)).frame(width: 2)
                inline(source).fixedSize(horizontal: false, vertical: true)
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
            table(rows, alignments, rowIndex: tableRow)
        }
    }

    @ViewBuilder
    private func inline(_ source: String) -> some View {
        let value = TranscriptMarkdownDocument.styled(source, theme: themeAppearance.effectiveTheme)
        if source.contains("!["), value.runs.contains(where: { $0.imageURL != nil }) {
            TranscriptMarkdownImages(value: value)
        } else { TranscriptInlineText(value: value) }
    }

    private func table(_ rows: [[String]], _ alignments: [TerminalMarkdownAlignment], rowIndex: Int) -> some View {
        let top: CGFloat = rowIndex == 0 ? 8 : 0
        let bottom: CGFloat = rowIndex == rows.count - 1 ? 8 : 0
        return MarkdownTableRowLayout {
            ForEach(alignments.indices, id: \.self) { columnIndex in
                let alignment = alignments[columnIndex]
                inline(rows[rowIndex][columnIndex])
                    .font(typography.font(size: typography.pointSize * 0.9, weight: rowIndex == 0 ? .semibold : .regular))
                    .multilineTextAlignment(textAlignment(alignment))
                    .frame(maxWidth: .infinity, alignment: frameAlignment(alignment))
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 9).padding(.vertical, 6)
                    .background(rowIndex == 0 ? TerminalInk.prompt : TerminalInk.raised.opacity(rowIndex.isMultiple(of: 2) ? 0.32 : 0.12))
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .clipShape(UnevenRoundedRectangle(topLeadingRadius: top, bottomLeadingRadius: bottom,
                                          bottomTrailingRadius: bottom, topTrailingRadius: top))
        .padding(.bottom, bottom == 0 ? 1 : 0)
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

// Each row uses the same column widths. Avoid asking every styled cell for
// its minimum, ideal and maximum widths before measuring wrapped text.
private struct MarkdownTableRowLayout: Layout {
    private func cellWidth(_ width: CGFloat, count: Int) -> CGFloat {
        max(0, (width + 1) / CGFloat(count) - 1)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard !subviews.isEmpty else { return .zero }
        let width: CGFloat
        if let proposed = proposal.width, proposed.isFinite {
            width = proposed
        } else {
            let ideal = subviews.reduce(CGFloat.zero) { max($0, $1.sizeThatFits(.unspecified).width) }
            width = (ideal + 1) * CGFloat(subviews.count) - 1
        }
        let cell = ProposedViewSize(width: cellWidth(width, count: subviews.count), height: nil)
        let height = subviews.reduce(CGFloat.zero) { max($0, $1.sizeThatFits(cell).height) }
        return CGSize(width: width, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard !subviews.isEmpty else { return }
        let width = cellWidth(bounds.width, count: subviews.count)
        for (column, view) in subviews.enumerated() {
            view.place(at: CGPoint(x: bounds.minX + CGFloat(column) * (width + 1), y: bounds.minY),
                       anchor: .topLeading, proposal: ProposedViewSize(width: width, height: nil))
        }
    }
}

/// Text links keep their normal click behavior through OpenURLAction. A context
/// menu on the inline run adds the same useful file actions without putting the
/// full path into the transcript body.
private struct TranscriptInlineText: View {
    let value: AttributedString
    @Environment(\.conversationFilePreview) private var preview
    @Environment(\.transcriptImageDirectory) private var project

    private var files: [TranscriptFileLink] {
        value.runs.compactMap { run in
            guard let url = run.link else { return nil }
            return TranscriptFileLink(url: url)
        }
    }

    var body: some View {
        if files.isEmpty {
            Text(value)
        } else {
            Text(value)
                .contextMenu {
                    ForEach(Array(files.enumerated()), id: \.offset) { _, file in
                        if let target = target(for: file) {
                            Button("预览 \(file.displayLabel)") { preview?(target) }
                            Button("在默认应用中打开") { NSWorkspace.shared.open(target.resolvedURL) }
                            Button("在 Finder 中显示") {
                                NSWorkspace.shared.activateFileViewerSelecting([target.resolvedURL])
                            }
                            Button("复制路径") {
                                NSPasteboard.general.clearContents()
                                NSPasteboard.general.setString(target.resolvedURL.path, forType: .string)
                            }
                        }
                    }
                }
        }
    }

    private func target(for file: TranscriptFileLink) -> FilePreviewTarget? {
        if let project { return FilePreviewTarget(link: file, project: project) }
        guard file.path.hasPrefix("/") else { return nil }
        return FilePreviewTarget(link: file,
                                 project: URL(fileURLWithPath: file.path).deletingLastPathComponent())
    }
}

// Keep one live revision per mounted reply. Intermediate token bursts must not evict cached history.
private final class TranscriptMarkdownCursor {
    private var last: TranscriptMarkdownDocument?

    func document(for source: String) -> TranscriptMarkdownDocument {
        if let last, last.snapshot.source == source { return last }
        let next = TranscriptMarkdownDocument.resolve(source, previous: last)
        last = next
        return next
    }

    func remember() { last?.cache() }
}

final class TranscriptMarkdownDocument {
    fileprivate let snapshot: TerminalMarkdownParser.Snapshot
    fileprivate var blocks: [TerminalMarkdownBlock] { snapshot.blocks }
    fileprivate var rowCount: Int { snapshot.rowCount }
    fileprivate var needsLazyLayout: Bool { rowCount > (snapshot.hasTables ? 32 : 64) }

    private init(_ source: String, previous: TranscriptMarkdownDocument?) {
        snapshot = TerminalMarkdownParser.snapshot(source, reusing: previous?.snapshot)
    }

    private static let documents: NSCache<NSString, TranscriptMarkdownDocument> = {
        let cache = NSCache<NSString, TranscriptMarkdownDocument>()
        cache.countLimit = 256
        cache.totalCostLimit = 12 * 1024 * 1024
        return cache
    }()

    fileprivate func cache() {
        Self.documents.setObject(self, forKey: snapshot.source as NSString,
                                 cost: snapshot.source.utf8.count * 2 + rowCount * 128)
    }

    fileprivate static func resolve(_ source: String, previous: TranscriptMarkdownDocument?) -> TranscriptMarkdownDocument {
        if let document = documents.object(forKey: source as NSString) { return document }
        let document = TranscriptMarkdownDocument(source, previous: previous)
        if previous == nil { document.cache() }
        return document
    }

    // History opens at the end. Warm the same cache visible rows read on the first layout.
    static func prewarm(_ source: String, theme: String) {
        let document = resolve(source, previous: nil)
        for block in document.blocks.suffix(16).reversed() {
            guard !Task.isCancelled else { return }
            switch block {
            case .text(let text), .heading(_, let text), .list(_, _, let text), .quote(let text):
                _ = styled(text, theme: theme)
            case .table(let rows, _):
                for row in rows.suffix(8) {
                    for cell in row.prefix(12) { _ = styled(cell, theme: theme) }
                }
            case .code, .separator, .spacing: break
            }
        }
    }

    private final class InlineText {
        let value: AttributedString
        init(_ value: AttributedString) { self.value = value }
    }

    private static let inlineText: NSCache<NSString, InlineText> = {
        let cache = NSCache<NSString, InlineText>()
        cache.countLimit = 2048
        cache.totalCostLimit = 8 * 1024 * 1024
        return cache
    }()

    static func styled(_ source: String, theme: String) -> AttributedString {
        let key = (theme + "\u{0}" + source) as NSString
        if let entry = inlineText.object(forKey: key) { return entry.value }
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        var parsed = (try? AttributedString(markdown: source, options: options)) ?? AttributedString(source)
        TranscriptFileReferences.addLinks(to: &parsed)
        // Keep transcript prose compact: local file links show the basename and
        // optional line range. The full path remains in the URL and is used when
        // opening the file preview or the system application.
        for run in Array(parsed.runs).reversed() {
            guard let url = run.link, let file = TranscriptFileLink(url: url) else { continue }
            var replacement = AttributedString(file.displayLabel)
            replacement.link = url
            parsed.replaceSubrange(run.range, with: replacement)
        }
        parsed.foregroundColor = OneStyle.text(theme).opacity(0.95)
        for run in Array(parsed.runs) {
            let intent = run.inlinePresentationIntent
            if let link = run.link {
                parsed[run.range].foregroundColor = OneStyle.accent(1, theme: theme)
                if TranscriptFileLink(url: link) != nil {
                    parsed[run.range].underlineStyle = .single
                }
            } else if intent?.contains(.stronglyEmphasized) == true { parsed[run.range].foregroundColor = OneStyle.accent(2, theme: theme) }
            else if intent?.contains(.code) == true { parsed[run.range].foregroundColor = OneStyle.accent(1, theme: theme) }
        }
        inlineText.setObject(InlineText(parsed), forKey: key, cost: source.utf8.count * 4 + 128)
        return parsed
    }
}
