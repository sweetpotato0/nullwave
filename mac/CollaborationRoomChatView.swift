import SwiftUI

struct CollaborationRoomChatView: View {
    @ObservedObject var state: CollaborationState
    let task: CollaborationTask?
    let onOpenAgentSession: (String, String?) -> Void

    @State private var draft = ""
    @State private var replyTo: [String: JSONValue]?
    @State private var mentionedAgentIDs = Set<String>()
    @State private var mentionPickerOpen = false
    @State private var mentionQuery = ""
    @FocusState private var composerFocused: Bool

    private var agents: [CollaborationAgent] {
        state.snapshot.agents.map { agent in
            guard let profile = state.taskAgentProfiles[agent.id] else { return agent }
            return CollaborationAgent(id: agent.id, workspaceID: agent.workspaceID,
                                     scopeTaskID: agent.scopeTaskID,
                                     role: profile.role, name: profile.name,
                                     capability: profile.capability, status: agent.status,
                                     policy: agent.policy, createdAt: agent.createdAt)
        }
    }
    private var messageRows: [(id: String, value: [String: JSONValue])] {
        state.snapshot.messages.reversed().compactMap { value in
            guard let object = value.objectValue, let id = object["id"]?.stringValue else { return nil }
            return (id, object)
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            channelHeader
            Divider().overlay(NWInk.edge)
            if let task {
                timeline(task: task)
                composer(task: task)
            } else {
                emptyRoom
            }
        }
        .background(NWInk.base)
        .foregroundStyle(NWInk.text)
        .onChange(of: draft) { value in
            guard let mention = Self.activeMention(in: value) else {
                mentionPickerOpen = false
                mentionQuery = ""
                return
            }
            mentionQuery = mention
            mentionPickerOpen = true
        }
    }

    private var channelHeader: some View {
        HStack(spacing: 10) {
            Image(systemName: "number").font(.system(size: 14, weight: .semibold)).foregroundStyle(NWInk.muted)
            VStack(alignment: .leading, spacing: 3) {
                Text(task?.title ?? "选择一个协作任务")
                    .font(.system(size: 14, weight: .semibold)).lineLimit(1)
                Text(task.map { "\($0.status.title) · \($0.kind.title) · \($0.objective.isEmpty ? "暂无任务说明" : $0.objective)" } ?? "在项目频道里讨论目标，@Agent 参与工作")
                    .font(.system(size: 10)).foregroundStyle(NWInk.muted).lineLimit(1)
            }
            Spacer()
            if let task {
                Text(task.status.title)
                    .font(.system(size: 9, weight: .medium)).foregroundStyle(NWInk.cyan)
                    .padding(.horizontal, 8).padding(.vertical, 4)
                    .background(NWInk.cyan.opacity(0.1), in: Capsule())
            }
        }
        .padding(.horizontal, 22).frame(height: 62)
    }

    private func timeline(task: CollaborationTask) -> some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 3) {
                    if state.hasMoreMessages {
                        Button("加载更早的消息") { state.loadMoreMessages() }
                            .buttonStyle(.plain).font(.system(size: 10, weight: .medium))
                            .foregroundStyle(NWInk.cyan).frame(maxWidth: .infinity).padding(.vertical, 9)
                    }
                    if messageRows.isEmpty {
                        VStack(spacing: 8) {
                            Image(systemName: "bubble.left.and.bubble.right").font(.system(size: 25)).foregroundStyle(NWInk.cyan)
                            Text("这是 #\(task.title) 的开始").font(.system(size: 14, weight: .semibold))
                            Text("发消息、引用回复，或 @ 一位 Agent 让他加入协作。")
                                .font(.system(size: 11)).foregroundStyle(NWInk.muted)
                        }.frame(maxWidth: .infinity, minHeight: 260)
                    } else {
                        ForEach(messageRows, id: \.id) { row in
                            CollaborationRoomMessageRow(
                                value: row.value,
                                parent: row.value["replyToId"]?.stringValue.flatMap { parentID in
                                    messageRows.first(where: { $0.id == parentID })?.value
                                },
                                agents: agents,
                                onReply: { replyTo = row.value; mentionPickerOpen = false },
                                onOpenSession: { agentID, threadID in onOpenAgentSession(agentID, threadID) },
                                onJumpTo: { id in withAnimation(.easeOut(duration: 0.18)) { proxy.scrollTo(id, anchor: .center) } }
                            )
                            .id(row.id)
                        }
                    }
                }
                .padding(.horizontal, 22).padding(.vertical, 12)
                .frame(maxWidth: 940)
                .frame(maxWidth: .infinity)
            }
            .onChange(of: messageRows.last?.id) { id in
                guard let id else { return }
                withAnimation(.easeOut(duration: 0.2)) { proxy.scrollTo(id, anchor: .bottom) }
            }
        }
    }

    private func composer(task: CollaborationTask) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            if let replyTo {
                HStack(spacing: 8) {
                    Image(systemName: "arrowshape.turn.up.left.fill").font(.system(size: 9)).foregroundStyle(NWInk.cyan)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("回复 \(displayName(for: replyTo["senderId"]?.stringValue ?? "user"))")
                            .font(.system(size: 9, weight: .semibold)).foregroundStyle(NWInk.cyan)
                        Text(replyTo["content"]?.stringValue ?? "")
                            .font(.system(size: 10)).foregroundStyle(NWInk.muted).lineLimit(1)
                    }
                    Spacer()
                    Button { self.replyTo = nil } label: { Image(systemName: "xmark") }
                        .buttonStyle(.plain).font(.system(size: 9)).foregroundStyle(NWInk.muted)
                        .help("取消引用回复")
                }
                .padding(.horizontal, 11).padding(.top, 8)
            }
            if mentionPickerOpen {
                mentionPicker
            }
            HStack(alignment: .bottom, spacing: 8) {
                TextField("发送到 #\(task.title)，输入 @ 选择 Agent", text: $draft, axis: .vertical)
                    .lineLimit(1...5)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12))
                    .focused($composerFocused)
                    .onSubmit(send)
                Button {
                    mentionPickerOpen.toggle()
                    mentionQuery = ""
                } label: {
                    Text("@").font(.system(size: 14, weight: .semibold)).foregroundStyle(NWInk.cyan)
                        .frame(width: 25, height: 25)
                }.buttonStyle(.plain).help("提及 Agent")
                Button(action: send) {
                    Image(systemName: "arrow.up")
                        .font(.system(size: 11, weight: .bold)).foregroundStyle(NWInk.base)
                        .frame(width: 25, height: 25).background(NWInk.cyan, in: RoundedRectangle(cornerRadius: 7))
                }.buttonStyle(.plain).disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .help("发送消息 · ⌘ Return")
                    .keyboardShortcut(.return, modifiers: .command)
            }
            .padding(.horizontal, 10).padding(.vertical, 8)
            .background(NWInk.panel, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(NWInk.edge))
            HStack(spacing: 5) {
                Text("消息会按时间出现在协作频道")
                if !mentionedAgentIDs.isEmpty {
                    Text("·").foregroundStyle(NWInk.muted)
                    Text("将通知 \(mentionedAgentIDs.count) 位 Agent").foregroundStyle(NWInk.cyan)
                }
                Spacer()
                Text("⌘ Return 发送").foregroundStyle(NWInk.muted)
            }.font(.system(size: 9)).foregroundStyle(NWInk.muted).padding(.horizontal, 3)
        }
        .padding(.horizontal, 22).padding(.top, 9).padding(.bottom, 13)
        .frame(maxWidth: 984)
        .frame(maxWidth: .infinity)
        .background(NWInk.base)
    }

    private var mentionPicker: some View {
        VStack(alignment: .leading, spacing: 3) {
            TextField("查找成员", text: $mentionQuery).textFieldStyle(.roundedBorder).font(.system(size: 10))
            let matches = agents.filter { agent in
                mentionQuery.isEmpty || agent.name.localizedCaseInsensitiveContains(mentionQuery)
                    || agent.role.localizedCaseInsensitiveContains(mentionQuery)
            }
            if matches.isEmpty {
                Text("没有匹配的 Agent").font(.system(size: 10)).foregroundStyle(NWInk.muted).padding(8)
            } else {
                ForEach(matches) { agent in
                    Button {
                        insertMention(agent)
                    } label: {
                        HStack(spacing: 8) {
                            agentAvatar(agent.name, color: NWInk.cyan, size: 22)
                            Text(agent.name).font(.system(size: 10, weight: .medium))
                            Text(agent.role).font(.system(size: 9)).foregroundStyle(NWInk.muted)
                            Spacer()
                            if mentionedAgentIDs.contains(agent.id) {
                                Image(systemName: "checkmark").font(.system(size: 9, weight: .bold)).foregroundStyle(NWInk.green)
                            }
                        }.padding(.horizontal, 7).padding(.vertical, 5).contentShape(Rectangle())
                    }.buttonStyle(.plain)
                }
            }
        }
        .padding(8).frame(width: 270, alignment: .leading)
        .background(NWInk.raised, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(NWInk.edge))
        .shadow(color: .black.opacity(0.2), radius: 12, y: 5)
    }

    private var emptyRoom: some View {
        VStack(spacing: 9) {
            Image(systemName: "number").font(.system(size: 25)).foregroundStyle(NWInk.cyan)
            Text("先创建一个协作任务频道").font(.system(size: 14, weight: .semibold))
            Text("每个任务有自己的消息时间线，Agent 的工作会话可以从消息中打开。")
                .font(.system(size: 11)).foregroundStyle(NWInk.muted)
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func send() {
        guard let task, !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        let content = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        let inferred = agents.filter { content.localizedCaseInsensitiveContains("@" + $0.name) }.map(\.id)
        let mentions = Array(Set(inferred + mentionedAgentIDs))
        state.sendChatMessage(taskID: task.id, content: content, replyToID: replyTo?["id"]?.stringValue,
                              mentionedAgentIDs: mentions)
        draft = ""
        replyTo = nil
        mentionedAgentIDs.removeAll()
        mentionPickerOpen = false
        mentionQuery = ""
    }

    private func insertMention(_ agent: CollaborationAgent) {
        if let range = draft.range(of: "@[^\\s]*$", options: .regularExpression) {
            draft.replaceSubrange(range, with: "@\(agent.name) ")
        } else {
            if !draft.isEmpty && !draft.hasSuffix(" ") { draft.append(" ") }
            draft += "@\(agent.name) "
        }
        mentionedAgentIDs.insert(agent.id)
        mentionPickerOpen = false
        mentionQuery = ""
        composerFocused = true
    }

    private func displayName(for id: String) -> String {
        if id == "user" { return "你" }
        return agents.first(where: { $0.id == id })?.name ?? id
    }

    private static func activeMention(in text: String) -> String? {
        guard let range = text.range(of: "(?:^|\\s)@([^\\s@]*)$", options: .regularExpression) else { return nil }
        let match = String(text[range])
        return String(match.drop(while: { $0.isWhitespace || $0 == "@" }))
    }
}

private struct CollaborationRoomMessageRow: View {
    let value: [String: JSONValue]
    let parent: [String: JSONValue]?
    let agents: [CollaborationAgent]
    let onReply: () -> Void
    let onOpenSession: (String, String?) -> Void
    let onJumpTo: (String) -> Void

    private var senderID: String { value["senderId"]?.stringValue ?? "system" }
    private var agent: CollaborationAgent? { agents.first(where: { $0.id == senderID }) }
    private var displayName: String { senderID == "user" ? "你" : (agent?.name ?? senderID) }
    private var initials: String { String(displayName.prefix(1)) }
    private var threadID: String? { value["sessionThreadId"]?.stringValue }

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            agentAvatar(initials, color: senderID == "user" ? NWInk.green : NWInk.cyan, size: 30)
                .padding(.top, 2)
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 7) {
                    Text(displayName).font(.system(size: 11, weight: .semibold))
                    if let agent { Text(agent.role).font(.system(size: 9)).foregroundStyle(NWInk.muted) }
                    if let type = value["messageType"]?.stringValue, type != "progress" {
                        Text(typeLabel(type)).font(.system(size: 8, weight: .medium)).foregroundStyle(NWInk.cyan)
                            .padding(.horizontal, 5).padding(.vertical, 2).background(NWInk.cyan.opacity(0.1), in: Capsule())
                    }
                    Text(Self.time(value["createdAt"]?.stringValue)).font(.system(size: 9)).foregroundStyle(NWInk.muted)
                    if let recipient = value["recipientId"]?.stringValue, let recipientAgent = agents.first(where: { $0.id == recipient }) {
                        Text("发给 \(recipientAgent.name)").font(.system(size: 8)).foregroundStyle(NWInk.amber)
                    }
                    Spacer()
                }
                if let parent {
                    Button { if let id = parent["id"]?.stringValue { onJumpTo(id) } } label: {
                        HStack(alignment: .top, spacing: 6) {
                            RoundedRectangle(cornerRadius: 1).fill(NWInk.cyan).frame(width: 2)
                            VStack(alignment: .leading, spacing: 2) {
                                Text("回复 \(agents.first(where: { $0.id == parent["senderId"]?.stringValue })?.name ?? "你")")
                                    .font(.system(size: 8, weight: .semibold)).foregroundStyle(NWInk.cyan)
                                Text(parent["content"]?.stringValue ?? "")
                                    .font(.system(size: 9)).foregroundStyle(NWInk.muted).lineLimit(2)
                            }
                            Spacer(minLength: 0)
                        }.padding(6).background(NWInk.panel.opacity(0.72), in: RoundedRectangle(cornerRadius: 5))
                    }.buttonStyle(.plain)
                }
                Text(value["content"]?.stringValue ?? "")
                    .font(.system(size: 11)).lineSpacing(3).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                let mentions = value["mentionedAgentIds"]?.arrayValue?.compactMap(\.stringValue) ?? []
                if !mentions.isEmpty {
                    HStack(spacing: 4) {
                        ForEach(mentions, id: \.self) { id in
                            if let mentioned = agents.first(where: { $0.id == id }) {
                                Text("@\(mentioned.name)").font(.system(size: 8, weight: .medium)).foregroundStyle(NWInk.cyan)
                                    .padding(.horizontal, 5).padding(.vertical, 2).background(NWInk.cyan.opacity(0.08), in: Capsule())
                            }
                        }
                    }
                }
                HStack(spacing: 12) {
                    Button(action: onReply) { Label("引用回复", systemImage: "arrowshape.turn.up.left") }
                        .buttonStyle(.plain).font(.system(size: 9)).foregroundStyle(NWInk.muted)
                    if let agent {
                        Button { onOpenSession(agent.id, threadID) } label: {
                            Label("打开 \(agent.name) 的工作会话", systemImage: "arrow.up.right.square")
                        }.buttonStyle(.plain).font(.system(size: 9)).foregroundStyle(NWInk.cyan)
                    } else if let threadID {
                        Button { onOpenSession(parent?["senderId"]?.stringValue ?? "user", threadID) } label: {
                            Label("打开关联的 Agent 会话", systemImage: "arrow.up.right.square")
                        }.buttonStyle(.plain).font(.system(size: 9)).foregroundStyle(NWInk.cyan)
                    }
                    Spacer()
                }.padding(.top, 1)
            }
        }
        .padding(.horizontal, 8).padding(.vertical, 7)
        .background(senderID == "user" ? NWInk.panel.opacity(0.35) : .clear,
                    in: RoundedRectangle(cornerRadius: 7, style: .continuous))
        .contentShape(Rectangle())
    }

    private func typeLabel(_ value: String) -> String {
        switch value {
        case "request": return "请求"
        case "proposal": return "提案"
        case "review": return "评审"
        case "challenge": return "质疑"
        case "blocker": return "阻塞"
        case "handoff": return "交接"
        case "decision": return "决策"
        case "evidence": return "证据"
        case "completion": return "完成"
        default: return value
        }
    }

    private static func time(_ raw: String?) -> String {
        guard let raw else { return "" }
        let seconds = raw.hasSuffix("Z") ? String(raw.dropLast()) : raw
        guard let timestamp = Double(seconds) else { return raw }
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "zh_CN")
        formatter.dateFormat = "HH:mm"
        return formatter.string(from: Date(timeIntervalSince1970: timestamp))
    }
}

struct CollaborationRoomInspectorView: View {
    @ObservedObject var state: CollaborationState
    let task: CollaborationTask?
    let onOpenAgentSession: (String, String?) -> Void
    let onEditAgent: (CollaborationAgent) -> Void

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 13) {
                HStack {
                    Text("成员").font(.system(size: 11, weight: .semibold))
                    Spacer()
                    Text("\(state.snapshot.agents.count)").font(NWInk.mono(9)).foregroundStyle(NWInk.muted)
                }
                ForEach(state.snapshot.agents) { agent in
                    let profile = state.taskAgentProfiles[agent.id]
                    let run = latestRun(for: agent)
                    HStack(spacing: 8) {
                        agentAvatar(String((profile?.name ?? agent.name).prefix(1)), color: NWInk.cyan, size: 27)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(profile?.name ?? agent.name).font(.system(size: 10, weight: .medium)).lineLimit(1)
                            Text(profile?.role ?? agent.role).font(.system(size: 8)).foregroundStyle(NWInk.muted).lineLimit(1)
                        }
                        Spacer(minLength: 2)
                        if task != nil {
                            Button { onEditAgent(agent) } label: {
                                Image(systemName: "pencil").font(.system(size: 9))
                            }.buttonStyle(.plain).foregroundStyle(NWInk.muted).help("仅编辑当前频道角色")
                        }
                        if let run {
                            Circle().fill(run["status"]?.stringValue == "running" ? NWInk.green : NWInk.muted)
                                .frame(width: 5, height: 5).help(run["status"]?.stringValue ?? "")
                            Button { onOpenAgentSession(agent.id, sessionThreadID(in: run)) } label: {
                                Image(systemName: "arrow.up.right.square").font(.system(size: 10))
                            }.buttonStyle(.plain).foregroundStyle(NWInk.cyan).help("打开工作会话")
                        }
                    }
                }
                Divider().overlay(NWInk.edge)
                if let task {
                    Text("频道详情").font(.system(size: 11, weight: .semibold))
                    Text(task.objective.isEmpty ? "还没有任务说明" : task.objective)
                        .font(.system(size: 9)).foregroundStyle(NWInk.muted).fixedSize(horizontal: false, vertical: true)
                    if !task.successConditions.isEmpty {
                        Label("\(task.successConditions.count) 项成功条件", systemImage: "checklist")
                            .font(.system(size: 9)).foregroundStyle(NWInk.muted)
                    }
                    if !task.requiredArtifacts.isEmpty {
                        Label("\(task.requiredArtifacts.count) 种必需产物", systemImage: "doc.badge.checkmark")
                            .font(.system(size: 9)).foregroundStyle(NWInk.muted)
                    }
                }
                Divider().overlay(NWInk.edge)
                HStack {
                    Text("待处理事项").font(.system(size: 11, weight: .semibold))
                    Spacer()
                    Text("\(state.snapshot.approvals.count)").font(NWInk.mono(9)).foregroundStyle(NWInk.amber)
                }
                if state.snapshot.approvals.isEmpty {
                    Text("暂无人工审批").font(.system(size: 9)).foregroundStyle(NWInk.muted)
                } else {
                    ForEach(Array(state.snapshot.approvals.prefix(8).enumerated()), id: \.offset) { _, value in
                        let approval = value.objectValue ?? [:]
                        VStack(alignment: .leading, spacing: 6) {
                            Text(approval["title"]?.stringValue ?? "需要确认").font(.system(size: 9, weight: .medium)).lineLimit(3)
                            Text(approval["detail"]?.stringValue ?? "").font(.system(size: 8)).foregroundStyle(NWInk.muted).lineLimit(3)
                            HStack(spacing: 6) {
                                Button("批准") {
                                    if let id = approval["id"]?.stringValue { state.resolveApproval(id: id, status: "approved") }
                                }.controlSize(.mini)
                                Button("拒绝") {
                                    if let id = approval["id"]?.stringValue { state.resolveApproval(id: id, status: "rejected") }
                                }.controlSize(.mini)
                            }
                        }.padding(8).frame(maxWidth: .infinity, alignment: .leading)
                            .background(NWInk.panel, in: RoundedRectangle(cornerRadius: 7))
                    }
                }
            }.padding(14)
        }
    }

    private func latestRun(for agent: CollaborationAgent) -> [String: JSONValue]? {
        state.snapshot.runs.compactMap(\.objectValue)
            .filter { $0["taskId"]?.stringValue == task?.id && $0["agentId"]?.stringValue == agent.id }
            .max { ($0["createdAt"]?.stringValue ?? "") < ($1["createdAt"]?.stringValue ?? "") }
    }

    private func sessionThreadID(in run: [String: JSONValue]) -> String? {
        run["input"]?.objectValue?["sessionThreadId"]?.stringValue
    }
}

private func agentAvatar(_ label: String, color: Color, size: CGFloat) -> some View {
    Circle().fill(color.opacity(0.14)).frame(width: size, height: size)
        .overlay(Text(label).font(.system(size: size * 0.4, weight: .semibold)).foregroundStyle(color))
        .accessibilityHidden(true)
}
