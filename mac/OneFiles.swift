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
    var id: String { path }
    var depth: Int { path.split(separator: "/").count - 1 }
}

private enum FileBrowserIO {
    static let maxBytes = 1024 * 1024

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
                                     regular: (info.st_mode & S_IFMT) == S_IFREG))
        }
        return entries.sorted {
            if $0.directory != $1.directory { return $0.directory }
            return $0.name.localizedStandardCompare($1.name) == .orderedAscending
        }
    }

    // Walk each component through a directory descriptor. O_NOFOLLOW also protects against a
    // file or ancestor being replaced by a symlink between selection and preview.
    static func text(_ root: URL, _ relative: String) throws -> String {
        let fd = try descriptor(root, relative, directory: false)
        defer { close(fd) }
        var info = stat()
        guard fstat(fd, &info) == 0, (info.st_mode & S_IFMT) == S_IFREG else {
            throw issue("Preview is available for regular files.")
        }
        guard info.st_size <= maxBytes else { throw issue("This file exceeds the 1 MB preview limit.") }
        let data = try FileHandle(fileDescriptor: fd, closeOnDealloc: false).read(upToCount: maxBytes + 1) ?? Data()
        guard data.count <= maxBytes else { throw issue("This file exceeds the 1 MB preview limit.") }
        guard !data.contains(0), let text = String(data: data, encoding: .utf8) else {
            throw issue("Binary file · text preview unavailable")
        }
        return text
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
    @Published fileprivate var pendingLink: TranscriptFileRequest?
    var original = ""
    var selectedDiffID: ChangedFile.ID?
    private(set) var root: URL?
    private var children: [String: [FileEntry]] = [:]
    private var previewCache: [String: (source: String, code: [FileCodeLine])] = [:]
    private var loading: Set<String> = []
    private var generation = UUID()
    private var selectionRevision = UUID()

    func requestOpen(_ link: TranscriptFileLink) {
        pendingLink = TranscriptFileRequest(link: link)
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
        generation = UUID()
        loading = []
        previewCache.removeAll(keepingCapacity: true)
        treeError = nil
        if !preserve {
            children = [:]; rows = []; expanded = []; selection = nil
            reading = false; error = nil; preview = ""; code = []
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
        guard reload || !(selection == path && reading) else { return }
        if selection == path, let cached = previewCache[path] {
            reading = false
            error = nil
            preview = cached.source
            code = cached.code
            return
        }
        if selection != path || (preview.isEmpty && code.isEmpty) {
            preview = ""
            error = nil
            reading = true
            code = []
        }
        selection = path
        selectionRevision = UUID()
        let revision = selectionRevision
        let dataset = generation
        Task {
            let result = await Task.detached(priority: .userInitiated) { Result {
                let text = try FileBrowserIO.text(root, path)
                return (text, FileSourceSyntax.lines(for: text, path: path))
            } }.value
            guard revision == selectionRevision, dataset == generation else { return }
            reading = false
            switch result {
            case .success(let document):
                error = nil
                preview = document.0
                code = document.1
                previewCache[path] = (document.0, document.1)
            case .failure(let problem): error = problem.localizedDescription
            }
        }
    }
}

private let fileMuted = Color(white: 0.56)

struct OneFiles: View {
    let project: URL
    @ObservedObject var changes: GitChanges
    let onClose: () -> Void
    let onReference: (String) -> Void
    let onReferenceRange: ((String, Int, Int) -> Void)?
    @AppStorage("oneTheme") private var theme = "Phosphor"
    @OneTypographyPreference private var typography
    @StateObject private var browser: FileBrowserState
    private let referenceTarget: String
    private let showsTree: Bool
    @State private var linkedDirectory = false
    @State private var linkedPath: String?
    @State private var linkFocus: TranscriptFileRequest?
    @State private var linkError: String?
    @AppStorage("nullwave.indexZoomPercent") private var indexZoom = 100
    @AppStorage("nullwave.fileTreeWidth") private var desiredTreeWidth = 211.0
    @State private var copied = false
    @State private var copyFeedback: Task<Void, Never>?
    @State private var markdownSource = false
    @State private var rootOpen = true
    @State private var filesOpen = true
    @State private var branch: String?
    @State private var includeHidden = false
    @AppStorage("nullwave.fileWordWrap") private var wrap = true
    @AppStorage("nullwave.editorTabSize") private var tabSize = 4
    @AppStorage("nullwave.filePreviewZoom") private var zoom = 100
    @State private var gitOpen = false
    @State private var pendingAction: (() -> Void)?
    @State private var askDiscard = false
    @State private var refreshBranch = 0
    @State private var menuTarget: FileEntry?
    @State private var menuPoint: CGPoint = .zero
    @State private var hoveredPath: String?
    @State private var quickLookURL: URL?
    @State private var fileActionError: String?
    @FocusState private var focusedFilePath: String?
    @State private var editorSelection: NSRange?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var fileSize: CGFloat { typography.pointSize * CGFloat(zoom) / 100 }
    private var treeScale: CGFloat { CGFloat(min(130, max(85, indexZoom))) / 100 }
    private var treeSize: CGFloat { typography.pointSize * 0.78 * treeScale }
    private var treeHeight: CGFloat { max(27 * treeScale, typography.lineHeight(size: treeSize) + 9 * treeScale) }

    private var palette: FileSyntaxPalette { FileSyntaxPalette(theme) }
    private var fileMuted: Color { palette.muted }

    @MainActor init(project: URL, changes: GitChanges, browser: FileBrowserState? = nil, referenceTarget: String = "Codex", showsTree: Bool = true,
                    onClose: @escaping () -> Void, onReference: @escaping (String) -> Void,
                    onReferenceRange: ((String, Int, Int) -> Void)? = nil) {
        _browser = StateObject(wrappedValue: browser ?? FileBrowserState())
        self.project = project
        self.changes = changes
        self.referenceTarget = referenceTarget
        self.showsTree = showsTree
        self.onClose = onClose
        self.onReference = onReference
        self.onReferenceRange = onReferenceRange
    }

    private var showChanges: Bool { browser.showingDiff }
    private var path: String? { showChanges && browser.draft == nil ? changes.selected?.path : browser.selection }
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
                if showsTree || linkedDirectory {
                    VStack(spacing: 0) {
                        filesHeader
                        index(height: box.size.height - 44)
                    }.frame(width: treeWidth)
                        .background(OneStyle.sidebar(theme), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                    StationColumnDivider(width: $desiredTreeWidth, visibleWidth: treeWidth, limits: minimum...maximum,
                                         defaultWidth: 211, label: "文件目录宽度")
                }
                document(width: max(1, box.size.width - (showsTree || linkedDirectory ? treeWidth + 8 : 0)))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(OneStyle.background(theme), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
            }
            .overlay {
                if let menuTarget {
                    OneFileMenu(point: menuPoint, directory: menuTarget.directory, theme: theme,
                                choose: { perform($0, on: menuTarget) }, close: { self.menuTarget = nil })
                        .id(menuTarget.path)
                }
            }
        }
        .coordinateSpace(name: "fileBrowser")
        .foregroundColor(palette.text)
        .quickLookPreview($quickLookURL)
        .alert("文件操作失败", isPresented: Binding(get: { fileActionError != nil }, set: { if !$0 { fileActionError = nil } })) {
            Button("好") { fileActionError = nil }
        } message: { Text(fileActionError ?? "") }
        .background(OneStyle.background(theme))
        .preferredColorScheme(.dark)
        .onAppear { activate() }
        .onChange(of: project) { _ in activate() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            refresh()
        }
        .onChange(of: path) { current in
            if linkedPath != current { linkedPath = nil; linkFocus = nil }
            markdownSource = linkFocus?.link.location != nil
            copied = false
            editorSelection = nil
        }
        .task(id: browser.pendingLink?.id) {
            if let request = browser.pendingLink { await openReference(request) }
        }
        .onChange(of: browser.saving) { saving in
            if !saving, let request = browser.pendingLink { browser.requestOpen(request.link) }
        }
        .onChange(of: browser.draft != nil) { editing in if !editing { editorSelection = nil } }
        .onDisappear { copyFeedback?.cancel() }
        .task(id: project) {
            let monitor = ProjectFileEvents(project)
            branch = await branchName(at: project)
            for await _ in monitor.updates {
                guard !Task.isCancelled else { break }
                if NSApp.isActive { refresh() }
            }
            withExtendedLifetime(monitor) {}
        }
        .onChange(of: refreshBranch) { _ in Task { let root = project; let updated = await branchName(at: root); if root == project { branch = updated } } }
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
                filesOpen = true
                gitOpen = false
                browser.showingDiff = false
                linkedDirectory = directory
                if path.split(separator: "/").contains(where: { $0.hasPrefix(".") }) { includeHidden = true }
                linkedPath = path
                linkFocus = request
                markdownSource = request.link.location != nil
                if directory { browse(path) }
                else if browser.draft == nil { browser.revealFile(path, root: root) }
            }
            if !directory, browser.selection == path, browser.draft != nil { open() }
            else { navigate(open) }
        }
    }

    private func activate() {
        if browser.root != project {
            browser.browse("", root: project)
        } else { browser.refresh(project, preserve: true) }
        changes.refresh(project, selectFirst: false, preferredID: browser.showingDiff ? browser.selectedDiffID : nil)
    }

    private var filesHeader: some View {
        HStack(spacing: 7) {
            Button {
                navigate {
                    filesOpen = true
                    gitOpen = false
                    browser.showingDiff = false
                }
            } label: {
                sectionTab(icon: "folder", count: browser.rows.count, active: !showChanges)
            }.buttonStyle(.plain).accessibilityLabel("项目文件").help("项目文件")
            Button {
                navigate {
                    filesOpen = false
                    gitOpen = true
                    browser.showingDiff = true
                }
            } label: {
                sectionTab(icon: "arrow.triangle.branch", count: nil, active: showChanges)
            }.buttonStyle(.plain).accessibilityLabel("Git 改动").help("Git 改动")
            Spacer(minLength: 0)
            HStack(spacing: 2) {
                tool(includeHidden ? "eye.fill" : "eye", "显示或隐藏点文件") { includeHidden.toggle() }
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
        let showFiles = filesOpen || !gitOpen
        let showGit = gitOpen
        let available = max(34, height - 8)
        let rowsHeight = min(max(40, height * 0.32), CGFloat(max(1, changes.files.count)) * (25 * treeScale + 1) + 13)
        let gitHeight = showFiles && showGit ? min(max(84, height * 0.34), rowsHeight + 42) : available
        let filesHeight = showFiles && showGit ? max(34, height - gitHeight - 8) : available
        return VStack(alignment: .leading, spacing: 8) {
            if showFiles {
                VStack(alignment: .leading, spacing: 0) {
                    fileSectionHeader
                    if rootOpen {
                        ScrollView {
                            LazyVStack(alignment: .leading, spacing: 1) {
                                ForEach(visibleRows) { row in fileRow(row) }
                                if let error = browser.treeError { Text(error).foregroundColor(fileMuted).padding(10) }
                                else if browser.rows.isEmpty { Text("目录为空").font(.system(size: 11)).foregroundStyle(fileMuted).padding(12) }
                            }.font(typography.font(size: treeSize))
                        }
                    }
                }.padding(7).frame(height: filesHeight, alignment: .topLeading)
                    .background(OneStyle.sidebar(theme), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(palette.muted.opacity(0.18)))
            }
            if showGit {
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
                }.padding(7).frame(height: gitHeight, alignment: .topLeading)
                    .background(OneStyle.sidebar(theme), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(palette.muted.opacity(0.18)))
            }
        }
        .padding(.horizontal, 7)
        .padding(.vertical, 6)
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
        }.padding(.horizontal, 5).frame(height: 28).contentShape(Rectangle())
    }

    private var gitSectionHeader: some View {
        Button {
            gitOpen = false
            filesOpen = true
            browser.showingDiff = false
        } label: {
            HStack(spacing: 7) {
                Image(systemName: "chevron.left").font(.system(size: 8))
                Image(systemName: "arrow.triangle.branch").font(.system(size: 12)).foregroundStyle(palette.yellow)
                Text("Git 改动").font(.system(size: 11, weight: .semibold))
                Spacer()
                Text(changes.loading ? "…" : String(changes.files.count)).font(NWInk.mono(10)).foregroundStyle(fileMuted)
            }.padding(.horizontal, 5).frame(height: 28).contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityLabel("Git 改动")
    }

    private func changeRow(_ file: ChangedFile) -> some View {
        Button {
            navigate {
                browser.showingDiff = true
                browser.select(file.path, root: project)
                browser.selectedDiffID = file.id
                changes.select(file, in: project)
            }
        } label: {
            HStack(spacing: 8) {
                let status = file.status.trimmingCharacters(in: .whitespaces)
                Text(status == "??" ? "U" : status).font(NWInk.mono(10, .bold))
                    .foregroundStyle(status.contains("D") ? palette.pink : status.contains("?") ? palette.green : palette.yellow)
                    .frame(width: 17)
                Text(verbatim: file.path).lineLimit(1).truncationMode(.middle)
                    .font(typography.font(size: treeSize))
                Spacer(minLength: 0)
            }.padding(.horizontal, 8).frame(height: 25 * treeScale).contentShape(Rectangle())
                .background(browser.showingDiff && file.id == changes.selected?.id ? NWInk.raised : .clear, in: RoundedRectangle(cornerRadius: 6))
        }.buttonStyle(FilePressStyle(tint: palette.yellow)).padding(.horizontal, 6).help(file.path).accessibilityLabel("查看改动 " + file.path)
    }

    private func document(width: CGFloat) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            let singleLine = width >= 790
            HStack(spacing: 7) {
                Image(systemName: showChanges ? "plus.forwardslash.minus" : FileSourceSyntax.icon(for: path ?? "", directory: false, link: false, palette: palette).0)
                    .font(.system(size: 12)).foregroundStyle(showChanges ? palette.yellow : palette.blue)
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
                tool("xmark", "关闭文件窗口", onClose)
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
        }
    }

    @ViewBuilder private func editingControls(compact: Bool) -> some View {
        if browser.draft != nil {
            fileButton(browser.saving ? "保存中" : "保存", icon: "checkmark", compact: compact,
                       accent: palette.green, action: save)
                .keyboardShortcut("s", modifiers: .command).disabled(browser.saving)
            fileButton("退出编辑", icon: "arrow.uturn.backward", compact: compact) { navigate {} }
                .disabled(browser.saving)
        } else {
            fileButton("编辑文件", icon: "pencil", compact: compact) {
                browser.original = browser.preview
                browser.draft = browser.original
            }.disabled(path == nil || path != browser.selection || browser.reading || browser.error != nil)
        }
        fileButton("格式化文件", icon: "wand.and.stars", compact: compact, accent: palette.green,
                   action: formatCurrent)
            .disabled(path == nil || browser.reading || browser.error != nil || showChanges)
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
                Button(markdownSource ? "显示阅读视图" : "显示 Markdown 源码") { markdownSource.toggle() }
            }
            Button(wrap ? "关闭折行" : "开启折行") { wrap.toggle() }
            if let path { Button("复制项目相对路径") { copy(path) } }
        } label: { Image(systemName: "ellipsis.circle") }
        .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
        .accessibilityLabel("预览选项").help("预览选项")
    }

    private func navigate(_ action: @escaping () -> Void) {
        guard !browser.saving else { return }
        browser.pendingLink = nil
        linkError = nil
        if let draft = browser.draft, draft != browser.original { pendingAction = action; askDiscard = true }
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
                browser.refresh(root, preserve: true)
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
        refreshBranch += 1
        browser.refresh(project, preserve: true)
        changes.refresh(project, selectFirst: false, preferredID: browser.showingDiff ? browser.selectedDiffID : nil)
    }
    private func tool(_ icon: String, _ label: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: icon).frame(width: 20, height: 23).contentShape(Rectangle()) }
            .buttonStyle(.plain).font(.system(size: 11)).foregroundColor(fileMuted).help(label).accessibilityLabel(label)
    }
    private var visibleRows: [FileEntry] {
        guard rootOpen else { return [] }
        if includeHidden { return browser.rows }
        let skip = browser.scope.split(separator: "/").count
        return browser.rows.filter { !$0.path.split(separator: "/").dropFirst(skip).contains(where: { $0.first == "." }) }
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

    private func fileRow(_ row: FileEntry) -> some View {
        let selected = row.path == (menuTarget?.path ?? (!showChanges ? browser.selection : nil))
        let hovered = row.path == hoveredPath && menuTarget == nil
        let focused = focusedFilePath == row.path
        let showReference = hovered || focused
        let changed = hasChange(row)
        let depth = max(0, row.depth - browser.scope.split(separator: "/").count)
        let symbol = FileSourceSyntax.icon(for: row.name, directory: row.directory, link: row.link, palette: palette)
        return HStack(spacing: 0) {
            Button {
                if browser.selection == row.path, browser.draft != nil { return }
                if row.directory { browser.tap(row, root: project) }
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
                    Image(systemName: symbol.0).font(.system(size: 12 * treeScale, weight: .medium)).foregroundColor(symbol.1).frame(width: 14 * treeScale)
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
                .focused($focusedFilePath, equals: row.path)
            if !row.directory {
                Button { onReference(row.path) } label: {
                    Text("@").font(.system(size: 12, weight: .bold, design: .monospaced))
                        .foregroundColor(palette.blue).frame(width: 21, height: 20)
                        .background(palette.blue.opacity(0.14), in: RoundedRectangle(cornerRadius: 4))
                }.buttonStyle(FilePressStyle(tint: palette.blue)).help("将路径插入终端").accessibilityLabel("引用 " + row.name)
                    .opacity(showReference ? 1 : 0).allowsHitTesting(showReference).accessibilityHidden(!showReference)
                    .padding(.leading, 3)
            }
        }
        .padding(.trailing, 8)
        .background(selected ? palette.blue.opacity(0.12) : focused ? palette.blue.opacity(0.10) : hovered ? palette.blue.opacity(0.09) : .clear, in: RoundedRectangle(cornerRadius: 7))
        .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(selected ? palette.blue.opacity(0.42) : focused ? palette.blue.opacity(0.32) : hovered ? palette.blue.opacity(0.24) : .clear))
        .overlay(alignment: .leading) {
            if selected || focused || hovered { Capsule().fill(palette.blue.opacity(selected ? 1 : 0.7)).frame(width: 2, height: 16).padding(.leading, 3) }
        }
        .animation(reduceMotion ? nil : .easeOut(duration: 0.10), value: hovered || focused)
        .oneSecondaryAction("文件操作", in: "fileBrowser", hover: { inside in
            if inside { hoveredPath = row.path }
            else if hoveredPath == row.path { hoveredPath = nil }
        }) { point in
            menuPoint = point; menuTarget = row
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
        case .open:
            NSWorkspace.shared.open(url, configuration: .init()) { _, error in
                if let error { DispatchQueue.main.async { fileActionError = error.localizedDescription } }
            }
        }
    }

    private func formatFile(at path: String) {
        navigate {
            browser.showingDiff = false
            let root = project
            Task {
                do {
                    let source = try await Task.detached(priority: .userInitiated) {
                        try FileBrowserIO.text(root, path)
                    }.value
                    let formatted = try await Task.detached(priority: .userInitiated) {
                        try FileFormatter.format(source, path: path)
                    }.value
                    guard root == project else { return }
                    browser.selection = path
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

    private var editorLineRange: ClosedRange<Int>? {
        guard let selection = editorSelection, selection.length > 0, let draft = browser.draft else { return nil }
        let start = lineNumber(in: draft, utf16Offset: selection.location)
        let end = lineNumber(in: draft, utf16Offset: selection.location + selection.length - 1)
        return start...max(start, end)
    }

    private func lineNumber(in text: String, utf16Offset: Int) -> Int {
        let source = text as NSString
        let offset = min(max(0, utf16Offset), source.length)
        guard offset > 0 else { return 1 }
        let prefix = source.substring(with: NSRange(location: 0, length: offset))
        return prefix.reduce(into: 1) { count, character in
            if character == "\n" { count += 1 }
        }
    }

    @ViewBuilder private var preview: some View {
        if browser.draft != nil {
            ZStack(alignment: .topTrailing) {
                if let saveError = browser.saveError {
                    Text(saveError).font(.caption).foregroundColor(.orange)
                        .padding(8).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                        .zIndex(2)
                        .allowsHitTesting(false)
                }
                FileEditor(text: Binding(get: { browser.draft ?? "" }, set: { browser.draft = $0 }), typography: typography,
                           size: fileSize, wrap: wrap, tabSize: tabSize, textColor: NSColor(palette.text), path: browser.selection ?? "",
                           syntaxTheme: theme, editable: !browser.saving, linkFocus: linkFocus,
                           onSelectionChange: { selection in
                               editorSelection = selection.length > 0 ? selection : nil
                           })
                    .padding(14)
                if let path = browser.selection, let lines = editorLineRange {
                    HStack(spacing: 8) {
                        VStack(alignment: .leading, spacing: 1) {
                            Text((path as NSString).lastPathComponent)
                                .font(NWInk.mono(10, .semibold)).lineLimit(1)
                            Text(lines.lowerBound == lines.upperBound ? "L\(lines.lowerBound)" : "L\(lines.lowerBound)-L\(lines.upperBound)")
                                .font(NWInk.mono(9)).foregroundStyle(fileMuted)
                        }
                        Button {
                            if let onReferenceRange {
                                onReferenceRange(path, lines.lowerBound, lines.upperBound)
                            } else {
                                onReference(path)
                            }
                            editorSelection = nil
                        } label: {
                            Image(systemName: "at")
                                .font(.system(size: 12, weight: .bold))
                                .foregroundStyle(palette.blue)
                                .frame(width: 26, height: 24)
                                .background(palette.blue.opacity(0.14), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                        }
                        .buttonStyle(FilePressStyle(tint: palette.blue))
                        .help("引用选中行")
                        .accessibilityLabel("引用选中行")
                    }
                    .padding(.horizontal, 8).padding(.vertical, 6)
                    .background(OneStyle.sidebar(theme).opacity(0.96), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(palette.blue.opacity(0.35)))
                    .shadow(color: palette.blue.opacity(0.14), radius: 8, y: 3)
                    .padding(.top, 12).padding(.trailing, 14)
                    .transition(.scale(scale: 0.88, anchor: .topTrailing).combined(with: .opacity))
                }
            }
        } else if showChanges {
            if let error = changes.error { Text(error).foregroundColor(fileMuted).padding() }
            else if changes.selected == nil { hint("没有可预览的改动") }
            else if changes.loadingDiff { ProgressView().controlSize(.small) }
            else if changes.diff.isEmpty { hint("没有文本差异") }
            else { FileCodeView(lines: FileSourceSyntax.plainLines(changes.diff, diff: true), diff: true, wrap: wrap, size: fileSize, typography: typography, palette: palette) }
        } else if browser.selection == nil { hint("选择文件以预览") }
        else if browser.reading { ProgressView().controlSize(.small) }
        else if let error = browser.error { Text(error).foregroundColor(fileMuted).padding() }
        else if markdown && !markdownSource { MarkdownFilePreview(text: browser.preview, size: fileSize, wrap: wrap, typography: typography) }
        else { FileCodeView(lines: browser.code, diff: false, wrap: wrap, size: fileSize, typography: typography, palette: palette, linkFocus: linkFocus) }
    }
    private func hint(_ label: String) -> some View {
        Text(label).font(.system(size: 12)).foregroundColor(fileMuted)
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

private struct FileCodeView: View {
    let lines: [FileCodeLine]
    let diff: Bool
    let wrap: Bool
    let size: CGFloat
    let typography: TerminalTypography
    let palette: FileSyntaxPalette
    var linkFocus: TranscriptFileRequest? = nil
    var body: some View {
        let gutter = max(36, CGFloat(String(lines.count).count + 2) * size * 0.62)
        let rowHeight = typography.lineHeight(size: size)
        let gap = typography.lineSpacing(size: size)
        let location = linkFocus?.link.location
        let focusRow = location.map { min($0.line, lines.count) }
        let lastRow = location.map { min($0.endLine, lines.count) }
        GeometryReader { box in
            ScrollViewReader { scroll in
                ScrollView(wrap ? [.vertical] : [.horizontal, .vertical]) {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(lines.indices, id: \.self) { i in
                            HStack(alignment: .firstTextBaseline, spacing: 10) {
                                if !diff {
                                    Text("\(i + 1)").font(typography.font(size: size * 0.79))
                                        .foregroundColor(palette.muted.opacity(0.8)).frame(width: gutter, alignment: .trailing)
                                }
                                Text(lines[i].attributed(palette))
                                    .font(typography.font(size: size)).lineSpacing(gap).textSelection(.enabled)
                                    .fixedSize(horizontal: !wrap, vertical: true)
                                Spacer(minLength: 0)
                            }.padding(.horizontal, diff ? 12 : 0).frame(minWidth: box.size.width, minHeight: rowHeight, alignment: .leading)
                            .background {
                                if let focusRow, let lastRow, (focusRow...lastRow).contains(i + 1) {
                                    palette.blue.opacity(0.12)
                                }
                            }
                            .id(i)
                        }
                    }.padding(.vertical, 9)
                        .background(alignment: .leading) {
                            if !diff { Rectangle().fill(palette.muted.opacity(0.10)).frame(width: 1).padding(.leading, gutter + 5) }
                        }
                }
                .task(id: linkFocus?.id) {
                    if let focusRow, focusRow > 0 { scroll.scrollTo(focusRow - 1, anchor: .center) }
                }
            }
        }
    }
}

private struct MarkdownFilePreview: View {
    struct Block: Identifiable {
        var id: Int
        var heading: Int
        var quote: Bool
        var code: Bool
        var text: String
    }
    private let blocks: [Block]
    let size: CGFloat
    let wrap: Bool
    let typography: TerminalTypography

    init(text: String, size: CGFloat, wrap: Bool, typography: TerminalTypography) {
        self.size = size
        self.wrap = wrap
        self.typography = typography
        var blocks: [Block] = []
        var fence: String?
        var code: [String] = []
        var paragraph: [String] = []
        func add(_ value: String, level: Int = 0, quoted: Bool = false, pre: Bool = false) {
            blocks.append(Block(id: blocks.count, heading: level, quote: quoted, code: pre, text: value))
        }
        func flush() {
            if !paragraph.isEmpty { for line in paragraph { add(line) }; paragraph = [] }
        }
        for line in text.components(separatedBy: .newlines) {
            if let marker = fence {
                if line.hasPrefix(marker) { add(code.joined(separator: "\n"), pre: true); code = []; fence = nil }
                else { code.append(line) }
                continue
            }
            if line.hasPrefix("```") || line.hasPrefix("~~~") { flush(); fence = String(line.prefix(3)); continue }
            let heading = line.prefix(while: { $0 == "#" }).count
            if heading > 0 && heading <= 6 && line.dropFirst(heading).first == " " {
                flush(); add(String(line.dropFirst(heading + 1)), level: heading)
            } else if line.trimmingCharacters(in: .whitespaces).isEmpty { flush() }
            else if line.hasPrefix("> ") { flush(); add(String(line.dropFirst(2)), quoted: true) }
            else if line.hasPrefix("- ") || line.hasPrefix("* ") { flush(); add("•   " + line.dropFirst(2)) }
            else { paragraph.append(line) }
        }
        if fence != nil { add(code.joined(separator: "\n"), pre: true) }
        flush()
        self.blocks = blocks
    }

    var body: some View {
        ScrollView(wrap ? [.vertical] : [.vertical, .horizontal]) {
            LazyVStack(alignment: .leading, spacing: typography.lineSpacing(size: size) + size * 0.3) {
                ForEach(blocks) { block in
                    if block.code {
                        Text(verbatim: block.text).textSelection(.enabled).font(typography.font(size: size))
                            .lineSpacing(typography.lineSpacing(size: size))
                            .padding(10).frame(maxWidth: .infinity, alignment: .leading)
                            .background(Color.white.opacity(0.045), in: RoundedRectangle(cornerRadius: 4))
                    } else {
                        let textSize = size * (block.heading == 1 ? 1.86 : block.heading == 2 ? 1.40 : block.heading > 0 ? 1.13 : 1)
                        HStack(alignment: .top, spacing: 9) {
                            if block.quote { Rectangle().fill(fileMuted).frame(width: 2) }
                            Text((try? AttributedString(markdown: block.text, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(block.text))
                                .textSelection(.enabled)
                                .fixedSize(horizontal: !wrap, vertical: true)
                                .font(typography.font(size: textSize, weight: block.heading > 0 ? .semibold : .regular))
                                .lineSpacing(typography.lineSpacing(size: textSize))
                        }
                        if block.heading == 1 { Divider().padding(.bottom, 8) }
                    }
                }
            }.frame(maxWidth: .infinity, alignment: .leading).padding(32)
        }
    }
}

struct FileEditor: NSViewRepresentable {
    @Binding var text: String
    let typography: TerminalTypography
    let size: CGFloat
    let wrap: Bool
    let tabSize: Int
    let textColor: NSColor
    let path: String
    let syntaxTheme: String
    let editable: Bool
    var linkFocus: TranscriptFileRequest? = nil
    let onSelectionChange: (NSRange) -> Void

    final class Coordinator: NSObject, NSTextViewDelegate {
        var owner: FileEditor
        var appliedTypography: TerminalTypography?
        var appliedSize: CGFloat?
        var appliedColor: NSColor?
        var appliedWrap: Bool?
        var appliedTabSize: Int?
        var appliedHighlightedText: String?
        var appliedPath: String?
        var appliedSyntaxTheme: String?
        var appliedLinkFocus: UUID?

        init(_ owner: FileEditor) { self.owner = owner }

        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? NSTextView, !view.hasMarkedText() else { return }
            owner.text = view.string
        }

        func textViewDidChangeSelection(_ notification: Notification) {
            guard let view = notification.object as? NSTextView else { return }
            DispatchQueue.main.async { [weak self, weak view] in
                guard let self, let view, view.window != nil else { return }
                self.owner.onSelectionChange(view.selectedRange())
            }
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSTextView.scrollableTextView()
        scroll.drawsBackground = false
        scroll.autohidesScrollers = true
        if let view = scroll.documentView as? NSTextView {
            view.delegate = context.coordinator
            view.isRichText = false
            view.allowsUndo = true
            view.usesFindBar = true
            view.isAutomaticQuoteSubstitutionEnabled = false
            view.isAutomaticDashSubstitutionEnabled = false
            view.isAutomaticTextReplacementEnabled = false
            view.isContinuousSpellCheckingEnabled = false
            view.isAutomaticSpellingCorrectionEnabled = false
            view.drawsBackground = false
            view.textContainerInset = NSSize(width: 2, height: 3)
            view.setAccessibilityLabel("文件编辑器")
        }
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let view = scroll.documentView as? NSTextView else { return }
        let state = context.coordinator
        state.owner = self
        view.isEditable = editable
        if state.appliedWrap != wrap {
            state.appliedWrap = wrap
            scroll.hasHorizontalScroller = !wrap
            view.isHorizontallyResizable = !wrap
            view.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
            view.autoresizingMask = wrap ? [.width] : []
            view.textContainer?.widthTracksTextView = wrap
            if wrap {
                view.setFrameSize(NSSize(width: scroll.contentSize.width, height: max(view.frame.height, scroll.contentSize.height)))
            } else {
                view.textContainer?.containerSize = view.maxSize
            }
        }
        guard !view.hasMarkedText() else { return }
        let replaced = view.string != text
        if replaced {
            view.string = text
            state.appliedHighlightedText = nil
        }
        let styleChanged = state.appliedTypography != typography || state.appliedSize != size || state.appliedColor != textColor || state.appliedTabSize != tabSize
        let syntaxChanged = state.appliedHighlightedText != text || state.appliedPath != path || state.appliedSyntaxTheme != syntaxTheme
        defer {
            if state.appliedLinkFocus != linkFocus?.id, let focus = linkFocus, let location = focus.link.location {
                state.appliedLinkFocus = focus.id
                let range = location.range(in: view.string)
                view.setSelectedRange(range)
                view.scrollRangeToVisible(range)
            }
        }
        guard replaced || styleChanged || syntaxChanged else { return }
        let font = typography.nsFont(size: size)
        let style = typography.paragraphStyle(size: size)
        let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: textColor, .paragraphStyle: style]
        view.font = font
        view.textColor = textColor
        view.defaultParagraphStyle = style
        if syntaxChanged || styleChanged {
            applySyntax(to: view, text: text, path: path, theme: syntaxTheme, base: attributes)
        }
        view.typingAttributes = attributes
        state.appliedTypography = typography
        state.appliedSize = size
        state.appliedColor = textColor
        state.appliedTabSize = tabSize
        state.appliedHighlightedText = text
        state.appliedPath = path
        state.appliedSyntaxTheme = syntaxTheme
    }

    private func applySyntax(to view: NSTextView, text: String, path: String, theme: String,
                             base: [NSAttributedString.Key: Any]) {
        let lines = FileSourceSyntax.lines(for: text, path: path)
        let palette = FileSyntaxPalette(theme)
        let highlighted = NSMutableAttributedString()
        for index in lines.indices {
            let line = lines[index]
            for span in line.spans {
                var attributes = base
                attributes[.foregroundColor] = NSColor(palette.color(for: span.role))
                highlighted.append(NSAttributedString(string: span.text, attributes: attributes))
            }
            if index < lines.count - 1 {
                highlighted.append(NSAttributedString(string: "\n", attributes: base))
            }
        }
        if text.isEmpty { highlighted.setAttributedString(NSAttributedString(string: "", attributes: base)) }
        let selection = view.selectedRange()
        view.textStorage?.setAttributedString(highlighted)
        let location = min(selection.location, highlighted.length)
        let length = min(selection.length, highlighted.length - location)
        view.setSelectedRange(NSRange(location: location, length: length))
    }
}
