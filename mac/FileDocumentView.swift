import AppKit
import SwiftUI

enum FileDocumentMode { case source, editor, markdown, diff }

/// TextKit selections and glyph locations use UTF-16, including both units of CRLF.
struct FileDocumentLines {
    let starts: [Int]
    let length: Int
    var sourceNumbers: [Int?]?

    init(_ text: NSString, sourceNumbers: [Int?]? = nil) {
        var offsets = [0]
        var start = 0
        while start < text.length {
            var end = 0, contentsEnd = 0
            text.getLineStart(nil, end: &end, contentsEnd: &contentsEnd, for: NSRange(location: start, length: 0))
            if end > contentsEnd { offsets.append(end) }
            start = end
        }
        starts = offsets
        length = text.length
        self.sourceNumbers = sourceNumbers
    }

    func index(at offset: Int) -> Int {
        var low = 0, high = starts.count
        while low < high {
            let middle = low + (high - low) / 2
            if starts[middle] <= offset { low = middle + 1 } else { high = middle }
        }
        return max(0, low - 1)
    }

    func sourceRange(for range: NSRange) -> ClosedRange<Int>? {
        guard range.length > 0, range.location >= 0, range.location < length, range.length <= length - range.location else { return nil }
        let first = index(at: range.location), last = index(at: NSMaxRange(range) - 1)
        guard let sourceNumbers else { return (first + 1)...(last + 1) }
        guard last < sourceNumbers.count, let from = sourceNumbers[first], let to = sourceNumbers[last],
              from <= to, !sourceNumbers[first...last].contains(nil) else { return nil }
        return from...to
    }
}

/// AppKit exposes NSTextView as a single accessibility element. The button must be a
/// sibling of the scroll view for VoiceOver and keyboard focus to reach it.
final class FileDocumentContainer: NSView {
    let scroll = NSScrollView()
    private var blamePopover: NSPopover?

    func showBlame(_ line: GitLensBlame.Line) {
        let content = NSViewController()
        let text = NSTextView(frame: NSRect(x: 0, y: 0, width: 360, height: 120))
        text.isEditable = false
        text.drawsBackground = false
        text.string = "\(line.summary)\n\n作者：\(line.author)\n提交：\(line.hash)\n日期：\(line.date)"
        content.view = text
        content.preferredContentSize = NSSize(width: 390, height: 130)
        let popover = NSPopover()
        popover.behavior = .transient
        popover.contentViewController = content
        popover.show(relativeTo: NSRect(x: 0, y: 0, width: 1, height: 1), of: scroll.documentView ?? self, preferredEdge: .maxY)
        blamePopover = popover
    }
    private var referenceOffset: Int?
    private var placedAt: (size: NSSize, y: CGFloat)?

    func focusLine(at offset: Int?) {
        referenceOffset = offset
        placedAt = nil
        if let view = scroll.documentView as? NSTextView { view.minSize.height = 0 }
        needsLayout = true
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, referenceOffset != nil { needsLayout = true }
    }

    override func layout() {
        super.layout()
        guard let offset = referenceOffset, window != nil,
              let view = scroll.documentView as? FileSelectionTextView,
              let layout = view.layoutManager, let container = view.textContainer,
              let length = view.textStorage?.length, offset <= length else { return }
        scroll.layoutSubtreeIfNeeded()
        let clip = scroll.contentView
        let size = clip.bounds.size
        guard size.width > 0, size.height > 0, placedAt?.size != size else { return }
        // Reflow on initial split-pane sizing, but never reset a user's scroll.
        if let placedAt, abs(clip.bounds.minY - placedAt.y) > 1 {
            referenceOffset = nil
            return
        }
        if container.widthTracksTextView, view.frame.width != size.width {
            view.setFrameSize(NSSize(width: size.width, height: view.frame.height))
        }
        // With non-contiguous layout, a distant glyph's y can be an estimate
        // until all the wrapped lines preceding it have been laid out.
        layout.ensureLayout(forCharacterRange: NSRange(location: 0, length: min(length, offset + 1)))
        let fragment: NSRect
        if offset == length {
            layout.ensureLayout(for: container)
            fragment = layout.extraLineFragmentRect
        } else {
            let glyph = layout.glyphIndexForCharacter(at: offset)
            fragment = layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
        }
        let y = max(0, ceil(view.textContainerOrigin.y + fragment.minY))
        // Leave only the space needed to top-align references near EOF.
        let minimum = ceil(y + size.height)
        view.minSize.height = minimum
        if view.frame.height < minimum {
            view.setFrameSize(NSSize(width: view.frame.width, height: minimum))
        }
        clip.scroll(to: NSPoint(x: 0, y: y))
        scroll.reflectScrolledClipView(clip)
        placedAt = (size, y)
    }
}

final class FileDocumentPosition {
    var requestedLine: Int?
    fileprivate struct Bookmark {
        let path: String
        let mode: FileDocumentMode
        let linkID: UUID?
        let range: NSRange
        let origin: NSPoint
    }
    fileprivate var bookmark: Bookmark?
}

struct FileDocumentView: NSViewRepresentable {
    let text: String
    let path: String
    let mode: FileDocumentMode
    let lines: [FileCodeLine]?
    let typography: TerminalTypography
    let size: CGFloat
    let wrap: Bool
    let tabSize: Int
    let theme: String
    let editable: Bool
    var isTabActive = true
    var position: FileDocumentPosition?
    let linkFocus: TranscriptFileRequest?
    var lineAnnotations: [GitLensBlame.Line?]?
    var onFind: (() -> Void)?
    var findMatch: NSRange?
    var onRenderedText: ((String) -> Void)?
    var onBlameClick: ((GitLensBlame.Line) -> Void)?
    let onEdit: (String) -> Void
    let onReference: (ClosedRange<Int>) -> Void
    @Environment(\.openURL) var openURL

    final class Coordinator: NSObject, NSTextViewDelegate {
        var owner: FileDocumentView
        var last: FileDocumentView?
        var lastAnnotations: [GitLensBlame.Line?]?
        var lastAnnotationText = ""
        var highlightedLink: NSRange?
        var highlightedFind: NSRange?
        var renderedText: String?
        var markdownTask: Task<Void, Never>?
        init(_ owner: FileDocumentView) { self.owner = owner }

        func textViewDidChangeSelection(_ notification: Notification) {
            guard let view = notification.object as? FileSelectionTextView else { return }
            view.updateSelectionAction()
        }

        func textView(_ textView: NSTextView, clickedOnLink link: Any, at charIndex: Int) -> Bool {
            guard let url = link as? URL else { return false }
            owner.openURL(url)
            return true
        }

        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? FileSelectionTextView, !view.hasMarkedText() else { return }
            guard owner.editable else { return }
            owner.onEdit(view.string)
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> FileDocumentContainer {
        let host = FileDocumentContainer()
        let scroll = host.scroll
        scroll.autoresizingMask = [.width, .height]
        scroll.frame = host.bounds
        host.addSubview(scroll)
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        let storage = NSTextStorage()
        let layout = NSLayoutManager()
        layout.allowsNonContiguousLayout = true
        storage.addLayoutManager(layout)
        let container = NSTextContainer(containerSize: NSSize(width: 0, height: CGFloat.greatestFiniteMagnitude))
        layout.addTextContainer(container)
        let view = FileSelectionTextView(frame: scroll.bounds, textContainer: container)
        view.delegate = context.coordinator
        view.isRichText = false
        view.usesFindBar = true
        view.isVerticallyResizable = true
        view.drawsBackground = false
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isAutomaticTextReplacementEnabled = false
        view.isContinuousSpellCheckingEnabled = false
        view.isAutomaticSpellingCorrectionEnabled = false
        scroll.documentView = view
        view.installSelectionAction(in: scroll, overlay: host)
        view.onBlameClick = { [weak host] line in
            host?.showBlame(line)
        }
        return host
    }

    static func dismantleNSView(_ host: FileDocumentContainer, coordinator: Coordinator) {
        coordinator.markdownTask?.cancel()
        guard let view = host.scroll.documentView as? FileSelectionTextView, let last = coordinator.last, !last.text.isEmpty else { return }
        last.position?.bookmark = .init(path: last.path, mode: last.mode, linkID: last.linkFocus?.id,
                                        range: view.selectedRange(), origin: host.scroll.contentView.bounds.origin)
    }

    func updateNSView(_ host: FileDocumentContainer, context: Context) {
        let coordinator = context.coordinator
        if coordinator.markdownTask != nil && (!isTabActive || !sameContent(as: coordinator.owner)) {
            coordinator.markdownTask?.cancel()
            coordinator.markdownTask = nil
        }
        coordinator.owner = self
        update(host, coordinator: coordinator)
    }

    private func sameContent(as other: Self?) -> Bool {
        guard let other else { return false }
        return other.path == path && other.mode == mode && other.text == text && other.theme == theme
            && other.size == size && other.typography == typography && other.tabSize == tabSize
            && other.lineAnnotations == lineAnnotations
            && (mode != .markdown || (other.wrap == wrap && other.position === position))
    }

    private func update(_ host: FileDocumentContainer, coordinator: Coordinator,
                        markdown: (NSAttributedString, FileDocumentLines)? = nil) {
        let scroll = host.scroll
        guard let view = scroll.documentView as? FileSelectionTextView else { return }
        let last = coordinator.last
        view.onBlameClick = { [weak host] line in host?.showBlame(line) }
        view.onFind = onFind
        if !isTabActive {
            if let window = view.window, window.firstResponder === view {
                window.makeFirstResponder(nil)
            }
            view.isEditable = false
            view.isSelectable = true
            view.updateSelectionAction()
            return
        }
        guard !view.hasMarkedText() else { return }
        let needsContent = !sameContent(as: last)
        // Keep small previews synchronous. A short, sparse table can still expand to many cells.
        if mode == .markdown, needsContent, markdown == nil,
           text.utf8.count > 1024 || (lines?.count ?? 0) > 64 {
            guard coordinator.markdownTask == nil else { return }
            // Preserve the previous layout while restyling, but never expose another document's selection.
            if last?.mode != .markdown || last?.path != path || last?.text != text || last?.position !== position {
                scroll.isHidden = true
                view.isEditable = false
                view.isSelectable = false
                view.updateSelectionAction()
            }
            let renderer = FileMarkdown(typography: typography, size: size, palette: FileSyntaxPalette(theme), wrap: wrap)
            coordinator.markdownTask = Task { @MainActor [weak coordinator, weak host, text, lines] in
                let result = await FileMarkdownWorker.shared.render(text, cached: lines, using: renderer)
                guard !Task.isCancelled, let coordinator, let host, coordinator.owner.isTabActive else { return }
                coordinator.markdownTask = nil
                // Find and selection callbacks may have changed while the document was being prepared.
                coordinator.owner.update(host, coordinator: coordinator, markdown: result)
            }
            return
        }
        coordinator.last = self
        scroll.isHidden = false
        view.isSelectable = true
        view.isEditable = editable
        view.isRichText = false
        view.insertionPointColor = NSColor(FileSyntaxPalette(theme).text)
        view.allowsUndo = mode == .editor
        view.onReference = onReference
        view.referenceName = (path as NSString).lastPathComponent

        if last?.wrap != wrap {
            scroll.hasHorizontalScroller = !wrap
            view.isHorizontallyResizable = !wrap
            view.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
            view.autoresizingMask = wrap ? [.width] : []
            view.textContainer?.widthTracksTextView = wrap
            if wrap {
                view.setFrameSize(NSSize(width: scroll.contentSize.width, height: max(view.frame.height, scroll.contentSize.height)))
            } else { view.textContainer?.containerSize = view.maxSize }
        }
        if needsContent {
            let palette = FileSyntaxPalette(theme)
            let font = typography.nsFont(size: size)
            let base: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor(palette.text),
                .kern: typography.tracking, .paragraphStyle: typography.paragraphStyle(size: size)]
            let content: NSAttributedString
            let lineIndex: FileDocumentLines
            if mode == .markdown {
                (content, lineIndex) = markdown ?? FileDocumentRendering.markdown(
                    text, typography: typography, size: size, palette: palette, cached: lines, wrap: wrap)
            } else {
                (content, lineIndex) = FileDocumentRendering.source(text, path: path, mode: mode, cached: lines,
                                                                     base: base, palette: palette)
            }
            view.lineIndex = lineIndex
            view.lineAnnotations = mode == .source ? lineAnnotations : nil
            let gutter = mode == .source ? max(36, CGFloat(String(lineIndex.starts.count).count + 2) * size * 0.62) : 0
            let inset: CGFloat = mode == .markdown ? 27 : mode == .diff ? 7 : mode == .editor ? 2 : gutter + 5
            view.textContainerInset = NSSize(width: inset, height: mode == .markdown ? 26 : mode == .editor ? 3 : 9)
            view.gutterWidth = gutter
            view.displaysMarkdown = mode == .markdown
            view.gutterAttributes = [.foregroundColor: NSColor(palette.muted), .font: typography.nsFont(size: size * 0.79)]
            view.setActionTint(NSColor(palette.blue), background: NSColor(OneStyle.sidebar(theme)))
            let label: String
            switch mode {
            case .source: label = "文件预览"
            case .editor: label = "文件编辑器"
            case .markdown: label = "Markdown 预览"
            case .diff: label = "Git 差异预览"
            }
            view.setAccessibilityLabel(label)
            let selection = view.selectedRange()
            if let storage = view.textStorage, mode == .editor, storage.string == content.string {
                // Highlighting a keystroke is an attribute edit. Leave the text system's undo
                // group, insertion point and composed input intact.
                storage.beginEditing()
                content.enumerateAttributes(in: NSRange(location: 0, length: content.length)) { attributes, range, _ in
                    storage.setAttributes(attributes, range: range)
                }
                storage.endEditing()
            } else { view.textStorage?.setAttributedString(content) }
            view.typingAttributes = base
            let preserve = last?.path == path && last?.mode == mode && (mode == .editor || last?.text == text)
            let location = preserve ? min(selection.location, content.length) : 0
            let length = preserve ? min(selection.length, content.length - location) : 0
            let restored = NSRange(location: location, length: length)
            if view.selectedRange() != restored { view.setSelectedRange(restored) }
            view.needsDisplay = true
            view.updateSelectionAction()
        }
        view.lineAnnotations = mode == .source ? lineAnnotations : nil
        let annotationText = lineAnnotations.map { lines in
            lines.map { $0.map { "\($0.hash)|\($0.author)|\($0.date)|\($0.summary)" } ?? "" }.joined(separator: "\n")
        } ?? ""
        if annotationText != coordinator.lastAnnotationText {
            coordinator.lastAnnotationText = annotationText
            view.needsDisplay = true
        }
        coordinator.lastAnnotations = lineAnnotations
        let newReference = last?.linkFocus?.id != linkFocus?.id || last?.mode != mode || last?.path != path
        let focusChanged = newReference || last?.text != text
        if focusChanged { host.focusLine(at: nil) }
        if let requestedLine = position?.requestedLine, !text.isEmpty, mode == .editor || mode == .source {
            position?.requestedLine = nil
            let line = min(max(0, requestedLine - 1), view.lineIndex.starts.count - 1)
            if !view.lineIndex.starts.isEmpty { host.focusLine(at: view.lineIndex.starts[line]) }
        }
        if focusChanged, let previous = coordinator.highlightedLink {
            let current = NSIntersectionRange(previous, NSRange(location: 0, length: view.textStorage?.length ?? 0))
            view.layoutManager?.removeTemporaryAttribute(.backgroundColor, forCharacterRange: current)
            coordinator.highlightedLink = nil
        }
        if let location = linkFocus?.link.location, focusChanged, mode == .editor || mode == .source, !text.isEmpty {
            let selection = location.range(in: text)
            if mode == .source {
                let wholeLines = (text as NSString).lineRange(for: selection)
                view.layoutManager?.addTemporaryAttribute(.backgroundColor, value: NSColor(FileSyntaxPalette(theme).blue).withAlphaComponent(0.15), forCharacterRange: wholeLines)
                coordinator.highlightedLink = wholeLines
            }
            if newReference || last?.text.isEmpty != false {
                if mode == .editor { view.setSelectedRange(selection) }
                let line = min(location.line - 1, view.lineIndex.starts.count - 1)
                host.focusLine(at: view.lineIndex.starts[line])
            }
        }
        if !text.isEmpty, last?.text.isEmpty != false, let bookmark = position?.bookmark,
           bookmark.path == path, bookmark.mode == mode, bookmark.linkID == linkFocus?.id {
            host.focusLine(at: nil)
            let count = view.textStorage?.length ?? 0
            let start = min(bookmark.range.location, count)
            view.setSelectedRange(NSRange(location: start, length: min(bookmark.range.length, count - start)))
            // The clip view obtains its final viewport after the representable is mounted.
            DispatchQueue.main.async { [weak scroll, weak coordinator] in
                guard let scroll, let coordinator, coordinator.owner.isTabActive,
                      coordinator.last?.path == bookmark.path, coordinator.last?.linkFocus?.id == bookmark.linkID,
                      coordinator.highlightedFind == nil else { return }
                var rect = scroll.contentView.bounds
                rect.origin = bookmark.origin
                scroll.contentView.scroll(to: scroll.contentView.constrainBoundsRect(rect).origin)
                scroll.reflectScrolledClipView(scroll.contentView)
            }
        }
        // Find offsets belong to the final displayed string, including Markdown rendering.
        if coordinator.renderedText != view.string {
            coordinator.renderedText = view.string
            let rendered = view.string
            DispatchQueue.main.async { [weak coordinator] in
                guard let coordinator, coordinator.owner.path == path, coordinator.owner.position === position,
                      coordinator.owner.mode == mode, coordinator.owner.text == text,
                      coordinator.renderedText == rendered else { return }
                coordinator.owner.onRenderedText?(rendered)
            }
        }
        if coordinator.highlightedFind != findMatch || focusChanged {
            if let previous = coordinator.highlightedFind {
                if findMatch == nil, view.selectedRange() == previous {
                    view.setSelectedRange(NSRange(location: min(previous.location, view.string.utf16.count), length: 0))
                }
                view.layoutManager?.removeTemporaryAttribute(.backgroundColor,
                    forCharacterRange: NSIntersectionRange(previous, NSRange(location: 0, length: view.string.utf16.count)))
            }
            coordinator.highlightedFind = nil
            if let findMatch, findMatch.location != NSNotFound,
               findMatch.location <= view.string.utf16.count,
               findMatch.length <= view.string.utf16.count - findMatch.location {
                host.focusLine(at: nil)
                view.setSelectedRange(findMatch)
                view.layoutManager?.addTemporaryAttribute(.backgroundColor,
                    value: NSColor.systemYellow.withAlphaComponent(0.38), forCharacterRange: findMatch)
                view.scrollRangeToVisible(findMatch)
                coordinator.highlightedFind = findMatch
            }
        }
    }
}

enum FileDocumentRendering {
    struct SyntaxStyle {
        let palette: FileSyntaxPalette
        let italic: NSFont?
        var tints: [FileSyntaxRole: NSColor] = [:]

        init(palette: FileSyntaxPalette, font: NSFont?) {
            self.palette = palette
            italic = font.map { NSFontManager.shared.convert($0, toHaveTrait: .italicFontMask) }
        }

        mutating func apply(_ line: FileCodeLine, to highlighted: NSMutableAttributedString, at start: Int) {
            var offset = start
            for span in line.spans {
                let length = span.text.utf16.count
                guard length <= highlighted.length - offset else { break }
                if span.role != .plain && length > 0 {
                    let tint = tints[span.role] ?? NSColor(palette.color(for: span.role))
                    tints[span.role] = tint
                    let range = NSRange(location: offset, length: length)
                    highlighted.addAttribute(.foregroundColor, value: tint, range: range)
                    if span.role == .comment, let italic { highlighted.addAttribute(.font, value: italic, range: range) }
                }
                offset += length
            }
        }
    }

    static func source(_ text: String, path: String, mode: FileDocumentMode, cached: [FileCodeLine]?,
                       base: [NSAttributedString.Key: Any], palette: FileSyntaxPalette) -> (NSAttributedString, FileDocumentLines) {
        var index = FileDocumentLines(text as NSString)
        let highlighted = NSMutableAttributedString(string: text, attributes: base)
        let tokens = cached ?? (mode == .diff ? FileSourceSyntax.plainLines(text, diff: true) : FileSourceSyntax.lines(for: text, path: path))
        var syntax = SyntaxStyle(palette: palette, font: base[.font] as? NSFont)
        highlighted.beginEditing()
        for (line, start) in zip(tokens, index.starts) {
            syntax.apply(line, to: highlighted, at: start)
        }
        highlighted.endEditing()
        if mode == .diff { index.sourceNumbers = diffSourceNumbers(tokens) }
        return (highlighted, index)
    }

    /// A staged patch and a working-tree patch may use different coordinates for the same file.
    private static func diffSourceNumbers(_ lines: [FileCodeLine]) -> [Int?] {
        let hasWorkingPatch = lines.contains { $0.spans.first?.text == "未暂存" }
        var active = true
        var next: Int?
        return lines.map { entry in
            let line = entry.spans.first?.text ?? ""
            if line == "已暂存" { active = !hasWorkingPatch; next = nil; return nil }
            if line == "未暂存" || line == "未跟踪" { active = true; next = nil; return nil }
            guard active else { return nil }
            if line.hasPrefix("@@ ") {
                let header = line.split(separator: " ", maxSplits: 3)
                if header.count >= 3, header[2].first == "+" {
                    next = Int(header[2].dropFirst().prefix(while: { $0.isNumber }))
                } else { next = nil }
                return nil
            }
            guard let number = next else { return nil }
            if line.hasPrefix("+") || line.hasPrefix(" ") {
                next = number + 1
                return number
            }
            if !line.hasPrefix("-") && !line.hasPrefix("\\") { next = nil }
            return nil
        }
    }

    static let blockDecoration = NSAttributedString.Key("Nullwave.FileMarkdownBlock")
}
