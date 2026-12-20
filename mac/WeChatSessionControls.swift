import AppKit
import SwiftUI

@MainActor
struct WeChatNewSession: View {
    let controller: WeChatClawBotController
    @Environment(\.dismiss) private var dismiss
    @State private var projects: [(project: WeChatProject, title: String)]
    @State private var selection: Int
    @State private var agent = WeChatAgent.defaultAgent
    @State private var failure: String?

    init(controller: WeChatClawBotController) {
        self.controller = controller
        let router = controller.router
        let current = router.project?.resolve(in: router.shelf) ?? router.shelf.current
        let options = router.shelf.projects.compactMap(WeChatProject.init)
        let counts = Dictionary(grouping: options, by: \.name).mapValues(\.count)
        _projects = State(initialValue: options.map { project in
            let path = (project.url.path as NSString).abbreviatingWithTildeInPath
            return (project, counts[project.name] == 1 ? project.name : path)
        })
        _selection = State(initialValue: options.firstIndex { $0.url == current.projectURL } ?? 0)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("新建微信会话").font(.headline)
            if projects.isEmpty {
                Text("请先在 Mac 打开一个项目，然后再新建会话。")
                    .foregroundStyle(.secondary)
                Button("关闭") { dismiss() }
            } else {
                Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: 10) {
                    GridRow {
                        Text("项目").foregroundStyle(.secondary)
                        selectionMenu(projects[selection].title) {
                            Picker("项目", selection: $selection) {
                                ForEach(projects.indices, id: \.self) { index in
                                    Text(projects[index].title).tag(index)
                                }
                            }
                        }
                        .help(projects[selection].project.url.path)
                    }
                    GridRow {
                        Text("Agent").foregroundStyle(.secondary)
                        selectionMenu(agent.displayName) {
                            Picker("Agent", selection: $agent) {
                                ForEach(WeChatAgent.all, id: \.self) { item in
                                    Text(item.displayName).tag(item)
                                }
                            }
                        }
                    }
                }
                .onChange(of: selection) { _ in failure = nil }
                .onChange(of: agent) { _ in failure = nil }
                Text("微信会自动选中新会话，Mac 上的会话保持不变。")
                    .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                if let failure {
                    Text(failure).font(.callout).foregroundStyle(Color.orange).fixedSize(horizontal: false, vertical: true)
                }
                HStack {
                    Text(agent.newCommand).font(.system(.callout, design: .monospaced))
                        .foregroundStyle(.secondary).textSelection(.enabled)
                    Spacer()
                    Button("取消") { dismiss() }.keyboardShortcut(.cancelAction)
                    Button("创建并选中", action: create).keyboardShortcut(.defaultAction)
                }
            }
        }
        .padding(18).frame(width: 360, alignment: .leading)
    }

    private func selectionMenu<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        Menu {
            content().labelsHidden().pickerStyle(.inline)
        } label: {
            Text(title).lineLimit(1).truncationMode(.middle).frame(width: 226, alignment: .leading)
        }
    }

    private func create() {
        guard projects.indices.contains(selection) else { return }
        do {
            try controller.createSession(agent, in: projects[selection].project)
            dismiss()
        } catch {
            failure = error.localizedDescription
        }
    }
}

struct WeChatCommandGuide: View {
    let theme: String
    @State private var copied: WeChatCommand?
    private var accent: Color { OneStyle.accent(1, theme: theme) }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("微信指令指南").font(.headline)
            Text(WeChatCommand.introduction)
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            ForEach(WeChatCommand.sections, id: \.title) { section in
                VStack(alignment: .leading, spacing: 4) {
                    Text(section.title).font(.system(size: 12, weight: .semibold))
                    ForEach(section.commands, id: \.self) { command in
                        Button {
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(command.example, forType: .string)
                            copied = command
                        } label: {
                            HStack(spacing: 8) {
                                Text(command.example)
                                    .font(.system(size: 12, weight: .medium, design: .monospaced))
                                    .foregroundStyle(accent).frame(width: 108, alignment: .leading)
                                Text(command.detail).font(.system(size: 12))
                                Spacer(minLength: 0)
                                Image(systemName: copied == command ? "checkmark" : "doc.on.doc")
                                    .font(.system(size: 10)).foregroundStyle(.secondary)
                            }
                            .frame(minHeight: 20).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .help("复制 \(command.example)")
                        .accessibilityLabel("复制 \(command.example)，\(command.detail)")
                    }
                }
            }
            Divider()
            Text(WeChatCommand.note)
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        }
        .padding(18).frame(width: 444, alignment: .leading)
        .task(id: copied) {
            guard copied != nil else { return }
            try? await Task.sleep(nanoseconds: 1_500_000_000)
            if !Task.isCancelled { copied = nil }
        }
    }
}
