import SwiftUI
import AppKit

private enum SidebarInk {
    static let text = Color(red: 0.81, green: 0.82, blue: 0.90)
    static let quiet = Color(red: 0.65, green: 0.66, blue: 0.75)
    static let muted = Color(red: 0.48, green: 0.49, blue: 0.59)
    static let branch = Color(red: 0.94, green: 0.56, blue: 0.69)
    static let lilac = Color(red: 0.77, green: 0.65, blue: 0.91)
    static let blue = Color(red: 0.53, green: 0.69, blue: 0.94)
    static let green = Color(red: 0.64, green: 0.86, blue: 0.64)
    static let border = Color.white.opacity(0.085)
}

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
    let branch: String?
    let page: OnePage
    let onNavigate: (OnePage) -> Void
    let onOpen: () -> Void
    let onNew: () -> Void
    let onSelect: (UUID) -> Void
    let onResume: (String) -> Void
    let onPalette: () -> Void
    let onSettings: () -> Void
    let onToggleSidebar: () -> Void
    var onWheel: (Workspace, CGPoint) -> Void
    var onSessionMenu: (Workspace, SidebarEntry, CGPoint) -> Void

    @AppStorage("onePinnedProjects") private var pinnedData = Data()
    private var pinnedPaths: [String] {
        (try? JSONDecoder().decode([String].self, from: pinnedData)) ?? []
    }

    private var displayedProjects: [Workspace] {
        let projects = shelf.projects
        let pins = pinnedPaths
        return pins.compactMap { path in projects.first { $0.projectURL?.path == path } }
            + projects.filter { !pins.contains($0.projectURL?.path ?? "") }
    }

    private func togglePin(_ path: String) {
        var pins = pinnedPaths
        if let i = pins.firstIndex(of: path) { pins.remove(at: i) }
        else { pins.append(path) }
        if let encoded = try? JSONEncoder().encode(pins) { pinnedData = encoded }
    }

    @AppStorage("oneTheme") private var theme = "Catppuccin Mocha"
    @AppStorage("oneDismissedDiscovery") private var dismissedDiscovery = false
    @AppStorage("oneDiscoverySteps") private var discoverySteps = 0
    @State private var foldedProjects = Set<String>()
    @State private var showGuide = false
    @State private var hovering: String?
    private static let mark = Bundle.main.url(forResource: "OneWordmark", withExtension: "png").flatMap { NSImage(contentsOf: $0) }

    private func entries(in workspace: Workspace) -> [SidebarEntry] {
        let opened = Set(workspace.slots.compactMap(\.nativeID))
        return workspace.slots.map(SidebarEntry.live) + workspace.history.filter { !opened.contains($0.id) }.map(SidebarEntry.saved)
    }
    private var sessionCount: Int { shelf.projects.reduce(0) { $0 + entries(in: $1).count } }
    private var allSlots: [WorkspaceSlot] { shelf.projects.flatMap(\.slots) }
    private var active: Int { allSlots.filter { $0.session.phase == .running || $0.session.phase == .waiting }.count }
    private var waiting: Int { allSlots.filter { $0.session.phase == .waiting }.count }
    private var discoveryProgress: Int { (discoverySteps & 15).nonzeroBitCount }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            wordmark
            HStack(spacing: 5) {
                navigation("Dashboard", symbol: "square.grid.2x2", target: .dashboard, trailing: nil)
                navigation("Matrix", symbol: "square.3.layers.3d", target: .matrix, trailing: "\(sessionCount) · ⌘M")
            }.padding(.horizontal, 12)
            sectionHeader
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    if !shelf.projects.isEmpty {
                        ForEach(displayedProjects, id: \.projectURL) { owner in
                            if let project = owner.projectURL { projectGroup(project, owner: owner) }
                        }
                    } else {
                        Button(action: onOpen) {
                            Label("打开项目文件夹", systemImage: "folder.badge.plus")
                                .font(.system(size: 13)).frame(maxWidth: .infinity, alignment: .leading)
                                .padding(12).contentShape(Rectangle())
                        }.buttonStyle(.plain).foregroundColor(SidebarInk.text)
                            .background(RoundedRectangle(cornerRadius: 9).fill(.white.opacity(0.025)))
                            .overlay(RoundedRectangle(cornerRadius: 9).stroke(SidebarInk.border))
                    }
                }.padding(.horizontal, 7).padding(.bottom, 5)
            }.frame(maxWidth: .infinity, maxHeight: .infinity)
            if !dismissedDiscovery { discovery }
            footer
        }
        .background(OneStyle.sidebar(theme).opacity(0.94))
        .onAppear { recordVisit(page) }
        .onChange(of: page) { recordVisit($0) }
        .overlay(alignment: .trailing) { Rectangle().fill(SidebarInk.border).frame(width: 1) }

    }

    private func recordVisit(_ page: OnePage) {
        let index: Int
        switch page { case .terminal: index = 0; case .files: index = 1; case .matrix: index = 2; case .dashboard: index = 3 }
        discoverySteps |= 1 << index
    }

    private var wordmark: some View {
        ZStack(alignment: .top) {
            Canvas { context, size in
                let left: CGFloat = 11, right = size.width - 11, bottom = size.height - 12
                let width = max(1, right - left)
                for i in 0..<2 {
                    let y = bottom - CGFloat(i) * 2.5
                    var p = Path()
                    p.move(to: CGPoint(x: left, y: y))
                    p.addQuadCurve(to: CGPoint(x: right, y: y), control: CGPoint(x: size.width/2, y: y - 27 + CGFloat(i)*3))
                    context.stroke(p, with: .linearGradient(Gradient(colors: [.clear, SidebarInk.quiet.opacity(i == 0 ? 0.6 : 0.22), .clear]),
                                                            startPoint: CGPoint(x: left - 10, y: 0), endPoint: CGPoint(x: right + 10, y: 0)),
                                   lineWidth: i == 0 ? 1 : 0.6)
                }
                for i in 1...13 {
                    let t = CGFloat(i) / 14
                    let x = left + width * t, y = bottom - 54 * (1 - t) * t
                    var tick = Path()
                    let h: CGFloat = i.isMultiple(of: 3) ? 2 : 1
                    tick.move(to: CGPoint(x: x, y: y - h)); tick.addLine(to: CGPoint(x: x, y: y + h))
                    context.stroke(tick, with: .color(SidebarInk.quiet.opacity(0.48)), lineWidth: 0.8)
                }
            }.accessibilityHidden(true)
            if let image = Self.mark {
                Image(nsImage: image).resizable().interpolation(.high).scaledToFit()
                    .frame(width: 120, height: 46).padding(.top, 6).accessibilityLabel("One · All agents in one.")
            } else {
                VStack(spacing: 0) {
                    HStack(spacing: 5) {
                        Image(systemName: "chevron.right.2").font(.system(size: 19, weight: .black)).foregroundColor(SidebarInk.blue)
                        Text("One").font(.system(size: 25, weight: .semibold))
                    }
                    Text("All agents in one.").font(.system(size: 9)).foregroundColor(SidebarInk.quiet)
                }.padding(.top, 7).foregroundColor(.white)
            }
        }.frame(height: 93)
    }

    private func navigation(_ title: String, symbol: String, target: OnePage, trailing: String?) -> some View {
        let selected = page == target
        return Button { onNavigate(target) } label: {
            HStack(spacing: 5) {
                if trailing == nil { Spacer(minLength: 0) }
                Image(systemName: symbol).font(.system(size: 12))
                Text(title).font(.system(size: 12))
                Spacer(minLength: 0)
                if let trailing {
                    Text(trailing).font(.system(size: 9, design: .monospaced)).lineLimit(1).foregroundColor(SidebarInk.muted)
                }
            }.padding(.horizontal, 8).frame(maxWidth: .infinity).frame(height: 32)
                .background(RoundedRectangle(cornerRadius: 7).fill(selected ? SidebarInk.blue.opacity(0.19) : Color.white.opacity(0.013)))
                .overlay(RoundedRectangle(cornerRadius: 7).stroke(selected ? SidebarInk.blue.opacity(0.66) : SidebarInk.border))
                .foregroundColor(selected ? SidebarInk.blue : SidebarInk.quiet).contentShape(Rectangle())
        }.buttonStyle(.plain).help(title == "Matrix" ? "打开 Matrix (⌘M)" : "打开 Dashboard")
    }

    private var sectionHeader: some View {
        HStack(spacing: 5) {
            Text("当前项目").font(.system(size: 12, weight: .medium))
            Text(String(shelf.projects.count)).font(.system(size: 10, weight: .semibold))
                .padding(.horizontal, 5).padding(.vertical, 1).background(Capsule().fill(.white.opacity(0.055)))
            Spacer()
            Text("\(sessionCount) 会话").font(.system(size: 11)).foregroundColor(SidebarInk.quiet)
            Button(action: onNew) {
                Label("新建", systemImage: "plus").font(.system(size: 11, weight: .medium))
                    .padding(.horizontal, 6).frame(height: 20)
                    .background(RoundedRectangle(cornerRadius: 4).fill(SidebarInk.blue.opacity(0.08)))
                    .overlay(RoundedRectangle(cornerRadius: 4).stroke(SidebarInk.blue.opacity(0.48)))
                    .contentShape(Rectangle())
            }.buttonStyle(.plain).foregroundColor(SidebarInk.text)
                .help("新建项目或打开已有文件夹")
        }.foregroundColor(SidebarInk.quiet).padding(.horizontal, 12).padding(.top, 4).frame(height: 39)
    }

    private func projectGroup(_ project: URL, owner: Workspace) -> some View {
        let expanded = !foldedProjects.contains(project.path)
        let current = shelf.current === owner
        let branchName = shelf.branch(for: owner) ?? (current ? branch : nil)
        let marker = shelf.projects.first === owner ? SidebarInk.lilac : SidebarInk.green
        let pinned = pinnedPaths.contains(project.path)
        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 5) {
                Button {
                    if current {
                        if expanded { foldedProjects.insert(project.path) }
                        else { foldedProjects.remove(project.path) }
                    } else {
                        shelf.activate(owner)
                        foldedProjects.remove(project.path)
                    }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: expanded ? "chevron.down" : "chevron.right").frame(width: 10).font(.system(size: 8, weight: .semibold)).foregroundColor(SidebarInk.quiet)
                        Image(systemName: "folder").font(.system(size: 12)).foregroundColor(marker)
                        Text(project.lastPathComponent).font(.system(size: 14, weight: .semibold)).lineLimit(1).truncationMode(.middle).layoutPriority(1)
                        if let branch = branchName {
                            HStack(spacing: 3) {
                                Image(systemName: "point.topleft.down.to.point.bottomright.curvepath").font(.system(size: 8))
                                Text(branch).font(.system(size: 10, design: .monospaced)).lineLimit(1).truncationMode(.middle)
                            }.padding(.horizontal, 4).frame(height: 17)
                                .foregroundColor(SidebarInk.branch)
                                .background(RoundedRectangle(cornerRadius: 4).fill(SidebarInk.branch.opacity(0.095)))
                        }
                        Spacer(minLength: 0)
                    }.contentShape(Rectangle())
                }.buttonStyle(.plain).help(project.path)
                GeometryReader { geo in
                    Button {
                        let rect = geo.frame(in: .named("oneDesktop"))
                        onWheel(owner, CGPoint(x: rect.midX, y: rect.midY))
                    } label: {
                        ZStack {
                            Circle().strokeBorder(SidebarInk.blue.opacity(0.86), lineWidth: 1.2).frame(width: 11, height: 11)
                            Circle().fill(SidebarInk.blue.opacity(0.85)).frame(width: 3.8, height: 3.8)
                        }.frame(width: 21, height: 21)
                            .background(RoundedRectangle(cornerRadius: 5).fill(SidebarInk.blue.opacity(0.09)))
                            .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(SidebarInk.blue.opacity(0.33)))
                            .contentShape(Rectangle())
                    }.buttonStyle(.plain).accessibilityLabel("打开工具轮盘，" + project.lastPathComponent)
                        .help("打开项目工具轮盘")
                }.frame(width: 21, height: 21)
                Button { togglePin(project.path) } label: {
                    Image(systemName: pinned ? "pin.fill" : "pin")
                        .rotationEffect(.degrees(40)).font(.system(size: 10))
                        .foregroundColor(pinned ? marker : SidebarInk.muted.opacity(0.65))
                        .frame(width: 20, height: 23).contentShape(Rectangle())
                }.buttonStyle(.plain).accessibilityLabel((pinned ? "取消固定" : "固定项目") + "，" + project.lastPathComponent)
                    .help(pinned ? "取消固定项目" : "固定项目至顶部")
            }.padding(.horizontal, 10).frame(height: 36)
                .background(marker.opacity(current ? 0.105 : 0.068))
                .overlay(alignment: .leading) {
                    RoundedRectangle(cornerRadius: 1.5).fill(marker.opacity(0.92)).frame(width: 3, height: 22)
                }.contextMenu { projectActions(project, owner: owner) }
            if expanded {
                SidebarFilesRow(project: project, selected: current && page == .files, marker: marker) {
                    shelf.activate(owner)
                    onNavigate(.files)
                }
                let entries = entries(in: owner)
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(entries.enumerated()), id: \.element.id) { i, entry in
                        treeRow(entry, last: i == entries.count - 1, owner: owner)
                    }
                }.padding(.bottom, entries.isEmpty ? 0 : 3)
            }
        }.foregroundColor(SidebarInk.text)
            .background(RoundedRectangle(cornerRadius: 9).fill(Color.white.opacity(0.022)))
            .clipShape(RoundedRectangle(cornerRadius: 9))
            .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(current ? marker.opacity(0.36) : marker.opacity(0.19)))
    }

    private func start(in owner: Workspace) {
        shelf.activate(owner)
        owner.newThread()
        onNavigate(.terminal)
    }

    @ViewBuilder private func projectActions(_ project: URL, owner: Workspace) -> some View {
        Button("新建 Codex 会话") { start(in: owner) }.disabled(!owner.canOpenThread)
        Button("打开项目文件夹…", action: onOpen)
        Button("在访达中显示") { NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath: project.path) }
        Button("刷新历史会话") { owner.refreshHistory(); shelf.refreshBranch(for: owner) }
    }

    private func treeRow(_ entry: SidebarEntry, last: Bool, owner: Workspace) -> some View {
        let title: String, model: String?, date: Date?, state: String, dot: Color, selected: Bool
        let tool: WorkbenchTool
        let marker = shelf.projects.first === owner ? SidebarInk.lilac : SidebarInk.green
        switch entry {
        case .live(let slot):
            tool = slot.tool; title = slot.title; model = slot.claude?.model ?? slot.session.model
            date = slot.claude?.lastUpdatedAt ?? slot.session.threads.first(where: { $0.id == slot.session.threadID })?.updatedAt
            if let terminal = slot.terminal {
                state = terminal.statusText
                dot = terminal.isRunning ? SidebarInk.green : SidebarInk.muted
            } else {
                (state, dot) = phaseInfo(slot.phase)
            }
            selected = shelf.current === owner && owner.selectedID == slot.id && page == .terminal
        case .saved(let thread):
            tool = .codex; title = owner.displayTitle(for: thread); model = thread.model; date = thread.updatedAt
            state = "历史会话"; dot = SidebarInk.muted; selected = false
        }
        return Button {
            shelf.activate(owner)
            switch entry {
            case .live(let slot): onSelect(slot.id)
            case .saved(let row): onResume(row.id)
            }
        } label: {
            HStack(spacing: 8) {
                ZStack {
                    RoundedRectangle(cornerRadius: 7).fill(tool == .shell ? Color.black.opacity(0.23) : Color.white.opacity(0.035))
                        .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(selected ? SidebarInk.blue.opacity(0.45) : SidebarInk.border))
                    OneToolGlyph(tool: tool, size: 16)
                }.frame(width: 26, height: 26)
                VStack(alignment: .leading, spacing: 5) {
                    Text(title).font(.system(size: 13, weight: selected ? .semibold : .regular)).foregroundColor(selected ? .white : SidebarInk.text)
                        .lineLimit(1).truncationMode(.tail)
                    HStack(spacing: 5) {
                        Circle().fill(dot).frame(width: 5, height: 5)
                        Text(state).font(.system(size: 10))
                        if let model {
                            Text(model).font(.system(size: 9, design: .monospaced)).lineLimit(1).truncationMode(.middle)
                                .foregroundColor(SidebarInk.blue.opacity(0.85))
                        }
                    }.foregroundColor(SidebarInk.quiet).lineLimit(1)
                }
                Spacer(minLength: 0)
                if let date { Text(age(date)).font(.system(size: 9, design: .monospaced)).foregroundColor(SidebarInk.muted).frame(maxHeight: .infinity, alignment: .top).padding(.top, 13) }
            }.padding(.leading, 33).padding(.trailing, 11).frame(height: 61).frame(maxWidth: .infinity, alignment: .leading)
                .background(alignment: .leading) {
                    Canvas { ctx, size in
                        let x: CGFloat = 16, y = size.height / 2
                        var p = Path(); p.move(to: CGPoint(x: x, y: 0))
                        if !last { p.addLine(to: CGPoint(x: x, y: size.height)); p.move(to: CGPoint(x: x, y: y - 8)) }
                        else { p.addLine(to: CGPoint(x: x, y: y - 8)) }
                        p.addQuadCurve(to: CGPoint(x: x + 8, y: y), control: CGPoint(x: x, y: y))
                        p.addLine(to: CGPoint(x: 32, y: y))
                        ctx.stroke(p, with: .color(marker.opacity(selected ? 0.72 : 0.34)), lineWidth: selected ? 1.4 : 1)
                    }
                }
                .background {
                    RoundedRectangle(cornerRadius: 8).fill(
                        LinearGradient(colors: selected ? [SidebarInk.blue.opacity(0.19), SidebarInk.blue.opacity(0.10)]
                                       : [.white.opacity(hovering == entry.id ? 0.042 : 0), .white.opacity(hovering == entry.id ? 0.042 : 0)],
                                       startPoint: .top, endPoint: .bottom))
                }
                .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(selected ? SidebarInk.blue.opacity(0.43) : .clear))
                .contentShape(Rectangle())
        }.buttonStyle(.plain).padding(.horizontal, 3)
            .onHover { inside in if inside { hovering = entry.id } else if hovering == entry.id { hovering = nil } }
            .help(title)
            .oneSecondaryAction("会话操作", in: "oneDesktop") { point in
                onSessionMenu(owner, entry, point)
            }
    }

    private func phaseInfo(_ phase: SessionPhase) -> (String, Color) {
        switch phase {
        case .idle: return ("空闲", SidebarInk.muted)
        case .connecting: return ("连接中", SidebarInk.blue)
        case .ready: return ("Ready", SidebarInk.green)
        case .readOnly: return ("只读", .yellow)
        case .running: return ("Running", SidebarInk.blue)
        case .waiting: return ("Waiting", .yellow)
        case .failed: return ("Failed", SidebarInk.branch)
        }
    }

    private func age(_ date: Date) -> String {
        let minutes = Int(max(0, Date().timeIntervalSince(date)) / 60)
        if minutes < 1 { return "刚刚" }
        if minutes < 60 { return "\(minutes)m" }
        if minutes < 1440 { return "\(minutes / 60)h" }
        return "\(minutes / 1440)d"
    }

    private var discovery: some View {
        HStack(spacing: 0) {
            Button { showGuide.toggle() } label: {
                HStack(spacing: 6) {
                    Image(systemName: "sparkle.magnifyingglass").font(.system(size: 10)).foregroundColor(SidebarInk.blue)
                    Text("探索 One").font(.system(size: 11, weight: .medium))
                    Text("\(discoveryProgress)/4").font(.system(size: 10, weight: .medium, design: .monospaced)).foregroundColor(SidebarInk.blue)
                    Spacer()
                    HStack(spacing: 2) {
                        ForEach(0..<4, id: \.self) { i in
                            Capsule().fill(i < discoveryProgress ? SidebarInk.blue : SidebarInk.border).frame(width: 7, height: 2)
                        }
                    }.accessibilityHidden(true)
                }.contentShape(Rectangle()).padding(.leading, 9).padding(.trailing, 6).frame(height: 29)
            }.buttonStyle(.plain)
                .popover(isPresented: $showGuide, arrowEdge: .top) {
                    VStack(alignment: .leading, spacing: 12) {
                        Text("探索 One").font(.headline)
                        guide("square.3.layers.3d", "Matrix", "查看并行会话，点击卡片进入对话。")
                        guide("square.grid.2x2", "Dashboard", "查看项目活动和 Codex 用量。")
                        guide("sidebar.left", "Files", "浏览文件，查看当前项目的 Git 改动。")
                    }.padding(17).frame(width: 290)
                }
            Button { dismissedDiscovery = true } label: {
                Image(systemName: "xmark").font(.system(size: 8)).foregroundColor(SidebarInk.muted).frame(width: 22, height: 29)
            }.buttonStyle(.plain).help("关闭探索 One").accessibilityLabel("关闭探索 One")
        }.foregroundColor(SidebarInk.text)
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(SidebarInk.border))
            .padding(.horizontal, 7).padding(.bottom, 5)
    }

    private func guide(_ symbol: String, _ title: String, _ text: String) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: symbol).frame(width: 17).foregroundColor(SidebarInk.blue)
            VStack(alignment: .leading, spacing: 2) { Text(title).font(.system(size: 12, weight: .semibold)); Text(text).font(.system(size: 11)).foregroundColor(.secondary) }
        }
    }

    private var footer: some View {
        HStack(spacing: 7) {
            Circle().fill(waiting > 0 ? .yellow : active > 0 ? SidebarInk.blue : SidebarInk.green).frame(width: 6, height: 6)
            Text(status).font(.system(size: 10)).foregroundColor(SidebarInk.quiet).lineLimit(1)
            Spacer()
            footerButton("command", help: "命令面板", action: onPalette)
            footerButton("sidebar.left", help: "折叠侧边栏", action: onToggleSidebar)
            footerButton("slider.horizontal.3", help: "设置", action: onSettings)
        }.padding(.horizontal, 10).frame(height: 37)
            .overlay(alignment: .top) { Rectangle().fill(SidebarInk.border).frame(height: 1) }
    }

    private var status: String {
        if waiting > 0 { return "\(waiting) 个会话等待处理" }
        if active > 0 { return "\(active) 个会话运行中" }
        if allSlots.contains(where: { $0.session.phase == .failed }) { return "会话出现错误" }
        if workspace.session.phase == .connecting { return "正在连接" }
        return workspace.projectURL == nil ? "未打开项目" : "全部就绪"
    }

    private func footerButton(_ symbol: String, help: String, action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: symbol).font(.system(size: 11)).frame(width: 17, height: 24) }
            .buttonStyle(.plain).foregroundColor(SidebarInk.quiet).help(help).accessibilityLabel(help)
    }
}

private struct SidebarFilesRow: View {
    let project: URL
    let selected: Bool
    let marker: Color
    let open: () -> Void
    @Environment(\.scenePhase) private var scenePhase
    @State private var summary = GitChangeSummary.empty

    var body: some View {
        let dirty = summary.count > 0
        Button(action: open) {
            HStack(spacing: 7) {
                if dirty {
                    Circle().fill(SidebarInk.blue).frame(width: 6, height: 6).frame(width: 12)
                } else {
                    Image(systemName: "sidebar.left").font(.system(size: 12)).foregroundColor(marker)
                }
                Text(dirty ? "Files & Diff" : "Files").font(.system(size: 12, weight: dirty ? .semibold : .medium))
                Spacer(minLength: 0)
                if summary.additions > 0 {
                    Text("+\(summary.additions)").font(.system(size: 10, weight: .medium, design: .monospaced))
                        .foregroundColor(SidebarInk.green)
                }
                if summary.deletions > 0 {
                    Text("−\(summary.deletions)").font(.system(size: 10, weight: .medium, design: .monospaced))
                        .foregroundColor(SidebarInk.branch)
                }
                if dirty {
                    Text(String(summary.count)).font(.system(size: 10, weight: .semibold)).foregroundColor(.yellow.opacity(0.88))
                        .padding(.horizontal, 5).frame(height: 17)
                        .background(RoundedRectangle(cornerRadius: 4).fill(.yellow.opacity(0.10)))
                        .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(.yellow.opacity(0.27)))
                }
                Text("⌘ O").font(.system(size: 10, weight: .medium)).padding(.horizontal, 5).padding(.vertical, 1)
                    .background(RoundedRectangle(cornerRadius: 4).fill(.white.opacity(0.045)))
                    .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(SidebarInk.border))
            }.padding(.horizontal, 12).frame(height: 32).contentShape(Rectangle())
        }.buttonStyle(.plain).foregroundColor(SidebarInk.text)
            .background(selected ? SidebarInk.blue.opacity(0.18) : Color.white.opacity(0.039))
            .overlay(alignment: .leading) {
                if selected { RoundedRectangle(cornerRadius: 1.5).fill(SidebarInk.blue).frame(width: 3, height: 21) }
            }
            .overlay(alignment: .bottom) { Rectangle().fill(SidebarInk.border).frame(height: 1) }
            .task(id: scenePhase) {
                guard scenePhase != .background else { return }
                while !Task.isCancelled {
                    let result = (try? await GitChanges.summary(in: project)) ?? .empty
                    guard !Task.isCancelled else { return }
                    if result != summary { summary = result }
                    do { try await Task.sleep(nanoseconds: 6_000_000_000) } catch { return }
                }
            }
            .help(dirty ? "\(summary.count) 个变更文件；已跟踪文件增加 \(summary.additions) 行、删除 \(summary.deletions) 行" : "打开项目文件")
    }
}
