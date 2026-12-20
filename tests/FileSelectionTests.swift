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
        try verifyMarkdown()
        try await verifyTableLayout()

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

    @MainActor private static func verifyMarkdown() throws {
        let source = [
            "说明", "====", "",
            "项目 | 状态 | 数量", ":--- | :---: | ---:",
            #"[文档][doc] | **完成** | `a\|b`"#,
            #"甲\|乙 | | ~~三~~"#, "短行 | 🦀", "",
            "3. 首项", "   + [x] 子项", "   + [ ] 待办", "",
            "> 引用 **跨", "> 行**", "", "---", "",
            "```txt", "| 字面 | 代码 |", "| --- | --- |", "```", "",
            "后文", "", "[doc]: guide.md#L2"
        ].joined(separator: "\r\n")
        let (content, lines) = FileDocumentRendering.markdown(source, typography: TerminalTypography(),
                                                              size: 15, palette: FileSyntaxPalette("Phosphor"))
        let visible = content.string as NSString
        func value(_ key: NSAttributedString.Key, _ word: String) -> Any? {
            let range = visible.range(of: word)
            guard range.location != NSNotFound else { return nil }
            return content.attribute(key, at: range.location, effectiveRange: nil)
        }
        var cells: [NSTextTableBlock] = []
        content.enumerateAttribute(.paragraphStyle, in: NSRange(location: 0, length: content.length)) { style, _, _ in
            if let cell = (style as? NSParagraphStyle)?.textBlocks.first as? NSTextTableBlock {
                cells.append(cell)
            }
        }
        guard cells.count == 12 else {
            throw NSError(domain: "Expected a 4 × 3 TextKit table including empty cells, got \(cells.count)", code: 1)
        }
        for (index, cell) in cells.enumerated() {
            precondition(cell.table === cells[0].table && cell.table.numberOfColumns == 3)
            precondition(cell.startingRow == index / 3 && cell.startingColumn == index % 3)
        }
        precondition((value(.paragraphStyle, "完成") as? NSParagraphStyle)?.alignment == .center)
        precondition((value(.paragraphStyle, "a|b") as? NSParagraphStyle)?.alignment == .right)
        precondition((value(.link, "文档") as? URL)?.relativeString == "guide.md#L2")
        precondition(value(.strikethroughStyle, "三") != nil)
        precondition(!visible.contains(":---") && !visible.contains("====") && !visible.contains("[doc]"))
        precondition(visible.contains("3.") && visible.contains("☑") && visible.contains("☐"))
        precondition(visible.contains("引用 跨\n行") && !visible.contains("**"))
        precondition(visible.contains("| 字面 | 代码 |\n| --- | --- |"))
        precondition(lines.sourceRange(for: visible.range(of: "项目")) == 4...4)
        precondition(lines.sourceRange(for: visible.range(of: "文档\n完成\na|b\n甲|乙")) == 6...7)
        precondition(lines.sourceRange(for: visible.range(of: "🦀")) == 8...8)
        precondition(lines.sourceRange(for: visible.range(of: "引用 跨\n行")) == 14...15)
        precondition(lines.sourceRange(for: visible.range(of: "后文")) == 24...24)

        let nested = [
            "> ```swift", "> let n = 1", "> ```", "", "---", "",
            "![](icon.png) | 状态", "--- | ---", "图标 | 完成", "| | |", "",
            "| 另表 | 键 |", "| --- | --- |", "| 项目 | 值 |"
        ].joined(separator: "\n")
        let (blocks, index) = FileDocumentRendering.markdown(nested, typography: TerminalTypography(),
                                                            size: 15, palette: FileSyntaxPalette("Phosphor"))
        let preview = blocks.string as NSString
        precondition(index.sourceRange(for: preview.range(of: "let n = 1")) == 2...2)
        precondition(index.sourceRange(for: preview.range(of: "icon.png\n状态")) == 7...7)
        precondition(index.sourceRange(for: preview.range(of: "图标\n完成")) == 9...9)
        precondition(index.sourceNumbers?.compactMap { $0 } == [2, 5, 7, 7, 9, 9, 10, 10, 12, 12, 14, 14])

        let invalid = "甲 | 乙\n不是分隔行 | 内容"
        let (paragraph, _) = FileDocumentRendering.markdown(invalid, typography: TerminalTypography(),
                                                            size: 15, palette: FileSyntaxPalette("Phosphor"))
        precondition(paragraph.string == invalid)
        let wide = String(repeating: "| x ", count: 65) + "|\n" + String(repeating: "| --- ", count: 65) + "|\n| 最后一行 |"
        let (fallback, original) = FileDocumentRendering.markdown(wide, typography: TerminalTypography(),
                                                                 size: 15, palette: FileSyntaxPalette("Phosphor"))
        precondition(fallback.string == wide)
        precondition(original.sourceRange(for: (wide as NSString).range(of: "最后一行")) == 3...3)
        print("PASS Markdown tables, column alignment, empty cells, reference links, lists and fenced literals")
    }

    @MainActor private static func verifyTableLayout() async throws {
        let source = "| 标题 | 状态 |\n| --- | --- |\n| 文档 | 完成<br>待审 |\n| 末行 | |"
        let text = String(repeating: "\n", count: 1024) + source
        var rendered: [String] = []
        func document(_ input: String, wrap: Bool, find: NSRange? = nil) -> FileDocumentView {
            FileDocumentView(text: input, path: "notes.md", mode: .markdown, lines: nil,
                             typography: TerminalTypography(), size: 14, wrap: wrap, tabSize: 4,
                             theme: wrap ? "Phosphor" : "纸白", editable: false, linkFocus: nil,
                             findMatch: find, onRenderedText: { rendered.append($0) },
                             onEdit: { _ in }, onReference: { _ in })
        }
        let host = NSHostingView(rootView: document(String(repeating: "**旧内容**\n", count: 300), wrap: true))
        let window = NSWindow(contentRect: NSRect(x: 80, y: 80, width: 380, height: 300),
                              styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.level = .init(rawValue: Int(CGWindowLevelForKey(.desktopWindow)) - 1)
        window.orderBack(nil)
        defer { window.close() }
        host.layoutSubtreeIfNeeded()
        guard let view = find(host, FileSelectionTextView.self, where: { _ in true }),
              let storage = view.textStorage, let layout = view.layoutManager, let container = view.textContainer else {
            preconditionFailure("Missing Markdown text view")
        }
        func lastCell() -> NSTextTableBlock? {
            guard storage.length > 0 else { return nil }
            let style = storage.attribute(.paragraphStyle, at: storage.length - 1, effectiveRange: nil) as? NSParagraphStyle
            return style?.textBlocks.first as? NSTextTableBlock
        }
        let match = NSRange(location: 6, length: 2)
        for wrap in [true, false] {
            host.rootView = document(text, wrap: wrap, find: match)
            host.layoutSubtreeIfNeeded()
            let deadline = ProcessInfo.processInfo.systemUptime + 5
            while rendered.isEmpty || lastCell()?.contentWidthValueType != (wrap ? .percentage : .absolute) {
                precondition(ProcessInfo.processInfo.systemUptime < deadline, "Timed out waiting for table layout")
                try await Task.sleep(nanoseconds: 1_000_000)
            }
            precondition(rendered == [view.string] && !view.string.contains("旧内容"))
            precondition(lastCell()?.startingColumn == 1 && lastCell()?.startingRow == 2)
            let visible = view.string as NSString
            precondition(visible.substring(with: match) == "文档" && view.selectedRange() == match)
            precondition(view.lineIndex.sourceRange(for: visible.range(of: "待审\n末行")) == 1027...1028)
            layout.ensureLayout(for: container)
            func bounds(_ word: String) -> NSRect {
                let glyphs = layout.glyphRange(forCharacterRange: visible.range(of: word), actualCharacterRange: nil)
                return layout.boundingRect(forGlyphRange: glyphs, in: container)
            }
            let first = bounds("标题"), second = bounds("状态")
            precondition(first.maxX < second.minX && abs(first.minY - second.minY) < 1)
            precondition(bounds("文档").minY > first.maxY && bounds("待审").minY > bounds("完成").minY)
            precondition(bounds("末行").minY > bounds("待审").maxY)
        }
        print("PASS Markdown native cell geometry, wrap, find, source lines and stale render cancellation")
    }

    @MainActor private static func find<T: NSView>(_ parent: NSView, _ type: T.Type, where matches: (T) -> Bool) -> T? {
        if let view = parent as? T, matches(view) { return view }
        for child in parent.subviews {
            if let match = find(child, type, where: matches) { return match }
        }
        return nil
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
