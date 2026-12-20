import AppKit

/// Position the reference action from the current selection in TextKit document coordinates.
final class FileSelectionTextView: NSTextView {
    var lineIndex = FileDocumentLines("")
    override var acceptsFirstResponder: Bool { true }
    var onFind: (() -> Void)?
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if event.modifierFlags.intersection(.deviceIndependentFlagsMask).contains(.command), event.charactersIgnoringModifiers?.lowercased() == "f" {
            onFind?()
            return true
        }
        return super.performKeyEquivalent(with: event)
    }
    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        super.mouseDown(with: event)
    }

    var displaysMarkdown = false
    var gutterWidth: CGFloat = 0
    var gutterAttributes: [NSAttributedString.Key: Any] = [:]
    var referenceName = ""
    var onReference: ((ClosedRange<Int>) -> Void)?
    var lineAnnotations: [GitLensBlame.Line?]?
    var onBlameClick: ((GitLensBlame.Line) -> Void)?
    private(set) var focusedLineIndex = 0
    private let referenceButton = NSButton()
    private var previousSelection = NSRange(location: 0, length: 0)
    private var anchorAtStart = false
    private var updatingAction = false

    func installSelectionAction(in scroll: NSScrollView, overlay: NSView) {
        referenceButton.isBordered = false
        referenceButton.image = NSImage(systemSymbolName: "at", accessibilityDescription: nil)
        referenceButton.imagePosition = .imageOnly
        referenceButton.target = self
        referenceButton.action = #selector(referenceSelection)
        referenceButton.setAccessibilityLabel("引用选中行")
        referenceButton.toolTip = "引用选中行"
        referenceButton.wantsLayer = true
        referenceButton.layer?.cornerRadius = 7
        referenceButton.layer?.borderWidth = 1
        referenceButton.isHidden = true
        overlay.addSubview(referenceButton)
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(self, selector: #selector(viewportChanged),
                                               name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        scroll.contentView.postsFrameChangedNotifications = true
        NotificationCenter.default.addObserver(self, selector: #selector(viewportChanged),
                                               name: NSView.frameDidChangeNotification, object: scroll.contentView)
    }

    func setActionTint(_ tint: NSColor, background: NSColor) {
        referenceButton.contentTintColor = tint
        referenceButton.layer?.backgroundColor = background.blended(withFraction: 0.14, of: tint)?.cgColor ?? background.cgColor
        referenceButton.layer?.borderColor = tint.withAlphaComponent(0.65).cgColor
    }

    @objc private func referenceSelection() {
        guard let range = lineIndex.sourceRange(for: selectedRange()) else { return }
        setSelectedRange(NSRange(location: selectedRange().location, length: 0))
        onReference?(range)
    }

    override func resignFirstResponder() -> Bool {
        // Commit the input method's current text before switching documents or inspecting a draft.
        if hasMarkedText() { unmarkText() }
        return super.resignFirstResponder()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        updateSelectionAction()
    }

    @objc private func viewportChanged() { updateSelectionAction() }

    func updateSelectionAction() {
        guard !updatingAction else { return }
        updatingAction = true
        defer { updatingAction = false }
        let selection = selectedRange()
        let nextLine = lineIndex.index(at: selection.location)
        if focusedLineIndex != nextLine {
            focusedLineIndex = nextLine
            needsDisplay = true
        }
        if previousSelection != selection {
            if NSMaxRange(selection) == NSMaxRange(previousSelection) && selection.location != previousSelection.location {
                anchorAtStart = true
            } else if selection.location == previousSelection.location || NSIntersectionRange(previousSelection, selection).length == 0 {
                anchorAtStart = false
            }
        }
        previousSelection = selection
        guard isSelectable, let window, selectedRanges.count == 1, !hasMarkedText(), lineIndex.length == textStorage?.length,
              let lines = lineIndex.sourceRange(for: selection) else { referenceButton.isHidden = true; return }
        let offset = anchorAtStart ? selection.location : NSMaxRange(selection) - 1
        let glyph = (string as NSString).rangeOfComposedCharacterSequence(at: offset)
        let rect = convert(window.convertFromScreen(firstRect(forCharacterRange: glyph, actualRange: nil)), from: nil)
        let viewport = visibleRect
        let edgeX = anchorAtStart ? rect.minX : rect.maxX
        guard viewport.intersects(rect), edgeX >= viewport.minX - 1, edgeX <= viewport.maxX + 1,
              viewport.width >= 32, viewport.height >= 28 else { referenceButton.isHidden = true; return }
        let width: CGFloat = 28, height: CGFloat = 24, gap: CGFloat = 4
        var x = anchorAtStart ? edgeX - width - gap : edgeX + gap
        var y = rect.midY - height / 2
        if x < viewport.minX || x + width > viewport.maxX {
            x = min(max(viewport.minX + 2, edgeX - width / 2), viewport.maxX - width - 2)
            y = rect.minY - height - gap
            if y < viewport.minY { y = rect.maxY + gap }
        }
        y = min(max(viewport.minY + 2, y), viewport.maxY - height - 2)
        referenceButton.frame = convert(NSRect(x: x, y: y, width: width, height: height), to: referenceButton.superview).integral
        let label = lines.lowerBound == lines.upperBound ? "L\(lines.lowerBound)" : "L\(lines.lowerBound)–L\(lines.upperBound)"
        referenceButton.toolTip = "引用 \(referenceName) · \(label)"
        referenceButton.isHidden = false
    }

    override func drawBackground(in rect: NSRect) {
        super.drawBackground(in: rect)
        guard gutterWidth > 0 || displaysMarkdown, let layout = layoutManager, let container = textContainer, let storage = textStorage else { return }
        let origin = textContainerOrigin
        let glyphs = layout.glyphRange(forBoundingRect: rect.offsetBy(dx: -origin.x, dy: -origin.y), in: container)
        if displaysMarkdown {
            let left = origin.x + container.lineFragmentPadding
            let right = max(left, bounds.width - left)
            let source = storage.string as NSString
            let muted = gutterAttributes[.foregroundColor] as? NSColor ?? .secondaryLabelColor
            layout.enumerateLineFragments(forGlyphRange: glyphs) { fragment, used, _, glyphs, _ in
                let chars = layout.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
                guard chars.length > 0, NSMaxRange(chars) <= source.length,
                      let block = storage.attribute(FileDocumentRendering.blockDecoration, at: chars.location, effectiveRange: nil) as? String else { return }
                let y = origin.y + fragment.minY
                switch block {
                case "code":
                    muted.withAlphaComponent(0.10).setFill()
                    NSRect(x: left, y: y, width: right - left, height: fragment.height).fill()
                case "quote":
                    muted.setFill()
                    NSRect(x: left, y: y, width: 2, height: used.height).fill()
                case "rule":
                    muted.withAlphaComponent(0.55).setFill()
                    NSRect(x: left, y: floor(origin.y + used.midY), width: right - left, height: 1).fill()
                default:
                    if NSMaxRange(chars) == source.length || source.character(at: NSMaxRange(chars) - 1) == 10 {
                        muted.withAlphaComponent(0.35).setFill()
                        NSRect(x: left, y: origin.y + used.maxY + 1, width: right - left, height: 1).fill()
                    }
                }
            }
            return
        }
        let separator = NSRect(x: gutterWidth + 3, y: rect.minY, width: 1, height: rect.height)
        (gutterAttributes[.foregroundColor] as? NSColor)?.withAlphaComponent(0.22).setFill()
        separator.fill()
        func drawNumber(_ index: Int, _ y: CGFloat, _ height: CGFloat) {
            let number = String(index + 1) as NSString
            let size = number.size(withAttributes: gutterAttributes)
            number.draw(at: NSPoint(x: gutterWidth - size.width, y: y + (height - size.height) / 2), withAttributes: gutterAttributes)
        }
        layout.enumerateLineFragments(forGlyphRange: glyphs) { _, used, _, range, _ in
            let offset = layout.characterIndexForGlyph(at: range.location)
            let index = self.lineIndex.index(at: offset)
            if self.lineIndex.starts[index] == offset { drawNumber(index, used.minY + origin.y, used.height) }
        }
        if lineIndex.starts.last == storage.length, layout.extraLineFragmentTextContainer != nil {
            let extra = layout.extraLineFragmentRect
            drawNumber(lineIndex.starts.count - 1, extra.minY + origin.y, extra.height)
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        guard let annotations = lineAnnotations, gutterWidth > 0, displaysMarkdown == false,
              let layout = layoutManager, let container = textContainer else { return }
        let origin = textContainerOrigin
        let glyphs = layout.glyphRange(forBoundingRect: dirtyRect.offsetBy(dx: -origin.x, dy: -origin.y), in: container)
        let font = NSFont.monospacedSystemFont(ofSize: max(9, (gutterAttributes[.font] as? NSFont)?.pointSize ?? 10), weight: .regular)
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineBreakMode = .byTruncatingTail
        let attrs: [NSAttributedString.Key: Any] = [.font: font,
            .foregroundColor: (gutterAttributes[.foregroundColor] as? NSColor)?.withAlphaComponent(0.76) ?? NSColor.secondaryLabelColor,
            .paragraphStyle: paragraph]
        layout.enumerateLineFragments(forGlyphRange: glyphs) { _, used, _, range, _ in
            let offset = layout.characterIndexForGlyph(at: range.location)
            let line = self.lineIndex.index(at: offset)
            guard line == self.focusedLineIndex, annotations.indices.contains(line), self.lineIndex.starts[line] == offset,
                  let item = annotations[line] else { return }
            let text = "\(item.author), \(item.date) · \(item.summary) · \(item.hash.prefix(7))" as NSString
            let width = max(0, min(520, self.bounds.width - self.textContainerInset.width - used.maxX - 20))
            guard width > 0 else { return }
            let height = max(used.height, font.pointSize + 2)
            let rect = NSRect(x: self.textContainerInset.width + used.maxX + 14,
                              y: origin.y + used.minY, width: width, height: height)
            text.draw(in: rect, withAttributes: attrs)
        }
    }

    override func mouseUp(with event: NSEvent) {
        super.mouseUp(with: event)
        guard let annotations = lineAnnotations, focusedLineIndex < annotations.count,
              let annotation = annotations[focusedLineIndex],
              let layout = layoutManager, let container = textContainer else { return }
        let point = convert(event.locationInWindow, from: nil)
        let origin = textContainerOrigin
        let glyphs = layout.glyphRange(forBoundingRect: dirtyRectForBlame(point).offsetBy(dx: -origin.x, dy: -origin.y), in: container)
        var clicked = false
        layout.enumerateLineFragments(forGlyphRange: glyphs) { _, used, _, range, _ in
            let offset = layout.characterIndexForGlyph(at: range.location)
            guard self.lineIndex.index(at: offset) == self.focusedLineIndex else { return }
            let width = max(0, min(520, self.bounds.width - self.textContainerInset.width - used.maxX - 20))
            let rect = NSRect(x: self.textContainerInset.width + used.maxX + 14, y: origin.y + used.minY,
                              width: width, height: max(used.height, 14))
            if rect.insetBy(dx: -4, dy: -2).contains(point) { clicked = true }
        }
        if clicked { onBlameClick?(annotation) }
    }

    private func dirtyRectForBlame(_ point: NSPoint) -> NSRect {
        NSRect(x: 0, y: max(0, point.y - 24), width: bounds.width, height: 48)
    }
}
