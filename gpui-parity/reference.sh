#!/bin/bash
# Build the repository's views with a test entry point, as in tests/run-macos-tests.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
repo="$PWD"
out="$repo/gpui-parity/target/pixels"
case "${1:-}" in
    "") live=NO ;;
    --recheck-live) live=YES; out="$repo/gpui-parity/target/recheck-windows" ;;
    --live|--host) live=YES; out="$repo/gpui-parity/target/windows" ;;
    *) echo "Usage: $0 [--live|--recheck-live|--host]" >&2; exit 2 ;;
esac
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
contents="$stage/Reference.app/Contents"
mkdir -p "$out" "$contents/MacOS" "$contents/Resources" "$stage"/{data,codex,claude}
cp mac/Info.plist "$contents/Info.plist"
/usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier local.nullwave.tests.pixel-reference' "$contents/Info.plist"
cp mac/Resources/ToolIcons-*.svg gpui-parity/fixtures/* "$contents/Resources/"
cp -R mac/Resources/FileSyntax "$contents/Resources/"
export CODEX_HOME="$stage/codex" CLAUDE_CONFIG_DIR="$stage/claude"
source script/build_core.sh
build_workbench_core "$repo" --lib

sources=()
for file in mac/*.swift; do
    case "$file" in
        mac/WorkbenchApp.swift)
            sed -e '/^@main$/d' \
                -e 's/@State private var installed: Set<WorkbenchTool>?$/@State private var installed: Set<WorkbenchTool>? = [.codex, .shell]/' \
                -e 's/@State private var selected: ProjectStartOption?$/@State private var selected: ProjectStartOption? = .codexCLI/' "$file" > "$stage/WorkbenchApp.swift"
            cat >> "$stage/WorkbenchApp.swift" <<'SWIFT'

@MainActor func referenceDesktop(_ name: String) -> some View {
    let state = SharedWorkbenchState()
    precondition(state.shelf.projects.isEmpty && state.scheduledTasks.tasks.isEmpty)
    if name == "desktop-overview-states-filled" || name == "desktop-overview-filled" || name.hasPrefix("desktop-project") || name.hasPrefix("desktop-files") || name.hasPrefix("desktop-chat") {
        state.shelf.seedProject()
        if name == "desktop-overview-filled" || name.hasPrefix("desktop-chat") { state.shelf.current.seedChat(filled: name.hasSuffix("-filled")) }
    }
    if name == "desktop-overview-states-filled" { state.shelf.current.seedStates() }
    if name.hasPrefix("desktop-chat-activity") { state.shelf.current.seedHistory() }
    if name.hasPrefix("desktop-chat-sources") { state.inspector.tabs(for: state.shelf.current).openSources() }
    if name.hasPrefix("desktop-files-"), name != "desktop-files-small", let root = state.shelf.current.projectURL {
        state.inspector.files(for: root).seedDocument(name, root: root)
        if name.hasPrefix("desktop-files-diff") { state.changes.seedDiff() }
    }
    if name == "desktop-archive-filled" { state.shelf.seedArchive() }
    if name.hasPrefix("desktop-settings") {
        var settings = OneSettings(weChatClawBot: state.weChatClawBot, collaboration: state.collaboration)
        settings.seedSection(name)
        return AnyView(settings)
    }
    var desktop = Desktop(shelf: state.shelf, changes: state.changes, inspector: state.inspector, shared: state)
    desktop.seedOverlay(name)
    if let lens = referenceGitLens(name) {
        return AnyView(desktop.overlay { ZStack { Color.black.opacity(0.4); lens } })
    }
    if name == "desktop-chat-resources-filled" {
        return AnyView(desktop.overlay(alignment: .topLeading) {
            SystemResourcePanel(telemetry: OneTelemetry.sample(), rankings: nil, hardware: nil)
                .padding(.leading, 825).padding(.top, 43)
        })
    }
    if name == "desktop-chat-summary-filled" {
        return AnyView(desktop.overlay(alignment: .topTrailing) {
            ConversationSummary(slot: state.shelf.current.selectedSlot!, project: state.shelf.current.projectURL!, onAction: { _ in })
                .clipShape(RoundedRectangle(cornerRadius: 13))
                .padding(.top, 40).padding(.trailing, 8)
        })
    }
    return AnyView(desktop)
}

extension Desktop {
    mutating func seedOverlay(_ name: String) {
        if name == "desktop-chat-activity-wide-filled" { _projectIndexWidth = AppStorage(wrappedValue: 380.0, "parity.wide") }
        if name == "desktop-chat-activity-small-filled" { _projectIndexWidth = AppStorage(wrappedValue: 176.0, "parity.narrow") }
        switch name {
        case "desktop-new-project", "desktop-new-project-small": _layer = State(initialValue: .newProject)
        case "desktop-archive", "desktop-archive-small", "desktop-archive-filled": _layer = State(initialValue: .archive)
        case "desktop-prompts", "desktop-chat-prompts-filled": _layer = State(initialValue: .prompts)
        case let sample where sample.hasPrefix("desktop-files"): _filesOpen = State(initialValue: true)
        case "desktop-chat-handoff-filled": _layer = State(initialValue: .handoff)
        case "desktop-chat-menu-filled", "desktop-chat-menu-small-filled", "desktop-chat-reviews-filled", "desktop-chat-rename-filled":
            let slot = shelf.current.selectedSlot!
            _menuTarget = State(initialValue: TargetSessionMenu(owner: shelf.current, entry: .live(slot), point: CGPoint(x: 121, y: name.contains("-small") ? 376 : 417)))
            _renameText = State(initialValue: slot.title)
            _layer = State(initialValue: name.contains("-rename") ? .rename : .sessionMenu)
        case "desktop-overview", "desktop-overview-states-filled", "desktop-overview-filled", "desktop-overview-small": _detail = State(initialValue: .matrix)
        case "desktop-usage", "desktop-usage-small": _detail = State(initialValue: .dashboard)
        case "desktop-scheduled": _detail = State(initialValue: .scheduledTasks)
        case "desktop-room", "desktop-room-small": _detail = State(initialValue: .collaboration)
        case "desktop-palette": _layer = State(initialValue: .palette)
        case "desktop-wheel":
            _wheelProject = State(initialValue: shelf.current)
            _layer = State(initialValue: .wheel)
        case "desktop-hidden": _sidebar = State(initialValue: false)
        default: break
        }
    }
}
SWIFT
            sources+=("$stage/WorkbenchApp.swift") ;;
        mac/OneSessionActions.swift)
            sed 's/@State private var reviews = false/@State private var reviews = PixelControl.state == "desktop-chat-reviews-filled"/' "$file" > "$stage/OneSessionActions.swift"
            sources+=("$stage/OneSessionActions.swift") ;;
        mac/OneFiles.swift)
            # The fixtures already have their tree and document. Do not start
            # filesystem observers or Git requests against the synthetic root.
            sed -e 's/task { await load() }/task { if project.path != "\/Projects\/Nullwave" { await load() } }/' \
                -e 's/task { await compare() }/task { if project.path != "\/Projects\/Nullwave" { await compare() } }/' \
                -e '/^            activate()$/i\
            if project.path == "/Projects/Nullwave" { return }
' "$file" > "$stage/OneFiles.swift"
            cat >> "$stage/OneFiles.swift" <<'SWIFT'

@MainActor func referenceGitLens(_ name: String) -> AnyView? {
    guard ["desktop-files-graph", "desktop-files-history", "desktop-files-compare"].contains(name) else { return nil }
    let project = URL(fileURLWithPath: "/Projects/Nullwave", isDirectory: true)
    let diff = try! String(contentsOf: Bundle.main.resourceURL!.appendingPathComponent("change.diff"), encoding: .utf8)
    let ids = (1...4).map { String(repeating: String($0), count: 40) }
    let rows = ["合并文档改动", "更新工作区名称", "补充使用说明", "初始化项目"].enumerated().map { i, text in
        GitCommit(hash: ids[i], parents: i == 0 ? [ids[1], ids[2]] : (i == 3 ? [] : [ids[3]]),
                  author: "Nullwave", timestamp: 1735000000, subject: text, refs: i == 0 ? "HEAD -> main" : "")
    }
    if name == "desktop-files-graph" {
        var sheet = GitLensGraphSheet(project: project)
        sheet.seed(rows, diff)
        return AnyView(sheet.frame(width: 980, height: 640).background(Color(nsColor: .windowBackgroundColor)).clipShape(RoundedRectangle(cornerRadius: 14)))
    }
    if name == "desktop-files-history" {
        var sheet = GitLensHistorySheet(project: project, path: "main.rs")
        sheet.seed(rows, diff)
        return AnyView(sheet.frame(width: 720, height: 480).background(Color(nsColor: .windowBackgroundColor)).clipShape(RoundedRectangle(cornerRadius: 14)))
    }
    var sheet = GitLensCompareSheet(project: project, base: ids[0])
    sheet.seed(diff)
    return AnyView(sheet.frame(width: 780, height: 520).background(Color(nsColor: .windowBackgroundColor)).clipShape(RoundedRectangle(cornerRadius: 14)))
}
private extension GitLensGraphSheet {
    mutating func seed(_ rows: [GitCommit], _ patch: String) {
        _commits = State(initialValue: rows)
        _selectedHash = State(initialValue: rows.first!.hash)
        let paths = [ChangedFile(nameBytes: Data("main.rs".utf8), status: "M"), ChangedFile(nameBytes: Data("docs/README.md".utf8), status: "A")]
        _files = State(initialValue: paths)
        _selectedFile = State(initialValue: paths.first)
        _diff = State(initialValue: patch)
    }
}
private extension GitLensHistorySheet {
    mutating func seed(_ commits: [GitCommit], _ patch: String) {
        _rows = State(initialValue: commits)
        _selected = State(initialValue: commits.first!.hash)
        _detail = State(initialValue: patch)
        _loading = State(initialValue: false)
    }
}
private extension GitLensCompareSheet {
    mutating func seed(_ patch: String) { _diff = State(initialValue: patch) }
}

extension FileBrowserState {
    func seedDocument(_ name: String, root: URL) {
        self.root = root
        let markdown = name.hasPrefix("desktop-files-markdown")
        let path = markdown ? "README.md" : "main.rs"
        let url = Bundle.main.resourceURL!.appendingPathComponent(markdown ? "reading.md" : "source.txt")
        preview = try! String(contentsOf: url, encoding: .utf8)
        original = preview
        selection = path
        code = FileBrowserIO.TextPreview(preview, path: path).lines
        rows = ["src", "main.rs", "README.md"].map {
            FileEntry(path: $0, name: $0, directory: $0 == "src", link: false, regular: $0 != "src", ignored: false)
        }
        showingDiff = name.hasPrefix("desktop-files-diff")
        if name == "desktop-files-edit" { draft = preview }
    }
}
SWIFT
            sources+=("$stage/OneFiles.swift") ;;
        mac/GitChanges.swift)
            cp "$file" "$stage/GitChanges.swift"
            cat >> "$stage/GitChanges.swift" <<'SWIFT'

extension GitChanges {
    func seedDiff() {
        files = [ChangedFile(nameBytes: Data("main.rs".utf8), status: "M", additions: 1, deletions: 1)]
        selected = files.first
        diff = try! String(contentsOf: Bundle.main.resourceURL!.appendingPathComponent("change.diff"), encoding: .utf8)
    }
}
SWIFT
            sources+=("$stage/GitChanges.swift") ;;
        mac/OneSettings.swift)
            cp "$file" "$stage/OneSettings.swift"
            cat >> "$stage/OneSettings.swift" <<'SWIFT'

extension OneSettings {
    mutating func seedSection(_ name: String) {
        switch name {
        case "desktop-settings-workspace": _section = State(initialValue: .workspace)
        case "desktop-settings-agents": _section = State(initialValue: .agents)
        case "desktop-settings-permissions": _section = State(initialValue: .permissions)
        case "desktop-settings-plugins": _section = State(initialValue: .plugins)
        case "desktop-settings-collaboration": _section = State(initialValue: .collaboration)
        default: break
        }
    }
}
SWIFT
            sources+=("$stage/OneSettings.swift") ;;
        mac/ProjectShelf.swift|mac/Workspace.swift|mac/Session.swift)
            # Create an offline workspace without starting a process, monitoring a
            # real repository, or taking a dependency on a local account.
            fileName="$(basename "$file")"
            cp "$file" "$stage/$fileName"
            case "$fileName" in
                Session.swift) echo 'extension Session { func seedProject() { projectURL = URL(fileURLWithPath: "/Projects/Nullwave", isDirectory: true) } }' >> "$stage/$fileName" ;;
                Workspace.swift) echo 'extension Workspace { func seedProject() { browser.seedProject(); historyIndex = [] } }' >> "$stage/$fileName" ;;
                ProjectShelf.swift) echo 'extension ProjectShelf { func seedProject() { let workspace = Workspace(); workspace.seedProject(); projects = [workspace]; selected = workspace; dirtyWorkspaces[ObjectIdentifier(workspace)] = workspace } }' >> "$stage/$fileName" ;;
            esac
            if [[ "$fileName" == Session.swift ]]; then
                cat >> "$stage/$fileName" <<'SWIFT'
extension Session {
    func seedState(_ index: Int) {
        seedChat(filled: index == 0)
        if index > 0 { messages = [SessionMessage(id: "u", role: "user", text: index == 1 ? "确认文档范围" : "核对使用说明")] }
        phase = index == 0 ? .running : (index == 1 ? .waiting : .ready)
        if index == 2 { readyStatusText = "已完成" }
    }
    func seedChat(filled: Bool) {
        seedProject()
        phase = .ready
        if PixelControl.state.hasPrefix("desktop-chat-activity") { phase = .running }
        if PixelControl.state.hasPrefix("desktop-chat-stats") {
            model = "gpt-5.5"
            effort = "high"
            contextWindow = 128000
            usage = SessionUsage(["totalTokens": 64200])
            lastUsage = SessionUsage(["totalTokens": 32000, "inputTokens": 30000, "cachedInputTokens": 24000, "outputTokens": 2000])
        }
        if filled {
            messages = [SessionMessage(id: "u", role: "user", text: "整理项目文档"),
                        SessionMessage(id: "a", role: "assistant", text: "已整理项目文档，并更新了使用说明。")]
            if PixelControl.state.hasPrefix("desktop-chat-activity") {
                let operation = SessionActivity.message(["id":"op","type":"commandExecution","command":"cat main.rs","commandActions":[["type":"read","path":"main.rs"]],"status":"completed","exitCode":0], key:"op", turn:"turn")!
                messages.insert(operation, at: 1)
                messages.append(SessionMessage(id:"more", role:"assistant", text:"**检查结果**\n\n- 更新 `main.rs`\n- 同步说明文件"))
            }
        }
    }
}
SWIFT
            elif [[ "$fileName" == Workspace.swift ]]; then
                cat >> "$stage/$fileName" <<'SWIFT'
extension Workspace {
    func seedHistory() {
        replaceHistory((1...12).map { i in
            SessionThread(id: "old-\(i)", title: "第 \(i) 条记录 · 核对很长的会话标题与右侧更新时间", updatedAt: Date(timeIntervalSinceNow: -Double(i * 3600)), model: "gpt-5.5")
        })
    }
    func seedStates() {
        for index in 0..<3 {
            let client = Session()
            client.seedState(index)
            let slot = WorkspaceSlot(id: UUID(), session: client, target: nil, sequence: index + 1)
            addSlot(slot)
            if index == 0 { selectedID = slot.id }
        }
    }
    func seedChat(filled: Bool) {
        let client = Session()
        client.seedChat(filled: filled)
        let slot = WorkspaceSlot(id: UUID(), session: client, target: nil, sequence: 1)
        addSlot(slot)
        selectedID = slot.id
    }
}
SWIFT
            elif [[ "$fileName" == ProjectShelf.swift ]]; then
                cat >> "$stage/$fileName" <<'SWIFT'

extension ProjectShelf {
    func seedArchive() {
        let path = "/Projects/Nullwave"
        let thread = SessionThread(id: "example", title: "整理项目文档", updatedAt: nil, cwd: path)
        let terminal = SavedTerminal(id: UUID(), tool: .shell, name: "本地终端")
        archivedProjects = [SavedProject(path: path, threads: [], archivedThreads: [thread.id],
                                         archivedSessionEntries: [thread], archivedTerminals: [terminal])]
    }
}
SWIFT
            fi
            sources+=("$stage/$fileName") ;;
        mac/WorkbenchTool.swift)
            # Keep installed tools deterministic for the wheel fixture.
            sed '/var executableURL: URL? {/a\
        if PixelControl.dial { return self == .shell ? URL(fileURLWithPath: "/bin/zsh") : nil }
' "$file" > "$stage/WorkbenchTool.swift"
            sources+=("$stage/WorkbenchTool.swift") ;;
        mac/OneTerminal.swift)
            # Leave the empty launcher's initial path lookup pending during the
            # live capture. The real task otherwise resolves local tools.
            sed '/let paths = await Task.detached(priority: .utility) {/i\
            if PixelControl.live { return }
' "$file" > "$stage/OneTerminal.swift"
            grep -q 'if PixelControl.live' "$stage/OneTerminal.swift"
            cat >> "$stage/OneTerminal.swift" <<'SWIFT'

extension OneTerminal {
    @MainActor static func launcherSample() -> some View {
        let terminal = OneTerminal(workspace: Workspace(), draft: .constant(""), onNew: {}, onOpen: {})
        return terminal.hero(narrow: false)
    }
}
SWIFT
            sources+=("$stage/OneTerminal.swift") ;;
        mac/OneUsageCard.swift)
            sed 's/@State private var visible = false/@State private var visible = PixelControl.state.hasPrefix("desktop-chat-stats")/' "$file" > "$stage/OneUsageCard.swift"
            sources+=("$stage/OneUsageCard.swift") ;;
        mac/ConversationSummary.swift)
            sed -e 's/@State private var sources: \[ConversationSource\]?$/@State private var sources: [ConversationSource]? = PixelControl.references/' \
                -e 's/@State private var branch: String?$/@State private var branch: String? = "main"/' \
                -e 's/@State private var summary: GitChangeSummary?$/@State private var summary: GitChangeSummary? = GitChangeSummary(count: 3, additions: 42, deletions: 8)/' "$file" > "$stage/ConversationSummary.swift"
            cat >> "$stage/ConversationSummary.swift" <<'SWIFT'
extension PixelControl {
    static var references: [ConversationSource] {
        let url = URL(fileURLWithPath: "/Projects/Nullwave/README.md")
        let web = URL(string: "https://example.org/guide")!
        return [ConversationSource(id: "file", title: "README.md", detail: url.path, target: .file(TranscriptFileLink(fileURL: url))),
                ConversationSource(id: "web", title: "example.org", detail: web.absoluteString, target: .web(web))]
    }
}
SWIFT
            sources+=("$stage/ConversationSummary.swift") ;;
        mac/OneTelemetry.swift)
            # Keep the meter in its initial, unsampled state for live captures.
            sed '/func start(_ observer: UUID, cadence: Cadence = .summary) {/a\
        if PixelControl.live { return }
' "$file" > "$stage/OneTelemetry.swift"
            grep -q 'if PixelControl.live' "$stage/OneTelemetry.swift"
            cat >> "$stage/OneTelemetry.swift" <<'SWIFT'
extension OneTelemetry {
    static func sample() -> OneTelemetry {
        let model = OneTelemetry()
        guard PixelControl.state.contains("chat-activity") || PixelControl.state.contains("chat-resources") else { return model }
        let levels = [12,20,55,72,64,51,61,53,50,36,29,22,20,12,15,41,25,56,27]
        for (i, level) in levels.enumerated() {
            model.record(SystemResourceReading(timestamp: Date(timeIntervalSince1970: Double(i * 3)), cpuFraction: Double(level) / 100, memoryUsedBytes: UInt64(8000000000 + i * 80000000), memoryTotalBytes: 17179869184, uploadBytesPerSecond: 12700, downloadBytesPerSecond: 2600000))
        }
        return model
    }
}
SWIFT
            sources+=("$stage/OneTelemetry.swift") ;;
        mac/NullwaveChrome.swift)
            sed 's/private var telemetry = OneTelemetry()/private var telemetry = OneTelemetry.sample()/' "$file" > "$stage/NullwaveChrome.swift"
            sources+=("$stage/NullwaveChrome.swift") ;;
        mac/SignalDisplay.swift)
            # Seed only the input state in the test build. Leave the original
            # control's drawing, layout, animation and event handlers unchanged.
            sed -e 's/pressed: configuration.isPressed)/pressed: configuration.isPressed || PixelControl.pressed)/' \
                -e 's/@State private var pointer: CGPoint?$/@State private var pointer: CGPoint? = PixelControl.pointer/' \
                "$file" > "$stage/SignalDisplay.swift"
            grep -q 'PixelControl.pressed' "$stage/SignalDisplay.swift"
            grep -q 'PixelControl.pointer' "$stage/SignalDisplay.swift"
            cat >> "$stage/SignalDisplay.swift" <<'SWIFT'

extension SignalDisplay {
    static func sample(phase: Double, pointer: CGSize) -> some View {
        Trace(phase: phase, pointer: pointer)
    }
}
SWIFT
            sources+=("$stage/SignalDisplay.swift") ;;
        *) sources+=("$file") ;;
    esac
done
if [[ "${1:-}" == --host ]]; then
    xcrun swiftc "${swift_core_args[@]}" -swift-version 5 -parse-as-library -target "$(uname -m)-apple-macosx13.0" \
        -DGPUI_HOST -emit-library "${sources[@]}" gpui-parity/Reference.swift -o "$contents/MacOS/libParityHost.dylib"
    (cd gpui-parity && MACOSX_DEPLOYMENT_TARGET=13.0 cargo build --locked --features live-capture)
    cp gpui-parity/target/debug/nullwave-gpui-parity "$contents/MacOS/Nullwave"
else
    (cd gpui-parity && cargo run --locked -- --fixtures) > "$stage/fixtures.tsv"
    xcrun swiftc "${swift_core_args[@]}" -swift-version 5 -parse-as-library -target "$(uname -m)-apple-macosx13.0" \
        "${sources[@]}" gpui-parity/Reference.swift gpui-parity/WindowCapture.swift -o "$contents/MacOS/Nullwave"
fi
codesign --force --sign - "$stage/Reference.app"
mkdir -p "$stage/reference/repeat"
capture() {
    local args=("$2" "$stage/fixtures.tsv")
    if [[ "$2" == --live-host* ]]; then args=("$2"); fi
    "$contents/MacOS/Nullwave" "${args[@]}" -pixelLive "$live" -nullwave.projectIndexWidth 244 -oneProjectLocation /Users -oneRestore NO -oneTheme Obsidian -oneFollowSystemAppearance NO \
            -oneFontTracking 0 -oneFontSize 18 -nullwave.filePreviewZoom 100 -nullwave.fileTreeWidth 211 -nullwave.fileWordWrap YES -oneBackdrop "$1" -oneStill YES -nullwave.appDataDirectory "$stage/data" \
            -nullwave.plugin.gitLens.compare YES -nullwave.plugin.wechatClawBot.enabled NO -AppleLanguages '(zh-Hans)' -AppleLocale zh_CN
}
if [[ "${1:-}" == --host ]]; then
    rc=0
    capture 光学极光 --live-host || rc=$?
    capture 纯净深色 --live-host-plain || rc=$?
    exit "$rc"
elif [[ "$live" == YES ]]; then
    capture 光学极光 "$stage/reference"
    capture 纯净深色 "$stage/reference"
else
    for dest in "$stage/reference" "$stage/reference/repeat"; do
        for backdrop in 光学极光 纯净深色; do
            capture "$backdrop" "$dest"
        done
    done
fi
# Only publish the new set once both captures have completed.
mkdir -p "$out/repeat"
cp "$stage/reference/"*.swift.png "$out/"
cp "$stage/reference/repeat/"*.swift.png "$out/repeat/"
