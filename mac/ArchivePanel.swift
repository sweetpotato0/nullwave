import SwiftUI

private struct ArchivedSessionItem: Identifiable {
    let project: SavedProject
    let thread: SessionThread
    var id: String { project.path + "#" + thread.id }
}

private struct ArchivedTerminalItem: Identifiable {
    let project: SavedProject
    let terminal: SavedTerminal
    var id: String { project.path + "#" + terminal.id.uuidString }
}

private enum ArchiveDeletion: Identifiable {
    case project(SavedProject)
    case thread(SavedProject, SessionThread)
    case terminal(SavedProject, SavedTerminal)

    var id: String {
        switch self {
        case .project(let project): return "project:" + project.path
        case .thread(let project, let thread): return "thread:" + project.path + "#" + thread.id
        case .terminal(let project, let terminal): return "terminal:" + project.path + "#" + terminal.id.uuidString
        }
    }

    var title: String {
        switch self {
        case .project(let project): return URL(fileURLWithPath: project.path).lastPathComponent
        case .thread(_, let thread): return thread.title
        case .terminal(_, let terminal): return terminal.name ?? terminal.tool.title
        }
    }
}

private enum ArchiveAlert: Identifiable {
    case confirm(ArchiveDeletion)
    case error(String)

    var id: String {
        switch self {
        case .confirm(let deletion): return "confirm:" + deletion.id
        case .error(let message): return "error:" + message
        }
    }
}

@MainActor
struct ArchivePanel: View {
    let shelf: ProjectShelf
    let restoreProject: (SavedProject) -> Void
    let restoreThread: (SavedProject, SessionThread) -> Void
    let restoreTerminal: (SavedProject, SavedTerminal) -> Void
    let deleteProject: (SavedProject) -> Void
    let deleteThread: (SavedProject, SessionThread, @escaping (String?) -> Void) -> Void
    let deleteTerminal: (SavedProject, SavedTerminal) -> Void
    let close: () -> Void
    @State private var alert: ArchiveAlert?

    private var savedProjects: [SavedProject] {
        var seen = Set<String>()
        return (shelf.archivedProjects + shelf.projects.compactMap(\.savedProject))
            .filter { seen.insert($0.path).inserted }
    }

    private var archivedSessions: [ArchivedSessionItem] {
        savedProjects.flatMap { project in
            let ids = Set(project.archivedThreads ?? [])
            var threads = (project.historyIndex ?? []).filter { ids.contains($0.id) }
            var known = Set(threads.map(\.id))
            for thread in project.archivedSessionEntries ?? [] where ids.contains(thread.id) && known.insert(thread.id).inserted {
                threads.append(thread)
            }
            for id in ids.sorted() where known.insert(id).inserted {
                threads.append(SessionThread(id: id, title: "已归档会话", updatedAt: nil, cwd: project.path))
            }
            return threads.map { ArchivedSessionItem(project: project, thread: $0) }
        }
    }

    private var archivedTerminals: [ArchivedTerminalItem] {
        savedProjects.flatMap { project in
            (project.archivedTerminals ?? []).map { ArchivedTerminalItem(project: project, terminal: $0) }
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 10) {
                Image(systemName: "archivebox.fill").foregroundStyle(NWInk.green)
                Text("归档").font(.system(size: 16, weight: .bold))
                Spacer()
                Text(verbatim: "项目 \(shelf.archivedProjects.count) · 会话 \(archivedSessions.count + archivedTerminals.count)")
                    .font(NWInk.mono(10)).foregroundStyle(NWInk.muted)
                Button(action: close) { Image(systemName: "xmark") }
                    .buttonStyle(.plain).accessibilityLabel("关闭归档")
            }.padding(.bottom, 14)

            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if shelf.archivedProjects.isEmpty && archivedSessions.isEmpty && archivedTerminals.isEmpty {
                        VStack(spacing: 9) {
                            Image(systemName: "archivebox").font(.system(size: 27)).foregroundStyle(NWInk.muted)
                            Text("暂无归档").font(.system(size: 14, weight: .semibold))
                            Text("移除项目或归档会话后，会在这里保留并支持还原。")
                                .font(.system(size: 11)).foregroundStyle(NWInk.muted).multilineTextAlignment(.center)
                        }.frame(maxWidth: .infinity).padding(.vertical, 30)
                    }
                    if !shelf.archivedProjects.isEmpty {
                        sectionTitle("已归档项目")
                        ForEach(shelf.archivedProjects, id: \.path) { project in
                            archiveRow(title: URL(fileURLWithPath: project.path).lastPathComponent,
                                       subtitle: project.path, icon: "folder.fill", tint: NWInk.green,
                                       restore: { restoreProject(project) },
                                       delete: { alert = .confirm(.project(project)) })
                        }
                    }
                    if !archivedSessions.isEmpty {
                        sectionTitle("已归档会话")
                        ForEach(archivedSessions) { item in
                            archiveRow(title: item.thread.title,
                                       subtitle: URL(fileURLWithPath: item.project.path).lastPathComponent,
                                       icon: "bubble.left.and.bubble.right.fill", tint: NWInk.cyan,
                                       restore: { restoreThread(item.project, item.thread) },
                                       delete: { alert = .confirm(.thread(item.project, item.thread)) })
                        }
                    }
                    if !archivedTerminals.isEmpty {
                        sectionTitle("已归档终端")
                        ForEach(archivedTerminals) { item in
                            archiveRow(title: item.terminal.name ?? item.terminal.tool.title,
                                       subtitle: URL(fileURLWithPath: item.project.path).lastPathComponent + " · " + item.terminal.tool.title,
                                       icon: "terminal.fill", tint: NWInk.amber,
                                       restore: { restoreTerminal(item.project, item.terminal) },
                                       delete: { alert = .confirm(.terminal(item.project, item.terminal)) })
                        }
                    }
                }
            }
        }
        .padding(20)
        .frame(width: 500, height: 520)
        .background(NWInk.panel, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(NWInk.edge))
        .shadow(color: .black.opacity(0.35), radius: 28, y: 12)
        .alert(item: $alert) { request in
            switch request {
            case .confirm(let deletion):
                return Alert(title: Text("永久删除“\(deletion.title)”？"),
                             message: Text("此操作会从归档中移除该项目或会话，无法通过归档还原。项目目录和源文件不会删除。"),
                             primaryButton: .destructive(Text("永久删除")) {
                                 switch deletion {
                                 case .project(let project): deleteProject(project)
                                 case .thread(let project, let thread):
                                     deleteThread(project, thread) { problem in
                                         if let problem { alert = .error(problem) }
                                     }
                                 case .terminal(let project, let terminal): deleteTerminal(project, terminal)
                                 }
                             },
                             secondaryButton: .cancel(Text("取消")))
            case .error(let message):
                return Alert(title: Text("删除提示"), message: Text(message), dismissButton: .default(Text("确定")))
            }
        }
    }

    private func sectionTitle(_ title: String) -> some View {
        Text(title).font(NWInk.mono(11, .semibold)).foregroundStyle(NWInk.muted)
            .padding(.horizontal, 2).padding(.top, 3)
    }

    private func archiveRow(title: String, subtitle: String, icon: String, tint: Color,
                            restore: @escaping () -> Void, delete: @escaping () -> Void) -> some View {
        HStack(spacing: 10) {
            Image(systemName: icon).font(.system(size: 14, weight: .semibold)).foregroundStyle(tint)
                .frame(width: 28, height: 28).background(tint.opacity(0.12), in: RoundedRectangle(cornerRadius: 8))
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.system(size: 12, weight: .semibold)).lineLimit(1)
                Text(subtitle).font(NWInk.mono(10)).foregroundStyle(NWInk.muted).lineLimit(1)
            }
            Spacer(minLength: 8)
            Button("还原", action: restore).buttonStyle(.borderedProminent).tint(NWInk.green)
            Button(action: delete) {
                Image(systemName: "trash")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(Color.red)
                    .frame(width: 28, height: 28)
                    .background(Color.red.opacity(0.10), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
            .buttonStyle(.plain)
            .help("永久删除")
            .accessibilityLabel("永久删除")
        }
        .padding(9)
        .background(NWInk.base.opacity(0.72), in: RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(NWInk.edge.opacity(0.85)))
    }
}
