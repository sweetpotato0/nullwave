import AppKit
import Combine
import SwiftUI
import UniformTypeIdentifiers

private enum StationDestination: Equatable { case terminal, matrix, dashboard, files, scheduledTasks, collaboration }
private enum Layer { case palette, newProject, prompts, wheel, sessionMenu, rename, handoff, archive }

private struct StationWorkAreaBounds: PreferenceKey {
    static var defaultValue: Anchor<CGRect>?

    static func reduce(value: inout Anchor<CGRect>?, nextValue: () -> Anchor<CGRect>?) {
        value = nextValue() ?? value
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private let networkStatus = MenuBarNetworkStatus()
    private var preferencesObserver: AnyCancellable?
    var hasActiveWork: () -> Bool = { false }
    var sessionStatusProvider: () -> SessionStatusCounts = { .init() }
    private var statusRefreshPending = false
    private var confirmingTermination = false

    func applicationDidFinishLaunching(_ notification: Notification) {
        UserDefaults.standard.register(defaults: [MenuBarNetworkStatus.preference: true])
        updateMenuBar()
        preferencesObserver = NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification, object: UserDefaults.standard)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] _ in self?.updateMenuBar() }
        NSApp.setActivationPolicy(.regular)
        NSApp.activate(ignoringOtherApps: true)
    }

    private func updateMenuBar() {
        networkStatus.setEnabled(UserDefaults.standard.bool(forKey: MenuBarNetworkStatus.preference))
    }

    func refreshSessionStatus() {
        guard !statusRefreshPending else { return }
        statusRefreshPending = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.statusRefreshPending = false
            let count = self.sessionStatusProvider().actionable
            let label = count > 0 ? String(min(99, count)) : nil
            guard NSApp.dockTile.badgeLabel != label else { return }
            NSApp.dockTile.badgeLabel = label
            NSApp.dockTile.display()
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        preferencesObserver = nil
        networkStatus.setEnabled(false)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard !confirmingTermination else { return .terminateCancel }
        guard hasActiveWork() else { return .terminateNow }
        confirmingTermination = true
        defer { confirmingTermination = false }

        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "仍有会话正在执行"
        alert.informativeText = "退出 Nullwave 将中断正在执行或等待处理的会话与定时任务。"
        alert.addButton(withTitle: "继续运行")
        alert.addButton(withTitle: "退出")
        alert.buttons[1].keyEquivalent = ""
        let cancelKeyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            guard event.window === alert.window, event.keyCode == 53 else { return event }
            alert.buttons[0].performClick(nil)
            return nil
        }
        defer { if let cancelKeyMonitor { NSEvent.removeMonitor(cancelKeyMonitor) } }
        sender.activate(ignoringOtherApps: true)
        return alert.runModal() == .alertSecondButtonReturn ? .terminateNow : .terminateCancel
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        guard let window = sender.windows.first(where: { $0.identifier?.rawValue == WorkbenchApp.stationWindowID }) else {
            return true
        }
        if sender.isHidden { sender.unhide(nil) }
        if window.isMiniaturized { window.deminiaturize(nil) }
        window.makeKeyAndOrderFront(nil)
        return false
    }
}

enum Action: String, CaseIterable {
    case open, project, new, newClaude, newShell, codexCLI, files, matrix, dashboard, terminal
    case scheduledTasks, archives, collaboration
    case quickFile, contentSearch
    case previousSession, nextSession, splitTerminal, launcher, sidebar, palette, settings, prompts

    var title: String {
        switch self {
        case .quickFile: return "快速打开文件…"
        case .contentSearch: return "搜索项目内容…"
        case .open: return "打开已有项目…"
        case .project: return "新建或打开项目…"
        case .new: return "新建 Codex 工作台会话"
        case .newClaude: return "打开 Claude Code"
        case .newShell: return "打开 Shell"
        case .codexCLI: return "打开 Codex CLI"
        case .files: return "打开或关闭文件窗口"
        case .matrix: return "打开会话总览"
        case .dashboard: return "打开用量面板"
        case .scheduledTasks: return "打开定时任务"
        case .archives: return "打开归档项目"
        case .collaboration: return "打开任务协作室"
        case .terminal: return "聚焦当前会话"
        case .launcher: return "新会话启动轮盘"
        case .splitTerminal: return "分屏终端"
        case .previousSession: return "上一个会话"
        case .nextSession: return "下一个会话"
        case .sidebar: return "显示或隐藏项目索引"
        case .palette: return "命令面板"
        case .settings: return "设置…"
        case .prompts: return "提示词足迹"
        }
    }

    var symbol: String {
        switch self {
        case .quickFile: return "doc.text.magnifyingglass"
        case .contentSearch: return "magnifyingglass"
        case .open: return "folder"
        case .project: return "folder.badge.plus"
        case .new: return "sparkles"
        case .newClaude: return "sparkle"
        case .newShell: return "terminal"
        case .codexCLI: return "chevron.left.forwardslash.chevron.right"
        case .files: return "sidebar.left"
        case .matrix: return "square.3.layers.3d"
        case .dashboard: return "square.grid.2x2"
        case .scheduledTasks: return "calendar.badge.clock"
        case .archives: return "archivebox"
        case .collaboration: return "point.3.connected.trianglepath.dotted"
        case .terminal: return "scope"
        case .launcher: return "plus.circle"
        case .splitTerminal: return "rectangle.split.1x2"
        case .previousSession: return "arrow.left"
        case .nextSession: return "arrow.right"
        case .sidebar: return "sidebar.leading"
        case .palette: return "command"
        case .settings: return "slider.horizontal.3"
        case .prompts: return "clock.arrow.circlepath"
        }
    }

    var key: KeyEquivalent {
        switch self {
        case .quickFile: return "p"
        case .contentSearch: return "f"
        case .new, .project: return "n"
        case .newShell, .codexCLI: return "t"
        case .newClaude: return "c"
        case .open, .files: return "o"
        case .matrix: return "m"
        case .dashboard: return "u"
        case .scheduledTasks: return "r"
        case .archives: return "a"
        case .collaboration: return "w"
        case .launcher: return "p"
        case .splitTerminal: return "j"
        case .terminal: return "1"
        case .previousSession: return .leftArrow
        case .nextSession: return .rightArrow
        case .sidebar: return "\\"
        case .palette: return "k"
        case .settings: return ","
        case .prompts: return "d"
        }
    }

    var modifiers: EventModifiers {
        switch self {
        case .contentSearch, .project, .newClaude, .codexCLI, .open, .matrix, .dashboard,
             .scheduledTasks, .archives, .collaboration, .splitTerminal, .launcher: return [.shift, .command]
        case .previousSession, .nextSession: return [.option, .command]
        default: return .command
        }
    }

    var shortcut: String {
        let prefix = modifiers.contains(.option) ? "⌥⌘" : modifiers.contains(.shift) ? "⇧⌘" : "⌘"
        switch self {
        case .previousSession: return prefix + "←"
        case .nextSession: return prefix + "→"
        default: return prefix + String(key.character).uppercased()
        }
    }
}

private let performAction = Notification.Name("local.codexworkbench.performAction")
private let launchCLI = Notification.Name("local.codexworkbench.launchCLI")
@main
struct WorkbenchApp: App {
    static let stationWindowID = "station"
    static let settingsWindowID = "settings"
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @StateObject private var shared = SharedWorkbenchState()
    @ObservedObject private var themeAppearance = ThemeAppearance.shared
    @AppStorage("oneTheme") private var savedTheme = "Obsidian"
    @AppStorage("oneFollowSystemAppearance") private var followsSystemAppearance = false
    @AppStorage(AgentDisplayPreferences.storageKey) private var visibleAgentIDs = AgentDisplayPreferences.defaultValue

    init() { NullwavePreferences.importEditorPreferences() }

    var body: some Scene {
        Window("Nullwave", id: Self.stationWindowID) {
            Desktop(shelf: shared.shelf, changes: shared.changes, inspector: shared.inspector, shared: shared)
                .preferredColorScheme(themeAppearance.previewTheme.map { OneStyle.isLight($0) ? .light : .dark }
                                      ?? (followsSystemAppearance ? nil : (OneStyle.isLight(savedTheme) ? .light : .dark)))
                .background { SystemAppearanceReader().frame(width: 1, height: 1).opacity(0).allowsHitTesting(false) }
                .onAppear {
                    themeAppearance.setFollowsSystemAppearance(followsSystemAppearance)
                    delegate.hasActiveWork = { [weak state = shared] in state?.hasActiveWork ?? false }
                    delegate.sessionStatusProvider = { [weak state = shared] in state?.shelf.sessionStatusCounts ?? .init() }
                    delegate.refreshSessionStatus()
                }
                .onChange(of: followsSystemAppearance) { themeAppearance.setFollowsSystemAppearance($0) }
                .onReceive(shared.shelf.objectWillChange) { _ in delegate.refreshSessionStatus() }
        }
        .defaultSize(width: 1340, height: 824)
        .windowStyle(.hiddenTitleBar)
        .windowResizability(.contentMinSize)
        .commands {
            CommandGroup(replacing: .newItem) {
                item(.launcher)
                item(.new)
                item(.newShell)
                item(.newClaude)
                item(.codexCLI)
                Divider()
                item(.open)
                item(.project)
            }
            CommandGroup(replacing: .appSettings) { item(.settings) }
            CommandMenu("工作区") {
                item(.palette)
                item(.terminal)
                item(.previousSession)
                item(.nextSession)
                Divider()
                item(.quickFile)
                item(.contentSearch)
                item(.files)
                item(.splitTerminal)
                item(.matrix)
                item(.dashboard)
                item(.scheduledTasks)
                item(.archives)
                item(.collaboration)
                item(.sidebar)
                item(.prompts)
            }
            CommandMenu("Agents") {
                Menu("在 Nullwave 中启动 CLI") {
                    ForEach(OneAgentWheel.tools.filter {
                        $0 == .shell || AgentDisplayPreferences.isVisible($0, in: visibleAgentIDs)
                    }) { tool in
                        Button(tool.title) { NotificationCenter.default.post(name: launchCLI, object: tool.rawValue) }
                            .disabled(!tool.isAvailable)
                    }
                }
            }
        }
        Window("Nullwave 设置", id: Self.settingsWindowID) {
            OneSettings(weChatClawBot: shared.weChatClawBot, collaboration: shared.collaboration)
        }
        .defaultSize(width: 1080, height: 760)
        .windowResizability(.contentMinSize)
    }

    private func item(_ action: Action) -> some View {
        Button(action.title) {
            NotificationCenter.default.post(name: performAction, object: action.rawValue)
        }
            .keyboardShortcut(action.key, modifiers: action.modifiers)
    }
}

@MainActor
final class SharedWorkbenchState: ObservableObject {
    let shelf: ProjectShelf
    let weChatClawBot: WeChatClawBotController
    let scheduledTasks: ScheduledTaskStore
    let collaboration: CollaborationState
    let changes = GitChanges()
    let inspector = StationInspectorState()
    @Published var worktreeFileContext: (project: URL, root: URL)?
    @Published var scheduledTasksPanelProject: String?
    var hasActiveWork: Bool { shelf.projects.contains(where: \.hasExecutingSessions) || scheduledTasks.hasActiveExecutions }
    init() {
        shelf = Desktop.launchShelf()
        collaboration = CollaborationState()
        weChatClawBot = WeChatClawBotController(shelf: shelf, collaboration: collaboration)
        scheduledTasks = ScheduledTaskStore(shelf: shelf)
    }
}

/// Keep the station's view tree alive while its window is hidden, including drafts.
@MainActor
final class StationWindowDelegate: NSObject, NSWindowDelegate {
    private let originalDelegate: NSWindowDelegate?

    init(forwarding delegate: NSWindowDelegate?) {
        originalDelegate = delegate
        super.init()
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        sender.orderOut(nil)
        return false
    }

    override func responds(to selector: Selector!) -> Bool {
        super.responds(to: selector) || originalDelegate?.responds(to: selector) == true
    }

    override func forwardingTarget(for selector: Selector!) -> Any? {
        if originalDelegate?.responds(to: selector) == true { return originalDelegate }
        return super.forwardingTarget(for: selector)
    }
}

private struct WindowChrome: NSViewRepresentable {
    final class Host: NSView {
        private var configured = false
        private var stationDelegate: StationWindowDelegate?
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            guard let window, !configured else { return }
            configured = true
            let delegate = StationWindowDelegate(forwarding: window.delegate)
            stationDelegate = delegate
            window.delegate = delegate
            window.titlebarAppearsTransparent = true
            window.titleVisibility = .hidden
            window.isMovableByWindowBackground = false
            for kind: NSWindow.ButtonType in [.closeButton, .miniaturizeButton, .zoomButton] {
                window.standardWindowButton(kind)?.isHidden = false
            }
            if ProcessInfo.processInfo.arguments.contains("--match-display"), let screen = window.screen ?? NSScreen.main {
                DispatchQueue.main.async { window.setFrame(screen.visibleFrame, display: true) }
            }
        }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
    func makeNSView(context: Context) -> Host { Host() }
    func updateNSView(_ nsView: Host, context: Context) {}
}

private struct TitleDrag: NSViewRepresentable {
    final class Strip: NSView {
        override func mouseDown(with event: NSEvent) {
            if event.clickCount == 2 { window?.zoom(nil) }
            else { window?.performDrag(with: event) }
        }
    }
    func makeNSView(context: Context) -> Strip { Strip() }
    func updateNSView(_ nsView: Strip, context: Context) {}
}

private struct Desktop: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.openWindow) private var openWindow
    @ObservedObject var shelf: ProjectShelf
    @ObservedObject var changes: GitChanges
    @State private var inspectorState: StationInspectorState
    @ObservedObject var shared: SharedWorkbenchState
    @StateObject private var sub2APIBilling = Sub2APIBillingMonitor.shared
    @AppStorage("oneRestore") private var restore = true
    @ObservedObject private var themeAppearance = ThemeAppearance.shared
    private var theme: String { themeAppearance.effectiveTheme }
    @AppStorage("oneBackdrop") private var backdrop = "光学极光"
    @AppStorage("oneStill") private var still = false
    @State private var detail: StationDestination?
    @State private var detailOrigin: CGPoint = .zero
    @State private var filesOpen = false
    @State private var worktreeFileContext: (project: URL, root: URL)?
    @AppStorage("nullwave.projectIndexWidth") private var projectIndexWidth = 244.0
    @State private var splitProjects = Set<URL>()
    @State private var splitFraction: CGFloat = 0.33
    @State private var layer: Layer?
    @State private var sidebar = true
    @State private var drafts: [UUID: String] = [:]
    @State private var blockedReference: (slot: WorkspaceSlot, token: String)?
    @State private var referenceConnection: (id: UUID, observation: AnyCancellable)?
    @State private var restoringReference = false
    @State private var wheelProject: Workspace?
    @State private var wheelCenter: CGPoint = .zero
    @State private var menuTarget: TargetSessionMenu?
    @State private var renameText = ""
    @State private var renameProblem: String?
    @State private var renaming = false
    private var workspace: Workspace { shelf.current }
    private var detailOpenMotion: Animation? {
        reduceMotion ? nil : .spring(response: 0.26, dampingFraction: 0.92)
    }
    private var detailCloseMotion: Animation? {
        reduceMotion ? nil : .easeOut(duration: 0.16)
    }
    private var popupMotion: Animation? {
        reduceMotion ? nil : .easeOut(duration: 0.16)
    }

    init(shelf: ProjectShelf, changes: GitChanges, inspector: StationInspectorState, shared: SharedWorkbenchState) {
        self.shelf = shelf
        self.changes = changes
        _inspectorState = State(initialValue: inspector)
        self.shared = shared
    }
    private var draft: Binding<String> {
        let id = workspace.selectedID
        return Binding(get: { id.flatMap { drafts[$0] } ?? "" }, set: { value in
            if let id { drafts[id] = value }
        })
    }

    private var stationTopBar: some View {
        OneTopBar(shelf: shelf, workspace: workspace, sub2APIBilling: sub2APIBilling, sidebar: sidebar,
                  overviewOpen: detail == .matrix, usageOpen: detail == .dashboard,
                  onPrompts: showPrompts, onHandoff: openHandoff,
                  onSessionStatus: { owner, slot in
                      shelf.activate(owner)
                      owner.selectSlot(slot.id)
                      shelf.markCompletionSeen(slot, in: owner)
                      navigate(.terminal)
                  },
                  onDashboard: openDashboard, run: run, onSummary: showSummaryItem)
            .background(TitleDrag())
    }

    private func projectSidebar(width: CGFloat) -> some View {
        OneSidebar(shelf: shelf, workspace: workspace, scheduledTasks: shared.scheduledTasks,
                   filesOpen: filesOpen,
                   overviewOpen: detail == .matrix, usageOpen: detail == .dashboard,
                   collaborationOpen: detail == .collaboration,
                   scheduledTasksOpen: detail == .scheduledTasks, archivesOpen: archiveLayerOpen,
                   onOverview: showOverview, onUsage: showUsage,
                   onCollaboration: showCollaboration,
                   onFiles: openFiles, onWorktreeFiles: openWorktreeFiles,
                   onOpen: chooseProject, onNew: showNewProject, onArchives: showArchives,
                   onScheduledTasks: showScheduledTasks,
                   onSelect: select, onResume: resumeThread, onStep: stepSession,
                   onWheel: showAgentWheel, onSessionMenu: showSessionMenu)
            .frame(width: width)
    }

    private func showOverview(_ point: CGPoint) { toggleDetail(.matrix, from: point) }
    private func showUsage(_ point: CGPoint) { toggleDetail(.dashboard, from: point) }
    private func showCollaboration(_ point: CGPoint) { toggleDetail(.collaboration, from: point) }
    private func openFiles() {
        worktreeFileContext = nil
        shared.worktreeFileContext = nil
        navigate(.files)
    }
    private func openWorktreeFiles(owner: Workspace, root: URL) {
        let context = (owner.projectURL ?? root, root)
        worktreeFileContext = context
        shared.worktreeFileContext = context
        shelf.activate(owner)
        navigate(.files)
    }
    private func showNewProject() { show(.newProject) }
    private func showArchives() { layer = .archive }
    private func showAgentWheel(owner: Workspace, point: CGPoint) {
        wheelProject = owner
        wheelCenter = point
        layer = .wheel
    }

    var body: some View {
        GeometryReader { geometry in
            let width = geometry.size.width
            let limits: ClosedRange<CGFloat> = 176...max(176, min(540, width - 540))
            let sideWidth = min(limits.upperBound, max(limits.lowerBound, projectIndexWidth))
            ZStack {
                ZStack {
                    OneStyle.background(theme)
                    VStack(spacing: 0) {
                        stationTopBar
                        HStack(spacing: 0) {
                            if sidebar {
                                projectSidebar(width: sideWidth)
                                StationColumnDivider(width: $projectIndexWidth, visibleWidth: sideWidth,
                                                     limits: limits, defaultWidth: 244, label: "调整项目与会话列表宽度")
                            }
                            workspaceColumn
                                .frame(maxWidth: .infinity, maxHeight: .infinity)
                                .anchorPreference(key: StationWorkAreaBounds.self, value: .bounds) { $0 }
                        }
                        .padding(.trailing, 6)
                        StationToolStrip(shelf: shelf, splitOpen: splitVisible, run: run)
                    }.disabled(layer != nil)
                    OneBackdrop(scene: backdrop, still: still).allowsHitTesting(false).accessibilityHidden(true)
                }
                .overlayPreferenceValue(StationWorkAreaBounds.self) { anchor in
                    GeometryReader { space in
                        if let detail {
                            detailOverlay(detail, in: space.size, workArea: anchor.map { space[$0] })
                        }
                    }
                }
                if let layer {
                    popup(layer, in: geometry.size)
                        .transition(.opacity)
                }
                // Initialize the radial launcher while the workspace is idle so the first
                // project click can display its dial without paying the view construction cost.
                OneAgentWheel(projectName: "", center: .zero, onSelect: { _ in }, onClose: {}, onNewNative: {}, keyboardEnabled: false)
                    .frame(width: 1, height: 1)
                    .opacity(0.001)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }.coordinateSpace(name: "oneDesktop")
                .animation(popupMotion, value: layer)
                .oneUsageOverlay(enabled: layer == nil)
        }
        .background(WindowChrome()).ignoresSafeArea()
        .frame(minWidth: 800, minHeight: 510)
        .tint(NWInk.green).foregroundStyle(NWInk.text)
        .alert("当前会话已被占用", isPresented: Binding(
            get: { blockedReference != nil }, set: { if !$0 { blockedReference = nil } }
        ), presenting: blockedReference) { request in
            Button("重试写入连接") {
                guard isCurrent(request.slot) else { return }
                request.slot.session.retryWriting()
                waitForWriter(request.slot, token: request.token)
            }
            Button("新建会话并引用") {
                guard isCurrent(request.slot) else { return }
                workspace.newThread()
                if let id = workspace.selectedID, id != request.slot.id {
                    insertReference(request.token, into: id)
                }
            }
            Button("取消", role: .cancel) {}
        } message: { request in
            Text(verbatim: "其他 Codex 客户端正在使用「\(request.slot.title)」，当前会话只读。请在另一客户端关闭该会话后重试，或将 \(request.token) 加入新会话草稿。")
        }
        .alert("会话正在恢复，请稍后再试", isPresented: $restoringReference) {}
        .onChange(of: workspace.selectedID) { id in
            if referenceConnection?.id != id { referenceConnection = nil }
            if let id, let slot = workspace.slots.first(where: { $0.id == id }) {
                shelf.markCompletionSeen(slot, in: workspace)
            }
        }
        .onChange(of: shelf.snapshot) { _ in shelf.save(enabled: restore) }
        .onChange(of: shelf.current.projectURL) { current in
            if worktreeFileContext?.project != current { worktreeFileContext = nil }
            if shared.worktreeFileContext?.project != current { shared.worktreeFileContext = nil }
        }
        .onChange(of: restore) { enabled in shelf.save(enabled: enabled) }
        .task {
            shared.scheduledTasks.start()
            if let project = workspace.projectURL {
                shared.collaboration.activate(projectURL: project, workspace: workspace)
            }
        }
        .onChange(of: workspace.projectURL) { project in
            if let project { shared.collaboration.activate(projectURL: project, workspace: workspace) }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.willTerminateNotification)) { _ in
            shelf.save(enabled: restore)
            shared.collaboration.client.shutdown()
            for project in shelf.projects {
                for slot in project.slots { slot.terminal?.close() }
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            shelf.refreshBranches()
            if workspace.canOpenThread { workspace.refreshHistory() }
        }
        .onReceive(NotificationCenter.default.publisher(for: .showSystemResources)) { _ in layer = nil }
        .onReceive(NotificationCenter.default.publisher(for: performAction)) { note in
            if let text = note.object as? String, let action = Action(rawValue: text) { run(action) }
        }
        .onReceive(NotificationCenter.default.publisher(for: launchCLI)) { note in
            guard let raw = note.object as? String, let tool = WorkbenchTool(rawValue: raw) else { return }
            launchTool(tool)
        }
        .onReceive(NotificationCenter.default.publisher(for: Notification.Name("local.codexworkbench.archiveThread"))) { note in
            guard let id = note.object as? String else { return }
            let owner = workspaceOwningConversation(id)
            owner?.archiveThread(id)
        }
        .onReceive(NotificationCenter.default.publisher(for: Notification.Name("local.codexworkbench.deleteThread"))) { note in
            guard let id = note.object as? String else { return }
            workspaceOwningConversation(id)?.deleteThread(id)
        }
        .onExitCommand {
            if layer != nil { layer = nil }
            else if detail != nil { closeDetail() }
            else if filesOpen { navigate(.terminal) }
        }
        .onReceive(NotificationCenter.default.publisher(for: Notification.Name("nullwave.focusFileIndex"))) { _ in
            if !filesOpen { navigate(.files) }
        }
    }

    private var splitVisible: Bool {
        guard let project = workspace.projectURL else { return false }
        return splitProjects.contains(project) && workspace.splitTerminal != nil && workspace.splitTerminalID != workspace.selectedID
    }

    private var archiveLayerOpen: Bool {
        if case .archive? = layer { return true }
        return false
    }

    private var workspaceColumn: some View {
        GeometryReader { space in
            VStack(spacing: 0) {
                if filesOpen {
                    StationInspector(workspace: workspace, changes: changes, state: inspectorState,
                                     projectOverride: worktreeFileContext?.root,
                                     onClose: { navigate(.terminal) }, onReference: reference,
                                     onReferenceRange: reference)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    ConversationInspector(workspace: workspace, files: inspectorState,
                                          onReference: reference, onReferenceRange: reference) {
                        OneTerminal(workspace: workspace, draft: draft, onNew: startThread, onOpen: chooseProject,
                                    onLaunchTool: launchTool, onStartPrompt: { prompt in
                                        workspace.newCodexSession { $0.send(prompt) }
                                    }, onOpenRecent: { url in openProject(url) }, onStartDraft: { text in
                                        workspace.newThread()
                                        if let id = workspace.selectedID { drafts[id] = text }
                                    })
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                            .clipShape(RoundedRectangle(cornerRadius: 13, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: 13, style: .continuous).strokeBorder(NWInk.edge).allowsHitTesting(false))
                    }
                }
                if splitVisible, let shell = workspace.splitTerminal {
                    StationResizeHandle(fraction: $splitFraction, available: space.size.height, limits: 0.22...0.59)
                    ToolTerminalView(terminal: shell, isPrimary: false)
                        .id(shell.id)
                        .frame(height: max(82, space.size.height * splitFraction))
                        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(NWInk.edge).allowsHitTesting(false))
                }
            }
        }
    }

    @ViewBuilder private func detailOverlay(_ destination: StationDestination, in size: CGSize, workArea: CGRect?) -> some View {
        let limits: ClosedRange<CGFloat> = 176...max(176, min(540, size.width - 540))
        let sidebarWidth = min(limits.upperBound, max(limits.lowerBound, CGFloat(projectIndexWidth)))
        let sidebarEdge = sidebar ? 6 + sidebarWidth + 8 : 8
        let scheduledTasks = destination == .scheduledTasks
        let fallback = CGRect(x: sidebarEdge, y: 54, width: max(320, size.width - sidebarEdge),
                              height: max(270, size.height - 54))
        let scheduledFallback = CGRect(x: sidebar ? sidebarEdge : 6, y: 54,
                                       width: max(1, size.width - (sidebar ? sidebarEdge : 6) - 6),
                                       height: max(1, size.height - 54 - 39))
        let panelFrame = workArea ?? (scheduledTasks ? scheduledFallback : fallback)
        let shape = RoundedRectangle(cornerRadius: scheduledTasks ? 13 : 16, style: .continuous)
        let originX = min(1, max(0, (detailOrigin.x - panelFrame.minX) / max(1, panelFrame.width)))
        let originY = min(1, max(0, (detailOrigin.y - panelFrame.minY) / max(1, panelFrame.height)))
        let origin = UnitPoint(x: originX, y: originY)
        let panelTransition: AnyTransition = reduceMotion
            ? .opacity
            : .asymmetric(
                insertion: .scale(scale: 0.97, anchor: origin).combined(with: .opacity),
                removal: .scale(scale: 0.985, anchor: origin).combined(with: .opacity)
            )
        Color.black.opacity(scheduledTasks ? (OneStyle.isLight(theme) ? 0.08 : 0.12) : 0.22)
            .ignoresSafeArea()
            .contentShape(Rectangle())
            .onTapGesture { closeDetail() }
            .transition(.opacity)
        HStack(spacing: 0) {
            ZStack(alignment: .topTrailing) {
                if destination == .matrix {
                    OneMatrix(shelf: shelf, workspace: workspace, onSelect: openOverviewSession, onNew: startThread)
                } else if destination == .scheduledTasks {
                    ScheduledTasksPanel(store: shared.scheduledTasks, projects: shelf.projects.compactMap(\.projectURL),
                                        projectPath: shared.scheduledTasksPanelProject,
                                        defaultProjectPath: workspace.projectURL?.path,
                                        onOpenConversation: openScheduledTaskConversation,
                                        onClose: closeDetail)
                } else if destination == .collaboration {
                    CollaborationWorkspaceView(projectURL: workspace.projectURL, workspace: workspace,
                                               state: shared.collaboration, onOpenAgentThread: { threadID, workingDirectory in
                        workspace.openCollaborationSession(threadID: threadID, workingDirectory: workingDirectory)
                        closeDetail()
                    })
                } else {
                    OneDashboard(shelf: shelf, workspace: workspace)
                }
            }
            .frame(width: panelFrame.width, height: panelFrame.height, alignment: .topLeading)
            .background(scheduledTasks ? NWInk.base : NWInk.panel)
            .clipShape(shape)
            .overlay(shape.strokeBorder(NWInk.edge).allowsHitTesting(false))
            .shadow(color: .black.opacity(scheduledTasks ? 0.12 : 0.38),
                    radius: scheduledTasks ? 10 : 24, y: scheduledTasks ? 3 : 12)
        }
        .padding(.top, panelFrame.minY)
        .padding(.leading, panelFrame.minX)
        .padding(.trailing, max(0, size.width - panelFrame.maxX))
        .padding(.bottom, max(0, size.height - panelFrame.maxY))
        .transition(panelTransition)
    }

    @ViewBuilder private func popup(_ which: Layer, in size: CGSize) -> some View {
        if which == .wheel, let owner = wheelProject {
            OneAgentWheel(projectName: owner.projectURL?.lastPathComponent ?? "", center: wheelCenter == .zero ? CGPoint(x: size.width * 0.5, y: size.height * 0.5) : wheelCenter,
                          onSelect: { tool in
                              if owner.projectURL != nil { openInTerminal(tool, in: owner) }
                              else { layer = nil; launchTool(tool) }
                          }, onClose: { layer = nil }, onNewNative: {
                              if owner.projectURL != nil { shelf.activate(owner) }
                              layer = nil
                              startThread()
                          })
        } else if which == .sessionMenu, let menuTarget {
            SessionContextMenu(target: menuTarget, select: menuAction, dismiss: { layer = nil })
        } else if which == .prompts {
            Color.black.opacity(0.001).onTapGesture { layer = nil }
            HStack {
                Spacer()
                PromptDrawer(messages: workspace.selectedSlot?.promptMessages ?? [], tool: workspace.selectedSlot?.tool ?? .codex, fill: { text in
                    if workspace.session.isReadOnly { copy(text); layer = nil }
                    else {
                        if let terminal = workspace.selectedSlot?.terminal { terminal.paste(text) }
                        else { draft.wrappedValue = text }
                        navigate(.terminal)
                    }
                }, close: { layer = nil })
                .frame(width: min(385, size.width * 0.42))
            }.padding(9).padding(.top, 36)
        } else {
            (which == .newProject ? Color.black.opacity(0.001) : OneStyle.background(theme).opacity(0.55))
                .onTapGesture { layer = nil }
            switch which {
            case .handoff:
                if let id = workspace.selectedID {
                    HandoffSheet(owner: workspace, slotID: id, start: { tool, brief in
                        startWithPrompt(tool, in: workspace, prompt: brief)
                    }, close: { layer = nil }).id(id).padding(20)
                }
            case .rename:
                renamePanel
            case .palette:
                VStack {
                    Palette(hasProject: workspace.projectURL != nil, run: run, close: { layer = nil })
                        .frame(width: min(596, size.width - 32), height: min(446, size.height - 44))
                    Spacer(minLength: 0)
                }.padding(.top, min(83, max(12, size.height - 458)))
            case .newProject:
                ProjectLauncher(project: workspace.projectURL,
                                choose: { chooseProject(starting: $0) },
                                create: createProject, close: { layer = nil })
                    .padding(20)
            case .archive:
                ArchivePanel(shelf: shelf,
                             restoreProject: { shelf.restoreArchivedProject($0); layer = nil },
                             restoreThread: { saved, thread in
                                 if let owner = shelf.projects.first(where: { $0.projectURL?.path == saved.path }) {
                                     shelf.activate(owner)
                                     owner.restoreArchivedThread(thread.id, summary: thread)
                                 } else {
                                     shelf.restoreArchivedProject(saved)
                                     if let owner = shelf.projects.first(where: { $0.projectURL?.path == saved.path }) {
                                         owner.restoreArchivedThread(thread.id, summary: thread)
                                     }
                                 }
                                 layer = nil
                                 navigate(.terminal)
                             },
                             restoreTerminal: { saved, terminal in
                                 if let owner = shelf.projects.first(where: { $0.projectURL?.path == saved.path }) {
                                     shelf.activate(owner)
                                     owner.restoreArchivedTerminal(terminal)
                                 } else {
                                     shelf.restoreArchivedProject(saved)
                                     if let owner = shelf.projects.first(where: { $0.projectURL?.path == saved.path }) {
                                         owner.restoreArchivedTerminal(terminal)
                                     }
                                 }
                                 layer = nil
                                 navigate(.terminal)
                             },
                             deleteProject: { saved in
                                 shelf.permanentlyDeleteArchivedProject(saved)
                             },
                             deleteThread: { saved, thread, completion in
                                 shelf.permanentlyDeleteArchivedThread(thread, from: saved, completion: completion)
                             },
                             deleteTerminal: { saved, terminal in
                                 shelf.permanentlyDeleteArchivedTerminal(terminal, from: saved)
                             },
                             close: { layer = nil })
                    .padding(20)
            case .prompts, .wheel, .sessionMenu: EmptyView()
            }
        }
    }

    private func show(_ target: Layer) { layer = layer == target ? nil : target }

    private var renamePanel: some View {
        VStack(alignment: .leading, spacing: 12) {
            Label("重命名会话", systemImage: "pencil").font(.headline)
            TextField("会话名称", text: $renameText).textFieldStyle(.roundedBorder).onSubmit(saveName)
            if let renameProblem { Text(renameProblem).font(.caption).foregroundStyle(.orange) }
            HStack {
                Spacer()
                Button("取消") { layer = nil }.keyboardShortcut(.cancelAction)
                Button("保存", action: saveName).keyboardShortcut(.defaultAction)
                    .disabled(renaming || renameText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }.padding(17).frame(width: 345).background(popColor, in: RoundedRectangle(cornerRadius: 9))
            .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(.white.opacity(0.13)))
    }

    private func saveName() {
        guard !renaming, let target = menuTarget else { return }
        let slotID: UUID?
        let nativeID: String?
        switch target.entry {
        case .live(let slot): slotID = slot.id; nativeID = slot.nativeID
        case .saved(let row): slotID = nil; nativeID = row.id
        }
        renaming = true
        target.owner.rename(slotID: slotID, nativeID: nativeID, to: renameText) { problem in
            renaming = false
            if layer == .rename { renameProblem = problem; if problem == nil { layer = nil } }
        }
    }

    private func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    private func launchTool(_ tool: WorkbenchTool) {
        if workspace.projectURL == nil { pickProject(starting: nil) }
        openInTerminal(tool, in: workspace)
    }

    private func openInTerminal(_ tool: WorkbenchTool, in owner: Workspace) {
        guard owner.openTerminal(tool) != nil else { return }
        shelf.activate(owner)
        navigate(.terminal)
    }

    private func startWithPrompt(_ tool: WorkbenchTool, in owner: Workspace, prompt: String) {
        shelf.activate(owner)
        navigate(.terminal)
        if tool == .codex {
            owner.newCodexSession { $0.send(prompt) }
        } else {
            owner.openTerminal(tool, initialPrompt: prompt)
        }
    }

    private func openHandoff() { if workspace.selectedID != nil { layer = .handoff } }

    private func menuAction(_ choice: SessionMenuChoice) {
        guard let target = menuTarget else { return }
        let owner = target.owner
        layer = nil
        switch choice {
        case .rename:
            switch target.entry {
            case .live(let slot): renameText = slot.title
            case .saved(let row): renameText = owner.displayTitle(for: row)
            }
            renameProblem = nil
            layer = .rename
        case .sessionID:
            switch target.entry {
            case .live(let slot):
                if let current = owner.slots.first(where: { $0.id == slot.id }) { copy(current.contextMenuSessionID) }
            case .saved(let row): copy(row.id)
            }
        case .archive:
            shelf.activate(owner)
            owner.archive(target.entry)
        case .close:
            owner.requestClose(target.entry)
            if case .live(let slot) = target.entry { drafts[slot.id] = nil }
        case .split:
            if case .live(let slot) = target.entry, slot.terminal != nil, let project = owner.projectURL {
                shelf.activate(owner)
                filesOpen = false
                owner.placeInSplit(slot.id)
                splitProjects.insert(project)
            }
        case .review(let tool):
            shelf.activate(owner)
            navigate(.terminal)
            if tool == .codex {
                owner.newCodexSession { $0.startReviewOfWorkingTree() }
            } else {
                startWithPrompt(tool, in: owner, prompt: "请审查当前项目尚未提交的修改，包括暂存、未暂存和新增的文件。请报告具体问题、文件位置及影响。")
            }
        case .reviewCodexCLI:
            shelf.activate(owner)
            navigate(.terminal)
            owner.openTerminal(.codex,
                               name: "Codex CLI 审查",
                               initialPrompt: "请审查当前项目尚未提交的修改，并报告具体问题、文件位置及影响。",
                               reviewsUncommittedChanges: true)
        case .prompts, .handoff:
            shelf.activate(owner)
            switch target.entry {
            case .live(let slot):
                shelf.markCompletionSeen(slot, in: owner)
                owner.selectSlot(slot.id)
            case .saved(let row): owner.resumeThread(row.id)
            }
            navigate(.terminal)
            if case .prompts = choice { layer = .prompts } else { openHandoff() }
        }
    }

    private func showSummaryItem(_ item: ConversationSummaryAction) {
        guard let project = workspace.projectURL, let slot = workspace.selectedSlot else { return }
        switch item {
        case .changes(let root):
            closeDetail()
            let readOnly = root.standardizedFileURL != project.standardizedFileURL
            worktreeFileContext = readOnly ? (project, root) : nil
            shared.worktreeFileContext = worktreeFileContext
            inspectorState.files(for: root, readOnly: readOnly).requestGitChanges()
            navigate(.files)
        case .sources:
            navigate(.terminal)
            inspectorState.tabs(for: workspace).openSources()
        case .file(let link):
            navigate(.terminal)
            inspectorState.tabs(for: workspace).openFile(link)
        case .childThread(let id, let path):
            navigate(.terminal)
            let resolved = slot.session.childThreadID(id, path: path) ?? id
            inspectorState.tabs(for: workspace).openThread(resolved, path: path)
        case .add:
            let panel = NSOpenPanel()
            panel.allowsMultipleSelection = true
            panel.canChooseDirectories = false
            panel.begin { response in
                guard response == .OK, isCurrent(slot) else { return }
                navigate(.terminal)
                let images = panel.urls.filter { UTType(filenameExtension: $0.pathExtension)?.conforms(to: .image) == true }
                if !images.isEmpty { slot.session.imageDraft.addFiles(images) }
                let files = panel.urls.filter { !images.contains($0) }.map { ComposerFileReference.text($0.path) }
                if !files.isEmpty { insertReference(files.joined(separator: " "), into: slot.id) }
            }
        }
    }

    private func navigate(_ target: StationDestination) {
        layer = nil
        switch target {
        case .terminal:
            closeDetail()
            filesOpen = false
            worktreeFileContext = nil
            shared.worktreeFileContext = nil
            focusConsole()
        case .files:
            if workspace.projectURL == nil {
                chooseProject()
                guard workspace.projectURL != nil else { return }
            }
            closeDetail()
            filesOpen = true
        case .matrix, .dashboard, .scheduledTasks, .collaboration:
            withAnimation(detailOpenMotion) {
                detailOrigin = CGPoint(x: 0, y: 82)
                detail = target
            }
        }
    }

    private func openScheduledTaskConversation(_ run: ScheduledTaskRun) {
        let project = URL(fileURLWithPath: run.projectPath, isDirectory: true).standardizedFileURL.resolvingSymlinksInPath()
        shelf.open(project)
        guard let owner = shelf.projects.first(where: { $0.projectURL == project }) else { return }
        if let slot = owner.slots.first(where: { $0.conversationID == run.conversationID }) {
            shelf.markCompletionSeen(slot, in: owner)
            owner.selectSlot(slot.id)
            navigate(.terminal)
        } else if let id = run.conversationID {
            owner.openScheduledConversation(id: id, title: run.taskName, agent: run.agent)
            navigate(.terminal)
        }
    }

    private func workspaceOwningConversation(_ id: String) -> Workspace? {
        for candidate in shelf.projects {
            if candidate.slots.contains(where: { $0.nativeID == id }) || candidate.history.contains(where: { $0.id == id }) {
                return candidate
            }
        }
        return nil
    }

    private func showScheduledTasks(_ projectPath: String?) {
        shared.scheduledTasksPanelProject = projectPath
        navigate(.scheduledTasks)
    }

    private func showSessionMenu(owner: Workspace, entry: SidebarEntry, point: CGPoint) {
        menuTarget = TargetSessionMenu(owner: owner, entry: entry, point: point)
        layer = .sessionMenu
    }

    private func showPrompts() { show(.prompts) }
    private func openDashboard() { navigate(.dashboard) }

    private func toggleDetail(_ target: StationDestination, from point: CGPoint) {
        layer = nil
        if detail == target {
            withAnimation(detailCloseMotion) {
                detail = nil
            }
        } else {
            withAnimation(detailOpenMotion) {
                detailOrigin = point
                detail = target
            }
        }
    }

    private func closeDetail() {
        guard detail != nil else { return }
        withAnimation(detailCloseMotion) {
            detail = nil
        }
    }

    private func focusConsole() {
        DispatchQueue.main.async {
            NotificationCenter.default.post(name: Notification.Name("nullwave.focusConsole"), object: nil)
        }
    }

    private func stepSession(_ offset: Int) {
        let ids = workspace.sidebarEntries?.compactMap { entry -> UUID? in
            guard case .live(let slot) = entry else { return nil }
            return slot.id
        } ?? workspace.slots.map(\.id)
        guard !ids.isEmpty else { return }
        let start = ids.firstIndex { $0 == workspace.selectedID } ?? (offset > 0 ? -1 : 0)
        select(ids[(start + offset + ids.count) % ids.count])
    }

    private func toggleSplit() {
        if workspace.projectURL == nil { chooseProject() }
        guard let project = workspace.projectURL else { return }
        if splitVisible {
            splitProjects.remove(project)
        } else {
            workspace.prepareSplitShell()
            splitProjects.insert(project)
        }
    }

    private func openProject(_ url: URL) {
        shelf.open(url)
        if workspace.projectURL == url.standardizedFileURL.resolvingSymlinksInPath() {
            NSDocumentController.shared.noteNewRecentDocumentURL(url)
        }
        navigate(.terminal)
    }
    private func startThread() {
        guard let project = workspace.projectURL else { pickProject(starting: .codex); return }
        if workspace.browser.phase == .failed { shelf.open(project) }
        workspace.newThread()
        navigate(.terminal)
    }
    private func select(_ id: UUID) {
        if let slot = workspace.slots.first(where: { $0.id == id }) {
            shelf.markCompletionSeen(slot, in: workspace)
        }
        workspace.selectSlot(id)
        navigate(.terminal)
    }
    private func openOverviewSession(_ owner: Workspace, _ entry: SidebarEntry) {
        shelf.activate(owner)
        switch entry {
        case .live(let slot):
            shelf.markCompletionSeen(slot, in: owner)
            owner.selectSlot(slot.id)
        case .saved(let thread): owner.resumeThread(thread.id)
        }
        navigate(.terminal)
    }
    private func resumeThread(_ id: String) {
        workspace.resumeThread(id)
        navigate(.terminal)
    }
    private func reference(_ path: String) {
        reference(path, token: ComposerFileReference.text(path))
    }

    private func reference(_ path: String, _ startLine: Int, _ endLine: Int) {
        reference(path, token: ComposerFileReference.range(path, startLine: startLine, endLine: endLine))
    }

    private func reference(_ path: String, token: String) {
        switch workspace.fileReferenceTarget() {
        case .restoring:
            restoringReference = true
        case .connecting(let slot):
            waitForWriter(slot, token: token)
        case .occupied(let slot):
            blockedReference = (slot, token)
        case .ready(let slot):
            if let terminal = slot.terminal {
                let value = terminal.tool == .shell ? "'" + path.replacingOccurrences(of: "'", with: "'\\''") + "'" : token
                terminal.paste(" " + value + " ")
                navigate(.terminal)
            } else {
                insertReference(token, into: slot.id)
            }
        }
    }

    private func isCurrent(_ slot: WorkspaceSlot) -> Bool {
        workspace.selectedID == slot.id && workspace.session === slot.session
    }

    private func waitForWriter(_ slot: WorkspaceSlot, token: String) {
        // Initialization briefly publishes .ready before thread/resume starts.
        let observation = slot.session.$phase.receive(on: DispatchQueue.main)
            .first { _ in slot.session.phase != .connecting }
            .sink { _ in
                referenceConnection = nil
                guard isCurrent(slot) else { return }
                if slot.session.isReadOnly {
                    blockedReference = (slot, token)
                } else {
                    insertReference(token, into: slot.id)
                }
            }
        referenceConnection = (slot.id, observation)
    }

    private func insertReference(_ token: String, into id: UUID) {
        let existing = drafts[id] ?? ""
        let space = existing.last.map { $0.isWhitespace ? "" : " " } ?? ""
        drafts[id] = existing + space + token + " "
        navigate(.terminal)
    }

    @MainActor fileprivate static func launchShelf() -> ProjectShelf {
        let shelf = ProjectShelf()
        let restore = UserDefaults.standard.object(forKey: "oneRestore") as? Bool ?? true
        let args = ProcessInfo.processInfo.arguments
        let directory: URL?
        if let i = args.firstIndex(of: "--project"), args.indices.contains(i + 1) {
            directory = URL(fileURLWithPath: args[i + 1], isDirectory: true)
        } else {
            directory = nil
        }
        shelf.launch(explicitDirectory: directory, restoreEnabled: restore)
        return shelf
    }
    private func chooseProject() { pickProject(starting: nil) }

    private func pickProject(starting tool: WorkbenchTool?) {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false; panel.canChooseDirectories = true; panel.allowsMultipleSelection = false
        panel.directoryURL = workspace.projectURL; panel.prompt = "打开项目"
        if panel.runModal() == .OK, let url = panel.url {
            openProject(url, starting: tool)
        }
    }
    private func openProject(_ url: URL, starting tool: WorkbenchTool?) {
        openProject(url)
        guard let tool, workspace.projectURL == url.standardizedFileURL.resolvingSymlinksInPath() else { return }
        if tool == .codex { startThread() }
        else { openInTerminal(tool, in: workspace) }
    }

    private func chooseProject(starting option: ProjectStartOption?) {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false; panel.canChooseDirectories = true; panel.allowsMultipleSelection = false
        panel.directoryURL = workspace.projectURL; panel.prompt = "打开项目"
        if panel.runModal() == .OK, let url = panel.url {
            openProject(url, starting: option)
        }
    }

    private func openProject(_ url: URL, starting option: ProjectStartOption?) {
        openProject(url)
        guard let option, workspace.projectURL == url.standardizedFileURL.resolvingSymlinksInPath() else { return }
        if option == .codexWorkbench { startThread() }
        else { openInTerminal(option.tool, in: workspace) }
    }

    private func createProject(named name: String, in parent: URL, starting option: ProjectStartOption?) -> String? {
        let folder = parent.appendingPathComponent(name, isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
            openProject(folder, starting: option)
            return nil
        } catch { return error.localizedDescription }
    }
    private func run(_ action: Action) {
        if action == .palette { show(.palette); return }
        layer = nil
        switch action {
        case .open: chooseProject()
        case .project: show(.newProject)
        case .new: startThread()
        case .newClaude: launchTool(.claude)
        case .newShell: launchTool(.shell)
        case .codexCLI: launchTool(.codex)
        case .quickFile, .contentSearch:
            navigate(.files)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
                NotificationCenter.default.post(name: Notification.Name("nullwave.searchProject"), object: action == .quickFile ? 0 : 1)
            }
        case .files:
            navigate(filesOpen ? .terminal : .files)
        case .dashboard: toggleDetail(.dashboard, from: CGPoint(x: 0, y: 82))
        case .matrix: toggleDetail(.matrix, from: CGPoint(x: 0, y: 82))
        case .scheduledTasks: showScheduledTasks(nil)
        case .collaboration: toggleDetail(.collaboration, from: CGPoint(x: 0, y: 82))
        case .archives: showArchives()
        case .terminal:
            closeDetail()
            navigate(.terminal)
        case .previousSession: stepSession(-1)
        case .nextSession: stepSession(1)
        case .splitTerminal: toggleSplit()
        case .launcher:
            wheelProject = workspace
            wheelCenter = .zero
            layer = .wheel
        case .sidebar: sidebar.toggle()
        case .palette: break
        case .settings: openWindow(id: WorkbenchApp.settingsWindowID)
        case .prompts: show(.prompts)
        }
    }
}

private let popColor = NWInk.panel
private let popText = NWInk.text
private let popMuted = NWInk.muted
private let popBlue = NWInk.green

private extension Action {
    var detail: String {
        switch self {
        case .new: return "在工作台中打开当前项目的 Codex 对话"
        case .newClaude: return "在当前项目中启动 Claude Code 交互终端"
        case .newShell: return "在当前项目中打开交互式命令行"
        case .codexCLI: return "在当前项目中启动 Codex 官方交互终端"
        case .project: return "创建新项目目录或选择已有文件夹并启动首个会话"
        case .open: return "选择目录并查看该项目的会话历史"
        case .matrix: return "查看多个项目的会话与运行状态"
        case .dashboard: return "按项目、模型和时间查看用量"
        case .scheduledTasks: return "查看和管理定时任务"
        case .archives: return "恢复或移除已归档项目"
        case .collaboration: return "组织多个 Agent 协作完成开发闭环"
        case .quickFile: return "按名称快速定位项目文件"
        case .contentSearch: return "搜索项目内容并跳转到匹配行"
        case .files: return "查看项目文件、编辑文本与检查 Git 差异"
        case .terminal: return "收起会话总览或用量，将焦点返回当前会话"
        case .launcher: return "从轮盘启动原生 Codex 对话或交互终端"
        case .splitTerminal: return "在会话下方打开或收起项目终端"
        case .previousSession: return "切到当前项目上一个已打开的会话"
        case .nextSession: return "切到当前项目下一个已打开的会话"
        case .prompts: return "查看当前会话的输入并填回草稿"
        case .sidebar: return "显示或隐藏项目侧栏"
        case .settings: return "打开工作台设置"
        case .palette: return ""
        }
    }

}

private struct Palette: View {
    let hasProject: Bool
    let run: (Action) -> Void
    let close: () -> Void
    @State private var query = ""
    @State private var selected: Action? = .new
    @State private var hovered: Action?
    private let groups: [(name: String, actions: [Action])] = [
        ("快速启动", [.launcher, .new, .newClaude, .newShell, .codexCLI]),
        ("项目与面板", [.open, .project, .files, .splitTerminal, .matrix, .dashboard, .scheduledTasks, .archives]),
        ("会话", [.terminal, .previousSession, .nextSession, .prompts]),
        ("视图与设置", [.sidebar, .settings])
    ]

    private var sections: [(name: String, actions: [Action])] {
        let key = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return groups.compactMap { group in
            let results = group.actions.filter { action in
                if !hasProject && [.terminal, .previousSession, .nextSession, .prompts].contains(action) { return false }
                let names = [action.title, action.rawValue, action.shortcut, description(action), group.name, action == .new ? "Agent" : ""]
                return key.isEmpty || names.contains { $0.localizedCaseInsensitiveContains(key) }
            }
            return results.isEmpty ? nil : (group.name, results)
        }
    }
    private var choices: [Action] { sections.flatMap(\.actions) }
    private func description(_ action: Action) -> String {
        if action == .new && !hasProject { return "选择项目文件夹并启动 Codex 会话" }
        return action.detail
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 14) {
                OneToolGlyph(tool: .codex, size: 17).foregroundColor(popBlue)
                PaletteSearch(query: $query, move: move, execute: execute, close: close)
                badge("\(choices.count)")
            }.padding(.horizontal, 16).frame(height: 47)
            Divider()
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(sections, id: \.name) { section in
                            Text(section.name).font(.system(size: 11, weight: .medium)).foregroundColor(popMuted)
                                .padding(.leading, 10).frame(height: 29, alignment: .bottomLeading).padding(.bottom, 3)
                            ForEach(section.actions, id: \.self) { action in
                                Button { run(action) } label: {
                                    HStack(spacing: 8) {
                                        Image(systemName: action.symbol).font(.system(size: 14))
                                            .frame(width: 20).foregroundColor(selected == action ? popBlue : popText)
                                        Text(action.title).font(.system(size: 13, weight: selected == action ? .semibold : .regular))
                                        Text(description(action)).font(.system(size: 11)).foregroundColor(popMuted).lineLimit(1)
                                        Spacer(minLength: 4)
                                        StationKeycap(text: action.shortcut)
                                    }
                                    .padding(.horizontal, 9).frame(height: 36)
                                    .background(RoundedRectangle(cornerRadius: 7).fill(Color.white.opacity(selected == action ? 0.10 : (hovered == action ? 0.045 : 0))))
                                    .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(selected == action ? popBlue.opacity(0.4) : .clear))
                                    .contentShape(Rectangle())
                                }.buttonStyle(.plain).padding(.vertical, 1.5).id(action)
                                    .onHover { inside in
                                        if inside { hovered = action } else if hovered == action { hovered = nil }
                                    }
                            }
                        }
                        if choices.isEmpty {
                            Text("没有匹配的命令").foregroundColor(popMuted).font(.system(size: 12))
                                .padding(14)
                        }
                    }.padding(.horizontal, 8).padding(.bottom, 6)
                }
                .onChange(of: selected) { action in
                    if let action { proxy.scrollTo(action) }
                }
            }
            Divider()
            HStack {
                Text("↑↓ 选择 · ↵ 执行 · Esc 关闭")
                Spacer()
                Text(Action.palette.shortcut)
            }.font(.system(size: 11)).foregroundColor(popMuted).padding(.horizontal, 15).frame(height: 29)
        }
        .foregroundColor(popText)
        .background(popColor, in: RoundedRectangle(cornerRadius: 13))
        .overlay(RoundedRectangle(cornerRadius: 13).strokeBorder(.white.opacity(0.12)))
        .shadow(color: .black.opacity(0.22), radius: 15, y: 6)
        .onChange(of: query) { _ in selected = choices.first }
        .onExitCommand(perform: close)
    }

    private func badge(_ text: String) -> some View {
        Text(text).font(.system(size: 10, design: .monospaced)).foregroundColor(popMuted)
            .padding(.horizontal, 6).frame(height: 22)
            .background(.white.opacity(0.025), in: RoundedRectangle(cornerRadius: 4))
            .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(.white.opacity(0.10)))
    }

    private func move(_ delta: Int) {
        let list = choices
        guard !list.isEmpty else { return }
        let index = selected.flatMap(list.firstIndex(of:)) ?? 0
        selected = list[(index + delta + list.count) % list.count]
    }

    private func execute() {
        if let action = choices.first(where: { $0 == selected }) ?? choices.first { run(action) }
    }
}

// Handle arrows in the actual field editor as well as Return and Escape.
// AppKit handles composition and text-editing shortcuts before issuing commands.
struct PaletteSearch: NSViewRepresentable {
    @Binding var query: String
    let move: (Int) -> Void
    let execute: () -> Void
    let close: () -> Void
    var placeholder = "搜索命令、工具或快捷键…"

    final class Field: NSTextField {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            guard window != nil else { return }
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                self.window?.makeFirstResponder(self)
            }
        }
    }

    final class Coordinator: NSObject, NSTextFieldDelegate {
        var parent: PaletteSearch
        init(_ parent: PaletteSearch) { self.parent = parent }

        func controlTextDidChange(_ note: Notification) {
            if let field = note.object as? NSTextField { parent.query = field.stringValue }
        }

        func control(_ control: NSControl, textView: NSTextView, doCommandBy command: Selector) -> Bool {
            guard !textView.hasMarkedText() else { return false }
            switch command {
            case #selector(NSResponder.moveUp(_:)): parent.move(-1)
            case #selector(NSResponder.moveDown(_:)): parent.move(1)
            case #selector(NSResponder.insertNewline(_:)): parent.execute()
            case #selector(NSResponder.cancelOperation(_:)): parent.close()
            default: return false
            }
            return true
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }
    func makeNSView(context: Context) -> Field {
        let field = Field()
        field.isBezeled = false
        field.drawsBackground = false
        field.focusRingType = .none
        field.font = .systemFont(ofSize: 14)
        field.textColor = NSColor(popText)
        field.placeholderString = placeholder
        field.delegate = context.coordinator
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return field
    }
    func updateNSView(_ field: Field, context: Context) {
        context.coordinator.parent = self
        if field.stringValue != query { field.stringValue = query }
    }
}

private enum ProjectStartOption: String, CaseIterable, Identifiable {
    case codexWorkbench, codexCLI, shell, claude, kimi, grok, antigravity, cursor, codebuddy

    var id: String { rawValue }

    static func defaultOption(for tool: WorkbenchTool) -> ProjectStartOption {
        switch tool {
        case .codex: return .codexCLI
        case .shell: return .shell
        case .claude: return .claude
        case .kimi: return .kimi
        case .grok: return .grok
        case .antigravity: return .antigravity
        case .cursor: return .cursor
        case .codebuddy: return .codebuddy
        }
    }

    var tool: WorkbenchTool {
        switch self {
        case .codexWorkbench, .codexCLI: return .codex
        case .claude: return .claude
        case .shell: return .shell
        case .kimi: return .kimi
        case .grok: return .grok
        case .antigravity: return .antigravity
        case .cursor: return .cursor
        case .codebuddy: return .codebuddy
        }
    }

    var title: String {
        switch self {
        case .codexWorkbench: return CodexPresentation.workbench.label
        case .codexCLI: return CodexPresentation.cli.label
        default: return tool.title
        }
    }

    var tint: Color? {
        switch self {
        case .codexWorkbench: return CodexPresentation.workbench.tint
        case .codexCLI: return CodexPresentation.cli.tint
        default: return nil
        }
    }
}

private struct ProjectLauncher: View {
    let project: URL?
    let choose: (ProjectStartOption?) -> Void
    let create: (String, URL, ProjectStartOption?) -> String?
    let close: () -> Void
    @AppStorage(AgentDisplayPreferences.storageKey) private var visibleAgentIDs = AgentDisplayPreferences.defaultValue
    @AppStorage("oneProjectLocation") private var savedLocation = ""
    @FocusState private var focused: Bool
    @State private var name = ""
    @State private var message: String?
    @State private var installed: Set<WorkbenchTool>?
    @State private var selected: ProjectStartOption?
    @State private var hovered: ProjectStartOption?

    private var visibleOptions: [ProjectStartOption] {
        ProjectStartOption.allCases.filter { option in
            option == .codexWorkbench || option.tool == .shell
                || AgentDisplayPreferences.isVisible(option.tool, in: visibleAgentIDs)
        }
    }

    private var location: URL {
        if !savedLocation.isEmpty {
            var directory: ObjCBool = false
            if FileManager.default.fileExists(atPath: savedLocation, isDirectory: &directory), directory.boolValue {
                return URL(fileURLWithPath: savedLocation, isDirectory: true)
            }
        }
        return project?.deletingLastPathComponent()
            ?? FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first
            ?? FileManager.default.homeDirectoryForCurrentUser
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("新建项目").font(.system(size: 14, weight: .semibold))
                Spacer()
                Button { choose(selected) } label: {
                    Label("打开已有文件夹…", systemImage: "folder")
                        .font(.system(size: 11, weight: .medium)).foregroundColor(popBlue)
                }.disabled(installed == nil)
            }.frame(height: 22)
            HStack(spacing: 12) {
                Image(systemName: "folder").foregroundColor(popBlue).font(.system(size: 12))
                TextField("输入项目名称，如 my-app", text: $name)
                    .textFieldStyle(.plain).font(.system(size: 13)).focused($focused).onSubmit(submit)
                    .accessibilityLabel("项目名称")
            }.padding(.horizontal, 12).frame(height: 40)
                .background(.white.opacity(0.035), in: RoundedRectangle(cornerRadius: 9))
                .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(popBlue.opacity(focused ? 0.57 : 0.28)))
                .padding(.top, 13)
            HStack(spacing: 6) {
                Text("位置")
                Button(action: pickLocation) {
                    HStack(spacing: 4) {
                        Text(verbatim: (location.path as NSString).abbreviatingWithTildeInPath)
                            .font(.system(size: 10, design: .monospaced)).lineLimit(1).truncationMode(.tail)
                        Image(systemName: "chevron.down").font(.system(size: 7, weight: .semibold))
                    }.padding(.horizontal, 6).frame(maxWidth: 205, alignment: .leading)
                        .fixedSize(horizontal: true, vertical: false).frame(height: 20)
                        .background(.white.opacity(0.05), in: RoundedRectangle(cornerRadius: 4))
                }.help("选择项目位置 · " + location.path).accessibilityLabel("选择项目位置 " + location.path)
            }.font(.system(size: 11)).foregroundColor(popMuted).padding(.top, 6)
            HStack {
                Text("启动工具")
                Spacer()
                if let hovered, installed?.contains(hovered.tool) == false {
                    Text(hovered.title + " 未安装")
                }
            }.font(.system(size: 11, weight: .medium)).foregroundColor(popMuted).padding(.top, 14)
            HStack(spacing: 6) {
                ForEach(visibleOptions) { option in
                    let available = installed?.contains(option.tool) == true
                    let active = selected == option
                    Button {
                        selected = option
                    } label: {
                        VStack(spacing: 0) {
                            OneToolGlyph(tool: option.tool, size: 19, tint: option.tint)
                                .saturation(available ? 1 : 0)
                        }
                        .frame(maxWidth: .infinity).frame(height: 50)
                        .background(active ? popBlue.opacity(0.14) : .white.opacity(0.03), in: RoundedRectangle(cornerRadius: 9))
                        .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(active ? popBlue.opacity(0.67) : .white.opacity(0.13)))
                        .contentShape(RoundedRectangle(cornerRadius: 9))
                    }
                    .opacity(available ? 1 : 0.44)
                    .disabled(!available)
                    .accessibilityLabel(option.title)
                    .help(option.title)
                    .accessibilityAddTraits(active ? .isSelected : [])
                    .onHover { over in
                        if over { hovered = option }
                        else if hovered == option { hovered = nil }
                    }
                    .help(installed == nil ? "正在检测" : available ? option.title : option.title + " 未安装")
                }
            }.padding(.top, 10)
            if let message {
                Text(message).font(.system(size: 11)).foregroundColor(.orange).padding(.top, 6)
            }
            Button(action: submit) {
                HStack(spacing: 7) {
                    Text(selected.map { "创建并用 " + $0.title + " 开始" } ?? "创建项目").font(.system(size: 13, weight: .semibold))
                    Text("↵").font(.system(size: 10, weight: .semibold)).frame(width: 16, height: 18)
                        .background(.black.opacity(0.14), in: RoundedRectangle(cornerRadius: 4))
                }.foregroundColor(popColor).frame(maxWidth: .infinity).frame(height: 36)
                    .background(popBlue, in: RoundedRectangle(cornerRadius: 8))
            }.keyboardShortcut(.defaultAction).disabled(installed == nil).padding(.top, 12)
        }
        .buttonStyle(.plain).padding(16).frame(width: 536)
        .foregroundColor(popText).background(popColor, in: RoundedRectangle(cornerRadius: 13))
        .overlay(RoundedRectangle(cornerRadius: 13).strokeBorder(.white.opacity(0.15)))
        .shadow(color: .black.opacity(0.24), radius: 12, y: 5)
        .onAppear { focused = true }
        .task {
            let tools = await Task.detached(priority: .userInitiated) {
                WorkbenchTool.allCases.filter(\.isAvailable)
            }.value
            guard !Task.isCancelled else { return }
            installed = Set(tools)
            if tools.contains(.codex) {
                selected = AgentDisplayPreferences.isVisible(.codex, in: visibleAgentIDs) ? .codexCLI : .codexWorkbench
            } else if let firstInstalled = tools.first {
                selected = ProjectStartOption.defaultOption(for: firstInstalled)
            }
        }
        .onChange(of: visibleAgentIDs) { _ in
            if let selected, !visibleOptions.contains(selected) {
                self.selected = visibleOptions.first { installed?.contains($0.tool) == true }
                    ?? visibleOptions.first
            }
        }
        .onChange(of: name) { _ in message = nil }
        .background(WindowMenuKeyboard { code in
            guard code == 53, (NSApp.keyWindow?.firstResponder as? NSTextView)?.hasMarkedText() != true else { return false }
            close()
            return true
        })
    }

    private func pickLocation() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.directoryURL = location
        panel.prompt = "选择位置"
        if panel.runModal() == .OK, let parent = panel.url {
            savedLocation = parent.standardizedFileURL.path
            message = nil
        }
        focused = true
    }

    private func submit() {
        let clean = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty, clean != ".", clean != "..", !clean.contains("/"), !clean.contains("\0") else {
            message = "请输入单个文件夹名称。"
            focused = true
            return
        }
        guard installed != nil else { return }
        message = create(clean, location, selected)
    }
}

private struct PromptDrawer: View {
    let messages: [SessionMessage]
    let tool: WorkbenchTool
    let fill: (String) -> Void
    let close: () -> Void
    private var prompts: [SessionMessage] { messages.filter { $0.role == "user" } }
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Label("Prompts", systemImage: "clock.arrow.circlepath").bold()
                Text("\(prompts.count)").foregroundStyle(.secondary)
                Spacer()
                Button(action: close) { Image(systemName: "xmark") }.buttonStyle(.plain).accessibilityLabel("关闭提示词足迹")
            }
            Text(tool.title + " · 当前会话").font(.caption).foregroundStyle(.secondary)
            Divider()
            if prompts.isEmpty { Text("当前会话还没有提示词").foregroundStyle(.secondary) }
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(Array(prompts.enumerated()), id: \.element.id) { index, prompt in
                        Button { fill(prompt.text) } label: {
                            VStack(alignment: .leading, spacing: 6) {
                                Text("#\(index + 1)").font(.caption.monospaced()).foregroundStyle(.secondary)
                                Text(prompt.text).lineLimit(6)
                            }.frame(maxWidth: .infinity, alignment: .leading).padding(10)
                                .background(Color.white.opacity(0.055), in: RoundedRectangle(cornerRadius: 5))
                        }.buttonStyle(.plain).help("填回输入框")
                        .contextMenu { Button("复制") { NSPasteboard.general.clearContents(); NSPasteboard.general.setString(prompt.text, forType: .string) } }
                    }
                }
            }
        }.padding(13).background(popColor.opacity(0.98), in: RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(.white.opacity(0.13)))
    }
}
