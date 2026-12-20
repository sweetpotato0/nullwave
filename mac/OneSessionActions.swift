import SwiftUI

enum SessionMenuChoice {
    case rename, prompts, sessionID, review(WorkbenchTool), reviewCodexCLI, handoff, split, archive, close
}

struct TargetSessionMenu {
    let owner: Workspace
    let entry: SidebarEntry
    let point: CGPoint
}

struct SessionContextMenu: View {
    let target: TargetSessionMenu
    let select: (SessionMenuChoice) -> Void
    let dismiss: () -> Void
    @AppStorage(AgentDisplayPreferences.storageKey) private var visibleAgentIDs = AgentDisplayPreferences.defaultValue
    @State private var reviews = false
    @State private var hovering: String?
    private var ink: Color { NWInk.text }
    private var blue: Color { NWInk.cyan }
    private var panel: Color { NWInk.panel }

    private var slot: WorkspaceSlot? {
        switch target.entry {
        case .live(let s): return target.owner.slots.first { $0.id == s.id }
        case .saved(let row): return target.owner.slots.first { $0.nativeID == row.id }
        }
    }

    private var hasID: Bool {
        switch target.entry {
        case .live: return slot != nil
        case .saved: return true
        }
    }

    private var sessionIDLabel: String {
        if case .live = target.entry, slot?.conversationID == nil { return "复制 Nullwave 会话 ID" }
        return "复制 Session ID"
    }

    var body: some View {
        GeometryReader { bounds in
            let width: CGFloat = 216
            let height: CGFloat = (hasID ? 248 : 216) + (slot?.terminal != nil ? 32 : 0)
            let x = min(max(6, target.point.x), bounds.size.width - width - 6)
            let y = min(max(6, target.point.y), bounds.size.height - height - 6)
            ZStack(alignment: .topLeading) {
                Color.black.opacity(0.001).onTapGesture(perform: dismiss)
                VStack(spacing: 0) {
                    row("重命名", "pencil") { select(.rename) }
                    row("提示词足迹", "clock.arrow.circlepath") { select(.prompts) }
                    if hasID { row(sessionIDLabel, "square.on.square") { select(.sessionID) } }
                    separator
                    row("发起审查", "sparkles", submenu: true) { reviews = true }
                    row("交接至新会话…", "return") { select(.handoff) }
                    separator
                    if slot?.terminal != nil {
                        row("移至下方分屏", "rectangle.split.1x2") { select(.split) }
                    }
                    row("归档会话", "archivebox") { select(.archive) }
                    row("关闭会话", "xmark") { select(.close) }
                }
                .padding(5).frame(width: width).background(menuSurface).offset(x: x, y: y)
                if reviews {
                    let subWidth: CGFloat = 190
                    let subX = x + width + subWidth < bounds.size.width - 5 ? x + width - 1 : x - subWidth + 1
                    let otherReviewTools = [WorkbenchTool.claude, .antigravity, .kimi, .grok, .cursor, .codebuddy]
                        .filter { AgentDisplayPreferences.isVisible($0, in: visibleAgentIDs) }
                    let showCodex = AgentDisplayPreferences.isVisible(.codex, in: visibleAgentIDs)
                    let hasReviewTools = showCodex || !otherReviewTools.isEmpty
                    let subHeight = CGFloat(max(1, otherReviewTools.count + (showCodex ? 2 : 0)) * 32 + 10)
                    let subY = max(4, min(y + (hasID ? 110 : 76), bounds.size.height - subHeight - 4))
                    VStack(spacing: 0) {
                        if showCodex {
                            reviewToolButton(.codex)
                            Button { select(.reviewCodexCLI) } label: {
                                HStack {
                                    OneToolGlyph(tool: .codex, size: 16, tint: CodexPresentation.cli.tint)
                                    Text(CodexPresentation.cli.label)
                                    Spacer()
                                    if !WorkbenchTool.codex.isAvailable { Text("未安装").font(.caption2).foregroundStyle(.secondary) }
                                }.font(.system(size: 13)).padding(.horizontal, 9).frame(height: 32)
                                    .background(hovering == "codexCLI" ? blue.opacity(0.12) : .clear, in: RoundedRectangle(cornerRadius: 5))
                                    .contentShape(Rectangle())
                            }.buttonStyle(.plain).disabled(!WorkbenchTool.codex.isAvailable)
                                .accessibilityLabel("用 Codex CLI 审查")
                                .onHover { if $0 { hovering = "codexCLI" } }
                        }
                        ForEach(otherReviewTools) { tool in reviewToolButton(tool) }
                        if !hasReviewTools {
                            Text("没有显示中的 Agent").font(.system(size: 11)).foregroundStyle(.secondary)
                                .frame(maxWidth: .infinity).frame(height: 32)
                        }
                    }.padding(5).frame(width: subWidth).background(menuSurface).offset(x: max(4, subX), y: subY)
                }
            }
            .foregroundColor(ink).onExitCommand(perform: dismiss)
        }
    }

    private func reviewToolButton(_ tool: WorkbenchTool) -> some View {
        Button { select(.review(tool)) } label: {
            HStack {
                OneToolGlyph(tool: tool, size: 16)
                Text(tool.title)
                Spacer()
                if !tool.isAvailable { Text("未安装").font(.caption2).foregroundStyle(.secondary) }
            }.font(.system(size: 13)).padding(.horizontal, 9).frame(height: 32)
                .background(hovering == tool.id ? blue.opacity(0.12) : .clear, in: RoundedRectangle(cornerRadius: 5))
                .contentShape(Rectangle())
        }.buttonStyle(.plain).disabled(!tool.isAvailable)
            .accessibilityLabel("用 " + tool.title + " 审查")
            .onHover { if $0 { hovering = tool.id } }
    }

    private var menuSurface: some View {
        RoundedRectangle(cornerRadius: 9).fill(panel)
            .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(NWInk.edge))
            .shadow(color: .black.opacity(0.3), radius: 10, y: 4)
    }

    private var separator: some View {
        Rectangle().fill(NWInk.edge).frame(height: 1).padding(.horizontal, 5).padding(.vertical, 3)
    }

    private func row(_ title: String, _ icon: String, submenu: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 10) {
                Image(systemName: icon).frame(width: 15).foregroundColor(submenu ? NWInk.green : ink.opacity(0.76))
                Text(title)
                Spacer()
                if submenu { Image(systemName: "chevron.right").font(.caption2).foregroundStyle(.green) }
            }.font(.system(size: 13)).padding(.horizontal, 10).frame(height: 32)
                .background(hovering == title ? blue.opacity(0.12) : .clear, in: RoundedRectangle(cornerRadius: 5))
                .contentShape(Rectangle())
        }.buttonStyle(.plain).onHover { over in
            if over { hovering = title; reviews = submenu }
        }
    }
}

@MainActor
struct HandoffSheet: View {
    let owner: Workspace
    let slotID: UUID
    let start: (WorkbenchTool, String) -> Void
    let close: () -> Void
    @AppStorage(AgentDisplayPreferences.storageKey) private var visibleAgentIDs = AgentDisplayPreferences.defaultValue
    @State private var tool = WorkbenchTool.codex
    @State private var brief = ""
    @State private var edited = false
    @ObservedObject private var workspace: Workspace

    init(owner: Workspace, slotID: UUID, start: @escaping (WorkbenchTool, String) -> Void, close: @escaping () -> Void) {
        self.owner = owner
        self.slotID = slotID
        self.start = start
        self.close = close
        _workspace = ObservedObject(wrappedValue: owner)
    }

    private var source: WorkspaceSlot? { workspace.slots.first { $0.id == slotID } }
    private var visibleAgentTools: [WorkbenchTool] {
        AgentDisplayPreferences.visibleTools(in: visibleAgentIDs)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 13) {
            HStack {
                Label("交接至新会话", systemImage: "arrow.turn.down.right").font(.headline)
                Spacer()
                Button(action: close) { Image(systemName: "xmark") }.buttonStyle(.plain).accessibilityLabel("关闭交接")
            }
            if let source {
                Text(source.title + "  ·  " + (workspace.projectURL?.lastPathComponent ?? ""))
                    .foregroundStyle(.secondary).lineLimit(1)
                HStack {
                    Text("接手工具")
                    if visibleAgentTools.isEmpty {
                        Text("没有显示中的 Agent").font(.system(size: 11)).foregroundStyle(.secondary)
                    } else {
                        Picker("接手工具", selection: $tool) {
                            ForEach(visibleAgentTools) { candidate in
                                Text(candidate.title + (candidate.isAvailable ? "" : " · 未安装")).tag(candidate).disabled(!candidate.isAvailable)
                            }
                        }.labelsHidden().frame(maxWidth: 175)
                    }
                }
                Text("交接内容").fontWeight(.medium)
                TextEditor(text: Binding(get: { brief }, set: { brief = $0; edited = true }))
                    .font(.system(size: 12, design: .monospaced)).scrollContentBackground(.hidden)
                    .padding(8).background(.black.opacity(0.17), in: RoundedRectangle(cornerRadius: 6))
                    .accessibilityLabel("交接内容")
                HStack {
                    Spacer()
                    Button("取消", action: close).keyboardShortcut(.cancelAction)
                    Button("创建并交接") { start(tool, brief) }
                        .keyboardShortcut(.defaultAction)
                        .disabled(visibleAgentTools.isEmpty || !visibleAgentTools.contains(tool)
                                  || brief.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                  || !tool.isAvailable || (tool == .codex && !workspace.canOpenThread))
                }
            }
        }.padding(19).frame(maxWidth: 570, maxHeight: 450)
            .background(OneStyle.ink(0x181825), in: RoundedRectangle(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(.white.opacity(0.14)))
            .onAppear {
                update()
                synchronizeVisibleTool()
            }
            .onChange(of: source?.messages.last?.text) { _ in update() }
            .onChange(of: visibleAgentIDs) { _ in
                synchronizeVisibleTool()
            }
            .onChange(of: source?.terminal?.preview) { _ in update() }
    }

    private func update() {
        if !edited, let source { brief = Self.brief(for: source, directory: workspace.projectURL) }
    }

    private func synchronizeVisibleTool() {
        guard !AgentDisplayPreferences.isVisible(tool, in: visibleAgentIDs),
              let first = AgentDisplayPreferences.visibleTools(in: visibleAgentIDs).first else { return }
        tool = first
    }

    static func brief(for source: WorkspaceSlot, directory: URL?) -> String {
        var parts = ["请在同一项目中接手以下工作。", "项目目录：" + (directory?.path ?? ""), "来源会话：" + source.title]
        if let id = source.conversationID { parts.append(source.tool.title + " 会话 ID：" + id) }
        if let terminal = source.terminal {
            if !terminal.prompts.isEmpty { parts.append("最近输入：\n" + terminal.prompts.suffix(5).joined(separator: "\n")) }
            if !terminal.preview.isEmpty { parts.append("终端信息：\n" + String(terminal.preview.suffix(2800))) }
        } else {
            let messages = source.messages
            if let first = messages.first(where: { $0.role == "user" }) { parts.append("最初任务：\n" + String(first.text.prefix(1500))) }
            for message in messages.suffix(8) {
                let label = message.role == "user" ? "用户" : message.role == "assistant" ? "助手" : "工具记录"
                parts.append(label + "：\n" + String(message.text.suffix(message.role == "tool" ? 500 : 1800)))
            }
        }
        return parts.joined(separator: "\n\n")
    }
}
