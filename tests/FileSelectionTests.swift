import AppKit
import Foundation
import SwiftUI

@main
enum FileSelectionTests {
    @MainActor static func main() async throws {
        _ = NSApplication.shared
        let palette = FileSyntaxPalette("Phosphor")
        let type = TerminalTypography()
        let text = "甲🙂\r\n二\r\n三\n"
        let string = text as NSString
        let lines = FileDocumentLines(string)
        precondition(lines.starts == [0, 5, 8, 10])
        precondition(lines.sourceRange(for: string.range(of: "🙂\r\n二")) == 1...2)
        precondition(lines.sourceRange(for: string.range(of: "二\r\n")) == 2...2)
        precondition(lines.sourceRange(for: NSRange(location: 5, length: 0)) == nil)
        precondition(lines.sourceRange(for: NSRange(location: NSNotFound, length: 1)) == nil)
        let tokens = [FileCodeLine(spans: [.init(text: "甲🙂", role: .comment)]),
                      FileCodeLine(spans: [.init(text: "二", role: .keyword)])]
        let (source, _) = FileDocumentRendering.source(text, path: "例.swift", mode: .source, cached: tokens,
                                                        base: [.font: type.nsFont(size: 15)], palette: palette)
        precondition(source.string == text)
        precondition(source.attribute(.foregroundColor, at: 5, effectiveRange: nil) as? NSColor == NSColor(palette.blue))

        let markdown = "# 标题\r\n\r\n- 富**文字**\r\n\r\n```rs\r\nlet x = 2;\r\n\r\nprintln!();\r\n```\r\n> 🦀 [文档](https://example.com)"
        let (rendered, mdLines) = FileDocumentRendering.markdown(markdown, typography: type, size: 15, palette: palette)
        let visible = rendered.string as NSString
        precondition(visible as String == "标题\n•   富文字\nlet x = 2;\n\nprintln!();\n🦀 文档")
        precondition(mdLines.sourceRange(for: visible.range(of: "富文字\nlet x")) == 3...6)
        precondition(mdLines.sourceRange(for: visible.range(of: "println!();\n🦀")) == 8...10)
        let link = rendered.attribute(.link, at: visible.range(of: "文档").location, effectiveRange: nil) as? URL
        precondition(link?.absoluteString == "https://example.com")

        let diff = "已暂存\n@@ -1 +1 @@\n+index\n\n未暂存\n@@ -15,2 +20,2 @@\n-old\n+new\n context\n"
        let (_, diffLines) = FileDocumentRendering.source(diff, path: "test.txt", mode: .diff,
                                                           cached: nil, base: [:], palette: palette)
        let patch = diff as NSString
        precondition(diffLines.sourceRange(for: patch.range(of: "+index")) == nil)
        precondition(diffLines.sourceRange(for: patch.range(of: "-old")) == nil)
        precondition(diffLines.sourceRange(for: patch.range(of: "+new\n context")) == 20...21)
        print("PASS UTF-16 ranges, CRLF sources, cached colors, rendered Markdown, links and Git hunk locations")
        try await FileImagePreviewTests.run()
        for mode in [FileDocumentMode.source, .editor, .markdown] {
            verifySelectionAction(mode: mode)
        }
    }

    @MainActor private static func verifySelectionAction(mode: FileDocumentMode) {
        let text = (1...11).map { "Line \($0)" }.joined(separator: "\n") + "\nFirst 🍵\n\n末行\n"
        var references: [ClosedRange<Int>] = []
        let document = FileDocumentView(text: text, path: "notes.md", mode: mode, lines: nil,
                                       typography: TerminalTypography(), size: 14, wrap: true, tabSize: 4,
                                       theme: "Phosphor", editable: mode == .editor, linkFocus: nil,
                                       onEdit: { _ in }, onReference: { references.append($0) })
        let host = NSHostingView(rootView: document)
        let window = NSWindow(contentRect: NSRect(x: 80, y: 80, width: 640, height: 480),
                              styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.level = .init(rawValue: Int(CGWindowLevelForKey(.desktopWindow)) - 1)
        window.orderBack(nil)
        defer { window.close() }
        host.layoutSubtreeIfNeeded()
        host.displayIfNeeded()

        func find<T: NSView>(_ parent: NSView, _ type: T.Type, where matches: (T) -> Bool) -> T? {
            if let view = parent as? T, matches(view) { return view }
            for child in parent.subviews {
                if let match = find(child, type, where: matches) { return match }
            }
            return nil
        }
        guard let view = find(host, NSTextView.self, where: { _ in true }),
              let action = find(host, NSButton.self, where: { $0.accessibilityLabel() == "引用选中行" }),
              let layout = view.layoutManager, let container = view.textContainer else {
            preconditionFailure("Missing document text or selection action in \(mode)")
        }
        precondition(view.isEditable == (mode == .editor) && action.isHidden)
        let displayed = view.string as NSString
        let first = displayed.range(of: "First 🍵"), last = displayed.range(of: "末行")
        precondition(first.location != NSNotFound && last.location != NSNotFound)
        let selection = NSRange(location: first.location, length: NSMaxRange(last) - first.location)
        view.setSelectedRange(selection)
        precondition(!action.isHidden, "Selection must reveal the reference action in \(mode)")

        // Measure the last selected glyph from TextKit independently of the button layout.
        let lastCharacter = NSRange(location: NSMaxRange(last) - 1, length: 1)
        let glyphs = layout.glyphRange(forCharacterRange: lastCharacter, actualCharacterRange: nil)
        let origin = view.textContainerOrigin
        let glyph = layout.boundingRect(forGlyphRange: glyphs, in: container)
            .offsetBy(dx: origin.x, dy: origin.y)
        let button = view.convert(action.bounds, from: action)
        precondition(view.visibleRect.contains(button), "Reference action outside viewport in \(mode)")
        precondition(abs(button.minX - glyph.maxX) < 14 && abs(button.midY - glyph.midY) < 10,
                     "Reference action \(button) too far from selected glyph \(glyph) in \(mode)")
        view.setSelectedRange(NSRange(location: selection.location, length: 0))
        precondition(action.isHidden && references.isEmpty, "Clearing a selection must dismiss without referencing")
        view.setSelectedRange(selection)
        action.performClick(nil)
        precondition(references == [12...14] && action.isHidden, "Wrong source range after click in \(mode)")
        print("PASS \(mode) selection action geometry, click and dismissal")
    }
}
