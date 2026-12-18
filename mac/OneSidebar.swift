import SwiftUI
import AppKit
import UniformTypeIdentifiers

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
    let filesOpen: Bool
    let overviewOpen: Bool
    let usageOpen: Bool
    let onOverview: (CGPoint) -> Void
    let onUsage: (CGPoint) -> Void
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
    @State private var folded = Set<String>()
    @State private var search = ""
    @State private var dropTargetSessionID: String?
    @State private var dropTargetProjectPath: String?
    @State private var dragNotice: String?
    @StateObject private var worktreeStatus = WorktreeDevelopmentStore()
    private var pinned: [String] { (try? JSONDecoder().decode([String].self, from: pins)) ?? [] }
    private var ordered: [Workspace] {
        pinned.compactMap { path in shelf.projects.first { $0.projectURL?.path == path } } +
            shelf.projects.filter { !pinned.contains($0.projectURL?.path ?? "") }
    }

    var body: some View {
        GeometryReader { sidebarGeometry in
        VStack(alignment: .leading, spacing: 8) {
            InsightDock(overviewOpen: overviewOpen, usageOpen: usageOpen,
                        onOverview: onOverview, onUsage: onUsage)

            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 14) {
                    HStack(spacing: 8) {
                        Image(systemName: "square.stack.3d.up").font(.system(size: 14, weight: .semibold)).foregroundStyle(NWInk.green)
                        Text("项目索引").font(.system(size: 16, weight: .bold))
                        Spacer()
                        Text(String(shelf.projects.count)).font(NWInk.mono(11)).foregroundStyle(NWInk.muted)
                        ChromeButton(symbol: "archivebox", label: "查看归档" + (shelf.archivedProjects.isEmpty ? "" : " · \(shelf.archivedProjects.count)"), action: onArchives)
                        Menu {
                            Picker("列表缩放", selection: $zoomPercent) {
                                ForEach([85, 100, 115, 130], id: \.self) { value in
                                    Text(verbatim: String(value) + "%").tag(value)
                                }
                            }.pickerStyle(.inline)
                        } label: {
                            Image(systemName: "textformat.size").font(.system(size: 12, weight: .medium))
                                .foregroundStyle(NWInk.muted).frame(width: 25, height: 23)
                                .background(NWInk.raised, in: Capsule())
                        }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                            .accessibilityLabel("项目与会话列表缩放")
                            .accessibilityValue(String(zoomPercent) + "%").help("调整项目与会话列表的字号和行高")
                        ChromeButton(symbol: "folder.badge.plus", label: "新建项目  " + Action.project.shortcut,
                                     action: onNew)
                    }
                }.padding(.horizontal, 11).padding(.vertical, 13)
                HStack(spacing: 7) {
                    Image(systemName: "line.3.horizontal.decrease").font(.system(size: 11))
                    TextField("筛选项目或会话", text: $search).textFieldStyle(.plain)
                        .font(.system(size: 11)).accessibilityLabel("筛选项目或会话")
                    if !search.isEmpty { Button { search = "" } label: { Image(systemName: "xmark") }.buttonStyle(.plain) }
                }.foregroundStyle(NWInk.muted).padding(.horizontal, 9).frame(height: 28)
                    .background(NWInk.base, in: Capsule()).overlay(Capsule().strokeBorder(NWInk.edge))
                    .padding(.horizontal, 14).padding(.bottom, 14)
                Button { onScheduledTasks(nil) } label: {
                    Label("定时任务", systemImage: "calendar.badge.clock")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(NWInk.text)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 12).frame(height: 32)
                        .background(NWInk.raised.opacity(0.7), in: RoundedRectangle(cornerRadius: 8))
                }.buttonStyle(.plain).padding(.horizontal, 9).padding(.bottom, 5)
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 6) {
                        if shelf.projects.isEmpty {
                            Text("尚未打开项目").foregroundStyle(NWInk.muted)
                                .font(.system(size: 12)).padding(16)
                        }
                        ForEach(ordered, id: \.projectURL) { owner in
                            if let url = owner.projectURL {
                                let rows = sessionItems(owner)
                                let match = search.isEmpty || url.lastPathComponent.localizedStandardContains(search)
                                let filtered = match ? rows : rows.filter { $0.title.localizedStandardContains(search) }
                                if match || !filtered.isEmpty {
                                    project(url, owner, filtered, rowWidth: max(0, sidebarGeometry.size.width - 30))
                                        .frame(width: max(0, sidebarGeometry.size.width - 24), alignment: .leading)
                                }
                            }
                        }
                    }.padding(.horizontal, 6).padding(.vertical, 3)
                }
                if let dragNotice {
                    Label(dragNotice, systemImage: "info.circle")
                        .font(.system(size: 10)).foregroundStyle(NWInk.amber)
                        .lineLimit(2).padding(.horizontal, 13).padding(.vertical, 6)
                        .transition(.opacity.combined(with: .move(edge: .top)))
                }
                if !workspace.slots.isEmpty {
                    Divider().overlay(NWInk.edge)
                    HStack(spacing: 4) {
                        stepButton(.previousSession, direction: -1)
                        Spacer(minLength: 1)
                        stepButton(.nextSession, direction: 1)
                    }.padding(.horizontal, 10).frame(height: 35)
                        .disabled(workspace.slots.count < 2).opacity(workspace.slots.count < 2 ? 0.56 : 1)
                }
            }
            .background(NWInk.panel, in: RoundedRectangle(cornerRadius: 13, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 13, style: .continuous)
                .strokeBorder(NWInk.edge.opacity(0.82)))
        }
        .padding(6)
        .foregroundStyle(NWInk.text)
        .background(NWInk.base.opacity(0.66))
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
            HStack(spacing: 4) {
                Image(systemName: direction < 0 ? "arrow.left" : "arrow.right").font(.system(size: 10))
                StationKeycap(text: action.shortcut)
            }.padding(.vertical, 3).contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityLabel(action.title).help(action.title + "  " + action.shortcut)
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
                    state: slot.activityStatusText, statusLabel: slot.sidebarStatusText, attention: slot.attention,
                    phase: phase, statusColor: statusColor, selected: selectedID == entry.id
                )
            case .saved(let thread):
                return SidebarSessionItem(
                    entry: .saved(thread), id: thread.id,
                    title: thread.title, tool: .codex, presentation: .workbench,
                    model: thread.model ?? "Codex", date: thread.updatedAt, state: "历史", statusLabel: nil, attention: nil,
                    phase: .idle, statusColor: NWInk.muted, selected: selectedID == thread.id
                )
            }
        }
    }

    private func project(_ url: URL, _ owner: Workspace, _ rows: [SidebarSessionItem], rowWidth: CGFloat) -> some View {
        let current = shelf.current === owner
        let open = !folded.contains(url.path) || !search.isEmpty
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
                        Spacer(minLength: 0)
                    }.contentShape(Rectangle()).foregroundStyle(current ? NWInk.green : NWInk.text)
                }.buttonStyle(.plain).help(url.path)
                GeometryReader { geo in
                    ChromeButton(symbol: "plus", label: "启动工具，" + url.lastPathComponent) {
                        let rect = geo.frame(in: .named("oneDesktop"))
                        onWheel(owner, .init(x: rect.midX, y: rect.midY))
                    }
                }.frame(width: 29,height: 28)
            }
            .padding(.leading, 9).padding(.trailing, 4).frame(height: 34 * scale)
                .background(current ? NWInk.raised : NWInk.panel, in: RoundedRectangle(cornerRadius: 8))
                .overlay {
                    if dropTargetProjectPath == url.path {
                        RoundedRectangle(cornerRadius: 8)
                            .strokeBorder(NWInk.cyan.opacity(0.8), lineWidth: 1.5)
                            .allowsHitTesting(false)
                    }
                }
                .onDrop(of: [SidebarDragPayload.type], delegate: SidebarProjectDropDelegate(
                    projectPath: url.path,
                    dropTargetPath: $dropTargetProjectPath,
                    perform: { payload in applySidebarDrop(payload, to: owner, relativeTo: nil) },
                    onInvalidPayload: { showDragNotice("无法读取拖动的会话，请重试") }
                ))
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
        .padding(3)
        .background(NWInk.base.opacity(0.42), in: RoundedRectangle(cornerRadius: 11))
        .overlay(RoundedRectangle(cornerRadius: 11).strokeBorder(NWInk.edge.opacity(0.75)).allowsHitTesting(false))
    }

    private func session(_ item: SidebarSessionItem, _ owner: Workspace, rowWidth: CGFloat) -> some View {
        let worktree = worktreeStatus.snapshot(for: item.id)
        let showsFolder = worktree?.shouldShowFolder == true
        let accessoryWidth = showsFolder ? 42 * scale : 0
        let arrowWidth = item.selected ? 20 * scale : 0
        let sessionWidth = max(0, rowWidth - accessoryWidth - arrowWidth)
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
        .background(item.selected ? accent.opacity(0.09) : .clear, in: RoundedRectangle(cornerRadius: 7))
        .overlay {
            if item.selected {
                RoundedRectangle(cornerRadius: 7)
                    .strokeBorder(accent.opacity(0.58), lineWidth: 1)
                    .allowsHitTesting(false)
            }
        }
        .overlay {
            if dropTargetSessionID == item.id {
                RoundedRectangle(cornerRadius: 7)
                    .strokeBorder(NWInk.cyan.opacity(0.8), lineWidth: 1.5)
                    .allowsHitTesting(false)
            }
        }
        .overlay(alignment: .leading) {
            if item.selected { Capsule().fill(accent).frame(width: 2, height: 21 * scale) }
        }
        .onDrag {
            SidebarDragPayload.provider(SidebarDragPayload(projectPath: owner.projectURL?.path ?? "", entryID: item.id))
        }
        .onDrop(of: [SidebarDragPayload.type], delegate: SidebarSessionDropDelegate(
            targetID: item.id,
            rowHeight: 43 * scale,
            dropTargetID: $dropTargetSessionID,
            perform: { payload, before in
                applySidebarDrop(payload, to: owner, relativeTo: item.id, before: before)
            },
            onInvalidPayload: { showDragNotice("无法读取拖动的会话，请重试") }
        ))
        .oneSecondaryAction("会话操作", in:"oneDesktop") { point in onSessionMenu(owner,item.entry,point) }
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
        .help(item.title)
        .accessibilityLabel(item.title + (item.presentation.map { "，" + $0.label } ?? ""))
        .accessibilityIdentifier("sidebar-session-" + item.id)
        .accessibilityValue(item.state)
    }

    private func applySidebarDrop(_ payload: SidebarDragPayload, to destination: Workspace,
                                  relativeTo targetID: String?, before: Bool = false) {
        if payload.projectPath == destination.projectURL?.path {
            if let targetID { destination.reorderSidebarEntry(payload.entryID, relativeTo: targetID, before: before) }
            else { destination.moveSidebarEntryToEnd(payload.entryID) }
            return
        }
        guard shelf.moveSavedThread(payload.entryID, fromProjectPath: payload.projectPath,
                                    to: destination, relativeTo: targetID, before: before) else {
            let source = shelf.projects.first { $0.projectURL?.path == payload.projectPath }
            let entry = source?.sidebarEntries?.first { $0.id == payload.entryID }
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

private struct SidebarDragPayload: Codable {
    static let type = UTType(exportedAs: "com.nullwave.sidebar-entry")

    let projectPath: String
    let entryID: String

    static func provider(_ payload: SidebarDragPayload) -> NSItemProvider {
        let provider = NSItemProvider()
        guard let data = try? JSONEncoder().encode(payload) else { return provider }
        provider.registerDataRepresentation(forTypeIdentifier: type.identifier, visibility: .ownProcess) { completion in
            completion(data, nil)
            return nil
        }
        return provider
    }

    static func load(from provider: NSItemProvider, completion: @escaping (SidebarDragPayload?) -> Void) {
        provider.loadDataRepresentation(forTypeIdentifier: type.identifier) { data, _ in
            let payload = data.flatMap { try? JSONDecoder().decode(SidebarDragPayload.self, from: $0) }
            DispatchQueue.main.async { completion(payload) }
        }
    }
}

private struct SidebarSessionDropDelegate: DropDelegate {
    let targetID: String
    let rowHeight: CGFloat
    @Binding var dropTargetID: String?
    let perform: (SidebarDragPayload, Bool) -> Void
    let onInvalidPayload: () -> Void

    func validateDrop(info: DropInfo) -> Bool {
        info.hasItemsConforming(to: [SidebarDragPayload.type])
    }

    func dropEntered(info: DropInfo) {
        dropTargetID = targetID
    }

    func dropExited(info: DropInfo) {
        if dropTargetID == targetID { dropTargetID = nil }
    }

    func dropUpdated(info: DropInfo) -> DropProposal? {
        DropProposal(operation: .move)
    }

    func performDrop(info: DropInfo) -> Bool {
        guard let provider = info.itemProviders(for: [SidebarDragPayload.type]).first else { return false }
        let before = info.location.y < rowHeight / 2
        SidebarDragPayload.load(from: provider) { payload in
            if let payload {
                perform(payload, before)
            } else { onInvalidPayload() }
            if dropTargetID == targetID { dropTargetID = nil }
        }
        return true
    }
}

private struct SidebarProjectDropDelegate: DropDelegate {
    let projectPath: String
    @Binding var dropTargetPath: String?
    let perform: (SidebarDragPayload) -> Void
    let onInvalidPayload: () -> Void

    func validateDrop(info: DropInfo) -> Bool {
        info.hasItemsConforming(to: [SidebarDragPayload.type])
    }

    func dropEntered(info: DropInfo) {
        dropTargetPath = projectPath
    }

    func dropExited(info: DropInfo) {
        if dropTargetPath == projectPath { dropTargetPath = nil }
    }

    func dropUpdated(info: DropInfo) -> DropProposal? {
        DropProposal(operation: .move)
    }

    func performDrop(info: DropInfo) -> Bool {
        guard let provider = info.itemProviders(for: [SidebarDragPayload.type]).first else { return false }
        SidebarDragPayload.load(from: provider) { payload in
            if let payload { perform(payload) }
            else { onInvalidPayload() }
            if dropTargetPath == projectPath { dropTargetPath = nil }
        }
        return true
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
    let statusLabel: String?
    let attention: WorkspaceAttention?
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
            && lhs.item.state == rhs.item.state
            && lhs.item.statusLabel == rhs.item.statusLabel
            && lhs.item.statusColor == rhs.item.statusColor
            && lhs.item.selected == rhs.item.selected
            && lhs.scale == rhs.scale
            && lhs.showsDate == rhs.showsDate
    }

    var body: some View {
        HStack(spacing: 9) {
            SidebarToolGlyph(tool: item.tool, presentation: item.presentation, phase: item.phase,
                             state: item.state, attention: item.attention,
                             statusColor: item.statusColor, scale: scale)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 5) {
                    Text(verbatim: item.title)
                        .font(.system(size: 12 * scale, weight: item.selected ? .semibold : .regular))
                        .lineLimit(1)
                    Spacer(minLength: 2)
                    if let status = item.statusLabel {
                        Text(status)
                            .font(.system(size: 8 * scale, weight: .medium))
                            .foregroundStyle(item.attention != nil || item.phase == .failed ? NWInk.amber : item.statusColor)
                            .padding(.horizontal, 4 * scale).padding(.vertical, 2 * scale)
                            .background((item.attention != nil || item.phase == .failed ? NWInk.amber : item.statusColor).opacity(0.12),
                                        in: RoundedRectangle(cornerRadius: 4 * scale))
                            .lineLimit(1).fixedSize()
                    }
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
        .padding(.leading, 27 * scale)
        .padding(.trailing, 8)
        .frame(height: 43 * scale)
        .contentShape(RoundedRectangle(cornerRadius: 7))
    }
}

private struct SidebarToolGlyph: View {
    let tool: WorkbenchTool
    let presentation: CodexPresentation?
    let phase: SessionPhase
    let state: String
    let attention: WorkspaceAttention?
    let statusColor: Color
    let scale: CGFloat

    var body: some View {
        let terminal = presentation == .cli
        let completed = state.localizedCaseInsensitiveContains("已完成")
            || state.localizedCaseInsensitiveContains("completed")
            || state.localizedCaseInsensitiveContains("exited")
        ZStack(alignment: .bottomTrailing) {
            OneToolGlyph(tool: tool, size: (terminal ? 13 : 17) * scale, tint: presentation?.tint)
                .frame(width: 19 * scale, height: 19 * scale)
                .overlay {
                    if terminal {
                        RoundedRectangle(cornerRadius: 3 * scale)
                            .strokeBorder(CodexPresentation.cli.tint, lineWidth: scale)
                    }
                }
            if let attention {
                Image(systemName: attention == .approval ? "hand.raised.fill" : "questionmark.bubble.fill")
                    .font(.system(size: 9 * scale, weight: .bold))
                    .foregroundStyle(NWInk.amber).padding(1 * scale)
                    .background(NWInk.base, in: Circle())
            } else if phase == .readOnly {
                Image(systemName: "lock.fill")
                    .font(.system(size: 7 * scale, weight: .bold))
                    .foregroundStyle(NWInk.muted)
                    .padding(1 * scale).background(NWInk.base, in: Circle())
            } else if completed {
                Image(systemName: "checkmark.circle.fill")
                    .font(.system(size: 9 * scale, weight: .semibold))
                    .foregroundStyle(NWInk.green).background(NWInk.base, in: Circle())
            } else if phase == .running {
                SessionStatusMark(phase: phase, tint: statusColor, dotSize: 4)
                    .scaleEffect(0.72, anchor: .bottomTrailing)
                    .background(NWInk.base, in: Circle())
            } else if phase == .failed || phase == .waiting {
                Circle().fill(statusColor).frame(width: 6 * scale, height: 6 * scale)
                    .overlay(Circle().strokeBorder(NWInk.base, lineWidth: 1.5 * scale))
            }
        }
        .frame(width: 22 * scale, height: 21 * scale)
        .accessibilityLabel(statusAccessibilityLabel(completed: completed))
    }

    private func statusAccessibilityLabel(completed: Bool) -> String {
        if let attention { return attention == .approval ? "需要审批" : "需要回答" }
        if phase == .readOnly { return "只读" }
        if phase == .running { return "运行中" }
        if completed { return "已完成" }
        if phase == .waiting { return "等待中" }
        if phase == .failed { return "出错" }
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

private struct InsightDock: View {
    let overviewOpen: Bool
    let usageOpen: Bool
    let onOverview: (CGPoint) -> Void
    let onUsage: (CGPoint) -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage("oneStill") private var still = false

    var body: some View {
        HStack(spacing: 17) {
            insightButton(symbol: "square.3.layers.3d", label: "会话总览  ⇧⌘M", active: overviewOpen, action: onOverview)
            insightButton(symbol: "chart.xyaxis.line", label: "用量分析  ⇧⌘U", active: usageOpen, action: onUsage)
        }
        .padding(.horizontal, 15).padding(.vertical, 11)
        .frame(maxWidth: .infinity, minHeight: 78, alignment: .center)
        .background(
            RoundedRectangle(cornerRadius: 22, style: .continuous)
                .fill(NWInk.panel.opacity(0.84))
                .overlay(RoundedRectangle(cornerRadius: 22, style: .continuous)
                    .strokeBorder(NWInk.edge.opacity(0.9)))
        )
    }

    private func insightButton(symbol: String, label: String, active: Bool,
                               action: @escaping (CGPoint) -> Void) -> some View {
        GeometryReader { proxy in
            Button {
                let frame = proxy.frame(in: .named("oneDesktop"))
                action(CGPoint(x: frame.midX, y: frame.midY))
            } label: {
                Image(systemName: symbol)
                    .font(.system(size: 16, weight: .semibold))
                    .frame(width: 50, height: 50)
                    .foregroundStyle(active ? NWInk.base : NWInk.text)
                    .background(active ? NWInk.green : NWInk.raised, in: Circle())
                    .overlay {
                        InsightRing(width: active ? 1.4 : 0.85, rotates: !reduceMotion && !still)
                            .allowsHitTesting(false).accessibilityHidden(true)
                    }
                    .shadow(color: active ? NWInk.green.opacity(0.36) : NWInk.cyan.opacity(0.12),
                            radius: active ? 9 : 4)
                    .contentShape(Circle())
            }
        }
        .frame(width: 50, height: 50)
        .shadow(color: active ? NWInk.green.opacity(0.24) : NWInk.cyan.opacity(0.10), radius: active ? 11 : 5)
        .buttonStyle(StationInteraction(tint: active ? NWInk.green : NWInk.cyan, radius: 25))
        .accessibilityLabel(label)
        .accessibilityAddTraits(active ? .isSelected : [])
        .help(label)
    }
}

/// Composite the orbit independently of SwiftUI session layout.
private struct InsightRing: NSViewRepresentable {
    let width: CGFloat
    let rotates: Bool

    final class RingView: NSView {
        private let gradient = CAGradientLayer()
        private let outline = CAShapeLayer()
        var rotates = false { didSet { updateMotion() } }
        var strokeWidth: CGFloat = 1 {
            didSet { if oldValue != strokeWidth { needsLayout = true } }
        }

        override init(frame: NSRect) {
            super.init(frame: frame)
            wantsLayer = true
            gradient.type = .conic
            gradient.colors = [NWInk.green, NWInk.cyan, NWInk.green].map { NSColor($0).cgColor }
            gradient.startPoint = CGPoint(x: 0.5, y: 0.5)
            gradient.endPoint = CGPoint(x: 1, y: 0.5)
            outline.fillColor = nil
            outline.strokeColor = NSColor.white.cgColor
            gradient.mask = outline
            layer?.addSublayer(gradient)
        }
        required init?(coder: NSCoder) { nil }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            updateMotion()
        }
        override func layout() {
            super.layout()
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            gradient.bounds = CGRect(origin: .zero, size: bounds.size)
            gradient.position = CGPoint(x: bounds.midX, y: bounds.midY)
            outline.frame = gradient.bounds
            outline.contentsScale = window?.backingScaleFactor ?? 2
            outline.lineWidth = strokeWidth
            outline.path = CGPath(ellipseIn: gradient.bounds.insetBy(dx: strokeWidth / 2, dy: strokeWidth / 2), transform: nil)
            CATransaction.commit()
        }
        private func updateMotion() {
            if rotates && window != nil {
                guard gradient.animation(forKey: "orbit") == nil else { return }
                let orbit = CABasicAnimation(keyPath: "transform.rotation.z")
                orbit.fromValue = 0
                orbit.toValue = 2 * Double.pi
                orbit.duration = 9
                orbit.repeatCount = .infinity
                gradient.add(orbit, forKey: "orbit")
            } else {
                gradient.removeAnimation(forKey: "orbit")
            }
        }
    }

    func makeNSView(context: Context) -> RingView { RingView(frame: .zero) }
    func updateNSView(_ view: RingView, context: Context) {
        view.strokeWidth = width
        view.rotates = rotates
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
