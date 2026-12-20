import Foundation
import JavaScriptCore
import SwiftUI

struct FileSyntaxPalette {
    let purple: Color
    let blue: Color
    let green: Color
    let yellow: Color
    let pink: Color
    let text: Color
    let muted: Color

    init(_ theme: String) {
        let swatches = OneStyle.fileSwatches(theme)
        purple = swatches[0]; blue = swatches[1]; green = swatches[2]; yellow = swatches[3]; pink = swatches[4]
        var foreground: (Int, Int)
        switch theme {
        case "Obsidian": foreground = (0xedf1f7, 0x7f8c9f)
        case "Phosphor": foreground = (0xe4eae0, 0x869b8a)
        case "Dracula": foreground = (0xf8f8f2, 0x8996bd)
        case "Nord": foreground = (0xd8dee9, 0x8996ac)
        case "Gruvbox Dark": foreground = (0xebdbb2, 0xa89984)
        case "Rosé Pine": foreground = (0xe0def4, 0x908caa)
        case "Kanagawa Wave": foreground = (0xdcd7ba, 0x939383)
        case "Tokyo Night Night": foreground = (0xc0caf5, 0x8590b5)
        case "One Dark": foreground = (0xabb2bf, 0x7f848e)
        case "Solarized Dark": foreground = (0x839496, 0x657b83)
        case "Material Ocean": foreground = (0xa6accd, 0x767c9e)
        case "Ayu Mirage": foreground = (0xcbccc6, 0x707a8c)
        default: foreground = (0xcdd6f4, 0x9399b2)
        }
        if OneStyle.isLight(theme) {
            foreground = (0x26342e, 0x637267)
        }
        text = OneStyle.ink(foreground.0); muted = OneStyle.ink(foreground.1)
    }

    func color(for role: FileSyntaxRole) -> Color {
        switch role {
        case .plain: return text
        case .comment: return muted
        case .keyword, .function: return blue
        case .type: return yellow
        case .string, .addition: return green
        case .number: return pink
        case .meta: return purple
        case .deletion: return pink
        }
    }
}

enum FileSyntaxRole: String {
    case plain, comment, keyword, function, type, string, number, meta, addition, deletion
    init(scope: String) {
        switch scope.components(separatedBy: ".").first {
        case "comment", "quote", "doctag": self = .comment
        case "keyword", "selector-tag", "name", "operator": self = .keyword
        case "type", "built_in", "class", "attribute", "attr", "property", "selector-class": self = .type
        case "title", "section", "link", "selector-id": self = .function
        case "string", "regexp", "bullet", "symbol", "template-tag", "code": self = .string
        case "number", "literal", "variable", "template-variable": self = .number
        case "meta", "tag", "subst": self = .meta
        case "addition": self = .addition
        case "deletion": self = .deletion
        default: self = .plain
        }
        if scope == "title.class" || scope == "title.class.inherited" { self = .type }
    }
}

struct FileCodeSpan {
    let text: String
    let role: FileSyntaxRole
}

struct FileCodeLine {
    enum MarkdownKind { case prose, fence, code }
    var spans: [FileCodeSpan] = []
    var markdownKind: MarkdownKind = .prose

    func attributed(_ palette: FileSyntaxPalette) -> AttributedString {
        var result = AttributedString()
        for span in spans {
            var run = AttributedString(span.text)
            run.foregroundColor = palette.color(for: span.role)
            if span.role == .comment { run.inlinePresentationIntent = .emphasized }
            result += run
        }
        return result.characters.isEmpty ? AttributedString(" ") : result
    }
}

enum FileSourceSyntax {
    // These aliases map filenames to grammars included in the bundled highlight.js common build.
    private static let byExtension: [String: String] = {
        var table: [String: String] = [:]
        let families = [
            "bash": "sh bash zsh ksh", "c": "c h", "cpp": "cc cpp cxx hpp hh hxx", "csharp": "cs",
            "css": "css", "go": "go", "graphql": "gql graphql", "ini": "ini toml cfg properties",
            "java": "java", "javascript": "js mjs cjs jsx", "json": "json jsonc jsonl ndjson geojson",
            "kotlin": "kt kts", "less": "less", "lua": "lua", "makefile": "mk", "markdown": "md markdown mdown",
            "objectivec": "m mm", "perl": "pl pm", "php": "php", "python": "py pyi pyw",
            "r": "r", "ruby": "rb rake", "rust": "rs", "scss": "scss", "sql": "sql",
            "swift": "swift", "typescript": "ts mts cts tsx", "vbnet": "vb", "wasm": "wat",
            "xml": "html htm xhtml xml xsd plist svg vue svelte", "yaml": "yaml yml", "diff": "diff patch",
        ]
        for (grammar, suffixes) in families {
            for ext in suffixes.split(separator: " ") { table[String(ext)] = grammar }
        }
        return table
    }()

    static func language(for path: String) -> String? {
        let name = (path as NSString).lastPathComponent.lowercased()
        switch name {
        case "makefile", "gnumakefile", "bsdmakefile": return "makefile"
        case "gemfile", "rakefile", "podfile": return "ruby"
        case ".gitconfig", ".editorconfig", ".env": return "ini"
        case ".bashrc", ".bash_profile", ".zshrc", ".profile": return "bash"
        default: return byExtension[(name as NSString).pathExtension]
        }
    }

    private static let grammar: String? = {
        guard let url = Bundle.main.url(forResource: "highlight.min", withExtension: "js", subdirectory: "FileSyntax") else { return nil }
        return try? String(contentsOf: url, encoding: .utf8)
    }()

    // The pinned grammar exposes its token tree before HTML rendering. File content is always passed
    // as a JavaScript argument, and tokens are displayed as native selectable text.
    private static let collect = #"""
    (source, language) => {
        let result;
        if (!language) {
            const sample = source.slice(0, 1024);
            const detected = hljs.highlightAuto(sample, [
                'typescript', 'python', 'bash', 'swift', 'rust', 'json', 'sql', 'go', 'cpp', 'xml', 'yaml'
            ]);
            language = detected.language;
            if (sample.length === source.length) result = detected;
        }
        if (!language || !hljs.getLanguage(language)) return null;
        if (!result) result = hljs.highlight(source, {language, ignoreIllegals: true});
        const root = result._emitter.rootNode;
        const lines = [[]];
        function walk(node, inherited) {
            if (typeof node === 'string') {
                const parts = node.split(/\r\n|[\n\r\u0085\u2028\u2029]/);
                for (let i = 0; i < parts.length; i++) {
                    if (i) lines.push([]);
                    if (parts[i].length) lines[lines.length - 1].push([inherited, parts[i]]);
                }
            } else {
                for (const child of node.children) walk(child, node.scope || inherited);
            }
        }
        walk(root, '');
        return JSON.stringify(lines);
    }
    """#

    // Keep the foreground editor independent of large background reads. A JSValue retains its
    // context; serial use of the background value also bounds concurrent grammar evaluations.
    private static func makeTokenizer() -> JSValue? {
        guard let grammar, let context = JSContext() else { return nil }
        context.evaluateScript(grammar)
        return context.evaluateScript(collect)
    }

    private static let editorTokenizer = makeTokenizer()
    private static let previewTokenizer = makeTokenizer()
    private static let tokenizerLock = NSLock()

    static func lines(for source: String, path: String) -> [FileCodeLine] {
        guard let language = language(for: path) else { return plainLines(source) }
        if language == "markdown" { return markdownLines(source) }
        return tokenize(source, language: language)
    }

    private static func fenceLanguage(_ info: String) -> String {
        let label = info.prefix { !$0.isWhitespace }.lowercased()
        switch label {
        case "python3", "py3": return "python"
        case "shell": return "bash"
        default: return byExtension[label] ?? label
        }
    }

    // Match NSString.getLineStart and keep a form feed or vertical tab within its line.
    private static func physicalLines(_ source: String) -> [Substring] {
        source.split(omittingEmptySubsequences: false) {
            $0.isNewline && $0 != "\u{0B}" && $0 != "\u{0C}"
        }
    }

    /// Tokenize whole blocks so multiline strings and comments retain their syntax
    /// across lines. The reader and editor use the same physical line numbers.
    static func markdownLines(_ source: String) -> [FileCodeLine] {
        let rows = physicalLines(source)
        var result: [FileCodeLine] = []
        result.reserveCapacity(rows.count)
        var proseStart = 0
        var index = 0
        while index < rows.count {
            if Task.isCancelled { return [] }
            guard let fence = TerminalMarkdownParser.openingFence(in: rows[index]) else {
                index += 1
                continue
            }
            if proseStart < index {
                result += tokenize(rows[proseStart..<index].joined(separator: "\n"), language: "markdown")
            }
            result.append(FileCodeLine(spans: [.init(text: String(rows[index]), role: .meta)], markdownKind: .fence))
            index += 1
            let start = index
            while index < rows.count, !TerminalMarkdownParser.closesFence(rows[index], with: fence) {
                index += 1
            }
            if start < index {
                let language = fenceLanguage(fence.language)
                let block = rows[start..<index]
                var code = tokenize(block.joined(separator: "\n"), language: language)
                if Task.isCancelled { return [] }
                // Commands and unfamiliar languages can have no recognised syntax at all.
                // Give those blocks the same accent as inline code.
                if code.count == block.count, code.contains(where: { $0.spans.contains { $0.role != .plain } }) {
                    for i in code.indices { code[i].markdownKind = .code }
                    result += code
                } else {
                    for line in block {
                        result.append(FileCodeLine(spans: [.init(text: String(line), role: .string)], markdownKind: .code))
                    }
                }
            }
            if index < rows.count {
                result.append(FileCodeLine(spans: [.init(text: String(rows[index]), role: .meta)], markdownKind: .fence))
                index += 1
            }
            proseStart = index
        }
        if proseStart < rows.count {
            result += tokenize(rows[proseStart...].joined(separator: "\n"), language: "markdown")
        }
        return result
    }

    private static func tokenize(_ source: String, language: String) -> [FileCodeLine] {
        let json: String?
        if Thread.isMainThread {
            json = editorTokenizer?.call(withArguments: [source, language])?.toString()
        } else {
            tokenizerLock.lock()
            if Task.isCancelled { tokenizerLock.unlock(); return [] }
            json = previewTokenizer?.call(withArguments: [source, language])?.toString()
            tokenizerLock.unlock()
        }
        guard !Task.isCancelled else { return [] }
        guard let json, let rows = try? JSONDecoder().decode([[[String]]].self, from: Data(json.utf8)) else {
            return plainLines(source)
        }
        return rows.map { row in
            FileCodeLine(spans: row.compactMap {
                guard $0.count == 2 else { return nil }
                return FileCodeSpan(text: $0[1], role: FileSyntaxRole(scope: $0[0]))
            })
        }
    }

    static func plainLines(_ source: String, diff: Bool = false) -> [FileCodeLine] {
        physicalLines(source).map { line in
            var role = FileSyntaxRole.plain
            if diff {
                if line.hasPrefix("@@") || line.hasPrefix("+++ ") || line.hasPrefix("--- ") { role = .meta }
                else if line.hasPrefix("+") { role = .addition }
                else if line.hasPrefix("-") { role = .deletion }
            }
            return FileCodeLine(spans: [.init(text: String(line), role: role)])
        }
    }
}
