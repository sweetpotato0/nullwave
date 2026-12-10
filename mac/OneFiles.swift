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
            guard let name, name != ".", name != "..", name != ".git" else { continue }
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
    @Published var showingDocument = false
    @Published var showingDiff = false
    var original = ""
    var selectedDiffID: ChangedFile.ID?
    private(set) var root: URL?
    private let selectFirst: Bool
    init(selectFirst: Bool = true) { self.selectFirst = selectFirst }
    private var children: [String: [FileEntry]] = [:]
    private var loading: Set<String> = []
    private var generation = UUID()
    private var selectionRevision = UUID()

    func browse(_ directory: String, root: URL) {
        self.root = root
        scope = directory
        refresh(root, preserve: false)
    }

    func refresh(_ root: URL, preserve: Bool) {
        generation = UUID()
        loading = []
        treeError = nil
        if !preserve {
            children = [:]; rows = []; expanded = []; selection = nil
            reading = false; error = nil; preview = ""; code = []
        }
        load(scope, root: root)
        for dir in expanded { load(dir, root: root) }
        if let path = selection, draft == nil, !showingDiff { select(path, root: root) }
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
                if selectFirst && path == scope && selection == nil {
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

    private func select(_ path: String, root: URL) {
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
    @AppStorage("oneTheme") private var theme = "Phosphor"
    @OneTypographyPreference private var typography
    @StateObject private var browser: FileBrowserState
    private let docked: Bool
    private let expanded: Bool
    @State private var markdownSource = false
    @State private var rootOpen = true
    @State private var branch: String?
    @State private var includeHidden = false
    @State private var wrap = true
    @State private var zoom = 100
    @State private var gitOpen = true
    @State private var pendingAction: (() -> Void)?
    @State private var askDiscard = false
    @State private var refreshBranch = 0
    @State private var menuTarget: FileEntry?
    @State private var menuPoint: CGPoint = .zero
    @State private var hoveredPath: String?
    @State private var quickLookURL: URL?
    @State private var fileActionError: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var fileSize: CGFloat { typography.pointSize * CGFloat(zoom) / 100 }
    private var treeSize: CGFloat { typography.pointSize * (2.0 / 3.0) }
    private var treeHeight: CGFloat { max(31, typography.lineHeight(size: treeSize) + 6) }

    private var palette: FileSyntaxPalette { FileSyntaxPalette(theme) }
    private var fileMuted: Color { palette.muted }

    @MainActor init(project: URL, changes: GitChanges, browser: FileBrowserState? = nil, expanded: Bool = true,
                    onClose: @escaping () -> Void, onReference: @escaping (String) -> Void) {
        self.docked = browser != nil
        self.expanded = expanded
        _browser = StateObject(wrappedValue: browser ?? FileBrowserState())

        self.project = project
        self.changes = changes
        self.onClose = onClose
        self.onReference = onReference
    }

    private var showChanges: Bool { browser.showingDiff }
    private var path: String? { showChanges ? changes.selected?.path : browser.selection }
    private var markdown: Bool {
        guard let path, !showChanges else { return false }
        return ["md", "markdown", "mdown"].contains((path as NSString).pathExtension.lowercased())
    }

    var body: some View {
        GeometryReader { box in
            VStack(spacing: 0) {
                filesHeader
                NWInk.edge.frame(height: 1)
                if box.size.width >= 510, browser.showingDocument || !docked {
                    HStack(spacing: 0) {
                        index(height: box.size.height - 44)
                            .frame(width: min(234, box.size.width * 0.37))
                        NWInk.edge.frame(width: 1)
                        document
                    }
                } else if browser.showingDocument {
                    document
                } else {
                    index(height: box.size.height - 44)
                }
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
        .onChange(of: path) { _ in markdownSource = false }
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

    private func activate() {
        if browser.root != project {
            browser.browse("", root: project)
        } else { browser.refresh(project, preserve: true) }
        changes.refresh(project, selectFirst: !docked || browser.showingDiff, preferredID: browser.showingDiff ? browser.selectedDiffID : nil)
    }

    private var filesHeader: some View {
        HStack(spacing: 4) {
            Image(systemName: "folder").font(.system(size: 13, weight: .medium)).foregroundStyle(palette.blue)
            Text("项目文件").font(.system(size: 13, weight: .bold))
            Spacer(minLength: 0)
            tool(includeHidden ? "eye.fill" : "eye", "显示或隐藏点文件") { includeHidden.toggle() }
            tool("arrow.clockwise", "刷新文件和改动") { refresh() }
            Button { if docked { onClose() } else { navigate(onClose) } } label: {
                HStack(spacing: 3) {
                    Image(systemName: docked ? (expanded ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right") : "xmark")
                    if docked { Text("⌘O").font(NWInk.mono(9, .medium)) }
                }.fixedSize().frame(minWidth: 33, minHeight: 26).contentShape(Rectangle()).foregroundStyle(fileMuted)
            }.buttonStyle(.plain).accessibilityLabel(docked ? (expanded ? "收窄文件栏" : "加宽文件栏") : "关闭文件")
                .help(docked ? "调整文件栏宽度  ⌘O" : "关闭文件")
        }.padding(.horizontal, 12).frame(height: 39).background(NWInk.panel)
    }

    private func index(height: CGFloat) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            treeRoot.padding(.top, 6)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 1) {
                    ForEach(visibleRows) { row in fileRow(row) }
                    if let error = browser.treeError { Text(error).foregroundColor(fileMuted).padding(10) }
                    else if browser.rows.isEmpty && rootOpen {
                        Text("目录为空").font(.system(size: 11)).foregroundStyle(fileMuted).padding(12)
                    }
                }.font(typography.font(size: treeSize))
            }.frame(maxWidth: .infinity, maxHeight: .infinity)
            NWInk.edge.frame(height: 1)
            Button { gitOpen.toggle() } label: {
                HStack(spacing: 7) {
                    Image(systemName: gitOpen ? "chevron.down" : "chevron.right").font(.system(size: 8))
                    Image(systemName: "arrow.triangle.branch").font(.system(size: 12)).foregroundStyle(palette.yellow)
                    Text("Git 改动").font(.system(size: 12, weight: .semibold))
                    Spacer()
                    Text(changes.loading ? "…" : String(changes.files.count)).font(NWInk.mono(11)).foregroundStyle(fileMuted)
                }.padding(.horizontal, 12).frame(height: 34).contentShape(Rectangle())
            }.buttonStyle(.plain).accessibilityLabel("Git 改动").accessibilityValue("\(changes.files.count)")
            if gitOpen {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 1) {
                        if changes.files.isEmpty {
                            Text(changes.error ?? (changes.loading ? "正在读取…" : "工作区干净"))
                                .font(.system(size: 11)).foregroundStyle(fileMuted).padding(.horizontal, 14).padding(.vertical, 4)
                        }
                        ForEach(changes.files) { file in changeRow(file) }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }.frame(height: min(max(40, height * 0.32), CGFloat(max(1, changes.files.count)) * 26 + 13))
            }
        }.background(NWInk.panel)
    }

    private func changeRow(_ file: ChangedFile) -> some View {
        Button {
            navigate {
                browser.showingDiff = true
                browser.showingDocument = true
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
            }.padding(.horizontal, 12).frame(height: 25).contentShape(Rectangle())
                .background(browser.showingDiff && file.id == changes.selected?.id ? NWInk.raised : .clear)
        }.buttonStyle(.plain).help(file.path).accessibilityLabel("查看改动 " + file.path)
    }

    private var document: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 5) {
                tool("chevron.left", "返回文件树") {
                    navigate { browser.showingDocument = false; browser.showingDiff = false }
                }
                Image(systemName: showChanges ? "plus.forwardslash.minus" : FileSourceSyntax.icon(for: path ?? "", directory: false, link: false, palette: palette).0)
                    .font(.system(size: 11)).foregroundStyle(showChanges ? palette.yellow : palette.blue)
                Text(verbatim: path ?? project.lastPathComponent).font(NWInk.mono(11, .semibold))
                    .lineLimit(1).truncationMode(.middle).help(path ?? "")
                Spacer(minLength: 0)
            }.padding(.horizontal, 7).frame(height: 32).background(NWInk.raised)
            HStack(spacing: 8) {
                if browser.draft != nil {
                    Button(browser.saving ? "正在保存" : "保存 ⌘S", action: save)
                        .keyboardShortcut("s", modifiers: .command).disabled(browser.saving)
                        .foregroundStyle(palette.green)
                    Button("取消") { navigate {} }.disabled(browser.saving)
                } else if !showChanges {
                    Button { browser.original = browser.preview; browser.draft = browser.original } label: {
                        Label("编辑", systemImage: "pencil")
                    }.disabled(path == nil || browser.error != nil || browser.reading)
                } else { Text("Diff").font(NWInk.mono(10)).foregroundStyle(palette.yellow) }
                Spacer(minLength: 0)
                tool("at", "引用文件到当前会话") { if let path { onReference(path) } }.disabled(path == nil)
                Menu {
                    if markdown { Button(markdownSource ? "显示阅读视图" : "显示 Markdown 源码") { markdownSource.toggle() } }
                    Button(wrap ? "关闭折行" : "开启折行") { wrap.toggle() }
                    Button("减小字号") { zoom = max(60, zoom - 10) }.disabled(zoom <= 60)
                    Button("恢复字号") { zoom = 100 }
                    Button("增大字号") { zoom = min(180, zoom + 10) }.disabled(zoom >= 180)
                    Divider()
                    Button(showChanges ? "复制 Diff" : "复制文件内容") { copy(showChanges ? changes.diff : browser.preview) }
                        .disabled(showChanges ? changes.diff.isEmpty : browser.reading || browser.error != nil)
                    if let path { Button("复制项目相对路径") { copy(path) } }
                } label: { Image(systemName: "ellipsis.circle") }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().help("预览选项")
            }.buttonStyle(.plain).font(.system(size: 11, weight: .medium))
                .padding(.horizontal, 11).frame(height: 32)
            NWInk.edge.frame(height: 1)
            preview.frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func navigate(_ action: @escaping () -> Void) {
        guard !browser.saving else { return }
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
                changes.refreshIfActive(root, selectFirst: !docked)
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
        changes.refresh(project, selectFirst: !docked || browser.showingDiff, preferredID: browser.showingDiff ? browser.selectedDiffID : nil)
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

    private func fileRow(_ row: FileEntry) -> some View {
        let selected = row.path == (menuTarget?.path ?? (browser.showingDocument && !showChanges ? browser.selection : nil))
        let hovered = row.path == hoveredPath && menuTarget == nil
        let depth = max(0, row.depth - browser.scope.split(separator: "/").count)
        let symbol = FileSourceSyntax.icon(for: row.name, directory: row.directory, link: row.link, palette: palette)
        return HStack(spacing: 0) {
            Button {
                if row.directory { browser.tap(row, root: project) }
                else {
                    navigate {
                        browser.showingDiff = false
                        browser.showingDocument = true
                        browser.tap(row, root: project)
                    }
                }
            } label: {
                HStack(spacing: 6) {
                    Group {
                        if row.directory { Image(systemName: browser.expanded.contains(row.path) ? "chevron.down" : "chevron.right") }
                        else { Color.clear }
                    }.font(.system(size: 8)).foregroundColor(fileMuted).frame(width: 8, height: 10)
                    Image(systemName: symbol.0).font(.system(size: 12, weight: .medium)).foregroundColor(symbol.1).frame(width: 14)
                    Text(row.name).lineLimit(1).truncationMode(.middle).foregroundColor(selected || row.directory ? palette.text : palette.text.opacity(0.80))
                    Spacer(minLength: 0)
                    if let status = changes.files.first(where: { $0.path == row.path })?.status {
                        Text(status.contains("?") ? "U" : status.trimmingCharacters(in: .whitespaces))
                            .font(.system(size: 10, weight: .medium)).foregroundColor(status.contains("?") ? palette.purple : palette.yellow)
                            .padding(.horizontal, 4).background(.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 3))
                    }
                }.padding(.leading, 25 + CGFloat(depth) * 12).frame(height: treeHeight)
                    .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }.buttonStyle(FilePressStyle(tint: palette.blue)).help(row.path)
            if (docked || hovered) && !row.directory {
                Button { onReference(row.path) } label: {
                    Text("@").font(.system(size: 12, weight: .bold, design: .monospaced))
                        .foregroundColor(hovered ? palette.blue : fileMuted).frame(width: 21, height: 20)
                        .background(hovered ? palette.blue.opacity(0.14) : .clear, in: RoundedRectangle(cornerRadius: 4))
                }.buttonStyle(FilePressStyle(tint: palette.blue)).help("将路径插入终端").accessibilityLabel("引用 " + row.name)
                    .padding(.leading, 3)
            }
        }
        .padding(.trailing, 8)
        .background(selected ? palette.blue.opacity(0.12) : hovered ? palette.blue.opacity(0.09) : .clear, in: RoundedRectangle(cornerRadius: 7))
        .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(selected ? palette.blue.opacity(0.42) : hovered ? palette.blue.opacity(0.24) : .clear))
        .overlay(alignment: .leading) {
            if selected || hovered { Capsule().fill(palette.blue.opacity(selected ? 1 : 0.7)).frame(width: 2, height: 16).padding(.leading, 3) }
        }
        .animation(reduceMotion ? nil : .easeOut(duration: 0.10), value: hovered)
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

    @ViewBuilder private var preview: some View {
        if showChanges {
            if let error = changes.error { Text(error).foregroundColor(fileMuted).padding() }
            else if changes.selected == nil { hint("没有可预览的改动") }
            else if changes.loadingDiff { ProgressView().controlSize(.small) }
            else if changes.diff.isEmpty { hint("没有文本差异") }
            else { FileCodeView(lines: FileSourceSyntax.plainLines(changes.diff, diff: true), diff: true, wrap: wrap, size: fileSize, typography: typography, palette: palette) }
        } else if browser.draft != nil {
            VStack(alignment: .leading, spacing: 0) {
                if let saveError = browser.saveError { Text(saveError).font(.caption).foregroundColor(.orange).padding(8) }
                FileEditor(text: Binding(get: { browser.draft ?? "" }, set: { browser.draft = $0 }), typography: typography,
                           size: fileSize, wrap: wrap, textColor: NSColor(palette.text), editable: !browser.saving)
                    .padding(14)
            }
        } else if browser.selection == nil { hint("选择文件以预览") }
        else if browser.reading { ProgressView().controlSize(.small) }
        else if let error = browser.error { Text(error).foregroundColor(fileMuted).padding() }
        else if markdown && !markdownSource { MarkdownFilePreview(text: browser.preview, size: fileSize, wrap: wrap, typography: typography) }
        else { FileCodeView(lines: browser.code, diff: false, wrap: wrap, size: fileSize, typography: typography, palette: palette) }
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
    var body: some View {
        let gutter = max(36, CGFloat(String(lines.count).count + 2) * size * 0.62)
        let rowHeight = typography.lineHeight(size: size)
        let gap = typography.lineSpacing(size: size)
        GeometryReader { box in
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
                    }
                }.padding(.vertical, 9)
                    .background(alignment: .leading) {
                        if !diff { Rectangle().fill(palette.muted.opacity(0.10)).frame(width: 1).padding(.leading, gutter + 5) }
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
    let textColor: NSColor
    let editable: Bool

    final class Coordinator: NSObject, NSTextViewDelegate {
        var owner: FileEditor
        var appliedTypography: TerminalTypography?
        var appliedSize: CGFloat?
        var appliedColor: NSColor?
        var appliedWrap: Bool?

        init(_ owner: FileEditor) { self.owner = owner }

        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? NSTextView, !view.hasMarkedText() else { return }
            owner.text = view.string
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
        if replaced { view.string = text }
        guard replaced || state.appliedTypography != typography || state.appliedSize != size ||
                state.appliedColor != textColor else { return }
        let font = typography.nsFont(size: size)
        let style = typography.paragraphStyle(size: size)
        let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: textColor, .paragraphStyle: style]
        view.font = font
        view.textColor = textColor
        view.defaultParagraphStyle = style
        if let storage = view.textStorage, storage.length > 0 {
            storage.addAttributes(attributes, range: NSRange(location: 0, length: storage.length))
        }
        view.typingAttributes = attributes
        state.appliedTypography = typography
        state.appliedSize = size
        state.appliedColor = textColor
    }
}
