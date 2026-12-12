import CoreText
import SwiftUI

/// Raw values match glyph names in the bundled Seti font, except for the four system symbols.
enum FileIcon: String, CaseIterable {
    case folder, link, document, diff
    case swift, rust, python, go = "go2", c, cpp, csharp = "c-sharp", apple, java, kotlin, scala
    case javascript, typescript, react, vue, svelte, html, css, sass, xml, graphql, wasm
    case ruby, php, perl, lua, r = "R", julia, dart, zig, elixir, haskell, clojure, fsharp = "f-sharp"
    case shell, powershell, windows, asm, cu, terraform, groovy = "grails", gradle, notebook, tex
    case json, yaml = "yml", config, editorconfig, db, csv, markdown, info, license, clock, lock
    case git, gitlab, docker, makefile, npm, yarn, tsconfig, vite, webpack, eslint, maven
    case image, svg, pdf, audio, video, font, zip, word, xls, photoshop, illustrator

    static func resolve(_ path: String, directory: Bool = false, link: Bool = false) -> Self {
        if link { return .link }
        if directory || path.hasSuffix("/") { return .folder }
        let name = (path as NSString).lastPathComponent.lowercased()
        switch name {
        case "readme", "readme.md", "readme.markdown", "readme.txt": return .info
        case "license", "license.md", "license.txt", "licence", "copying": return .license
        case "changelog", "changelog.md", "history.md": return .clock
        case ".gitignore", ".gitattributes", ".gitmodules", ".gitconfig", ".gitkeep": return .git
        case ".gitlab-ci.yml": return .gitlab
        case ".editorconfig": return .editorconfig
        case ".npmrc", ".npmignore", "package.json", "package-lock.json": return .npm
        case "yarn.lock", ".yarnrc", ".yarnrc.yml": return .yarn
        case "tsconfig.json", "jsconfig.json": return .tsconfig
        case "cargo.toml": return .rust
        case "go.mod", "go.sum", "go.work": return .go
        case "pyproject.toml", "requirements.txt", "pipfile": return .python
        case "pom.xml", "mvnw": return .maven
        case "cmakelists.txt": return .makefile
        case ".dockerignore", "dockerfile", "containerfile", "compose.yaml", "compose.yml",
             "docker-compose.yml", "docker-compose.yaml": return .docker
        default: break
        }
        if name.hasPrefix(".env.") { return .config }
        if name.hasPrefix("dockerfile.") { return .docker }
        if name.hasPrefix("vite.config.") { return .vite }
        if name.hasPrefix("webpack.config.") { return .webpack }
        if name.hasPrefix("eslint.config.") || name.hasPrefix(".eslintrc") { return .eslint }

        // Frameworks and formats can share a syntax highlighter but have distinct logos.
        switch (name as NSString).pathExtension {
        case "jsx", "tsx": return .react
        case "vue": return .vue
        case "svelte": return .svelte
        case "html", "htm", "xhtml": return .html
        case "less": return .css
        case "svg", "svgz": return .svg
        case "sass", "scss": return .sass
        case "wasm": return .wasm
        case "mdx": return .markdown
        case "ipynb": return .notebook
        case "scala", "sc": return .scala
        case "gradle": return .gradle
        case "groovy": return .groovy
        case "jl": return .julia
        case "dart": return .dart
        case "zig": return .zig
        case "ex", "exs": return .elixir
        case "hs", "lhs": return .haskell
        case "clj", "cljs", "cljc", "edn": return .clojure
        case "fs", "fsi", "fsx": return .fsharp
        case "asm", "s": return .asm
        case "cu", "cuh": return .cu
        case "tex", "latex", "bib": return .tex
        case "fish", "command": return .shell
        case "ps1", "psm1", "psd1": return .powershell
        case "bat", "cmd": return .windows
        case "tf", "tfvars": return .terraform
        case "env", "conf", "config", "xcconfig": return .config
        case "db", "sqlite", "sqlite3": return .db
        case "csv", "tsv": return .csv
        case "lock", "pem", "key", "crt", "cer": return .lock
        case "pdf": return .pdf
        case "psd": return .photoshop
        case "ai": return .illustrator
        case "doc", "docx": return .word
        case "xls", "xlsx": return .xls
        case "mp3", "wav", "flac", "m4a", "ogg", "aac", "aiff", "opus": return .audio
        case "mov", "mp4", "m4v", "webm", "avi", "mkv", "mpg": return .video
        case "ttf", "ttc", "otf", "woff", "woff2", "eot": return .font
        case "zip", "7z", "rar", "tar", "tgz", "gz", "xz", "bz2", "zst", "jar": return .zip
        default: break
        }
        switch FileSourceSyntax.language(for: name) {
        case "bash": return .shell
        case "csharp": return .csharp
        case "objectivec": return .apple
        case "ini": return .config
        case "less": return .css
        case "sql": return .db
        case "yaml": return .yaml
        case "go": return .go
        case "r": return .r
        case "vbnet": return .windows
        case let language?: return Self(rawValue: language) ?? .document
        case nil: return FileImagePreview.supports(name) ? .image : .document
        }
    }

    fileprivate var symbol: String? {
        switch self {
        case .folder: return "folder"
        case .link: return "link"
        case .diff: return "plus.forwardslash.minus"
        case .document: return "doc.text"
        default: return nil
        }
    }

    fileprivate func color(in palette: FileSyntaxPalette) -> Color {
        switch self {
        case .swift, .html, .git, .gitlab, .java, .svelte, .illustrator: return OneStyle.ink(0xff8657)
        case .rust: return OneStyle.ink(0xf1a57c)
        case .javascript: return OneStyle.ink(0xf7df55)
        case .typescript, .tsconfig, .python, .docker, .css: return OneStyle.ink(0x61b4ff)
        case .go, .react, .dart: return OneStyle.ink(0x60d7ef)
        case .vue: return OneStyle.ink(0x51d6a1)
        case .ruby, .npm, .pdf, .maven: return OneStyle.ink(0xff737e)
        case .sass, .graphql, .db, .video, .scala: return palette.pink
        case .php, .csharp, .fsharp, .elixir, .haskell, .kotlin, .image, .wasm, .julia,
             .terraform, .eslint, .vite: return palette.purple
        case .shell, .csv, .xls, .cu, .gradle, .clojure, .audio: return palette.green
        case .license, .lock, .svg, .json, .zip, .diff, .zig, .makefile, .notebook: return palette.yellow
        case .document: return palette.muted
        case .config, .apple, .font, .editorconfig: return palette.text
        default: return palette.blue
        }
    }

    // Cache one centered vector outline per glyph, independent of file count, theme and zoom.
    private static let outlines: [FileIcon: Path] = {
        guard let url = Bundle.main.url(forResource: "seti", withExtension: "woff", subdirectory: "FileSyntax"),
              let provider = CGDataProvider(url: url as CFURL), let source = CGFont(provider) else { return [:] }
        let font = CTFontCreateWithGraphicsFont(source, 1000, nil, nil)
        var result: [FileIcon: Path] = [:]
        for icon in allCases where icon.symbol == nil {
            let glyph = CTFontGetGlyphWithName(font, icon.rawValue as CFString)
            guard glyph != 0, let path = CTFontCreatePathForGlyph(font, glyph, nil) else { continue }
            let bounds = path.boundingBoxOfPath
            guard !bounds.isEmpty else { continue }
            let scale = 1 / max(bounds.width, bounds.height)
            let transform = CGAffineTransform(translationX: 0.5, y: 0.5)
                .scaledBy(x: scale, y: -scale)
                .translatedBy(x: -bounds.midX, y: -bounds.midY)
            result[icon] = Path(path).applying(transform)
        }
        return result
    }()

    var outline: Path? { Self.outlines[self] }
}

struct FileTypeIcon: View {
    let icon: FileIcon
    let palette: FileSyntaxPalette
    var size: CGFloat = 15

    var body: some View {
        Group {
            if let symbol = icon.symbol {
                Image(systemName: symbol).font(.system(size: size * 0.82, weight: .medium))
            } else if let outline = icon.outline {
                outline.applying(CGAffineTransform(scaleX: size, y: size)).fill()
            } else {
                Image(systemName: "doc.text").font(.system(size: size * 0.82))
            }
        }
        .frame(width: size, height: size)
        .foregroundStyle(icon.color(in: palette))
        .accessibilityHidden(true)
    }
}
