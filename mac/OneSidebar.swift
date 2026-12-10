import SwiftUI
import AppKit

enum SidebarEntry: Identifiable {
    case live(WorkspaceSlot)
    case saved(SessionThread)

    @MainActor var id: String {
        switch self {
        case .live(let slot): return slot.session.threadID ?? slot.id.uuidString
        case .saved(let row): return row.id
        }
    }
}

@MainActor
struct OneSidebar: View {
    @ObservedObject var shelf: ProjectShelf
    @ObservedObject var workspace: Workspace
    let onFiles: () -> Void
    let onOpen: () -> Void
    let onNew: () -> Void
    let onSelect: (UUID) -> Void
    let onResume: (String) -> Void
    let onStep: (Int) -> Void
    var onWheel: (Workspace, CGPoint) -> Void
    var onSessionMenu: (Workspace, SidebarEntry, CGPoint) -> Void

    @AppStorage("onePinnedProjects") private var pins = Data()
    @State private var folded = Set<String>()
    @State private var search = ""
    private var pinned: [String] { (try? JSONDecoder().decode([String].self, from: pins)) ?? [] }
    private var ordered: [Workspace] {
        pinned.compactMap { path in shelf.projects.first { $0.projectURL?.path == path } } +
            shelf.projects.filter { !pinned.contains($0.projectURL?.path ?? "") }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 14) {
                HStack(spacing: 8) {
                    Image(systemName: "square.stack.3d.up").font(.system(size: 14, weight: .semibold)).foregroundStyle(NWInk.green)
                    Text("项目索引").font(.system(size: 16, weight: .bold))
                    Spacer()
                    Text(String(shelf.projects.count)).font(NWInk.mono(12)).foregroundStyle(NWInk.muted)
                }
                HStack(spacing: 5) {
                    projectCommand("打开", action: .open, perform: onOpen)
                    projectCommand("新建", action: .project, perform: onNew)
                }
            }.padding(.horizontal, 11).padding(.vertical, 13)
            HStack(spacing: 7) {
                Image(systemName: "line.3.horizontal.decrease").font(.system(size: 11))
                TextField("筛选项目或会话", text: $search).textFieldStyle(.plain)
                    .font(.system(size: 11)).accessibilityLabel("筛选项目或会话")
                if !search.isEmpty { Button { search = "" } label: { Image(systemName: "xmark") }.buttonStyle(.plain) }
            }.foregroundStyle(NWInk.muted).padding(.horizontal, 9).frame(height: 28)
                .background(NWInk.base).overlay(Rectangle().strokeBorder(NWInk.edge))
                .padding(.horizontal, 14).padding(.bottom, 14)
            NWInk.edge.frame(height: 1)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if shelf.projects.isEmpty {
                        Text("尚未打开项目").foregroundStyle(NWInk.muted)
                            .font(.system(size: 12)).padding(16)
                    }
                    ForEach(ordered, id: \.projectURL) { owner in
                        if let url = owner.projectURL {
                            let rows = entries(owner)
                            let match = search.isEmpty || url.lastPathComponent.localizedStandardContains(search)
                            let filtered = match ? rows : rows.filter { title($0, owner).localizedStandardContains(search) }
                            if match || !filtered.isEmpty { project(url, owner, filtered) }
                        }
                    }
                }
            }
            if !workspace.slots.isEmpty {
                NWInk.edge.frame(height: 1)
                HStack(spacing: 4) {
                    stepButton(.previousSession, direction: -1)
                    Spacer(minLength: 1)
                    stepButton(.nextSession, direction: 1)
                }.padding(.horizontal, 10).frame(height: 35)
                    .disabled(workspace.slots.count < 2).opacity(workspace.slots.count < 2 ? 0.56 : 1)
            }
        }.foregroundStyle(NWInk.text).background(NWInk.panel)
            .overlay(alignment: .trailing) { NWInk.edge.frame(width: 1) }
    }

    private func projectCommand(_ title: String, action: Action, perform: @escaping () -> Void) -> some View {
        Button(action: perform) {
            HStack(spacing: 3) {
                Text(title).font(.system(size: 11, weight: .medium))
                Spacer(minLength: 0)
                StationKeycap(text: action.shortcut)
            }.padding(.horizontal, 5).frame(maxWidth: .infinity).frame(height: 26)
                .background(NWInk.raised, in: RoundedRectangle(cornerRadius: 4)).contentShape(Rectangle())
        }.buttonStyle(StationInteraction(tint: NWInk.cyan)).help(action.title + "  " + action.shortcut)
    }

    private func stepButton(_ action: Action, direction: Int) -> some View {
        Button { onStep(direction) } label: {
            HStack(spacing: 4) {
                Image(systemName: direction < 0 ? "arrow.left" : "arrow.right").font(.system(size: 10))
                StationKeycap(text: action.shortcut)
            }.padding(.vertical, 3).contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityLabel(action.title).help(action.title + "  " + action.shortcut)
    }

    private func entries(_ owner: Workspace) -> [SidebarEntry] {
        let ids = Set(owner.slots.compactMap(\.nativeID))
        return owner.slots.map(SidebarEntry.live) + owner.history.filter { !ids.contains($0.id) }.map(SidebarEntry.saved)
    }

    private func title(_ entry: SidebarEntry, _ owner: Workspace) -> String {
        switch entry {
        case .live(let slot): return slot.title
        case .saved(let thread): return owner.displayTitle(for: thread)
        }
    }

    private func project(_ url: URL, _ owner: Workspace, _ rows: [SidebarEntry]) -> some View {
        let current = shelf.current === owner
        let open = !folded.contains(url.path) || !search.isEmpty
        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 4) {
                Button {
                    if !current { shelf.activate(owner); folded.remove(url.path) }
                    else if open { folded.insert(url.path) } else { folded.remove(url.path) }
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: open ? "chevron.down" : "chevron.right").font(NWInk.mono(9))
                        Text(verbatim: url.lastPathComponent).font(NWInk.mono(13,.semibold)).lineLimit(1)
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
            }.padding(.leading, 14).padding(.trailing, 7).frame(height: 40)
                .background(current ? NWInk.raised : NWInk.panel)
                .contextMenu {
                    Button(pinned.contains(url.path) ? "取消固定" : "固定项目") {
                        var paths = pinned
                        if paths.contains(url.path) { paths.removeAll { $0 == url.path } } else { paths.append(url.path) }
                        if let bytes = try? JSONEncoder().encode(paths) { pins = bytes }
                    }
                    Button("在访达中显示") { NSWorkspace.shared.activateFileViewerSelecting([url]) }
                    Button("刷新会话列表") { owner.refreshHistory(); shelf.refreshBranch(for: owner) }
                    Button("新建 Codex 原生会话") { shelf.activate(owner); owner.newThread() }
                        .disabled(!owner.canOpenThread)
                }
            if open {
                SidebarFilesRow(branch: shelf.branch(for: owner)) {
                    shelf.activate(owner); onFiles()
                }
                ForEach(rows) { entry in session(entry, owner) }
            }
            NWInk.edge.frame(height: 1)
        }
    }

    private func session(_ entry: SidebarEntry, _ owner: Workspace) -> some View {
        let selected: Bool, selectedTool: WorkbenchTool, state: String, statusColor: Color
        switch entry {
        case .live(let slot):
            selected = owner === shelf.current && slot.id == owner.selectedID
            selectedTool = slot.tool
            if let term = slot.terminal { state = term.statusText; statusColor = term.isRunning ? NWInk.green : NWInk.muted }
            else {
                switch slot.phase {
                case .running: state = "运行中"; statusColor = NWInk.green
                case .ready: state = "就绪"; statusColor = NWInk.green
                case .waiting: state = "等待输入"; statusColor = NWInk.amber
                case .failed: state = "错误"; statusColor = NWInk.amber
                case .readOnly: state = "只读"; statusColor = NWInk.muted
                case .connecting: state = "连接中"; statusColor = NWInk.muted
                case .idle: state = "空闲"; statusColor = NWInk.muted
                }
            }
        case .saved:
            selected = false; selectedTool = .codex; state = "历史"; statusColor = NWInk.muted
        }
        return Button {
            shelf.activate(owner)
            switch entry { case .live(let slot): onSelect(slot.id); case .saved(let row): onResume(row.id) }
        } label: {
            HStack(spacing: 9) {
                OneToolGlyph(tool: selectedTool, size: 15).frame(width: 19)
                VStack(alignment: .leading,spacing: 4) {
                    Text(verbatim: title(entry,owner)).font(.system(size: 12, weight: selected ? .semibold : .regular)).lineLimit(1)
                    HStack(spacing: 5) {
                        Rectangle().fill(statusColor).frame(width: 4,height: 4)
                        Text(verbatim: selectedTool.title + " / " + state).lineLimit(1)
                    }.font(NWInk.mono(9)).foregroundStyle(NWInk.muted)
                }
                Spacer(minLength: 2)
                if selected { Image(systemName: "chevron.right").font(NWInk.mono(10)).foregroundStyle(NWInk.green) }
            }.padding(.horizontal, 15).frame(height: 45)
                .background(selected ? NWInk.green.opacity(0.075) : .clear)
                .overlay(alignment: .leading) { if selected { NWInk.green.frame(width: 2) } }.contentShape(Rectangle())
        }.buttonStyle(StationInteraction(tint: NWInk.green, radius: 0)).help(title(entry,owner))
            .oneSecondaryAction("会话操作", in:"oneDesktop") { point in onSessionMenu(owner,entry,point) }
    }
}

private struct SidebarFilesRow: View {
    let branch: String?
    let open: () -> Void
    var body: some View {
        Button(action: open) {
            HStack(spacing: 6) {
                Image(systemName: branch == nil ? "folder" : "arrow.triangle.branch")
                Text(verbatim: branch ?? "项目文件").lineLimit(1)
                Spacer(minLength: 0)
                Text(verbatim: Action.files.shortcut)
            }.font(NWInk.mono(10)).foregroundStyle(NWInk.muted)
                .padding(.horizontal, 14).frame(height: 27).contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityLabel("项目文件与改动").help("展开文件栏  " + Action.files.shortcut)
    }
}
