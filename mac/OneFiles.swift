import SwiftUI
import AppKit
import Darwin
import QuickLook
import CoreServices

/// FSEvents batches filesystem writes from the shell, other editors, and Git.
/// A single recursive stream follows the currently visible project.
private final class ProjectFileEvents {
    let updates: AsyncStream<Void>
    private let continuation: AsyncStream<Void>.Continuation
    private var stream: FSEventStreamRef?

    init(_ project: URL) {
        var sink: AsyncStream<Void>.Continuation!
        updates = AsyncStream(bufferingPolicy: .bufferingNewest(1)) { sink = $0 }
        continuation = sink
        var context = FSEventStreamContext(version: 0, info: Unmanaged.passUnretained(self).toOpaque(),
                                           retain: nil, release: nil, copyDescription: nil)
        let callback: FSEventStreamCallback = { _, pointer, _, _, _, _ in
            guard let pointer else { return }
            Unmanaged<ProjectFileEvents>.fromOpaque(pointer).takeUnretainedValue().continuation.yield(())
        }
        stream = FSEventStreamCreate(nil, callback, &context, [project.path] as CFArray,
                                     FSEventStreamEventId(kFSEventStreamEventIdSinceNow), 1.6, 0)
        guard let stream else { continuation.finish(); return }
        FSEventStreamSetDispatchQueue(stream, .main)
        if !FSEventStreamStart(stream) {
            FSEventStreamInvalidate(stream)
            FSEventStreamRelease(stream)
            self.stream = nil
            continuation.finish()
        }
    }

    deinit {
        if let stream {
            FSEventStreamStop(stream)
            FSEventStreamInvalidate(stream)
            FSEventStreamRelease(stream)
        }
        continuation.finish()
    }
}

struct FileEntry: Identifiable {
    let path: String
    let name: String
    let directory: Bool
    let link: Bool
    let regular: Bool
    let ignored: Bool
    var id: String { path }
    var depth: Int { path.split(separator: "/").count - 1 }
}

enum FileBrowserIO {
    static let maxBytes = 1024 * 1024
    private static let maxImageBytes = 64 * 1024 * 1024

    struct TextPreview {
        let source: String
        let lines: [FileCodeLine]
        let cacheCost: Int

        init(_ source: String, path: String) {
            self.source = source
            lines = FileSourceSyntax.lines(for: source, path: path)
            // Count both source and token strings, plus the per-line arrays and span storage.
            let spans = lines.reduce(0) { $0 + $1.spans.count }
            cacheCost = source.utf8.count * 2 + lines.count * (MemoryLayout<FileCodeLine>.stride + 32)
                + spans * MemoryLayout<FileCodeSpan>.stride
        }
    }

    enum Preview {
        case text(TextPreview)
        case image(CGImage, svgSource: String?)
    }

    private static func descriptor(_ root: URL, _ relative: String, directory: Bool) throws -> Int32 {
        let parts = relative.isEmpty ? [] : relative.split(separator: "/", omittingEmptySubsequences: false)
        guard (directory || !parts.isEmpty), parts.allSatisfy({ !$0.isEmpty && $0 != "." && $0 != ".." }) else {
            throw CocoaError(.fileReadNoPermission)
        }
        var fd = open(root.path, O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW)
        guard fd >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
        for (index, part) in parts.enumerated() {
            let flag = directory || index + 1 < parts.count ? O_DIRECTORY : 0
            let next = openat(fd, String(part), O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK | flag)
            let code = errno
            close(fd)
            guard next >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: code) ?? .EIO) }
            fd = next
        }
        return fd
    }

    static func isDirectory(_ root: URL, _ relative: String) throws -> Bool {
        let fd = try descriptor(root, relative, directory: relative.isEmpty)
        defer { close(fd) }
        var info = stat()
        guard fstat(fd, &info) == 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
        return (info.st_mode & S_IFMT) == S_IFDIR
    }

    static func children(_ root: URL, _ relative: String) throws -> [FileEntry] {
        let fd = try descriptor(root, relative, directory: true)
        guard let dir = fdopendir(fd) else {
            let code = errno
            close(fd)
            throw POSIXError(POSIXErrorCode(rawValue: code) ?? .EIO)
        }
        defer { closedir(dir) }
        var entries: [FileEntry] = []
        while true {
            errno = 0
            guard let entry = readdir(dir) else {
                if errno != 0 { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
                break
            }
            let name = withUnsafeBytes(of: &entry.pointee.d_name) {
                String(bytes: $0.prefix(while: { $0 != 0 }), encoding: .utf8)
            }
            // Keep dot files in the model. The view filters them until the eye
            // control is enabled, which also makes `.git` browsable on demand.
            guard let name, name != ".", name != ".." else { continue }
            var info = stat()
            guard fstatat(fd, name, &info, AT_SYMLINK_NOFOLLOW) == 0 else { continue }
            entries.append(FileEntry(path: relative.isEmpty ? name : relative + "/" + name, name: name,
                                     directory: (info.st_mode & S_IFMT) == S_IFDIR,
                                     link: (info.st_mode & S_IFMT) == S_IFLNK,
                                     regular: (info.st_mode & S_IFMT) == S_IFREG, ignored: false))
        }
        let ignored = ignoredPaths(root, entries: entries.map(\.path))
        entries = entries.map { entry in
            FileEntry(path: entry.path, name: entry.name, directory: entry.directory, link: entry.link,
                      regular: entry.regular, ignored: ignored.contains(entry.path))
        }
        return entries.sorted {
            if $0.directory != $1.directory { return $0.directory }
            return $0.name.localizedStandardCompare($1.name) == .orderedAscending
        }
    }

    private static func ignoredPaths(_ root: URL, entries: [String]) -> Set<String> {
        guard !entries.isEmpty else { return [] }
        let input = entries.joined(separator: "\0") + "\0"
        let output = Pipe()
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/git")
        process.arguments = ["-C", root.path, "check-ignore", "--stdin", "-z", "--no-index"]
        let stdin = Pipe()
        process.standardInput = stdin
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        do {
            try process.run()
            // Git may fill stdout before consuming all the paths in a large folder.
            DispatchQueue.global(qos: .utility).async {
                defer { try? stdin.fileHandleForWriting.close() }
                try? stdin.fileHandleForWriting.write(contentsOf: Data(input.utf8))
            }
            let data = output.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()
            guard process.terminationStatus == 0 else { return [] }
            return Set(data.split(separator: 0).map { String(decoding: $0, as: UTF8.self) })
        } catch {
            return []
        }
    }

    // Walk each component through a directory descriptor. O_NOFOLLOW also protects against a
    // file or ancestor being replaced by a symlink between selection and preview.
    private static func data(_ root: URL, _ relative: String, limit: Int) throws -> Data {
        let fd = try descriptor(root, relative, directory: false)
        defer { close(fd) }
        var info = stat()
        guard fstat(fd, &info) == 0, (info.st_mode & S_IFMT) == S_IFREG else {
            throw issue("Preview is available for regular files.")
        }
        let limitMessage = "文件超过 \(limit / (1024 * 1024)) MiB 预览上限。"
        guard info.st_size <= limit else { throw issue(limitMessage) }
        let data = try FileHandle(fileDescriptor: fd, closeOnDealloc: false).read(upToCount: limit + 1) ?? Data()
        guard data.count <= limit else { throw issue(limitMessage) }
        return data
    }

    static func text(_ root: URL, _ relative: String) throws -> String {
        let data = try data(root, relative, limit: maxBytes)
        guard !data.contains(0), let text = String(data: data, encoding: .utf8) else {
            throw issue("Binary file · text preview unavailable")
        }
        return text
    }

    static func preview(_ root: URL, _ path: String) throws -> Preview {
        try Task.checkCancellation()
        if FileImagePreview.supports(path) {
            let data = try data(root, path, limit: maxImageBytes)
            try Task.checkCancellation()
            let svgSource = FileImagePreview.isSVG(path) && data.count <= maxBytes && !data.contains(0)
                ? String(data: data, encoding: .utf8) : nil
            do {
                return .image(try FileImagePreview.decode(data, path: path), svgSource: svgSource)
            } catch {
                // Keep malformed SVG source available for repair.
                if let svgSource { return .text(TextPreview(svgSource, path: path)) }
                throw error
            }
        }
        let source = try text(root, path)
        try Task.checkCancellation()
        return .text(TextPreview(source, path: path))
    }

    static func save(_ root: URL, path: String, original: String, edited: String) throws {
        let bytes = Data(edited.utf8)
        guard bytes.count <= maxBytes, !bytes.contains(0) else { throw issue("编辑内容超过 1 MiB 或含有二进制数据。") }
        let parts = path.split(separator: "/", omittingEmptySubsequences: false)
        guard let name = parts.last, parts.allSatisfy({ !$0.isEmpty && $0 != "." && $0 != ".." }) else {
            throw CocoaError(.fileWriteNoPermission)
        }
        let parent = try descriptor(root, parts.dropLast().joined(separator: "/"), directory: true)
        defer { close(parent) }
        let source = openat(parent, String(name), O_RDWR | O_NONBLOCK | O_NOFOLLOW | O_CLOEXEC)
        guard source >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
        defer { close(source) }
        var before = stat()
        guard fstat(source, &before) == 0, before.st_mode & S_IFMT == S_IFREG, before.st_size <= maxBytes else {
            throw issue("这个文件不支持编辑。")
        }
        let previous = try FileHandle(fileDescriptor: source, closeOnDealloc: false).read(upToCount: maxBytes + 1) ?? Data()
        guard previous == Data(original.utf8) else { throw issue("文件已被其他程序修改。请复制编辑内容并重新载入。") }
        let tempName = ".workbench-" + UUID().uuidString
        let temp = openat(parent, tempName, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC | O_NOFOLLOW, 0o600)
        guard temp >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
        defer { close(temp); unlinkat(parent, tempName, 0) }
        // Preserve Finder attributes, access controls and permissions when swapping in the edited file.
        guard fcopyfile(source, temp, nil, copyfile_flags_t(COPYFILE_METADATA)) == 0 else {
            throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
        }
        let out = FileHandle(fileDescriptor: temp, closeOnDealloc: false)
        try out.write(contentsOf: bytes)
        try out.synchronize()
        var now = stat()
        guard fstatat(parent, String(name), &now, AT_SYMLINK_NOFOLLOW) == 0,
              before.st_dev == now.st_dev, before.st_ino == now.st_ino,
              before.st_size == now.st_size, before.st_mtimespec.tv_sec == now.st_mtimespec.tv_sec,
              before.st_mtimespec.tv_nsec == now.st_mtimespec.tv_nsec else {
            throw issue("文件已移动或修改，请重新载入。")
        }
        guard renameat(parent, tempName, parent, String(name)) == 0 else {
            throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
        }
    }

    private static func issue(_ message: String) -> NSError {
        NSError(domain: "Workbench.Files", code: 1, userInfo: [NSLocalizedDescriptionKey: message])
    }
}

private enum FileFormatter {
    private static let pythonExtensions: Set<String> = ["py", "pyw", "pyi"]

    static func format(_ source: String, path: String) throws -> String {
        let extensionName = (path as NSString).pathExtension.lowercased()
        if ["json", "geojson"].contains(extensionName) {
            guard let input = source.data(using: .utf8),
                  let object = try? JSONSerialization.jsonObject(with: input, options: [.fragmentsAllowed]) else {
                throw issue("文件不是有效的 JSON，无法格式化。")
            }
            let output = try JSONSerialization.data(withJSONObject: object,
                                                     options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
            guard var result = String(data: output, encoding: .utf8) else {
                throw issue("无法编码格式化后的文件。")
            }
            if !result.hasSuffix("\n") { result.append("\n") }
            return result
        }
        if pythonExtensions.contains(extensionName),
           let formatted = runPythonFormatter(source, path: path) {
            return formatted
        }
        let normalized = source.replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\r", with: "\n")
        var result = normalized.split(separator: "\n", omittingEmptySubsequences: false)
            .map { $0.replacingOccurrences(of: #"[ \t]+$"#, with: "", options: .regularExpression) }
            .joined(separator: "\n")
        if !result.hasSuffix("\n") { result.append("\n") }
        return result
    }

    private static func runPythonFormatter(_ source: String, path: String) -> String? {
        let attempts: [(String, [String])] = [
            ("ruff", ["format", "--stdin-filename", path, "-"]),
            ("black", ["--quiet", "--code", "-"]),
            // Use the standard library AST formatter when Ruff and Black are unavailable.
            // It gives Python files a structural, deterministic result instead of only
            // trimming whitespace.
            ("python3", ["-c", "import ast,sys; print(ast.unparse(ast.parse(sys.stdin.read())))"])
        ]
        for (executable, arguments) in attempts {
            guard let output = run(executable: executable, arguments: arguments, input: source),
                  !output.isEmpty else { continue }
            var result = output.replacingOccurrences(of: "\r\n", with: "\n")
                .replacingOccurrences(of: "\r", with: "\n")
            if !result.hasSuffix("\n") { result.append("\n") }
            return result
        }
        return nil
    }

    private static func run(executable: String, arguments: [String], input: String) -> String? {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/env")
        process.arguments = [executable] + arguments
        let inputPipe = Pipe()
        let outputPipe = Pipe()
        process.standardInput = inputPipe
        process.standardOutput = outputPipe
        process.standardError = outputPipe
        let finished = DispatchSemaphore(value: 0)
        process.terminationHandler = { _ in finished.signal() }
        do {
            try process.run()
            inputPipe.fileHandleForWriting.write(Data(input.utf8))
            inputPipe.fileHandleForWriting.closeFile()
            if finished.wait(timeout: .now() + .seconds(4)) == .timedOut {
                process.terminate()
                return nil
            }
            guard process.terminationStatus == 0 else { return nil }
            return String(data: outputPipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8)
        } catch {
            return nil
        }
    }

    private static func issue(_ message: String) -> NSError {
        NSError(domain: "Workbench.Files", code: 2, userInfo: [NSLocalizedDescriptionKey: message])
    }
}

@MainActor
final class FileBrowserState: ObservableObject {
    @Published private(set) var scope = ""
    @Published private(set) var code: [FileCodeLine] = []
    @Published private(set) var image: CGImage?
    @Published var rows: [FileEntry] = []
    @Published var expanded: Set<String> = []
    @Published var selection: String?
    @Published var preview = ""
    @Published var error: String?
    @Published var reading = false
    @Published var treeError: String?
    @Published var draft: String?
    @Published var saving = false
    @Published var saveError: String?
    @Published var showingDiff = false
    @Published var gitLensEnabled: Bool
    @Published private(set) var gitLens: GitLensBlame?
    private var blameTask: Task<Void, Never>?

    init(gitLensEnabled: Bool = false) { self.gitLensEnabled = gitLensEnabled }
    @Published fileprivate var pendingGitChanges = false
    @Published fileprivate var pendingLink: TranscriptFileRequest?
    @Published fileprivate var linkedDirectory = false
    @Published fileprivate var linkedPath: String?
    @Published fileprivate var linkFocus: TranscriptFileRequest?
    @Published fileprivate var markdownSource = false
    fileprivate let documentPosition = FileDocumentPosition()
    var original = ""
    var selectedDiffID: ChangedFile.ID?
    private(set) var root: URL?
    private var children: [String: [FileEntry]] = [:]
    private var previewCache: [String: FileBrowserIO.TextPreview] = [:]
    private var recentPaths: [String] = []
    private var cachedBytes = 0
    private static let cacheBudget = 12 * 1024 * 1024
    private var visibleViews = Set<UUID>()
    private var suspended = false
    private var loading: Set<String> = []
    private var generation = UUID()
    private var selectionRevision = UUID()
    private var previewTask: Task<Result<FileBrowserIO.Preview, Error>, Never>?

    var hasUnsavedChanges: Bool { draft.map { $0 != original } ?? false }

    func show(in view: UUID) {
        visibleViews.insert(view)
        suspended = false
    }

    func hide(from view: UUID, keepOpenDocument: Bool = false) {
        let wasVisible = visibleViews.remove(view) != nil
        guard visibleViews.isEmpty else { return }
        if wasVisible {
            suspended = true
            previewTask?.cancel()
            previewTask = nil
            generation = UUID()
            loading.removeAll()
            clearPreviewCache()
            children.removeAll()
            rows.removeAll()
            reading = false
        }
        if !keepOpenDocument, draft == nil {
            preview = ""
            original = ""
            code = []
            image = nil
        }
    }

    private func clearPreviewCache() {
        previewCache.removeAll()
        recentPaths.removeAll()
        cachedBytes = 0
    }

    private func remember(_ item: FileBrowserIO.TextPreview, for path: String) {
        guard item.cacheCost <= Self.cacheBudget else { return }
        while cachedBytes + item.cacheCost > Self.cacheBudget || recentPaths.count >= 24 {
            let oldest = recentPaths.removeFirst()
            if let removed = previewCache.removeValue(forKey: oldest) { cachedBytes -= removed.cacheCost }
        }
        previewCache[path] = item
        recentPaths.append(path)
        cachedBytes += item.cacheCost
    }

    func canEdit(_ path: String?) -> Bool {
        guard let path, selection == path, !reading, !saving, error == nil else { return false }
        return image == nil || (FileImagePreview.isSVG(path) && !preview.isEmpty)
    }

    func requestOpen(_ link: TranscriptFileLink) {
        pendingGitChanges = false
        pendingLink = TranscriptFileRequest(link: link)
    }

    func requestGitChanges() {
        pendingLink = nil
        pendingGitChanges = true
    }

    fileprivate func openDocument(_ path: String, root: URL) {
        self.root = root
        select(path, root: root)
    }

    fileprivate func revealFile(_ path: String, root: URL) {
        if self.root != root || (!scope.isEmpty && !path.hasPrefix(scope + "/")) {
            browse("", root: root)
        }
        var parent = scope
        let relative = scope.isEmpty ? path[...] : path.dropFirst(scope.count + 1)
        for part in relative.split(separator: "/").dropLast() {
            parent = parent.isEmpty ? String(part) : parent + "/" + part
            expanded.insert(parent)
            if children[parent] == nil { load(parent, root: root) }
        }
        updateRows()
        select(path, root: root)
    }

    func browse(_ directory: String, root: URL) {
        self.root = root
        scope = directory
        refresh(root, preserve: false)
    }

    func refresh(_ root: URL, preserve: Bool) {
        guard !suspended else { return }
        previewTask?.cancel()
        generation = UUID()
        loading = []
        clearPreviewCache()
        treeError = nil
        if !preserve {
            children = [:]; rows = []; expanded = []; selection = nil
            reading = false; error = nil; preview = ""; code = []; image = nil
        }
        load(scope, root: root)
        for dir in expanded { load(dir, root: root) }
        if let path = selection, draft == nil { select(path, root: root, reload: true) }
    }

    private func load(_ path: String, root: URL) {
        guard loading.insert(path).inserted else { return }
        let revision = generation
        Task {
            let result = await Task.detached { Result { try FileBrowserIO.children(root, path) } }.value
            guard generation == revision else { return }
            loading.remove(path)
            switch result {
            case .success(let entries):
                children[path] = entries
                if path == scope && selection == nil && !showingDiff {
                    let candidates = entries.filter(\.regular)
                    if let first = candidates.first(where: { $0.name.lowercased() == "readme.md" }) ?? candidates.first {
                        ComposerCatalog.rememberFile(relative: first.path, project: root)
                        select(first.path, root: root)
                    }
                }
            case .failure(let problem): treeError = problem.localizedDescription
            }
            updateRows()
        }
    }

    private func updateRows() {
        func walk(_ parent: String) -> [FileEntry] {
            (children[parent] ?? []).flatMap { row in
                row.directory && expanded.contains(row.path) ? [row] + walk(row.path) : [row]
            }
        }
        rows = walk(scope)
    }

    func tap(_ row: FileEntry, root: URL) {
        if row.directory {
            if expanded.remove(row.path) == nil {
                expanded.insert(row.path)
                if children[row.path] == nil { load(row.path, root: root) }
            }
            updateRows()
        } else {
            if row.regular { ComposerCatalog.rememberFile(relative: row.path, project: root) }
            select(row.path, root: root)
        }
    }

    func select(_ path: String, root: URL, reload: Bool = false) {
        guard !suspended, reload || !(selection == path && reading) else { return }
        if !reload, selection == path, image != nil || !code.isEmpty { return }
        if reload, let previous = previewCache.removeValue(forKey: path) {
            cachedBytes -= previous.cacheCost
            recentPaths.removeAll { $0 == path }
        }
        previewTask?.cancel()
        selectionRevision = UUID()
        let changed = selection != path
        selection = path
        gitLens = nil
        blameTask?.cancel()
        if gitLensEnabled { loadGitLens(path, root: root) }
        if !reload, let cached = previewCache[path] {
            recentPaths.removeAll { $0 == path }
            recentPaths.append(path)
            image = nil
            reading = false
            error = nil
            preview = cached.source
            code = cached.lines
            return
        }
        if changed || (preview.isEmpty && code.isEmpty && image == nil) {
            preview = ""
            error = nil
            reading = true
            code = []
            image = nil
        }
        let revision = selectionRevision
        let dataset = generation
        let task = Task.detached(priority: .userInitiated) {
            Result { try FileBrowserIO.preview(root, path) }
        }
        previewTask = task
        Task {
            let result = await task.value
            guard revision == selectionRevision, dataset == generation else { return }
            previewTask = nil
            reading = false
            switch result {
            case .success(.text(let item)):
                error = nil
                image = nil
                preview = item.source
                code = item.lines
                remember(item, for: path)
            case .success(.image(let bitmap, let svgSource)):
                error = nil
                preview = svgSource ?? ""
                code = []
                image = bitmap
            case .failure(let problem):
                image = nil
                preview = ""
                code = []
                error = problem.localizedDescription
            }
        }
    }

    private func loadGitLens(_ path: String, root: URL) {
        let task = Task {
            let result = try? await GitChanges.blame(path, in: root)
            await MainActor.run {
                guard !Task.isCancelled, selection == path, self.root == root else { return }
                gitLens = result?.lines.isEmpty == false ? result : nil
            }
        }
        blameTask = task
    }

    func setGitLensEnabled(_ enabled: Bool) {
        if gitLensEnabled == enabled {
            if enabled, gitLens == nil, let selection, let root { loadGitLens(selection, root: root) }
            return
        }
        gitLensEnabled = enabled
        if gitLensEnabled, let selection, let root { loadGitLens(selection, root: root) }
        else { blameTask?.cancel(); gitLens = nil }
    }
}

struct OneFiles: View {
    let project: URL
    @ObservedObject var changes: GitChanges
    let onClose: (() -> Void)?
    let onReference: (String) -> Void
    let onReferenceRange: ((String, Int, Int) -> Void)?
    @ObservedObject private var themeAppearance = ThemeAppearance.shared
    private var theme: String { themeAppearance.effectiveTheme }
    @OneTypographyPreference private var typography
    @StateObject private var browser: FileBrowserState
    @State private var viewID = UUID()
    private let referenceTarget: String
    private let showsTree: Bool
    private let allowsIndependentWindow: Bool
    private let readOnly: Bool
    private let isTabActive: Bool
    private let onOpenFile: ((TranscriptFileLink) -> Void)?
    @State private var linkError: String?
    @AppStorage("nullwave.indexZoomPercent") private var indexZoom = 100
    @AppStorage("nullwave.plugin.gitLens.enabled") private var gitLensPluginEnabled = false
    @AppStorage("nullwave.plugin.gitLens.blame") private var gitLensBlameEnabled = true
    @AppStorage("nullwave.plugin.gitLens.history") private var gitLensHistoryEnabled = true
    @AppStorage("nullwave.plugin.gitLens.compare") private var gitLensCompareEnabled = true
    @AppStorage("nullwave.plugin.gitLens.graph") private var gitLensGraphEnabled = true
    @AppStorage("nullwave.fileTreeWidth") private var desiredTreeWidth = 211.0
    @State private var gitRepositoryStack: [URL] = []
    private var gitProject: URL { gitRepositoryStack.last ?? project }
    private func gitFilePath(_ path: String) -> String {
        let prefix = gitProject.path.dropFirst(project.path.count).trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        return prefix.isEmpty ? path : prefix + "/" + path
    }
    @State private var copied = false
    @State private var copyFeedback: Task<Void, Never>?
    @State private var rootOpen = true
    @State private var branch: String?
    @State private var includeHidden = false
    @State private var includeIgnored = false
    @State private var editorFindText = ""
    @State private var editorFindVisible = false
    @State private var editorFindQuery = ""
    @State private var editorFindCaseSensitive = false
    @State private var editorFindWholeWord = false
    @State private var editorFindRegex = false
    @State private var editorFindIndex = 0
    @State private var activeFindMatch: NSRange?
    @FocusState private var editorFindFocused: Bool
    @State private var quickOpen = false
    @State private var quickSelection = 0
    @State private var collapsedSearchPaths = Set<String>()
    @State private var searchMode = 0
    @State private var searchQuery = ""
    @State private var fileMatches: [String] = []
    @State private var contentMatches: [(path: String, line: Int, text: String)] = []
    @State private var searchError: String?
    @State private var searchRevision = UUID()
    @State private var searchTask: Task<Void, Never>?
    @FocusState private var searchFieldFocused: Bool
    @AppStorage("nullwave.fileWordWrap") private var wrap = true
    @AppStorage("nullwave.editorTabSize") private var tabSize = 4
    @AppStorage("nullwave.filePreviewZoom") private var zoom = 100
    @State private var pendingAction: (() -> Void)?
    @State private var askDiscard = false
    private struct BranchRequest: Equatable {
        let project: URL
        let revision: Int
    }
    @State private var refreshBranch = 0
    @State private var menuTarget: FileEntry?
    @State private var menuPoint: CGPoint = .zero
    @State private var hoveredPath: String?
    @State private var quickLookURL: URL?
    @State private var fileActionError: String?
    @State private var gitLensSheet: GitLensSheetRoute?
    @FocusState private var focusedFilePath: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var fileSize: CGFloat { typography.pointSize * CGFloat(zoom) / 100 }
    private var treeScale: CGFloat { CGFloat(min(130, max(85, indexZoom))) / 100 }
    private var treeSize: CGFloat { typography.pointSize * 0.78 * treeScale }
    private var treeHeight: CGFloat { max(27 * treeScale, typography.lineHeight(size: treeSize) + 9 * treeScale) }

    private var palette: FileSyntaxPalette { FileSyntaxPalette(theme) }
    private var fileMuted: Color { palette.muted }

    @MainActor init(project: URL, changes: GitChanges, browser: FileBrowserState? = nil, referenceTarget: String = "Codex", showsTree: Bool = true,
                    readOnly: Bool = false, isTabActive: Bool = true, allowsIndependentWindow: Bool = true,
                    onOpenFile: ((TranscriptFileLink) -> Void)? = nil,
                    onClose: (() -> Void)?, onReference: @escaping (String) -> Void,
                    onReferenceRange: ((String, Int, Int) -> Void)? = nil) {
        let projectBrowser = browser ?? FileBrowserState(gitLensEnabled: UserDefaults.standard.bool(forKey: "nullwave.plugin.gitLens.enabled"))
        _browser = StateObject(wrappedValue: projectBrowser)
        self.project = project
        self.changes = changes
        self.referenceTarget = referenceTarget
        self.showsTree = showsTree
        self.allowsIndependentWindow = allowsIndependentWindow
        self.readOnly = readOnly
        self.isTabActive = isTabActive
        self.onOpenFile = onOpenFile
        self.onClose = onClose
        self.onReference = onReference
        self.onReferenceRange = onReferenceRange
    }

    private var showChanges: Bool { browser.showingDiff }
    private var path: String? { showChanges && browser.draft == nil ? changes.selected.map { gitFilePath($0.path) } : browser.selection }
    private var markdown: Bool {
        guard let path, !showChanges else { return false }
        return ["md", "markdown", "mdown"].contains((path as NSString).pathExtension.lowercased())
    }

    var body: some View {
        GeometryReader { box in
            let minimum = min(140, max(96, box.size.width * 0.27))
            let maximum = max(minimum, min(410, box.size.width * 0.49, box.size.width - 306))
            let treeWidth = min(maximum, max(minimum, CGFloat(desiredTreeWidth)))
            HStack(spacing: 0) {
                if showsTree || browser.linkedDirectory {
                    VStack(spacing: 0) {
                        filesHeader
                        index(height: box.size.height - 44)
                    }.frame(width: treeWidth)
                        .background(OneStyle.sidebar(theme), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                    StationColumnDivider(width: $desiredTreeWidth, visibleWidth: treeWidth, limits: minimum...maximum,
                                         defaultWidth: 211, label: "文件目录宽度")
                }
                document(width: max(1, box.size.width - (showsTree || browser.linkedDirectory ? treeWidth + 8 : 0)))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(OneStyle.background(theme), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
            }
            .overlay {
                if let menuTarget {
                    OneFileMenu(point: menuPoint, entry: menuTarget, theme: theme, readOnly: readOnly,
                                choose: { perform($0, on: menuTarget) }, close: { self.menuTarget = nil })
                        .id(menuTarget.path)
                }
            }
        }
        .coordinateSpace(name: "fileBrowser")
        .onReceive(NotificationCenter.default.publisher(for: Notification.Name("nullwave.focusFileIndex"))) { _ in
            guard isTabActive, showsTree, let window = NSApp.keyWindow else { return }
            DispatchQueue.main.async {
                window.makeFirstResponder(nil)
                if let path = browser.selection { focusedFilePath = path }
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: Notification.Name("nullwave.searchProject"))) { notification in
            guard isTabActive, showsTree else { return }
            searchMode = notification.object as? Int ?? 0
            quickOpen = searchMode == 0
            searchQuery = ""
            runSearch()
            if quickOpen { searchFieldFocused = true }
        }
        .sheet(isPresented: $quickOpen) { quickOpenPanel }
        .onReceive(NotificationCenter.default.publisher(for: Notification.Name("nullwave.selectFileSearchMatch"))) { notification in
            guard let value = notification.object as? NSValue else { return }
            activeFindMatch = value.rangeValue
        }
        .onReceive(NotificationCenter.default.publisher(for: Notification.Name("nullwave.findInFile"))) { _ in
            guard isTabActive, browser.selection != nil, !showChanges else { return }
            openEditorFind()
        }
        .onChange(of: searchQuery) { _ in runSearch() }
        .onChange(of: searchMode) { _ in runSearch() }
        .onDisappear { searchTask?.cancel() }
        .foregroundColor(palette.text)
        .quickLookPreview($quickLookURL)
        .alert("文件操作失败", isPresented: Binding(get: { fileActionError != nil }, set: { if !$0 { fileActionError = nil } })) {
            Button("好") { fileActionError = nil }
        } message: { Text(fileActionError ?? "") }
        .sheet(item: $gitLensSheet) { route in
            switch route {
            case .history(let path): GitLensHistorySheet(project: project, path: path).frame(minWidth: 720, minHeight: 480)
            case .graph: GitLensGraphSheet(project: project).frame(minWidth: 980, minHeight: 640)
            case .compare(let base): GitLensCompareSheet(project: project, base: base).frame(minWidth: 780, minHeight: 520)
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: .gitLensCompare)) { notification in
            if let hash = notification.object as? String { gitLensSheet = .compare(hash) }
        }
        .background(OneStyle.background(theme))
        .preferredColorScheme(OneStyle.isLight(theme) ? .light : .dark)
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            if isTabActive { refresh() }
        }
        .onChange(of: path) { current in
            if browser.linkedPath != current { browser.linkedPath = nil; browser.linkFocus = nil }
            browser.markdownSource = browser.linkFocus?.link.location != nil
            copied = false
        }
        .task(id: isTabActive ? browser.pendingLink?.id : nil) {
            if isTabActive, let request = browser.pendingLink {
                browser.show(in: viewID)
                await openReference(request)
            }
        }
        .task(id: isTabActive && browser.pendingGitChanges && !browser.saving) {
            guard isTabActive, browser.pendingGitChanges, !browser.saving else { return }
            browser.pendingGitChanges = false
            showGitChanges()
        }
        .onChange(of: browser.saving) { saving in
            if isTabActive, !saving, let request = browser.pendingLink { browser.requestOpen(request.link) }
        }
        .onAppear {
            browser.setGitLensEnabled(gitLensPluginEnabled)
            browser.show(in: viewID)
        }
        .onChange(of: gitLensPluginEnabled) { enabled in browser.setGitLensEnabled(enabled) }
        .onDisappear { copyFeedback?.cancel(); browser.hide(from: viewID) }
        .task(id: isTabActive ? project : nil) {
            guard isTabActive else { browser.hide(from: viewID, keepOpenDocument: true); return }
            browser.show(in: viewID)
            activate()
            let monitor = ProjectFileEvents(project)
            for await _ in monitor.updates {
                guard !Task.isCancelled else { break }
                if NSApp.isActive { refresh() }
            }
            withExtendedLifetime(monitor) {}
        }
        .task(id: isTabActive && (showsTree || browser.linkedDirectory) ? BranchRequest(project: project, revision: refreshBranch) : nil) {
            guard isTabActive, showsTree || browser.linkedDirectory else { return }
            let updated = await branchName(at: project)
            if !Task.isCancelled { branch = updated }
        }
        .disabled(!isTabActive)
        .alert("放弃未保存的修改？", isPresented: $askDiscard) {
            Button("继续编辑", role: .cancel) { pendingAction = nil }
            Button("放弃修改", role: .destructive) {
                let action = pendingAction
                pendingAction = nil
                browser.draft = nil
                browser.saveError = nil
                action?()
            }
        }
    }

    @MainActor private func openReference(_ request: TranscriptFileRequest) async {
        guard !browser.saving else { return }
        let root = project
        let target = await Task.detached(priority: .userInitiated) {
            Result { () -> (String, Bool) in
                let path = try request.link.relativePath(in: root)
                return (path, try FileBrowserIO.isDirectory(root, path))
            }
        }.value
        guard !Task.isCancelled, browser.pendingLink?.id == request.id else { return }
        browser.pendingLink = nil
        switch target {
        case .failure(let error):
            linkError = request.link.path + " · " + error.localizedDescription
        case .success(let (path, directory)):
            linkError = nil
            let open = {
                rootOpen = true
                browser.showingDiff = false
                browser.linkedDirectory = directory
                if path.split(separator: "/").contains(where: { $0.hasPrefix(".") }) { includeHidden = true }
                browser.linkedPath = path
                browser.linkFocus = request
                browser.markdownSource = request.link.location != nil
                if directory {
                    browse(path)
                    changes.refresh(root, selectFirst: false)
                } else if browser.draft == nil {
                    if showsTree { browser.revealFile(path, root: root) }
                    else { browser.openDocument(path, root: root) }
                }
            }
            if !directory, browser.selection == path, browser.draft != nil { open() }
            else { navigate(open) }
        }
    }

    private func activate() {
        if showsTree || browser.linkedDirectory, browser.root != project {
            browser.browse("", root: project)
            changes.refresh(project, selectFirst: showChanges)
        } else if browser.pendingLink == nil {
            refresh()
        }
    }

    private func showGitChanges() {
        navigate {
            browser.showingDiff = true
            changes.refresh(gitProject, selectFirst: true, preferredID: browser.selectedDiffID)
        }
    }

    private var filesHeader: some View {
        HStack(spacing: 7) {
            Button {
                navigate { browser.showingDiff = false }
            } label: {
                sectionTab(icon: "folder", count: browser.rows.count, active: !showChanges)
            }.buttonStyle(.plain).accessibilityLabel("项目文件").help("项目文件")
            Button(action: showGitChanges) {
                sectionTab(icon: "arrow.triangle.branch", count: nil, active: showChanges)
            }.buttonStyle(.plain).accessibilityLabel("Git 改动").help("Git 改动")
            if allowsIndependentWindow {
                tool("macwindow", "在独立窗口打开文件浏览") {
                    IndependentProjectFilesWindow.open(project: project)
                }
                .accessibilityIdentifier("file-browser-independent-window")
            }
            Spacer(minLength: 0)
            tool("magnifyingglass", "搜索文件或内容") {
                searchMode = 0; searchFieldFocused = true
            }
            HStack(spacing: 2) {
                tool(includeHidden ? "eye.fill" : "eye", includeHidden ? "隐藏点文件" : "显示点文件") {
                    includeHidden.toggle()
                }
                .foregroundColor(includeHidden ? palette.blue : fileMuted)
                tool(includeIgnored ? "eye.slash.fill" : "eye.slash", includeIgnored ? "隐藏 Git 忽略项" : "显示 Git 忽略项") {
                    includeIgnored.toggle()
                }
                .foregroundColor(includeIgnored ? palette.blue : fileMuted)
                tool("arrow.clockwise", "刷新文件和改动") { refresh() }
            }
        }
        .padding(.horizontal, 7).padding(.vertical, 6)
        .frame(height: 42)
        .background {
            OneStyle.sidebar(theme).brightness(0.018)
                .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        }
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(palette.muted.opacity(0.23)))
        .padding(.horizontal, 7).padding(.top, 7)
    }

    private func sectionTab(icon: String, count: Int?, active: Bool) -> some View {
        HStack(spacing: 5) {
            Image(systemName: icon).font(.system(size: 12, weight: .semibold))
            if let count { Text(verbatim: String(count)).font(NWInk.mono(10, .semibold)) }
        }
        .foregroundStyle(active ? palette.text : fileMuted)
        .padding(.horizontal, 8).frame(height: 26)
        .background(active ? palette.blue.opacity(0.15) : palette.muted.opacity(0.035),
                    in: RoundedRectangle(cornerRadius: 7, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous)
            .strokeBorder(active ? palette.blue.opacity(0.55) : palette.muted.opacity(0.12)))
        .shadow(color: active ? palette.blue.opacity(0.12) : .clear, radius: 5)
    }

    private func index(height: CGFloat) -> some View {
        let available = max(34, height - 8)
        return VStack(alignment: .leading, spacing: 8) {
            if !showChanges {
                VStack(alignment: .leading, spacing: 0) {
                    fileSectionHeader
                    searchPanel
                    if rootOpen {
                        ScrollView {
                            LazyVStack(alignment: .leading, spacing: 1) {
                                ForEach(visibleRows) { row in fileRow(row) }
                                if let error = browser.treeError { Text(error).foregroundColor(fileMuted).padding(10) }
                                else if browser.rows.isEmpty { Text("目录为空").font(.system(size: 11)).foregroundStyle(fileMuted).padding(12) }
                            }.font(typography.font(size: treeSize))
                        }
                        // Rows show focus. Keep the tree keyboard-navigable without a ring around the scroll area.
                        .contentShape(.focusEffect, Rectangle().size(.zero))
                        .focusable()
                        .onMoveCommand(perform: moveFileCursor)
                    }
                }
            } else {
                VStack(alignment: .leading, spacing: 0) {
                    gitSectionHeader
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 1) {
                            if changes.files.isEmpty {
                                Text(changes.error ?? (changes.loading ? "正在读取…" : "工作区干净"))
                                    .font(.system(size: 11)).foregroundStyle(fileMuted).padding(.horizontal, 14).padding(.vertical, 4)
                            }
                            ForEach(changes.files) { file in changeRow(file) }
                        }.frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
        }
        .padding(7).frame(height: available, alignment: .topLeading)
        .background(OneStyle.sidebar(theme), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(palette.muted.opacity(0.18)))
        .padding(.horizontal, 7)
        .padding(.vertical, 6)
    }

    private var contentPaths: [String] {
        var seen = Set<String>()
        return contentMatches.compactMap { seen.insert($0.path).inserted ? $0.path : nil }
    }

    private var quickOpenPanel: some View {
        VStack(alignment: .leading, spacing: 10) {
            PaletteSearch(query: $searchQuery, move: { delta in
                quickSelection = min(max(0, fileMatches.count - 1), max(0, quickSelection + delta))
            }, execute: {
                if fileMatches.indices.contains(quickSelection) { openSearchFile(fileMatches[quickSelection]) }
            }, close: { quickOpen = false }, placeholder: "按名称搜索文件")
                .frame(height: 30)
            ScrollViewReader { reader in
                ScrollView {
                    LazyVStack(spacing: 2) {
                        ForEach(Array(fileMatches.enumerated()), id: \.element) { index, path in
                            Button { openSearchFile(path) } label: {
                                HStack(spacing: 8) {
                                    Image(systemName: "doc.text").foregroundStyle(palette.blue)
                                    Text((path as NSString).lastPathComponent).fontWeight(.medium)
                                    Text((path as NSString).deletingLastPathComponent).foregroundStyle(fileMuted).lineLimit(1).truncationMode(.middle)
                                    Spacer()
                                }.padding(8).contentShape(Rectangle())
                                    .background(index == quickSelection ? palette.blue.opacity(0.2) : .clear, in: RoundedRectangle(cornerRadius: 5))
                            }.buttonStyle(.plain).id(index)
                        }
                    }
                }
                .onChange(of: quickSelection) { reader.scrollTo($0) }
            }
            if let searchError { Text(searchError).foregroundStyle(palette.pink) }
        }.padding(16).frame(width: 680, height: 440)
            .onMoveCommand { direction in
                if direction == .down { quickSelection = min(max(0, fileMatches.count - 1), quickSelection + 1) }
                if direction == .up { quickSelection = max(0, quickSelection - 1) }
            }
            .onExitCommand { quickOpen = false }
            .onChange(of: searchQuery) { _ in quickSelection = 0 }
            .onAppear { searchFieldFocused = true; runSearch() }
    }

    private var searchPanel: some View {
        VStack(spacing: 5) {
            HStack(spacing: 5) {
                Image(systemName: "magnifyingglass").font(.system(size: 10)).foregroundStyle(fileMuted)
                TextField(searchMode == 0 ? "搜索文件名" : "搜索文件内容", text: $searchQuery)
                    .textFieldStyle(.plain).font(.system(size: 11)).focused($searchFieldFocused)
                    .onSubmit { if searchMode == 0, let first = fileMatches.first { openSearchFile(first) } }
                    .accessibilityLabel(searchMode == 0 ? "搜索文件名" : "搜索文件内容")
                if !searchQuery.isEmpty { Button { searchQuery = "" } label: { Image(systemName: "xmark") }.buttonStyle(.plain) }
                Picker("搜索类型", selection: $searchMode) {
                    Text("文件").tag(0); Text("内容").tag(1)
                }.labelsHidden().pickerStyle(.segmented).frame(width: 94).controlSize(.small)
            }
            if !searchQuery.isEmpty {
                if searchMode == 1 {
                    Text("\(contentPaths.count) 个文件，\(contentMatches.count) 处匹配（最多 200 行）")
                        .font(.system(size: 10)).foregroundStyle(fileMuted)
                }
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 2) {
                        if let searchError { Text(searchError).font(.system(size: 10)).foregroundStyle(palette.pink).padding(6) }
                        else if searchMode == 0 {
                            ForEach(fileMatches, id: \.self) { path in
                                Button { openSearchFile(path) } label: {
                                    HStack(spacing: 5) { Image(systemName: "doc").foregroundStyle(palette.blue); Text(path).lineLimit(1).truncationMode(.middle) }
                                        .font(.system(size: 10)).frame(maxWidth: .infinity, alignment: .leading).padding(5)
                                }.buttonStyle(.plain)
                            }
                        } else {
                            ForEach(contentPaths, id: \.self) { path in
                                DisclosureGroup(isExpanded: Binding(get: { !collapsedSearchPaths.contains(path) }, set: { if $0 { collapsedSearchPaths.remove(path) } else { collapsedSearchPaths.insert(path) } })) {
                                    ForEach(Array(contentMatches.filter { $0.path == path }.enumerated()), id: \.offset) { _, hit in
                                        Button { openSearchHit(hit) } label: {
                                            HStack(alignment: .top, spacing: 5) {
                                                Text("\(hit.line)").foregroundStyle(palette.blue)
                                                Text(hit.text).lineLimit(2)
                                            }.font(.system(size: 11)).frame(maxWidth: .infinity, alignment: .leading).padding(4)
                                        }.buttonStyle(.plain)
                                    }
                                } label: {
                                    Text(path).font(.system(size: 11, weight: .medium)).lineLimit(1).truncationMode(.middle)
                                }
                            }
                        }
                        if searchError == nil && searchMode == 0 && fileMatches.isEmpty { Text("没有匹配文件").font(.system(size: 10)).foregroundStyle(fileMuted).padding(6) }
                        if searchError == nil && searchMode == 1 && contentMatches.isEmpty { Text("没有内容匹配").font(.system(size: 10)).foregroundStyle(fileMuted).padding(6) }
                    }
                }.frame(maxHeight: searchMode == 1 ? .infinity : 180)
            }
        }.padding(.horizontal, 5).padding(.vertical, 5)
    }

    private func runSearch() {
        searchTask?.cancel(); let revision = UUID(); searchRevision = revision
        fileMatches = []; contentMatches = []; searchError = nil
        let query = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !query.isEmpty || quickOpen else { return }
        let root = project, mode = searchMode
        searchTask = Task {
            do {
                try await Task.sleep(nanoseconds: 100_000_000)
                if mode == 0 {
                    let result = try await GitChanges.searchFiles(query, in: root)
                    guard !Task.isCancelled, searchRevision == revision else { return }
                    fileMatches = result
                } else {
                    let result = try await GitChanges.searchContent(query, in: root)
                    guard !Task.isCancelled, searchRevision == revision else { return }
                    contentMatches = result.map { (path: $0.0, line: $0.1, text: $0.2) }
                }
            } catch {
                guard !Task.isCancelled, searchRevision == revision else { return }
                searchError = error.localizedDescription
            }
        }
    }

    private func openSearchFile(_ path: String) {
        navigate {
            browser.showingDiff = false; quickOpen = false; rootOpen = true
            browser.revealFile(path, root: project)
        }
    }

    private func openSearchHit(_ hit: (path: String, line: Int, text: String)) {
        navigate {
            browser.showingDiff = false; rootOpen = true
            browser.markdownSource = true
            browser.documentPosition.requestedLine = hit.line
            browser.revealFile(hit.path, root: project)
        }
    }

    private var fileSectionHeader: some View {
        HStack(spacing: 7) {
            if !browser.scope.isEmpty {
                tool("arrow.up", "返回上级目录") {
                    let parent = browser.scope.split(separator: "/").dropLast().joined(separator: "/")
                    navigate { browse(parent) }
                }
            }
            Button { rootOpen.toggle() } label: {
                Image(systemName: rootOpen ? "chevron.down" : "chevron.right").font(.system(size: 8))
            }.buttonStyle(.plain).accessibilityLabel(rootOpen ? "收起项目目录" : "展开项目目录")
            Image(systemName: "folder").foregroundStyle(palette.green)
            Text("项目目录").font(.system(size: 11, weight: .semibold))
            Spacer(minLength: 0)
            if let branch {
                Text(branch)
                    .font(NWInk.mono(9, .medium))
                    .foregroundStyle(fileMuted)
                    .lineLimit(1)
                    .padding(.horizontal, 5)
                    .padding(.vertical, 2)
                    .background(palette.muted.opacity(0.09), in: Capsule())
            }
            Text(browser.scope.isEmpty ? project.lastPathComponent : browser.scope)
                .font(NWInk.mono(9)).foregroundStyle(fileMuted).lineLimit(1).truncationMode(.middle)
            if readOnly {
                Text("只读 Worktree").font(NWInk.mono(8, .semibold)).foregroundStyle(palette.blue)
                    .padding(.horizontal, 6).padding(.vertical, 3)
                    .background(palette.blue.opacity(0.10), in: Capsule())
                    .accessibilityIdentifier("worktree-files-read-only")
            }
        }.padding(.horizontal, 5).frame(height: 28).contentShape(Rectangle())
    }

    private var gitSectionHeader: some View {
        Button {
            if !gitRepositoryStack.isEmpty {
                gitRepositoryStack.removeLast()
                browser.selectedDiffID = nil
                changes.refresh(gitProject, selectFirst: true)
            } else { browser.showingDiff = false }
        } label: {
            HStack(spacing: 7) {
                Image(systemName: "chevron.left").font(.system(size: 8))
                Image(systemName: "arrow.triangle.branch").font(.system(size: 12)).foregroundStyle(palette.yellow)
                Text(gitRepositoryStack.isEmpty ? "Git 改动" : gitProject.lastPathComponent).font(.system(size: 11, weight: .semibold)).lineLimit(1).help(gitProject.path)
                Spacer()
                Text(changes.loading ? "…" : String(changes.files.count)).font(NWInk.mono(10)).foregroundStyle(fileMuted)
            }.padding(.horizontal, 5).frame(height: 28).contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityLabel("Git 改动")
    }

    private func changeRow(_ file: ChangedFile) -> some View {
        Button {
            navigate {
                browser.showingDiff = true
                browser.select(gitFilePath(file.path), root: project)
                browser.selectedDiffID = file.id
                changes.select(file, in: gitProject)
            }
        } label: {
            HStack(spacing: 6) {
                let status = file.status.trimmingCharacters(in: .whitespaces)
                Text(status == "??" ? "U" : status).font(NWInk.mono(10, .bold))
                    .foregroundStyle(status.contains("D") ? palette.pink : status.contains("?") ? palette.green : palette.yellow)
                    .frame(width: 17)
                FileTypeIcon(icon: .resolve(file.path), palette: palette, size: 15 * treeScale)
                Text(verbatim: file.path).lineLimit(1).truncationMode(.middle)
                    .font(typography.font(size: treeSize))
                Spacer(minLength: 0)
                if let additions = file.additions, let deletions = file.deletions {
                    HStack(spacing: 4) {
                        Text("+\(additions)").foregroundStyle(palette.green)
                        Text("-\(deletions)").foregroundStyle(palette.pink)
                    }
                    .font(NWInk.mono(8, .medium)).monospacedDigit().fixedSize()
                    .accessibilityHidden(true)
                }
            }.padding(.horizontal, 8).frame(height: 25 * treeScale).contentShape(Rectangle())
                .background(browser.showingDiff && file.id == changes.selected?.id ? NWInk.raised : .clear, in: RoundedRectangle(cornerRadius: 6))
        }.buttonStyle(FilePressStyle(tint: palette.yellow)).padding(.horizontal, 6)
        .simultaneousGesture(TapGesture(count: 2).onEnded { enterNestedRepository(file) })
        .contextMenu { Button("进入嵌套 Git 仓库") { enterNestedRepository(file) } }
        .help(file.path + (file.additions.map { " · +\($0)" } ?? "")
              + (file.deletions.map { " -\($0)" } ?? "") + " · 双击进入嵌套 Git 仓库")
        .accessibilityLabel("查看改动 " + file.path
                            + (file.additions.map { "，新增 \($0) 行" } ?? "")
                            + (file.deletions.map { "，删除 \($0) 行" } ?? ""))
    }

    private func enterNestedRepository(_ file: ChangedFile) {
        let source = gitProject
        Task {
            do {
                let nested = try await GitChanges.nestedRepository(file.path, in: source)
                guard source == gitProject else { return }
                navigate {
                    gitRepositoryStack.append(nested)
                    browser.showingDiff = true
                    browser.selectedDiffID = nil
                    changes.refresh(nested, selectFirst: true)
                }
            } catch {
                guard source == gitProject else { return }
                fileActionError = error.localizedDescription
            }
        }
    }

    private func document(width: CGFloat) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            let singleLine = width >= 790
            HStack(spacing: 7) {
                FileTypeIcon(icon: path.map { .resolve($0) } ?? (showChanges ? .diff : .document), palette: palette)
                Text(verbatim: path ?? project.lastPathComponent).font(NWInk.mono(12, .semibold))
                    .lineLimit(1).truncationMode(.middle).help(path ?? "")
                Spacer(minLength: 0)
                if showChanges && !changes.loadingDiff && !changes.diff.isEmpty {
                    Text(verbatim: changes.diffCounts.label)
                        .font(NWInk.mono(10, .medium)).foregroundStyle(palette.muted)
                        .padding(.horizontal, 7).padding(.vertical, 3)
                        .background(palette.muted.opacity(0.09), in: Capsule())
                        .accessibilityLabel("差异统计 " + changes.diffCounts.label)
                }
                if singleLine { editingControls(compact: false) }
                previewOptions
                if showsTree {
                    tool("scope", "定位当前文件") {
                        if let path = browser.selection { focusedFilePath = path }
                        else { focusedFilePath = visibleRows.first?.path }
                    }
                }
                if let onClose { tool("xmark", "关闭文件窗口", onClose) }
            }.padding(.horizontal, 10).frame(height: singleLine ? 47 : 35)
            if !singleLine {
                HStack(spacing: 5) {
                    Spacer(minLength: 0)
                    editingControls(compact: width < 440)
                }.padding(.horizontal, 9).padding(.bottom, 7)
            }
            Capsule().fill(NWInk.edge).frame(height: 1).padding(.horizontal, 8)
            if let linkError {
                HStack {
                    Text(verbatim: linkError).foregroundColor(palette.yellow).textSelection(.enabled)
                    Spacer()
                    tool("xmark", "收起文件引用提示") { self.linkError = nil }
                }.font(.caption).padding(8)
            }
            preview.frame(maxWidth: .infinity, maxHeight: .infinity)
                .overlay(alignment: .topTrailing) {
                    if editorFindVisible { editorFindPanel.padding(.top, 8).padding(.trailing, 12).zIndex(2) }
                }
        }
    }

    @ViewBuilder private func editingControls(compact: Bool) -> some View {
        let imagePath = path.map(FileImagePreview.supports) == true
        let hasImage = browser.draft == nil && path == browser.selection && browser.image != nil
        let showEdit = !imagePath || browser.canEdit(path)
        if !readOnly, browser.draft != nil {
            fileButton(browser.saving ? "保存中" : "保存", icon: "checkmark", compact: compact,
                       accent: palette.green, action: save)
                .keyboardShortcut(isTabActive ? KeyboardShortcut("s", modifiers: .command) : nil)
                .disabled(browser.saving)
            fileButton("退出编辑", icon: "arrow.uturn.backward", compact: compact) { navigate {} }
                .disabled(browser.saving)
        } else if !readOnly, showEdit {
            fileButton("编辑文件", icon: "pencil", compact: compact) {
                browser.original = browser.preview
                browser.draft = browser.original
            }.disabled(!browser.canEdit(path))
        }
        if !readOnly && (browser.draft != nil || showEdit) {
            fileButton("格式化文件", icon: "wand.and.stars", compact: compact, accent: palette.green,
                       action: formatCurrent)
                .disabled(path == nil || browser.reading || browser.error != nil || showChanges)
        }
        if hasImage {
            fileButton("快速预览", icon: "eye", compact: compact) {
                if let path { quickLookURL = project.appendingPathComponent(path) }
            }
        }
        if showChanges || browser.draft != nil || (!hasImage && showEdit) {
            HStack(spacing: 0) {
                zoomButton("minus", label: "缩小字号") { zoom = max(60, zoom - 10) }.disabled(zoom <= 60)
                zoomButton("textformat.size", label: "恢复 100%（当前 \(zoom)%）") { zoom = 100 }
                zoomButton("plus", label: "放大字号") { zoom = min(180, zoom + 10) }.disabled(zoom >= 180)
            }
            .padding(2).background(palette.muted.opacity(0.065), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(palette.muted.opacity(0.21)))
            fileButton(copied ? "已复制" : "复制", icon: copied ? "checkmark" : "doc.on.doc", compact: compact) {
                guard let copyText else { return }
                copy(copyText)
                copied = true
                copyFeedback?.cancel()
                copyFeedback = Task { @MainActor in
                    try? await Task.sleep(nanoseconds: 1_150_000_000)
                    if !Task.isCancelled { copied = false }
                }
            }.disabled(copyText == nil)
        }
        if gitLensPluginEnabled && gitLensHistoryEnabled && !showChanges && browser.draft == nil && path != nil {
            fileButton("提交历史", icon: "clock.arrow.circlepath", compact: compact) { if let path { gitLensSheet = .history(path) } }
        }
        if gitLensPluginEnabled && gitLensGraphEnabled {
            fileButton("提交图", icon: "point.3.connected.trianglepath.dotted", compact: compact) { gitLensSheet = .graph }
        }
        fileButton("抛给 " + referenceTarget, icon: "at", compact: compact, accent: palette.blue) {
            if let path { onReference(path) }
        }.disabled(path == nil)
    }

    private var copyText: String? {
        if let draft = browser.draft { return draft }
        if showChanges { return changes.loadingDiff || changes.diff.isEmpty ? nil : changes.diff }
        guard path != nil, !browser.reading, browser.error == nil else { return nil }
        return browser.preview
    }

    private func zoomButton(_ title: String, label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: title).font(.system(size: 10, weight: .semibold))
                .frame(width: 25, height: 25).contentShape(Rectangle())
        }.buttonStyle(FilePressStyle(tint: palette.blue)).help(label).accessibilityLabel(label)
            .accessibilityValue("当前字号 \(zoom)%")
    }

    private func fileButton(_ title: String, icon: String, compact: Bool, accent: Color? = nil, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon).font(.system(size: 11, weight: .semibold))
                .frame(width: 27, height: 26).contentShape(Rectangle())
                .foregroundStyle(accent ?? palette.text)
                .background((accent ?? palette.muted).opacity(accent == nil ? 0.07 : 0.13),
                            in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder((accent ?? palette.muted).opacity(accent == nil ? 0.19 : 0.45)))
                .contentShape(Rectangle())
        }.buttonStyle(FilePressStyle(tint: accent ?? palette.blue)).accessibilityLabel(title).help(title)
    }

    private var previewOptions: some View {
        Menu {
            if markdown {
                Button(browser.markdownSource ? "显示阅读视图" : "显示 Markdown 源码") { browser.markdownSource.toggle() }
            }
            if showChanges || browser.draft != nil || browser.image == nil {
                Button(wrap ? "关闭折行" : "开启折行") { wrap.toggle() }
            }
            if let path { Button("复制项目相对路径") { copy(path) } }
        } label: { Image(systemName: "ellipsis.circle") }
        .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
        .accessibilityLabel("预览选项").help("预览选项")
    }

    private func navigate(_ action: @escaping () -> Void) {
        guard !browser.saving else { return }
        browser.pendingLink = nil
        linkError = nil
        if browser.hasUnsavedChanges { pendingAction = action; askDiscard = true }
        else { browser.draft = nil; browser.saveError = nil; action() }
    }

    private func save() {
        guard let path, let draft = browser.draft, !browser.saving else { return }
        let root = project
        let baseline = browser.original
        browser.saving = true; browser.saveError = nil
        Task {
            do {
                try await Task.detached { try FileBrowserIO.save(root, path: path, original: baseline, edited: draft) }.value
                browser.draft = nil; browser.original = ""
                if showsTree || browser.linkedDirectory { browser.refresh(root, preserve: true) }
                else { browser.select(path, root: root, reload: true) }
                changes.refreshIfActive(root, selectFirst: false)
            } catch { browser.saveError = error.localizedDescription }
            browser.saving = false
        }
    }

    private func copy(_ value: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(value, forType: .string)
    }
    private func refresh() {
        guard showsTree || browser.linkedDirectory else {
            if let path = browser.selection, browser.draft == nil, browser.pendingLink == nil {
                browser.select(path, root: project, reload: true)
            }
            return
        }
        refreshBranch += 1
        browser.refresh(project, preserve: true)
        changes.refresh(gitProject, selectFirst: showChanges, preferredID: showChanges ? browser.selectedDiffID : nil)
    }
    private func tool(_ icon: String, _ label: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: icon).frame(width: 20, height: 23).contentShape(Rectangle()) }
            .buttonStyle(.plain).font(.system(size: 11)).foregroundColor(fileMuted).help(label).accessibilityLabel(label)
    }
    private var visibleRows: [FileEntry] {
        guard rootOpen else { return [] }
        let skip = browser.scope.split(separator: "/").count
        return browser.rows.filter {
            let hidden = $0.path.split(separator: "/").dropFirst(skip).contains(where: { $0.first == "." })
            return (includeHidden || !hidden) && (includeIgnored || !$0.ignored)
        }
    }

    private var treeRoot: some View {
        HStack(spacing: 3) {
            if !browser.scope.isEmpty {
                tool("arrow.up", "返回上级目录") {
                    let parent = browser.scope.split(separator: "/").dropLast().joined(separator: "/")
                    navigate { browse(parent) }
                }
            }
            Button { rootOpen.toggle() } label: {
                HStack(spacing: 7) {
                    Image(systemName: rootOpen ? "chevron.down" : "chevron.right").font(.system(size: 8))
                    Image(systemName: "folder").foregroundColor(palette.green)
                    Text(browser.scope.isEmpty ? project.lastPathComponent : (browser.scope as NSString).lastPathComponent)
                        .fontWeight(.semibold).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 0)
                    if let branch {
                        Text(branch).font(.system(size: 10, design: .monospaced)).foregroundColor(fileMuted)
                            .lineLimit(1).padding(.horizontal, 4).background(.black.opacity(0.1), in: Capsule())
                    }
                }.contentShape(Rectangle())
            }.buttonStyle(.plain)
        }.padding(.horizontal, 10).frame(height: treeHeight)
            .background(.white.opacity(0.033), in: RoundedRectangle(cornerRadius: 5))
            .padding(.horizontal, 7).padding(.bottom, 3)
    }

    private func hasChange(_ row: FileEntry) -> Bool {
        if browser.draft != nil, browser.selection == row.path { return true }
        return changes.files.contains { file in
            file.path == row.path || (row.directory && file.path.hasPrefix(row.path + "/"))
        }
    }

    private func moveFileCursor(_ direction: MoveCommandDirection) {
        guard !showChanges, direction == .up || direction == .down else { return }
        let rows = visibleRows
        guard !rows.isEmpty else { return }
        let current = focusedFilePath.flatMap { path in rows.firstIndex { $0.path == path } }
            ?? browser.selection.flatMap { path in rows.firstIndex { $0.path == path } }
        let next: Int
        if let current {
            next = min(rows.count - 1, max(0, current + (direction == .down ? 1 : -1)))
        } else {
            next = direction == .down ? 0 : rows.count - 1
        }
        let row = rows[next]
        focusedFilePath = row.path
        guard !row.directory else { return }
        navigate {
            browser.showingDiff = false
            browser.tap(row, root: project)
        }
    }

    private func fileRow(_ row: FileEntry) -> some View {
        let selected = row.path == (menuTarget?.path ?? (!showChanges ? browser.selection : nil))
        let hovered = row.path == hoveredPath && menuTarget == nil
        let focused = focusedFilePath == row.path
        let showReference = hovered || focused
        let changed = hasChange(row)
        let depth = max(0, row.depth - browser.scope.split(separator: "/").count)
        let icon = FileIcon.resolve(row.name, directory: row.directory, link: row.link)
        return HStack(spacing: 0) {
            Button {
                if !row.directory, let onOpenFile {
                    onOpenFile(TranscriptFileLink(fileURL: project.appendingPathComponent(row.path)))
                } else if browser.selection == row.path, browser.draft != nil { return }
                else if row.directory { browser.tap(row, root: project) }
                else {
                    navigate {
                        browser.showingDiff = false
                        browser.tap(row, root: project)
                    }
                }
            } label: {
                HStack(spacing: 6) {
                    Group {
                        if row.directory { Image(systemName: browser.expanded.contains(row.path) ? "chevron.down" : "chevron.right") }
                        else { Color.clear }
                    }.font(.system(size: 8)).foregroundColor(fileMuted).frame(width: 8, height: 10)
                    FileTypeIcon(icon: icon, palette: palette, size: 15 * treeScale)
                    Text(row.name).lineLimit(1).truncationMode(.middle).foregroundColor(selected || row.directory ? palette.text : palette.text.opacity(0.80))
                    Spacer(minLength: 0)
                    if changed {
                        Text("M")
                            .font(.system(size: 10, weight: .semibold)).foregroundColor(palette.yellow)
                            .padding(.horizontal, 4).background(.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 3))
                    }
                }.padding(.leading, 10 + CGFloat(min(depth, 8)) * 10 * treeScale).frame(height: treeHeight)
                    .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }.buttonStyle(FilePressStyle(tint: palette.blue)).help(row.path).accessibilityLabel(row.name)
                .contentShape(.focusEffect, Rectangle().size(.zero))
                .focusable()
                .focused($focusedFilePath, equals: row.path)
            if !row.directory {
                if !readOnly {
                    Button { onReference(row.path) } label: {
                        Text("@").font(.system(size: 12, weight: .bold, design: .monospaced))
                            .foregroundColor(palette.blue).frame(width: 21, height: 20)
                            .background(palette.blue.opacity(0.14), in: RoundedRectangle(cornerRadius: 4))
                    }.buttonStyle(FilePressStyle(tint: palette.blue)).help("将路径插入终端").accessibilityLabel("引用 " + row.name)
                        .opacity(showReference ? 1 : 0).allowsHitTesting(showReference).accessibilityHidden(!showReference)
                        .padding(.leading, 3)
                }
            }
        }
        .padding(.trailing, 8)
        .background(selected ? palette.blue.opacity(0.12) : focused ? palette.blue.opacity(0.10) : hovered ? palette.blue.opacity(0.09) : .clear,
                    in: RoundedRectangle(cornerRadius: 7))
        .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(selected ? palette.blue.opacity(0.42) : focused ? palette.blue.opacity(0.32) : hovered ? palette.blue.opacity(0.24) : .clear))
        .overlay(alignment: .leading) {
            if selected || focused || hovered {
                Capsule().fill(palette.blue.opacity(selected ? 1 : 0.7)).frame(width: 2, height: 16).padding(.leading, 3)
            }
        }
        .animation(reduceMotion ? nil : .easeOut(duration: 0.10), value: hovered || focused)
        .oneSecondaryAction("文件操作", in: "fileBrowser", hover: { inside in
            if inside { hoveredPath = row.path }
            else if hoveredPath == row.path { hoveredPath = nil }
        }) { point in
            menuPoint = point; menuTarget = row
        }
        .contextMenu {
            ForEach(FileTreeAction.actions(for: row, readOnly: readOnly)) { action in
                Button(action.rawValue, systemImage: action.icon) { perform(action, on: row) }
            }
        }
        .padding(.horizontal, 7)
    }

    private func browse(_ directory: String) {
        rootOpen = true
        hoveredPath = nil
        browser.browse(directory, root: project)
    }

    private func perform(_ action: FileTreeAction, on row: FileEntry) {
        menuTarget = nil
        let url = project.appendingPathComponent(row.path, isDirectory: row.directory)
        switch action {
        case .quickLook: quickLookURL = url
        case .browse: navigate { browse(row.path) }
        case .format: formatFile(at: row.path)
        case .reference: onReference(row.path)
        case .copyName: copy(row.name)
        case .copyRelative: copy(row.path)
        case .copyAbsolute: copy(url.path)
        case .reveal: NSWorkspace.shared.activateFileViewerSelecting([url])
        case .independentWindow:
            guard !row.directory else { return }
            IndependentProjectFilesWindow.open(project: project)
        case .open:
            NSWorkspace.shared.open(url, configuration: .init()) { _, error in
                if let error { DispatchQueue.main.async { fileActionError = error.localizedDescription } }
            }
        }
    }

    private func formatFile(at path: String) {
        guard !readOnly else { return }
        navigate {
            browser.showingDiff = false
            let root = project
            browser.select(path, root: root)
            Task {
                do {
                    let source = try await Task.detached(priority: .userInitiated) {
                        try FileBrowserIO.text(root, path)
                    }.value
                    let formatted = try await Task.detached(priority: .userInitiated) {
                        try FileFormatter.format(source, path: path)
                    }.value
                    guard root == project, browser.selection == path else { return }
                    browser.preview = source
                    browser.original = source
                    browser.draft = formatted
                    browser.error = nil
                    browser.saveError = nil
                } catch {
                    guard root == project else { return }
                    fileActionError = error.localizedDescription
                }
            }
        }
    }

    private func formatCurrent() {
        guard !readOnly else { return }
        guard let path, !browser.reading, browser.error == nil else { return }
        if let draft = browser.draft {
            Task {
                do {
                    let formatted = try await Task.detached(priority: .userInitiated) {
                        try FileFormatter.format(draft, path: path)
                    }.value
                    guard browser.selection == path else { return }
                    browser.draft = formatted
                } catch {
                    fileActionError = error.localizedDescription
                }
            }
        } else {
            formatFile(at: path)
        }
    }

    private func fileText(_ text: String, path: String, mode: FileDocumentMode, lines: [FileCodeLine]? = nil) -> some View {
        FileDocumentView(text: text, path: path, mode: mode, lines: lines, typography: typography, size: fileSize,
                         wrap: mode == .diff ? false : wrap, tabSize: tabSize, theme: theme,
                         editable: !readOnly && mode == .editor && !browser.saving,
                         isTabActive: isTabActive, position: browser.documentPosition, linkFocus: browser.linkFocus,
                         lineAnnotations: mode == .source && browser.gitLensEnabled && gitLensBlameEnabled ? browser.gitLens?.lines : nil,
                         onFind: { openEditorFind() }, findMatch: activeFindMatch,
                         onRenderedText: { rendered in
                             editorFindText = rendered
                             editorFindIndex = 0
                             applyEditorFindSelection()
                         },
                         onBlameClick: nil,
                         onEdit: { browser.draft = $0 }, onReference: { range in
            if let onReferenceRange { onReferenceRange(path, range.lowerBound, range.upperBound) }
            else { onReference(path) }
        }).id(path)
    }

    private var editorFindRanges: [NSRange] {
        guard !editorFindQuery.isEmpty, !showChanges else { return [] }
        let source = editorFindText
        let literal = editorFindRegex ? editorFindQuery : NSRegularExpression.escapedPattern(for: editorFindQuery)
        let pattern = editorFindWholeWord ? "(?<![\\p{L}\\p{N}_])(?:" + literal + ")(?![\\p{L}\\p{N}_])" : literal
        guard let expression = try? NSRegularExpression(pattern: pattern,
            options: editorFindCaseSensitive ? [] : [.caseInsensitive]) else { return [] }
        return expression.matches(in: source, range: NSRange(location: 0, length: source.utf16.count)).map(\.range)
    }

    private func openEditorFind() {
        editorFindVisible = true
        searchFieldFocused = false
        editorFindFocused = false
        DispatchQueue.main.async { editorFindFocused = true }
    }

    private var editorFindPanel: some View {
        VStack(spacing: 5) {
            HStack(spacing: 4) {
                TextField("查找", text: $editorFindQuery).textFieldStyle(.plain).frame(width: 150)
                    .focused($editorFindFocused)
                    .onSubmit { stepEditorFind(1) }
                Toggle("Aa", isOn: $editorFindCaseSensitive).toggleStyle(.button).help("区分大小写")
                Toggle("ab", isOn: $editorFindWholeWord).toggleStyle(.button).help("全词匹配")
                Toggle(".*", isOn: $editorFindRegex).toggleStyle(.button).help("正则表达式")
                Text(editorFindRanges.isEmpty ? "0/0" : "\(min(editorFindIndex + 1, editorFindRanges.count))/\(editorFindRanges.count)")
                    .font(.system(size: 10, design: .monospaced)).foregroundStyle(fileMuted).frame(minWidth: 36)
                Button { stepEditorFind(-1) } label: { Image(systemName: "chevron.up") }.help("上一个")
                Button { stepEditorFind(1) } label: { Image(systemName: "chevron.down") }.help("下一个")
                Button { editorFindVisible = false; activeFindMatch = nil } label: { Image(systemName: "xmark") }.help("关闭查找")
            }
            if editorFindRegex && !editorFindQuery.isEmpty && (try? NSRegularExpression(pattern: editorFindQuery)) == nil {
                Text("正则表达式无效").font(.system(size: 10)).foregroundStyle(palette.pink)
            }
        }.padding(8).background(OneStyle.sidebar(theme), in: RoundedRectangle(cornerRadius: 9))
            .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(palette.blue.opacity(0.45)))
            .shadow(color: .black.opacity(0.3), radius: 12, y: 5)
            .onChange(of: editorFindQuery) { _ in editorFindIndex = 0; applyEditorFindSelection() }
            .onChange(of: editorFindCaseSensitive) { _ in editorFindIndex = 0; applyEditorFindSelection() }
            .onChange(of: editorFindWholeWord) { _ in editorFindIndex = 0; applyEditorFindSelection() }
            .onChange(of: editorFindRegex) { _ in editorFindIndex = 0; applyEditorFindSelection() }
            .onExitCommand { editorFindVisible = false; editorFindFocused = false; activeFindMatch = nil }
            .onAppear { DispatchQueue.main.async { editorFindFocused = true } }
    }

    private func stepEditorFind(_ delta: Int) {
        let count = editorFindRanges.count
        guard count > 0 else { return }
        editorFindIndex = (editorFindIndex + delta + count) % count
        applyEditorFindSelection()
    }

    private func applyEditorFindSelection() {
        activeFindMatch = editorFindVisible && editorFindRanges.indices.contains(editorFindIndex) ? editorFindRanges[editorFindIndex] : nil
    }

    @ViewBuilder private var preview: some View {
        if let draft = browser.draft, let path = browser.selection {
            fileText(draft, path: path, mode: .editor).padding(14)
                .overlay(alignment: .topLeading) {
                    if let saveError = browser.saveError {
                        Text(saveError).font(.caption).foregroundColor(.orange).padding(8).allowsHitTesting(false)
                    }
                }
        } else if showChanges {
            if let error = changes.error { Text(error).foregroundColor(fileMuted).padding() }
            else if changes.selected == nil { hint("没有可预览的改动") }
            else if changes.loadingDiff { ProgressView().controlSize(.small) }
            else if changes.diff.isEmpty { hint("没有文本差异") }
            else if let path = changes.selected?.path { fileText(changes.diff, path: path, mode: .diff) }
        } else if browser.selection == nil { hint("选择文件以预览") }
        else if browser.reading { ProgressView().controlSize(.small) }
        else if let error = browser.error { Text(error).foregroundColor(fileMuted).padding() }
        else if let image = browser.image {
            Image(image, scale: 1, orientation: .up, label: Text(verbatim: "图片预览 " + (path ?? "")))
                .resizable().interpolation(.high).scaledToFit().padding(12)
        }
        else if let path = browser.selection {
            fileText(browser.preview, path: path, mode: markdown && !browser.markdownSource ? .markdown : .source, lines: browser.code)
        }
    }
    private func hint(_ label: String) -> some View {
        Text(label).font(.system(size: 12)).foregroundColor(fileMuted)
    }
}

private enum GitLensSheetRoute: Identifiable {
    case history(String), graph, compare(String)
    var id: String {
        switch self { case .history(let path): return "history:\(path)"; case .graph: return "graph"; case .compare(let hash): return "compare:\(hash)" }
    }
}

private struct GitLensCompareSheet: View {
    let project: URL
    let base: String
    @State private var target = "HEAD"
    @State private var diff = ""
    @State private var error: String?
    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text("提交比较").font(.headline)
                Text(base.prefix(7)).font(.system(.caption, design: .monospaced))
                Image(systemName: "arrow.left.arrow.right")
                TextField("目标提交或 HEAD", text: $target).textFieldStyle(.roundedBorder).frame(width: 220)
                Button("比较") { Task { await compare() } }.keyboardShortcut(.defaultAction)
                Spacer()
            }.padding(12)
            Divider()
            if let error { Text(error).foregroundStyle(.red).padding() }
            ScrollView { Text(diff.isEmpty ? "输入目标提交后开始比较。" : diff).font(.system(size: 11, design: .monospaced)).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading).padding(14) }
        }.task { await compare() }
    }
    private func compare() async {
        do { diff = try await GitChanges.compare(base, target, in: project); error = nil }
        catch { self.error = error.localizedDescription }
    }
}

private struct GitLensHistorySheet: View {
    let project: URL
    let path: String
    @State private var rows: [GitCommit] = []
    @State private var selected: GitCommit.ID?
    @State private var detail = ""
    @State private var snapshot = ""
    @State private var loading = true
    var body: some View {
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 8) {
                Text("文件提交历史").font(.headline).padding(.horizontal, 12).padding(.top, 12)
                Text(path).font(.system(size: 10, design: .monospaced)).foregroundStyle(.secondary).lineLimit(1).padding(.horizontal, 12)
                List(rows, selection: $selected) { row in
                    VStack(alignment: .leading, spacing: 4) {
                        Text(row.subject).lineLimit(2)
                        Text("\(row.author) · \(row.date) · \(row.hash.prefix(7))").font(.caption).foregroundStyle(.secondary)
                    }.tag(row.id)
                }.frame(minWidth: 280)
            }
            Divider()
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text(rows.first(where: { $0.id == selected })?.subject ?? "提交详情").font(.headline).lineLimit(1)
                    Spacer()
                    if let selected { Button("复制 SHA") { NSPasteboard.general.clearContents(); NSPasteboard.general.setString(selected, forType: .string) } }
                    Button("比较此版本") { if let selected { NotificationCenter.default.post(name: .gitLensCompare, object: selected) } }
                }.padding(12)
                Picker("显示", selection: $showSnapshot) {
                    Text("提交详情与 Diff").tag(false)
                    Text("文件历史版本").tag(true)
                }.pickerStyle(.segmented).padding(.horizontal, 12)
                ScrollView { Text(showSnapshot ? snapshot : detail).font(.system(size: 11, design: .monospaced)).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading).padding(14) }
            }
        }
        .task { await load() }
        .onChange(of: selected) { hash in if let hash { Task { await inspect(hash) } } }
    }
    @State private var showSnapshot = false
    private func load() async {
        defer { loading = false }
        rows = (try? await GitChanges.fileHistory(path, in: project)) ?? []
        if let first = rows.first { selected = first.id; await inspect(first.id) }
    }
    private func inspect(_ hash: String) async {
        async let commit = GitChanges.commit(hash, in: project)
        async let file = GitChanges.snapshot(hash, path: path, in: project)
        detail = (try? await commit) ?? "无法读取提交详情。"
        snapshot = (try? await file) ?? "该提交没有此文件的快照。"
    }
}

extension Notification.Name { static let gitLensCompare = Notification.Name("nullwave.gitLens.compare") }


private struct GitGraphTrack: View {
    let row: GitGraphLayout.Row
    private let colors: [Color] = [.teal, .blue, .purple, .orange, .pink, .green]
    var body: some View {
        Canvas { context, size in
            let middle = size.height / 2
            func x(_ lane: Int) -> CGFloat { 8 + CGFloat(lane) * 14 }
            func edge(_ edge: GitGraphLayout.Edge, top: Bool) {
                let start = CGPoint(x: x(edge.from), y: top ? 0 : middle)
                let end = CGPoint(x: x(edge.to), y: top ? middle : size.height)
                var path = Path()
                path.move(to: start)
                path.addCurve(to: end, control1: CGPoint(x: start.x, y: start.y + (end.y - start.y) * 0.65),
                              control2: CGPoint(x: end.x, y: end.y - (end.y - start.y) * 0.65))
                context.stroke(path, with: .color(colors[edge.color % colors.count]),
                               style: StrokeStyle(lineWidth: 2, lineCap: .butt))
            }
            for line in row.incoming { edge(line, top: true) }
            for line in row.outgoing { edge(line, top: false) }
            let node = Path(ellipseIn: CGRect(x: x(row.lane) - 4, y: middle - 4, width: 8, height: 8))
            context.fill(node, with: .color(colors[row.color % colors.count]))
            context.stroke(node, with: .color(.primary.opacity(0.65)), lineWidth: 1)
        }.accessibilityHidden(true)
    }
}

private struct GitLensGraphSheet: View {
    let project: URL
    @State private var commits: [GitCommit] = []
    @State private var selectedHash: String?
    @State private var files: [ChangedFile] = []
    @State private var selectedFile: ChangedFile?
    @State private var diff = ""
    @State private var query = ""
    @State private var error: String?
    @State private var leftWidth: CGFloat = 260
    @State private var middleWidth: CGFloat = 250
    private var selectedCommit: GitCommit? { commits.first { $0.hash == selectedHash } }
    private var topology: GitGraphLayout { GitGraphLayout(commits: commits.map { ($0.hash, $0.parents) }) }
    private func matches(_ commit: GitCommit) -> Bool {
        query.isEmpty || "\(commit.subject) \(commit.author) \(commit.hash) \(commit.refs)".localizedCaseInsensitiveContains(query)
    }
    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Image(systemName: "point.3.connected.trianglepath.dotted").foregroundStyle(.green)
                Text("GitLens · 提交图").font(.headline)
                Text(project.lastPathComponent).foregroundStyle(.secondary)
                Spacer()
                TextField("搜索提交、作者或 SHA", text: $query).textFieldStyle(.roundedBorder).frame(width: 250)
                Button { Task { await load() } } label: { Image(systemName: "arrow.clockwise") }.help("刷新")
            }.padding(12)
            Divider()
            GeometryReader { geometry in
                HStack(spacing: 0) {
                ScrollView {
                    let graph = topology
                    LazyVStack(spacing: 0) {
                        ForEach(Array(commits.enumerated()), id: \.element.hash) { index, commit in
                            Button { select(commit) } label: {
                                HStack(spacing: 8) {
                                    GitGraphTrack(row: graph.rows[index])
                                        .frame(width: CGFloat(graph.rows.map(\.width).max() ?? 1) * 14 + 8, height: 52)
                                    VStack(alignment: .leading, spacing: 3) {
                                        Text(commit.subject).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                                        HStack(spacing: 4) {
                                            Text(commit.author).lineLimit(1); Text(commit.date).lineLimit(1)
                                            if !commit.refs.isEmpty { Text(commit.refs).foregroundStyle(.green).lineLimit(1) }
                                            Spacer(minLength: 2); Text(commit.hash.prefix(7)).monospaced()
                                        }.font(.caption2).foregroundStyle(.secondary)
                                    }
                                }.padding(.horizontal, 7).frame(height: 52)
                                    .opacity(matches(commit) ? 1 : 0.3)
                                    .contentShape(Rectangle())
                                    .background(selectedHash == commit.hash ? Color.accentColor.opacity(0.24) : .clear, in: RoundedRectangle(cornerRadius: 5))
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("\(commit.subject), \(commit.author), \(commit.hash.prefix(7))")
                        }
                    }.padding(5)
                }.frame(width: leftWidth)
                    .overlay(ResizeHandle { delta in leftWidth = min(max(220, leftWidth + delta), max(220, geometry.size.width - middleWidth - 360)) }, alignment: .trailing)
                VStack(alignment: .leading, spacing: 0) {
                    if let commit = selectedCommit {
                        HStack {
                            VStack(alignment: .leading, spacing: 3) {
                                Text(commit.subject).font(.headline).lineLimit(1)
                                Text("\(commit.author) · \(commit.date) · \(commit.hash)").font(.caption).foregroundStyle(.secondary)
                            }
                            Spacer()
                            Button("复制 SHA") { NSPasteboard.general.clearContents(); NSPasteboard.general.setString(commit.hash, forType: .string) }
                            if UserDefaults.standard.bool(forKey: "nullwave.plugin.gitLens.compare") {
                                Button("比较此提交") { NotificationCenter.default.post(name: .gitLensCompare, object: commit.hash) }
                            }
                        }.padding(12)
                        Divider()
                        HStack(spacing: 0) {
                            ScrollView {
                                LazyVStack(spacing: 0) {
                                    ForEach(files) { file in
                                        Button { select(file) } label: {
                                            HStack(spacing: 8) {
                                                Text(file.status).foregroundStyle(.orange).frame(width: 15)
                                                Text(file.path).lineLimit(1).truncationMode(.middle).frame(maxWidth: .infinity, alignment: .leading)
                                            }
                                            .font(.system(size: 12))
                                            .padding(.horizontal, 9).frame(height: 32)
                                            .contentShape(Rectangle())
                                            .background(selectedFile?.id == file.id ? Color.accentColor.opacity(0.20) : .clear)
                                        }
                                        .buttonStyle(.plain)
                                        .overlay(alignment: .bottom) { Rectangle().fill(Color.secondary.opacity(0.16)).frame(height: 1) }
                                    }
                                }
                            }.frame(width: middleWidth)
                            Divider()
                            ScrollView { DiffCodeView(text: diff.isEmpty ? "选择一个文件查看此提交的差异" : diff).padding(12) }
                        }
                    } else if let error { Text(error).foregroundStyle(.red).padding() }
                    else { VStack(spacing: 8) { Image(systemName: "point.3.connected.trianglepath.dotted").font(.system(size: 24)); Text("选择一条提交") }.foregroundStyle(.secondary).frame(maxWidth: .infinity, maxHeight: .infinity) }
                }.frame(width: max(1, geometry.size.width - leftWidth))
                    .overlay(ResizeHandle { delta in middleWidth = min(max(180, middleWidth + delta), geometry.size.width - leftWidth - 300) }, alignment: .leading)
                }
            }
        }
        .background(WindowDragHandle(), alignment: .top)
        .task { await load() }
    }
    private func load() async {
        do {
            commits = try await GitChanges.graph(in: project)
            if selectedHash == nil, let first = commits.first { select(first) }
            error = nil
        } catch { self.error = error.localizedDescription }
    }
    private func select(_ commit: GitCommit) {
        selectedHash = commit.hash
        selectedFile = nil
        files = []
        diff = "正在读取提交…"
        Task { await inspect(commit.hash) }
    }
    private func select(_ file: ChangedFile) {
        selectedFile = file
        diff = "正在读取差异…"
        guard let selectedHash else { return }
        Task { await inspectFile(selectedHash, file: file) }
    }
    private func inspect(_ hash: String) async {
        do {
            let loadedFiles = try await GitChanges.commitFiles(hash, in: project)
            guard selectedHash == hash else { return }
            files = loadedFiles
            if let first = loadedFiles.first {
                selectedFile = first
                diff = try await GitChanges.commit(hash, path: first.path, in: project)
            } else {
                selectedFile = nil
                diff = try await GitChanges.commit(hash, in: project)
            }
        } catch {
            guard selectedHash == hash else { return }
            diff = error.localizedDescription
        }
    }
    private func inspectFile(_ hash: String, file: ChangedFile) async {
        do {
            let result = try await GitChanges.commit(hash, path: file.path, in: project)
            guard selectedHash == hash, selectedFile?.id == file.id else { return }
            diff = result
        } catch {
            guard selectedHash == hash, selectedFile?.id == file.id else { return }
            diff = error.localizedDescription
        }
    }
}

private struct FilePressStyle: ButtonStyle {
    let tint: Color
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(configuration.isPressed ? tint.opacity(0.16) : .clear, in: RoundedRectangle(cornerRadius: 4))
            .opacity(configuration.isPressed ? 0.80 : 1)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.09), value: configuration.isPressed)
    }
}

private struct ResizeHandle: View {
    let onDrag: (CGFloat) -> Void
    @State private var last: CGFloat = 0
    var body: some View {
        Rectangle().fill(Color.clear).frame(width: 8).contentShape(Rectangle())
            .overlay(Rectangle().fill(Color.secondary.opacity(0.28)).frame(width: 1))
            .gesture(DragGesture(minimumDistance: 1).onChanged { value in
                onDrag(value.translation.width - last); last = value.translation.width
            }.onEnded { _ in last = 0 })
            .onHover { inside in if inside { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() } }
    }
}

private struct DiffCodeView: View {
    let text: String
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(text.split(separator: "\n", omittingEmptySubsequences: false).enumerated()), id: \.offset) { _, line in
                Text(String(line)).font(.system(size: 10, design: .monospaced))
                    .foregroundStyle(line.first == "+" ? Color.green : line.first == "-" ? Color.red : line.hasPrefix("@@") ? Color.cyan : Color.primary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.vertical, 1)
                    .background(line.first == "+" ? Color.green.opacity(0.10) : line.first == "-" ? Color.red.opacity(0.10) : .clear)
            }
        }.textSelection(.enabled)
    }
}

private struct WindowDragHandle: NSViewRepresentable {
    func makeNSView(context: Context) -> DragView { DragView() }
    func updateNSView(_ nsView: DragView, context: Context) {}
    final class DragView: NSView {
        override func mouseDown(with event: NSEvent) {
            window?.performDrag(with: event)
        }
        override var mouseDownCanMoveWindow: Bool { true }
    }
}
