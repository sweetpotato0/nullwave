import SwiftUI
import AppKit

enum SidebarEntry: Identifiable {
    case live(WorkspaceSlot)
    case saved(SessionThread)

    @MainActor var id: String {
        switch self {
        case .live(let slot): return slot.sidebarID
        case .saved(let row): return row.id
        }
    }
}

@MainActor
struct OneSidebar: View {
    @ObservedObject var shelf: ProjectShelf
    @ObservedObject var workspace: Workspace
    @ObservedObject var scheduledTasks: ScheduledTaskStore
    let filesOpen: Bool
    let overviewOpen: Bool
    let usageOpen: Bool
    let collaborationOpen: Bool
    let scheduledTasksOpen: Bool
    let archivesOpen: Bool
    let onOverview: (CGPoint) -> Void
    let onUsage: (CGPoint) -> Void
    let onCollaboration: (CGPoint) -> Void
    let onFiles: () -> Void
    let onWorktreeFiles: (Workspace, URL) -> Void
    let onOpen: () -> Void
    let onNew: () -> Void
    let onArchives: () -> Void
    var onScheduledTasks: (String?) -> Void = { _ in }
    let onSelect: (UUID) -> Void
    let onResume: (String) -> Void
    let onStep: (Int) -> Void
    var onWheel: (Workspace, CGPoint) -> Void
    var onSessionMenu: (Workspace, SidebarEntry, CGPoint) -> Void

    @AppStorage("onePinnedProjects") private var pins = Data()
    @AppStorage("nullwave.indexZoomPercent") private var zoomPercent = 100
    private var scale: CGFloat { CGFloat(min(130, max(85, zoomPercent))) / 100 }
    private var activeScheduledTaskCount: Int { scheduledTasks.tasks.filter(\.isEnabled).count }
    private var scheduledTaskAttentionCount: Int {
        var latest: [UUID: ScheduledTaskRun] = [:]
        for run in scheduledTasks.runs where latest[run.taskID].map({ $0.startedAt < run.startedAt }) ?? true {
            latest[run.taskID] = run
        }
        return latest.values.filter { $0.status == .failed }.count
    }
    @State private var folded = Set<String>()
    @State private var search = ""
    @State private var dragLayout = SidebarDragLayout()
    @GestureState private var drag: SidebarDrag?
    @State private var dragNotice: String?
    @StateObject private var worktreeStatus = WorktreeDevelopmentStore()
    private var pinned: [String] { (try? JSONDecoder().decode([String].self, from: pins)) ?? [] }
    private var ordered: [Workspace] {
        pinned.compactMap { path in shelf.projects.first { $0.projectURL?.path == path } } +
            shelf.projects.filter { !pinned.contains($0.projectURL?.path ?? "") }
    }

    var body: some View {
        GeometryReader { sidebarGeometry in
        VStack(alignment: .leading, spacing: 0) {
            let compact = sidebarGeometry.size.height < 550
            HStack(spacing: 8) {
                SidebarInsightButton(symbol: Action.matrix.symbol, title: "会话总览", shortcut: Action.matrix.shortcut,
                                     tint: NWInk.cyan, active: overviewOpen, compact: compact, action: onOverview)
                SidebarInsightButton(symbol: "chart.xyaxis.line", title: "用量分析", shortcut: Action.dashboard.shortcut,
                                     tint: NWInk.emerald, active: usageOpen, compact: compact, action: onUsage)
            }
            .frame(maxWidth: 280).padding(.horizontal, 10).frame(maxWidth: .infinity)
            .padding(.top, compact ? 6 : 12).padding(.bottom, compact ? 4 : 9)

            SidebarInsightButton(symbol: "point.3.connected.trianglepath.dotted", title: "任务协作室", shortcut: "⇧⌘W",
                                 tint: NWInk.pink, active: collaborationOpen, compact: compact, action: onCollaboration)
                .frame(maxWidth: 280).padding(.horizontal, 10).padding(.bottom, compact ? 4 : 8)

            SessionExecutionSignal(runningCount: shelf.sessionStatusCounts.running)

            HStack(spacing: 8) {
                Image(systemName: "square.stack.3d.up")
                    .font(.system(size: 13, weight: .semibold)).foregroundStyle(NWInk.green)
                Text("项目索引").font(.system(size: 13, weight: .semibold))
                Text(String(shelf.projects.count)).font(NWInk.mono(10)).foregroundStyle(NWInk.muted)
                Spacer(minLength: 2)
                ChromeButton(symbol: "folder.badge.plus", label: "新建项目  " + Action.project.shortcut,
                             action: onNew)
            }
            .padding(.horizontal, 10).padding(.top, 8).padding(.bottom, 6)

            HStack(spacing: 7) {
                Image(systemName: "line.3.horizontal.decrease").font(.system(size: 11))
                TextField("筛选项目或会话", text: $search).textFieldStyle(.plain)
                    .font(.system(size: 11.5)).accessibilityLabel("筛选项目或会话")
                if !search.isEmpty {
                    Button { search = "" } label: { Image(systemName: "xmark") }
                        .buttonStyle(.plain).accessibilityLabel("清除筛选")
                }
            }
            .foregroundStyle(NWInk.muted).padding(.horizontal, 9).frame(height: 28)
            .background(NWInk.base.opacity(0.86), in: RoundedRectangle(cornerRadius: 5, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 5, style: .continuous)
                .strokeBorder(NWInk.edge.opacity(0.95), lineWidth: 0.85))
            .padding(.horizontal, 10).padding(.bottom, 7)

            ScrollView {
                LazyVStack(alignment: .leading, spacing: 8) {
                    if shelf.projects.isEmpty {
                        Text("尚未打开项目").foregroundStyle(NWInk.muted)
                            .font(.system(size: 12)).padding(.horizontal, 8).padding(.vertical, 12)
                    }
                    ForEach(ordered, id: \.projectURL) { owner in
                        if let url = owner.projectURL {
                            let rows = sessionItems(owner)
                            let match = search.isEmpty || url.lastPathComponent.localizedStandardContains(search)
                            let filtered = match ? rows : rows.filter { $0.title.localizedStandardContains(search) }
                            if match || !filtered.isEmpty {
                                project(url, owner, filtered, rowWidth: max(0, sidebarGeometry.size.width - 22))
                                    .frame(width: max(0, sidebarGeometry.size.width - 16), alignment: .leading)
                            }
                        }
                    }
                }.padding(.horizontal, 8).padding(.vertical, 3)
            }
            .coordinateSpace(name: SidebarDragLayout.space)
            .onGeometryChange(for: CGSize.self, of: { $0.size }) {
                dragLayout.viewport = CGRect(origin: .zero, size: $0)
            }

            if let dragNotice {
                Label(dragNotice, systemImage: "info.circle")
                    .font(.system(size: 10)).foregroundStyle(NWInk.amber)
                    .lineLimit(2).padding(.horizontal, 13).padding(.vertical, 6)
                    .transition(.opacity.combined(with: .move(edge: .top)))
            }

            Divider().overlay(NWInk.edge)

            HStack(spacing: 4) {
                stepButton(.previousSession, direction: -1)
                stepButton(.nextSession, direction: 1)
                Spacer(minLength: 4)
                Menu {
                    Picker("列表缩放", selection: $zoomPercent) {
                        ForEach([85, 100, 115, 130], id: \.self) { value in
                            Text(verbatim: String(value) + "%").tag(value)
                        }
                    }.pickerStyle(.inline)
                } label: {
                    Text("Aa \(zoomPercent)%")
                        .font(NWInk.mono(10.5, .medium)).foregroundStyle(NWInk.muted)
                        .padding(.horizontal, 7).frame(height: 22)
                        .background(NWInk.base.opacity(0.7), in: RoundedRectangle(cornerRadius: 4, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 4, style: .continuous)
                            .strokeBorder(NWInk.edge.opacity(0.86), lineWidth: 0.75))
                }
                .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                .accessibilityLabel("项目与会话列表缩放")
                .accessibilityValue(String(zoomPercent) + "%")
                .help("调整项目与会话列表的字号和行高")
            }
            .padding(.horizontal, 10).padding(.vertical, 4)

            HStack(spacing: 7) {
                SidebarFooterButton(symbol: "calendar.badge.clock", title: "定时任务", compactTitle: "任务",
                                    shortcut: Action.scheduledTasks.shortcut,
                                    count: activeScheduledTaskCount, countLabel: "已启用",
                                    attentionCount: scheduledTaskAttentionCount, tint: NWInk.amber,
                                    active: scheduledTasksOpen) { onScheduledTasks(nil) }
                SidebarFooterButton(symbol: "archivebox", title: "归档项目", compactTitle: "归档",
                                    shortcut: Action.archives.shortcut,
                                    count: shelf.archivedProjects.count, countLabel: "已归档", tint: NWInk.muted,
                                    active: archivesOpen, action: onArchives)
            }
            .padding(.horizontal, 9).padding(.bottom, 9)
        }
        .foregroundStyle(NWInk.text)
        .background(NWInk.panel)
        }
        .task {
            await refreshWorktreeStatus()
        }
        .onChange(of: worktreeScanKey) { _ in
            Task { await refreshWorktreeStatus() }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            Task { await worktreeStatus.refresh(worktreeScanRequests) }
        }
    }

    private var worktreeScanRequests: [WorktreeDevelopmentStore.ScanRequest] {
        ordered.compactMap { owner in
            guard let project = owner.projectURL else { return nil }
            let sessions = (owner.sidebarEntries ?? []).map { entry -> WorktreeDevelopmentStore.SessionDirectory in
                switch entry {
                case .live(let slot):
                    var directories = [slot.workingDirectory].compactMap { $0 }
                    let cliThread = slot.terminal?.tool == .codex
                        ? slot.terminal?.codexSessionID.flatMap { id in owner.history.first { $0.id == id } }
                        : nil
                    if let terminal = slot.terminal, terminal.tool == .codex { directories.append(terminal.projectURL) }
                    if let directory = cliThread?.workingDirectory { directories.append(directory) }
                    directories.append(contentsOf: slot.session.relatedWorktreeDirectories)
                    return WorktreeDevelopmentStore.SessionDirectory(
                        id: entry.id, directories: directories,
                        rolloutPath: cliThread?.rolloutPath ?? slot.threadSummary?.rolloutPath,
                        revision: slot.session.worktreeScanRevision
                    )
                case .saved(let thread):
                    return WorktreeDevelopmentStore.SessionDirectory(
                        id: entry.id, directories: [thread.workingDirectory].compactMap { $0 },
                        rolloutPath: thread.rolloutPath, revision: 0
                    )
                }
            }
            return WorktreeDevelopmentStore.ScanRequest(project: project, sessions: sessions)
        }
    }

    private var worktreeScanKey: String {
        worktreeScanRequests.map { request in
            let sessions = request.sessions.map { session in
                [session.id, session.rolloutPath ?? "", String(session.revision)]
                    .joined(separator: "\n") + "\n" + session.directories.map(\.path).sorted().joined(separator: "\n")
            }
            return request.project.path + "\n" + sessions.joined(separator: "\n---\n")
        }.joined(separator: "\n---\n")
    }

    private func refreshWorktreeStatus() async {
        let requests = worktreeScanRequests
        await worktreeStatus.refresh(requests)
    }

    private func stepButton(_ action: Action, direction: Int) -> some View {
        Button { onStep(direction) } label: {
            Image(systemName: direction < 0 ? "chevron.left" : "chevron.right")
                .font(.system(size: 10, weight: .medium))
                .foregroundStyle(NWInk.muted)
                .frame(width: 24, height: 22).contentShape(Rectangle())
        }.buttonStyle(StationInteraction(tint: NWInk.cyan, radius: 4))
            .accessibilityLabel(action.title).help(action.title + "  " + action.shortcut)
    }

    private func sessionItems(_ owner: Workspace) -> [SidebarSessionItem] {
        let current = shelf.current === owner
        let selectedID = current && !filesOpen ? owner.sidebarSelectedID : nil
        return (owner.sidebarEntries ?? []).map { entry in
            switch entry {
            case .live(let slot):
                let cliThread = slot.terminal?.tool == .codex
                    ? slot.terminal?.codexSessionID.flatMap { id in owner.history.first { $0.id == id } }
                    : nil
                let model = slot.claude?.model ?? slot.session.model ?? slot.threadSummary?.model ?? cliThread?.model ?? slot.tool.title
                let nativeDate = slot.threadSummary?.updatedAt
                let phase = slot.phase
                let statusColor: Color
                switch phase {
                case .running, .ready: statusColor = NWInk.green
                case .waiting, .failed: statusColor = NWInk.amber
                case .readOnly, .connecting, .idle: statusColor = NWInk.muted
                }
                let title = cliThread.flatMap { $0.title.isEmpty ? nil : $0.title } ?? slot.title
                return SidebarSessionItem(
                    entry: entry, id: entry.id, title: title, tool: slot.tool, presentation: CodexPresentation(slot: slot),
                    model: model,
                    date: [slot.terminal?.lastActivityAt, slot.claude?.lastUpdatedAt, nativeDate, cliThread?.updatedAt]
                        .compactMap { $0 }.max(),
                    state: slot.activityStatusText, attention: slot.attention,
                    unreadCompletion: shelf.isCompletionUnread(slot, in: owner),
                    completed: slot.isCompleted,
                    phase: phase, statusColor: statusColor, selected: selectedID == entry.id
                )
            case .saved(let thread):
                return SidebarSessionItem(
                    entry: .saved(thread), id: thread.id,
                    title: thread.title, tool: .codex, presentation: .workbench,
                    model: thread.model ?? "Codex", date: thread.updatedAt, state: "历史", attention: nil,
                    unreadCompletion: false, completed: false, phase: .idle,
                    statusColor: NWInk.muted, selected: selectedID == thread.id
                )
            }
        }
    }

    private func project(_ url: URL, _ owner: Workspace, _ rows: [SidebarSessionItem], rowWidth: CGFloat) -> some View {
        let current = shelf.current === owner
        let open = !folded.contains(url.path) || !search.isEmpty
        let header = SidebarDropRow(project: ObjectIdentifier(owner), sessionID: nil)
        return LazyVStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 4) {
                Button {
                    if !current { shelf.activate(owner); folded.remove(url.path) }
                    else if open { folded.insert(url.path) } else { folded.remove(url.path) }
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: open ? "chevron.down" : "chevron.right").font(NWInk.mono(9))
                        Text(verbatim: url.lastPathComponent).font(NWInk.mono(13 * scale,.semibold)).lineLimit(1)
                        if pinned.contains(url.path) { Image(systemName: "pin.fill").font(.system(size: 9)) }
                    }.contentShape(Rectangle()).foregroundStyle(current ? NWInk.green : NWInk.text)
                }.buttonStyle(.plain).help(url.path)
                Spacer(minLength: 4)
                SidebarProjectStatus(shelf: shelf, workspace: owner)
                GeometryReader { geo in
                    ChromeButton(symbol: "plus", label: "启动工具，" + url.lastPathComponent) {
                        let rect = geo.frame(in: .named("oneDesktop"))
                        onWheel(owner, .init(x: rect.midX, y: rect.midY))
                    }
                }.frame(width: 29,height: 28)
            }
                .padding(.leading, 9).padding(.trailing, 4).frame(height: 34 * scale)
                .sidebarDropRow(header, in: dragLayout)
                .overlay {
                    if drag?.target == header {
                        RoundedRectangle(cornerRadius: 8)
                            .strokeBorder(NWInk.cyan.opacity(0.8), lineWidth: 1.5)
                            .allowsHitTesting(false)
                    }
                }
                .contextMenu {
                    Button(pinned.contains(url.path) ? "取消固定" : "固定项目") {
                        var paths = pinned
                        if paths.contains(url.path) { paths.removeAll { $0 == url.path } } else { paths.append(url.path) }
                        if let bytes = try? JSONEncoder().encode(paths) { pins = bytes }
                    }
                    Button("在访达中显示") { NSWorkspace.shared.activateFileViewerSelecting([url]) }
                    Button("刷新会话列表") { owner.refreshHistory(); shelf.refreshBranch(for: owner) }
                    Button("查看此项目的定时任务") { onScheduledTasks(url.path) }
                    Button("新建 Codex 工作台会话") { shelf.activate(owner); owner.newThread() }
                        .disabled(!owner.canOpenThread)
                    Divider()
                    Button("移除项目（可在归档中还原）", role: .destructive) { shelf.archive(owner) }
                }
            if open {
                SidebarFilesRow(project: url, branch: shelf.branch(for: owner), scale: scale, selected: current && filesOpen) {
                    shelf.activate(owner); onFiles()
                }
                if owner.sidebarEntriesAreLoading {
                    HStack(spacing: 7) {
                        ProgressView().controlSize(.small)
                        Text("正在读取会话列表…")
                    }.font(.caption).foregroundStyle(NWInk.muted).padding(.leading, 27).padding(.vertical, 6)
                }
                if let problem = owner.sidebarLoadError {
                    Button { owner.refreshHistory() } label: {
                        Label("会话列表读取失败，重试", systemImage: "arrow.clockwise")
                    }.buttonStyle(.plain).font(.caption).foregroundStyle(NWInk.amber)
                        .padding(.leading, 27).padding(.vertical, 5).help(problem)
                }
                ForEach(rows) { entry in session(entry, owner, rowWidth: rowWidth) }
            }
        }
        .padding(.vertical, 3).padding(.horizontal, 2)
    }

    private func session(_ item: SidebarSessionItem, _ owner: Workspace, rowWidth: CGFloat) -> some View {
        let worktree = worktreeStatus.snapshot(for: item.id)
        let showsFolder = worktree?.shouldShowFolder == true
        let accessoryWidth = showsFolder ? 42 * scale : 0
        let arrowWidth = item.selected ? 20 * scale : 0
        let sessionWidth = max(0, rowWidth - accessoryWidth - arrowWidth)
        let row = SidebarDropRow(project: ObjectIdentifier(owner), sessionID: item.id)
        let accent = item.presentation?.tint ?? NWInk.green
        return HStack(spacing: 0) {
            sessionButton(item, owner: owner, showsDate: !showsFolder)
                .frame(width: sessionWidth, height: 43 * scale)

            if showsFolder, let worktree {
                worktreeAccessory(worktree, session: item, owner: owner)
            }

            if item.selected {
                Image(systemName: "chevron.right")
                    .font(NWInk.mono(10))
                    .foregroundStyle(accent)
                    .frame(width: arrowWidth - 5 * scale, height: 43 * scale, alignment: .trailing)
                    .padding(.trailing, 5 * scale)
                    .accessibilityHidden(true)
            }
        }
        .frame(width: rowWidth, height: 43 * scale, alignment: .leading)
        .background(item.selected ? LinearGradient(colors: [accent.opacity(0.14), NWInk.raised.opacity(0.76)], startPoint: .leading, endPoint: .trailing)
                                  : LinearGradient(colors: [.clear, .clear], startPoint: .leading, endPoint: .trailing),
                    in: RoundedRectangle(cornerRadius: 7, style: .continuous))
        .overlay {
            if item.selected {
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(accent.opacity(0.42), lineWidth: 0.85)
                    .allowsHitTesting(false)
            }
        }
        .overlay(alignment: drag?.before == true ? .top : .bottom) {
            if let drag, drag.target == row {
                insertionIndicator
                    .padding(.horizontal, 7 * scale)
                    .offset(y: drag.before ? -scale : scale)
                    .allowsHitTesting(false)
            }
        }
        .overlay(alignment: .leading) {
            if item.selected {
                Capsule().fill(accent).frame(width: 2.5, height: 22 * scale)
                    .shadow(color: accent.opacity(0.65), radius: 4)
                    .allowsHitTesting(false)
            }
        }
        .opacity(drag?.source == row ? 0.55 : 1)
        .sidebarDropRow(row, in: dragLayout)
        .contentShape(Rectangle())
        .highPriorityGesture(sessionDrag(from: row))
        .oneSecondaryAction("会话操作", in: "oneDesktop") { point in onSessionMenu(owner, item.entry, point) }
    }

    private var insertionIndicator: some View {
        Capsule()
            .fill(LinearGradient(colors: [NWInk.cyan.opacity(0.25), NWInk.cyan, NWInk.emerald.opacity(0.82)],
                                 startPoint: .leading, endPoint: .trailing))
            .frame(height: max(2, 2 * scale))
            .shadow(color: NWInk.cyan.opacity(0.72), radius: 5 * scale)
    }

    private func sessionButton(_ item: SidebarSessionItem, owner: Workspace, showsDate: Bool) -> some View {
        Button {
            shelf.activate(owner)
            switch item.entry {
            case .live(let slot): onSelect(slot.id)
            case .saved(let row): onResume(row.id)
            }
        } label: {
            SidebarSessionLabel(item: item, scale: scale, showsDate: showsDate).equatable()
        }
        .buttonStyle(StationInteraction(tint: item.presentation?.tint ?? NWInk.green, radius: 7))
        .help(item.title + " · " + item.state)
        .accessibilityLabel(item.title + (item.presentation.map { "，" + $0.label } ?? ""))
        .accessibilityIdentifier("sidebar-session-" + item.id)
        .accessibilityValue(item.state)
        .accessibilityHint("拖动以调整会话顺序")
    }

    private func sessionDrag(from row: SidebarDropRow) -> some Gesture {
        // Let the session and Worktree buttons handle clicks until the pointer actually moves.
        DragGesture(minimumDistance: 5, coordinateSpace: .named(SidebarDragLayout.space))
            .updating($drag) { value, state, _ in
                let next = dragLayout.drag(from: row, at: value.location)
                if state != next { state = next }
            }
            .onEnded { value in
                applySidebarDrop(dragLayout.drag(from: row, at: value.location))
            }
    }

    private func applySidebarDrop(_ drag: SidebarDrag) {
        guard let entryID = drag.source.sessionID, let target = drag.target,
              let source = shelf.projects.first(where: { ObjectIdentifier($0) == drag.source.project }),
              let destination = shelf.projects.first(where: { ObjectIdentifier($0) == target.project }),
              let projectPath = source.projectURL?.path else { return }
        if source === destination {
            if let targetID = target.sessionID { destination.reorderSidebarEntry(entryID, relativeTo: targetID, before: drag.before) }
            else { destination.moveSidebarEntryToEnd(entryID) }
            return
        }
        guard shelf.moveSavedThread(entryID, fromProjectPath: projectPath,
                                    to: destination, relativeTo: target.sessionID, before: drag.before) else {
            let entry = source.sidebarEntries?.first { $0.id == entryID }
            let message: String
            if let entry, case .live = entry {
                message = "正在运行的会话暂不能移动到其他项目"
            } else {
                message = "无法移动会话；请确认源项目与目标项目均已加载"
            }
            showDragNotice(message)
            return
        }
    }

    private func showDragNotice(_ message: String) {
        withAnimation(.easeOut(duration: 0.16)) { dragNotice = message }
        Task { @MainActor in
            try? await Task.sleep(nanoseconds: 2_500_000_000)
            if dragNotice == message {
                withAnimation(.easeOut(duration: 0.16)) { dragNotice = nil }
            }
        }
    }

    private func worktreeAccessory(_ worktree: WorktreeDevelopmentSnapshot,
                                   session: SidebarSessionItem,
                                   owner: Workspace) -> some View {
        VStack(alignment: .trailing, spacing: 2 * scale) {
            if let date = session.date {
                RelativeMinuteText(date: date)
                    .font(NWInk.mono(8 * scale))
                    .foregroundStyle(NWInk.muted)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .center)
            } else {
                Color.clear.frame(height: 10 * scale)
            }
            Button {
                shelf.activate(owner)
                onWorktreeFiles(owner, worktree.root)
            } label: {
                HStack(spacing: 2) {
                    Image(systemName: "folder").font(.system(size: 10 * scale, weight: .medium))
                    if let badge = worktree.badge {
                        Text(badge).font(NWInk.mono(7 * scale, .semibold)).lineLimit(1)
                    }
                }
                .foregroundStyle(NWInk.cyan)
                .frame(width: 30 * scale, height: 19 * scale)
                .contentShape(Rectangle())
            }
            .buttonStyle(StationInteraction(tint: NWInk.cyan, radius: 5))
            .accessibilityLabel("打开 Worktree 文件")
            .accessibilityIdentifier("sidebar-worktree-" + session.id)
            .accessibilityElement(children: .ignore)
            .help(worktree.help)
        }
        .frame(width: 42 * scale, height: 43 * scale, alignment: .center)
    }

}

private struct SidebarDropRow: Hashable {
    let project: ObjectIdentifier
    let sessionID: String? // A project header appends to the end of its list.
}

private struct SidebarDrag: Equatable {
    let source: SidebarDropRow
    let target: SidebarDropRow?
    let before: Bool
}

// Only mounted rows participate. Scrolling updates hit testing without invalidating the sidebar.
private final class SidebarDragLayout {
    static let space = "sidebarSessions"
    var viewport = CGRect.zero
    var frames: [SidebarDropRow: CGRect] = [:]

    func drag(from source: SidebarDropRow, at point: CGPoint) -> SidebarDrag {
        // Include half of the 2 pt row spacing so dropping on the insertion line works.
        guard viewport.contains(point),
              let (row, frame) = frames.first(where: { $0.value.insetBy(dx: 0, dy: -1).contains(point) }),
              row != source else {
            return SidebarDrag(source: source, target: nil, before: false)
        }
        return SidebarDrag(source: source, target: row, before: point.y < frame.midY)
    }
}

private extension View {
    func sidebarDropRow(_ row: SidebarDropRow, in layout: SidebarDragLayout) -> some View {
        onGeometryChange(for: CGRect.self, of: { $0.frame(in: .named(SidebarDragLayout.space)) }) { frame in
            layout.frames[row] = frame
        }
        .onDisappear { layout.frames[row] = nil }
    }
}

private struct SidebarSessionItem: Identifiable {
    let entry: SidebarEntry
    let id: String
    let title: String
    let tool: WorkbenchTool
    let presentation: CodexPresentation?
    let model: String
    let date: Date?
    let state: String
    let attention: WorkspaceAttention?
    let unreadCompletion: Bool
    let completed: Bool
    let phase: SessionPhase
    let statusColor: Color
    let selected: Bool
}

private struct SidebarSessionLabel: View, Equatable {
    let item: SidebarSessionItem
    let scale: CGFloat
    var showsDate = true

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.item.id == rhs.item.id
            && lhs.item.title == rhs.item.title
            && lhs.item.tool == rhs.item.tool
            && lhs.item.presentation == rhs.item.presentation
            && lhs.item.model == rhs.item.model
            && lhs.item.date == rhs.item.date
            && lhs.item.phase == rhs.item.phase
            && lhs.item.attention == rhs.item.attention
            && lhs.item.unreadCompletion == rhs.item.unreadCompletion
            && lhs.item.completed == rhs.item.completed
            && lhs.item.state == rhs.item.state
            && lhs.item.statusColor == rhs.item.statusColor
            && lhs.item.selected == rhs.item.selected
            && lhs.scale == rhs.scale
            && lhs.showsDate == rhs.showsDate
    }

    var body: some View {
        HStack(spacing: 9) {
            SidebarToolGlyph(tool: item.tool, presentation: item.presentation, phase: item.phase,
                             attention: item.attention,
                             unreadCompletion: item.unreadCompletion,
                             completed: item.completed,
                             statusColor: item.statusColor, scale: scale)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 5) {
                    Text(verbatim: item.title)
                        .font(.system(size: 12 * scale, weight: item.selected ? .semibold : .regular))
                        .lineLimit(1)
                    Spacer(minLength: 2)
                    if showsDate, let date = item.date {
                        RelativeMinuteText(date: date)
                            .font(NWInk.mono(8 * scale))
                            .foregroundStyle(NWInk.muted)
                            .lineLimit(1)
                    }
                }
                SidebarSessionDetails(presentation: item.presentation, model: item.model,
                                      state: item.state, scale: scale)
            }
            Spacer(minLength: 2)
        }
        .padding(.leading, 7 * scale)
        .padding(.trailing, 8)
        .frame(height: 43 * scale)
        .contentShape(RoundedRectangle(cornerRadius: 7))
    }
}

private struct SidebarToolGlyph: View {
    let tool: WorkbenchTool
    let presentation: CodexPresentation?
    let phase: SessionPhase
    let attention: WorkspaceAttention?
    let unreadCompletion: Bool
    let completed: Bool
    let statusColor: Color
    let scale: CGFloat

    var body: some View {
        let terminal = presentation == .cli
        HStack(spacing: 3 * scale) {
            statusMark
                .frame(width: 12 * scale, height: 16 * scale)
            OneToolGlyph(tool: tool, size: (terminal ? 13 : 17) * scale, tint: presentation?.tint)
                .frame(width: 18 * scale, height: 19 * scale)
                .overlay {
                    if terminal {
                        RoundedRectangle(cornerRadius: 3 * scale)
                            .strokeBorder(CodexPresentation.cli.tint, lineWidth: scale)
                    }
                }
        }
        .frame(width: 34 * scale, height: 21 * scale, alignment: .leading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(statusAccessibilityLabel)
    }

    @ViewBuilder private var statusMark: some View {
        if let attention {
            Image(systemName: attention == .approval ? "hand.raised.fill" : "questionmark.bubble.fill")
                .font(.system(size: 10 * scale, weight: .semibold)).foregroundStyle(NWInk.amber)
        } else if phase == .running {
            SessionStatusMark(phase: phase, tint: statusColor, dotSize: 4 * scale)
                .scaleEffect(0.9, anchor: .center)
        } else if completed || unreadCompletion {
            Image(systemName: "checkmark.circle.fill")
                .font(.system(size: 11 * scale, weight: .semibold)).foregroundStyle(NWInk.green)
        } else if phase == .waiting {
            Image(systemName: "ellipsis.circle.fill")
                .font(.system(size: 11 * scale, weight: .semibold)).foregroundStyle(NWInk.amber)
        } else if phase == .failed {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.system(size: 10 * scale, weight: .semibold)).foregroundStyle(NWInk.amber)
        } else if phase == .readOnly {
            Image(systemName: "lock.fill")
                .font(.system(size: 9 * scale, weight: .semibold)).foregroundStyle(NWInk.muted)
        } else if phase == .connecting {
            Image(systemName: "arrow.triangle.2.circlepath")
                .font(.system(size: 10 * scale, weight: .semibold)).foregroundStyle(NWInk.cyan)
        } else if phase == .idle {
            Image(systemName: "clock")
                .font(.system(size: 10 * scale, weight: .medium)).foregroundStyle(NWInk.muted)
        } else if phase == .ready {
            Image(systemName: "checkmark.circle")
                .font(.system(size: 10 * scale, weight: .semibold)).foregroundStyle(statusColor)
        } else {
            Circle().fill(statusColor.opacity(0.85)).frame(width: 7 * scale, height: 7 * scale)
        }
    }

    private var statusAccessibilityLabel: String {
        if let attention { return attention == .approval ? "需要审批" : "需要回答" }
        if phase == .running { return "运行中" }
        if completed || unreadCompletion { return "已完成" }
        if phase == .waiting { return "等待中" }
        if phase == .failed { return "出错" }
        if phase == .readOnly { return "只读" }
        if phase == .connecting { return "连接中" }
        if phase == .idle { return "历史会话" }
        return "就绪"
    }
}

private struct SidebarSessionDetails: View {
    let presentation: CodexPresentation?
    let model: String
    let state: String
    let scale: CGFloat

    var body: some View {
        let detail = presentation != nil && model == WorkbenchTool.codex.title ? "Codex" : model
        Text(verbatim: detail).lineLimit(1)
            .accessibilityLabel(presentation.map { $0.label + "，" + detail + "，" + state } ?? detail + "，" + state)
        .font(NWInk.mono(9 * scale))
        .foregroundStyle(NWInk.muted)
    }
}

private struct SidebarProjectStatus: View {
    @ObservedObject var shelf: ProjectShelf
    @ObservedObject var workspace: Workspace

    private var attentionCount: Int { workspace.slots.filter { $0.attention != nil }.count }
    private var failedCount: Int { workspace.slots.filter { $0.phase == .failed }.count }
    private var completedCount: Int {
        workspace.slots.filter { shelf.isCompletionUnread($0, in: workspace) }.count
    }

    var body: some View {
        HStack(spacing: 5) {
            statusCount(attentionCount, symbol: "hand.raised.fill", tint: NWInk.amber, label: "待处理")
            statusCount(failedCount, symbol: "exclamationmark.triangle.fill", tint: NWInk.amber, label: "出错")
            statusCount(completedCount, symbol: "checkmark.circle.fill", tint: NWInk.emerald, label: "新完成")
        }
        .accessibilityElement(children: .combine)
        .accessibilityHidden(attentionCount + failedCount + completedCount == 0)
    }

    @ViewBuilder private func statusCount(_ count: Int, symbol: String, tint: Color, label: String) -> some View {
        if count > 0 {
            HStack(spacing: 2) {
                Image(systemName: symbol).font(.system(size: 8, weight: .semibold))
                Text(String(min(99, count))).font(NWInk.mono(8, .bold)).monospacedDigit()
            }
            .foregroundStyle(tint)
            .accessibilityLabel("\(count) 个\(label)会话")
        }
    }
}

private struct SidebarInsightButton: View {
    let symbol: String
    let title: String
    let shortcut: String
    let tint: Color
    let active: Bool
    let compact: Bool
    let action: (CGPoint) -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage("oneStill") private var still = false
    @State private var hovered = false

    var body: some View {
        let diameter: CGFloat = compact ? 50 : 64
        let lit = active || hovered
        let motion = still || reduceMotion
        GeometryReader { proxy in
            Button {
                let frame = proxy.frame(in: .named("oneDesktop"))
                action(CGPoint(x: frame.midX, y: frame.minY + diameter / 2))
            } label: {
                ZStack {
                    Circle().fill(LinearGradient(colors: [tint.opacity(lit ? 0.3 : 0.13), NWInk.raised, NWInk.base],
                                                 startPoint: .topLeading, endPoint: .bottomTrailing))
                        .overlay(Circle().strokeBorder(tint.opacity(lit ? 0.72 : 0.34), lineWidth: 1))
                        .padding(5)
                    Circle().strokeBorder(
                        AngularGradient(colors: [tint, tint.opacity(0.08), tint.opacity(0.18), tint,
                                                 tint.opacity(0.05), tint.opacity(0.12), tint], center: .center),
                        lineWidth: lit ? 2 : 1.3
                    )
                    Circle().inset(by: 2).strokeBorder(NWInk.specular.opacity(lit ? 0.8 : 0.48), lineWidth: 0.6)
                    VStack(spacing: 2) {
                        Image(systemName: symbol).font(.system(size: compact ? 12 : 15, weight: .medium))
                            .foregroundStyle(tint)
                        Text(title == "会话总览" ? "总览" : "用量")
                            .font(.system(size: compact ? 10 : 12, weight: .semibold))
                            .foregroundStyle(lit ? tint : NWInk.text)
                    }
                }
                .frame(width: diameter, height: diameter)
                .scaleEffect(lit && !motion ? 1.045 : 1)
                .shadow(color: tint.opacity(lit ? 0.2 : 0.06), radius: lit ? 10 : 4, y: 2)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .contentShape(Circle())
            }
            .buttonStyle(.plain)
            .onHover { hovered = $0 }
            .animation(motion ? nil : .easeOut(duration: 0.18), value: hovered)
            .accessibilityLabel(title + "，" + shortcut)
            .accessibilityIdentifier(title == "会话总览" ? "sidebar-insight-overview" : "sidebar-insight-usage")
            .accessibilityAddTraits(active ? .isSelected : [])
            .help(title + "  " + shortcut)
        }
        .frame(height: diameter + 2)
    }
}

struct SessionExecutionSignal: View {
    let runningCount: Int

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage("oneStill") private var still = false
    @State private var windowVisible = false

    private var animating: Bool {
        runningCount > 0 && windowVisible && !reduceMotion && !still
    }

    var body: some View {
        HStack(spacing: 10) {
            ZStack {
                Circle().fill(runningCount > 0 ? NWInk.green.opacity(0.13) : NWInk.raised)
                    .frame(width: 29, height: 29)
                Circle().strokeBorder(runningCount > 0 ? NWInk.green.opacity(0.66) : NWInk.edge,
                                      lineWidth: 1.1).frame(width: 29, height: 29)
                if runningCount > 0 {
                    Text(String(format: "%02d", min(99, runningCount)))
                        .font(NWInk.mono(8, .bold)).monospacedDigit()
                        .foregroundStyle(NWInk.green)
                        .accessibilityHidden(true)
                } else {
                    Circle().fill(NWInk.muted).frame(width: 4, height: 4)
                }
            }
            .frame(width: 30)
            SessionActivitySignal(active: runningCount > 0, animating: animating,
                                  tint: NWInk.green, muted: NWInk.muted)
                .frame(maxWidth: .infinity).frame(height: 34)
                .clipShape(Capsule())
                .padding(.horizontal, 8)
                .background {
                    Capsule().fill(LinearGradient(colors: [NWInk.base, NWInk.raised.opacity(0.94), NWInk.base],
                                                   startPoint: .top, endPoint: .bottom))
                    Capsule().strokeBorder(NWInk.edge.opacity(0.92), lineWidth: 1)
                        .overlay(alignment: .top) {
                            Capsule().fill(NWInk.specular.opacity(0.25)).frame(height: 0.8)
                                .padding(.horizontal, 13).padding(.top, 1)
                        }
                }
                .shadow(color: animating ? NWInk.green.opacity(0.21) : .black.opacity(0.14), radius: 7, y: 2)
        }
        .frame(maxWidth: .infinity).frame(height: 46)
        .padding(.horizontal, 12).padding(.vertical, 2)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("会话执行状态")
        .accessibilityIdentifier("sidebar-execution-signal")
        .accessibilityValue(runningCount > 0 ? "\(runningCount) 个会话正在执行" : "当前没有会话执行")
        .background { BackdropWindowObserver { windowVisible = $0 }.frame(width: 0, height: 0) }
    }

}

private struct SidebarFooterButton: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var hovered = false
    let symbol: String
    let title: String
    let compactTitle: String
    let shortcut: String
    let count: Int
    let countLabel: String
    var attentionCount = 0
    let tint: Color
    let active: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            ViewThatFits(in: .horizontal) {
                label(title, showCount: true)
                label(compactTitle, showCount: true)
                label(compactTitle, showCount: false)
            }
            .frame(maxWidth: .infinity, minHeight: 40)
            .background(LinearGradient(colors: [tint.opacity(active ? 0.2 : hovered ? 0.13 : 0.085), NWInk.raised],
                                       startPoint: .topLeading, endPoint: .bottomTrailing), in: Capsule())
            .overlay(Capsule().strokeBorder(tint.opacity(active ? 0.7 : hovered ? 0.44 : 0.25),
                                            lineWidth: hovered ? 1 : 0.8))
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .scaleEffect(hovered && !reduceMotion ? 1.012 : 1)
        .offset(y: hovered && !reduceMotion ? -0.8 : 0)
        .animation(reduceMotion ? nil : .spring(response: 0.24, dampingFraction: 0.8), value: hovered)
        .accessibilityLabel(title + "，" + shortcut)
        .accessibilityValue("\(count) 个\(countLabel)" + (attentionCount > 0 ? "，\(attentionCount) 个需要处理" : ""))
        .accessibilityAddTraits(active ? .isSelected : [])
        .help("\(title) · \(shortcut) · \(count) 个\(countLabel)")
    }

    private func label(_ text: String, showCount: Bool) -> some View {
        HStack(spacing: 5) {
            Image(systemName: symbol).foregroundStyle(tint)
            Text(text).foregroundStyle(active ? tint : NWInk.text)
            if showCount && count > 0 {
                Text(String(count)).font(NWInk.mono(10, .bold)).foregroundStyle(tint)
            }
            if attentionCount > 0 {
                Text(String(min(99, attentionCount))).font(NWInk.mono(9, .bold))
                    .foregroundStyle(NWInk.base)
                    .padding(.horizontal, 4).frame(minWidth: 15, minHeight: 15)
                    .background(NWInk.amber, in: Circle())
            }
        }
        .font(.system(size: 11, weight: .semibold))
        .padding(.horizontal, 9).fixedSize()
    }
}

private struct SidebarFilesRow: View {
    let project: URL
    let branch: String?
    let scale: CGFloat
    let selected: Bool
    let open: () -> Void
    var body: some View {
        Button(action: open) {
            HStack(spacing: 6) {
                Image(systemName: "folder")
                Text("文件").fixedSize()
                if let branch {
                    Text(verbatim: branch).lineLimit(1).truncationMode(.middle).foregroundStyle(NWInk.muted)
                }
                Spacer(minLength: 0)
                Text(verbatim: Action.files.shortcut)
            }.font(NWInk.mono(10 * scale)).foregroundStyle(selected ? NWInk.green : NWInk.text)
                .padding(.horizontal, 9).frame(height: 27 * scale)
                .background(selected ? NWInk.green.opacity(0.09) : .clear, in: RoundedRectangle(cornerRadius: 7))
                .contentShape(Rectangle())
        }.buttonStyle(StationInteraction(tint: NWInk.cyan, radius: 7))
            .accessibilityLabel("项目文件与改动").help("在当前窗口打开文件  " + Action.files.shortcut)
            .contextMenu {
                Button("独立窗口打开", systemImage: "macwindow") {
                    IndependentProjectFilesWindow.open(project: project)
                }
                Button("在当前窗口打开", systemImage: "sidebar.left", action: open)
            }
    }
}

@MainActor
enum IndependentProjectFilesWindow {
    private static var windows: [String: NSWindowController] = [:]

    static func open(project: URL) {
        let key = project.standardizedFileURL.path
        if let existing = windows[key] {
            existing.showWindow(nil)
            existing.window?.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
            return
        }

        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1040, height: 720),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable],
                              backing: .buffered, defer: false)
        window.title = "文件 · \(project.lastPathComponent)"
        window.contentMinSize = NSSize(width: 680, height: 420)
        window.center()
        window.contentView = NSHostingView(rootView: IndependentProjectFilesContent(project: project))
        let controller = NSWindowController(window: window)
        windows[key] = controller
        NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification, object: window, queue: .main) { _ in
            Task { @MainActor in windows.removeValue(forKey: key) }
        }
        controller.showWindow(nil)
        NSApp.activate(ignoringOtherApps: true)
    }
}

@MainActor
private struct IndependentProjectFilesContent: View {
    let project: URL
    @State private var changes = GitChanges()

    var body: some View {
        OneFiles(project: project, changes: changes, allowsIndependentWindow: false,
                 onClose: { NSApp.keyWindow?.close() }, onReference: { _ in })
            .frame(minWidth: 680, minHeight: 420)
    }
}
