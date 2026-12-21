import SwiftUI

struct CollaborationWorkspaceView: View {
    let projectURL: URL?
    let workspace: Workspace?
    @ObservedObject var state: CollaborationState
    let onOpenAgentThread: (String, String?) -> Void
    @State private var showingComposer = false
    @State private var showingPluginComposer = false
    @State private var selectedSection = "讨论"
    @State private var showingAgentInvite = false
    @State private var expandedArtifactIDs = Set<String>()
    @State private var artifactReviewComments: [String: String] = [:]
    @State private var agentRole = "开发"
    @State private var agentName = ""
    @State private var agentCapability = ""
    @State private var editingAgent: CollaborationAgent?

    private var projectName: String { projectURL?.lastPathComponent ?? "未选择项目" }
    private var pendingApprovals: Int { state.snapshot.approvals.count }

    var body: some View {
        VStack(spacing: 0) {
            header
            Divider().overlay(NWInk.edge)
            HStack(spacing: 0) {
                leftColumn
                    .frame(width: 230)
                Divider().overlay(NWInk.edge)
                Group {
                    if selectedSection == "讨论" {
                        CollaborationRoomChatView(state: state,
                                                  task: state.snapshot.tasks.first(where: { $0.id == state.selectedTaskID }),
                                                  onOpenAgentSession: openAgentSession)
                    } else {
                        mainColumn
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                Divider().overlay(NWInk.edge)
                Group {
                    if selectedSection == "讨论" {
                        CollaborationRoomInspectorView(state: state,
                                                       task: state.snapshot.tasks.first(where: { $0.id == state.selectedTaskID }),
                                                       onOpenAgentSession: openAgentSession,
                                                       onEditAgent: { editingAgent = $0 })
                    } else {
                        rightColumn
                    }
                }.frame(width: 286)
            }
        }
        .background(NWInk.base)
        .foregroundStyle(NWInk.text)
        .task {
            if let projectURL { state.activate(projectURL: projectURL, workspace: workspace) }
        }
        .sheet(isPresented: $showingComposer) {
            CollaborationTaskComposer(theme: "Obsidian", onCreate: { title, objective, kind, success, artifacts, risk, auto, workspaceMode, worktreeEnabled in
                state.createTask(title: title, objective: objective, kind: kind, successConditions: success,
                                 requiredArtifacts: artifacts, riskLevel: risk, autoCompleteAllowed: auto,
                                 workspaceMode: workspaceMode, worktreeEnabled: worktreeEnabled)
            }, onClose: { showingComposer = false })
        }
        .sheet(isPresented: $showingAgentInvite) {
            CollaborationAgentInviteSheet(role: $agentRole, name: $agentName, capability: $agentCapability,
                                          templates: state.snapshot.agentTemplates,
                                          onInviteTemplate: { template in
                                              state.inviteAgent(template: template, taskID: state.selectedTaskID)
                                              showingAgentInvite = false
                                          },
                                          onInvite: {
                                              state.inviteAgent(role: agentRole, name: agentName, capability: agentCapability,
                                                                taskID: state.selectedTaskID)
                                              showingAgentInvite = false
                                          },
                                          onCreateTemplate: { role, name, capability in
                                              state.saveAgentTemplate(id: nil, role: role, name: name, capability: capability)
                                          },
                                          onClose: { showingAgentInvite = false })
        }
        .sheet(item: $editingAgent) { agent in
            CollaborationAgentProfileSheet(agent: agent,
                                           profile: state.taskAgentProfiles[agent.id],
                                           onSave: { role, name, capability, templateID in
                                               if let taskID = state.selectedTaskID {
                                                   state.saveTaskAgentProfile(taskID: taskID, agentID: agent.id, role: role,
                                                                              name: name, capability: capability, templateID: templateID)
                                               }
                                               editingAgent = nil
                                           },
                                           onReset: {
                                               if let taskID = state.selectedTaskID {
                                                   state.resetTaskAgentProfile(taskID: taskID, agentID: agent.id)
                                               }
                                               editingAgent = nil
                                           },
                                           onClose: { editingAgent = nil })
        }
        .sheet(isPresented: $showingPluginComposer) {
            CollaborationPluginComposer(onCreate: { id, name, version, capabilities in
                state.upsertPlugin(id: id, name: name, version: version, capabilities: capabilities)
                showingPluginComposer = false
            }, onClose: { showingPluginComposer = false })
        }
    }

    private var header: some View {
        HStack(spacing: 13) {
            ZStack {
                RoundedRectangle(cornerRadius: 10, style: .continuous).fill(NWInk.cyan.opacity(0.16))
                Image(systemName: "point.3.connected.trianglepath.dotted").foregroundStyle(NWInk.cyan)
            }.frame(width: 35, height: 35)
            VStack(alignment: .leading, spacing: 3) {
                Text("任务协作室").font(.system(size: 18, weight: .semibold, design: .rounded))
                Text(projectName + (state.snapshot.workspace.map { "  ·  \($0.name)" } ?? ""))
                    .font(NWInk.mono(10)).foregroundStyle(NWInk.muted)
            }
            Spacer()
            if state.isLoading { ProgressView().controlSize(.small) }
            if let error = state.errorMessage {
                Label(error, systemImage: "exclamationmark.triangle").font(.system(size: 10)).foregroundStyle(NWInk.amber).lineLimit(1)
            }
            if !state.snapshot.agents.isEmpty {
                Menu {
                    ForEach(state.snapshot.agents) { agent in
                        Button("以 \(effectiveAgent(agent).name) 继续协作") {
                            if let task = state.snapshot.tasks.first(where: { $0.id == state.selectedTaskID }), let workspace {
                                state.startTask(task, using: agent, in: workspace)
                            }
                        }.disabled(state.selectedTaskID == nil)
                    }
                } label: { Label("启动 Agent", systemImage: "play.fill") }
                    .buttonStyle(.bordered).controlSize(.small)
            }
            Button { showingAgentInvite = true } label: {
                Image(systemName: "plus").font(.system(size: 11, weight: .semibold))
                    .frame(width: 26, height: 24)
            }.buttonStyle(.bordered).controlSize(.small)
                .help("从角色模板添加 Agent").accessibilityLabel("从角色模板添加 Agent")
            Button { showingComposer = true } label: { Label("新建任务", systemImage: "plus") }
                .buttonStyle(.borderedProminent).tint(NWInk.cyan).controlSize(.small)
        }.padding(.horizontal, 18).frame(height: 64)
    }

    private var leftColumn: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    HStack {
                        Label("频道", systemImage: "number").font(.system(size: 11, weight: .semibold)).foregroundStyle(NWInk.muted)
                        Spacer()
                        Button { showingComposer = true } label: { Image(systemName: "plus") }
                            .buttonStyle(.plain).font(.system(size: 11, weight: .semibold)).foregroundStyle(NWInk.muted)
                            .help("新建协作任务频道")
                    }
                    if state.snapshot.tasks.isEmpty {
                        Text("还没有任务频道").font(.system(size: 10)).foregroundStyle(NWInk.muted).padding(.vertical, 5)
                    }
                    ForEach(state.snapshot.tasks.reversed()) { task in
                        Button {
                            state.selectTask(task.id)
                            selectedSection = "讨论"
                        } label: {
                            HStack(spacing: 7) {
                                Image(systemName: task.status.symbol).font(.system(size: 9)).foregroundStyle(task.status == .completed ? NWInk.green : NWInk.muted)
                                Text(task.title).font(.system(size: 10, weight: state.selectedTaskID == task.id ? .semibold : .regular)).lineLimit(1)
                                Spacer(minLength: 2)
                            }.padding(.horizontal, 8).frame(height: 29)
                                .background(state.selectedTaskID == task.id ? NWInk.cyan.opacity(0.12) : .clear,
                                            in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                        }.buttonStyle(.plain).foregroundStyle(state.selectedTaskID == task.id ? NWInk.cyan : NWInk.text)
                    }
                    if state.hasMoreTasks {
                        Button("加载更多频道") { state.loadMoreTasks() }
                            .buttonStyle(.plain).font(.system(size: 9, weight: .medium)).foregroundStyle(NWInk.cyan)
                            .padding(.leading, 9).padding(.vertical, 3)
                    }
                    Divider().overlay(NWInk.edge)
                    Text("工作台").font(.system(size: 11, weight: .semibold)).foregroundStyle(NWInk.muted)
                    ForEach(["任务", "Agent", "产物", "记忆", "时间线", "能力包"], id: \.self) { item in
                        Button { selectedSection = item } label: {
                            Label(item, systemImage: itemSymbol(item)).frame(maxWidth: .infinity, alignment: .leading)
                        }.buttonStyle(CollaborationNavButton(selected: selectedSection == item))
                    }
                }.padding(17)
            }
            Divider().overlay(NWInk.edge)
            HStack(spacing: 7) {
                Image(systemName: "tray.full").foregroundStyle(NWInk.amber)
                Text("待处理").foregroundStyle(NWInk.muted)
                Spacer()
                Text(String(pendingApprovals)).font(NWInk.mono(10, .semibold))
            }.font(.system(size: 10)).padding(.horizontal, 17).frame(height: 40)
        }
    }

    private var mainColumn: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 10) {
                if selectedSection == "Agent" {
                    agentList
                } else if selectedSection == "讨论" {
                    messageList
                } else if selectedSection == "产物" {
                    artifactList
                } else if selectedSection == "记忆" {
                    memoryList
                } else if selectedSection == "时间线" {
                    timelineList
                } else if selectedSection == "能力包" {
                    pluginList
                } else if selectedSection == "任务", let task = state.snapshot.tasks.first(where: { $0.id == state.selectedTaskID }) {
                    CollaborationTaskDetail(task: task,
                                            onBack: { state.selectTask(nil) },
                                            onPause: { state.pauseTask(task) },
                                            onResume: { state.resumeTask(task) },
                                            onCancel: { state.cancelTask(task) })
                } else if state.snapshot.tasks.isEmpty {
                    VStack(spacing: 10) {
                        Image(systemName: "square.stack.3d.up").font(.system(size: 28)).foregroundStyle(NWInk.cyan)
                        Text("还没有协作任务").font(.system(size: 15, weight: .semibold))
                        Text("创建一个正式任务或探索任务，开始组织多个 Agent。")
                            .font(.system(size: 11)).foregroundStyle(NWInk.muted)
                    }.frame(maxWidth: .infinity, minHeight: 320)
                } else {
                    taskGraphSummary
                    ForEach(state.snapshot.tasks) { task in
                        CollaborationTaskRow(task: task, selected: state.selectedTaskID == task.id,
                                             onSelect: { state.selectTask(task.id) },
                                             onStart: { state.startTask(task, in: workspace) },
                                             onPause: { state.pauseTask(task) },
                                             onResume: { state.resumeTask(task) },
                                             onCancel: { state.cancelTask(task) })
                    }
                    if state.hasMoreTasks {
                        Button("加载更多任务") { state.loadMoreTasks() }
                            .buttonStyle(.bordered).controlSize(.small)
                            .frame(maxWidth: .infinity, alignment: .center).padding(.top, 8)
                    }
                }
            }.padding(18)
        }
    }

    private var agentList: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Agent roster").font(.system(size: 13, weight: .semibold))
            if state.snapshot.agents.isEmpty {
                Text("还没有加入 Agent。点击右上角邀请角色。既有角色可以在运行时继续邀请新的子 Agent。")
                    .font(.system(size: 11)).foregroundStyle(NWInk.muted).padding(.vertical, 18)
            }
            ForEach(state.snapshot.agents) { agent in
                let effective = effectiveAgent(agent)
                HStack(spacing: 11) {
                    Circle().fill(NWInk.cyan.opacity(0.22)).frame(width: 32, height: 32)
                        .overlay(Text(String(effective.name.prefix(1))).font(.system(size: 13, weight: .semibold)).foregroundStyle(NWInk.cyan))
                    VStack(alignment: .leading, spacing: 3) {
                        Text(effective.name).font(.system(size: 12, weight: .semibold))
                        Text(effective.role + (effective.capability.isEmpty ? "" : " · " + effective.capability)).font(.system(size: 10)).foregroundStyle(NWInk.muted).lineLimit(2)
                    }
                    Spacer()
                    Text(effective.status).font(.system(size: 10)).foregroundStyle(NWInk.muted)
                    if state.selectedTaskID != nil {
                        Button { editingAgent = agent } label: {
                            Image(systemName: "pencil").font(.system(size: 10))
                        }.buttonStyle(.plain).foregroundStyle(NWInk.cyan).help("仅编辑当前频道角色")
                    }
                }.padding(12).background(NWInk.panel, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(NWInk.edge))
            }
        }
    }

    private func effectiveAgent(_ agent: CollaborationAgent) -> CollaborationAgent {
        guard let profile = state.taskAgentProfiles[agent.id] else { return agent }
        return CollaborationAgent(id: agent.id, workspaceID: agent.workspaceID,
                                  scopeTaskID: agent.scopeTaskID,
                                  role: profile.role, name: profile.name,
                                  capability: profile.capability, status: agent.status,
                                  policy: agent.policy, createdAt: agent.createdAt)
    }

    private var artifactList: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("共享产物").font(.system(size: 13, weight: .semibold))
            if state.snapshot.artifacts.isEmpty { Text("正式任务提交的需求、架构、代码、测试和发布产物会出现在这里。就绪前版本保持不可变。").font(.system(size: 11)).foregroundStyle(NWInk.muted).padding(.vertical, 18) }
            ForEach(Array(state.snapshot.artifacts.enumerated()), id: \.offset) { _, value in
                let object = value.objectValue ?? [:]
                let id = object["id"]?.stringValue
                let expanded = id.map { expandedArtifactIDs.contains($0) } ?? false
                VStack(alignment: .leading, spacing: 4) {
                    HStack { Text(object["title"]?.stringValue ?? "未命名产物").font(.system(size: 12, weight: .semibold)); Spacer(); Text(object["status"]?.stringValue ?? "草稿").font(.system(size: 10)).foregroundStyle(NWInk.muted) }
                    Text((object["artifactType"]?.stringValue ?? "generic") + "  ·  v" + String(object["latestVersion"]?.intValue ?? 1)).font(NWInk.mono(9)).foregroundStyle(NWInk.muted)
                    if let id {
                        Button(expanded ? "收起产物内容" : "查看产物内容") {
                            if expanded { expandedArtifactIDs.remove(id) }
                            else { expandedArtifactIDs.insert(id); state.loadArtifact(id: id) }
                        }.buttonStyle(.plain).font(.system(size: 10, weight: .medium)).foregroundStyle(NWInk.cyan)
                        if expanded {
                            if let detail = state.artifactDetails[id]?.objectValue,
                               let content = detail["versions"]?.arrayValue?.last?.objectValue?["content"]?.stringValue {
                                Text(content).font(.system(size: 10, design: .monospaced)).textSelection(.enabled)
                                    .frame(maxWidth: .infinity, alignment: .leading).padding(9)
                                    .background(NWInk.base, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                            } else {
                                ProgressView("正在加载产物").controlSize(.small).font(.system(size: 9))
                            }
                        }
                    }
                    if object["status"]?.stringValue == "pending_review", let id = object["id"]?.stringValue {
                        HStack {
                            Button("接受") { state.reviewArtifact(id: id, version: object["latestVersion"]?.intValue ?? 1, result: "accepted") }.controlSize(.mini)
                        }
                        HStack(spacing: 6) {
                            TextField("填写返修意见", text: Binding(
                                get: { artifactReviewComments[id] ?? "" },
                                set: { artifactReviewComments[id] = $0 }
                            )).textFieldStyle(.roundedBorder).font(.system(size: 10))
                            Button("要求修改") {
                                let comment = artifactReviewComments[id]?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                                state.reviewArtifact(id: id, version: object["latestVersion"]?.intValue ?? 1,
                                                     result: "changes_requested", comment: comment)
                                artifactReviewComments[id] = nil
                            }.controlSize(.mini).disabled((artifactReviewComments[id] ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        }
                    }
                }.padding(11).frame(maxWidth: .infinity, alignment: .leading).background(NWInk.panel, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
            }
        }
    }

    private var messageList: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Agent 讨论").font(.system(size: 13, weight: .semibold))
            Text("按时间查看请求、提案、评审、交接、决策和完成消息。")
                .font(.system(size: 10)).foregroundStyle(NWInk.muted)
            if state.snapshot.messages.isEmpty {
                Text("还没有讨论消息。Agent 可在任务过程中互相提问、评审和交接。")
                    .font(.system(size: 11)).foregroundStyle(NWInk.muted).padding(.vertical, 18)
            }
            ForEach(Array(state.snapshot.messages.reversed().enumerated()), id: \.offset) { _, value in
                let message = value.objectValue ?? [:]
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text(message["messageType"]?.stringValue ?? "消息")
                            .font(.system(size: 10, weight: .semibold)).foregroundStyle(NWInk.cyan)
                        Text(message["senderId"]?.stringValue ?? "Agent")
                            .font(NWInk.mono(9)).foregroundStyle(NWInk.muted)
                        if let recipient = message["recipientId"]?.stringValue {
                            Text("→ " + recipient).font(NWInk.mono(9)).foregroundStyle(NWInk.muted)
                        }
                        Spacer()
                        Text(message["priority"]?.stringValue ?? "normal")
                            .font(.system(size: 9)).foregroundStyle(NWInk.muted)
                    }
                    Text(message["content"]?.stringValue ?? "")
                        .font(.system(size: 10)).fixedSize(horizontal: false, vertical: true)
                    if let action = message["expectedAction"]?.stringValue, !action.isEmpty {
                        Label(action, systemImage: "arrow.turn.down.right")
                            .font(.system(size: 9)).foregroundStyle(NWInk.amber)
                    }
                }.padding(11).frame(maxWidth: .infinity, alignment: .leading)
                    .background(NWInk.panel, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(NWInk.edge))
            }
            if state.hasMoreMessages {
                Button("加载更早的讨论") { state.loadMoreMessages() }
                    .buttonStyle(.bordered).controlSize(.small)
            }
        }
    }

    private var memoryList: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("项目记忆").font(.system(size: 13, weight: .semibold))
            Text("Agent 提议的项目约定会先等待用户或授权评审 Agent 确认。")
                .font(.system(size: 10)).foregroundStyle(NWInk.muted)
            ForEach(Array(state.snapshot.memories.enumerated()), id: \.offset) { _, value in
                let memory = value.objectValue ?? [:]
                VStack(alignment: .leading, spacing: 7) {
                    Text(memory["content"]?.stringValue ?? "记忆提议").font(.system(size: 11)).fixedSize(horizontal: false, vertical: true)
                    HStack {
                        Text(memory["scope"]?.stringValue ?? "project").font(NWInk.mono(9)).foregroundStyle(NWInk.muted)
                        Text(memory["status"]?.stringValue ?? "proposed").font(.system(size: 9)).foregroundStyle(NWInk.muted)
                        Spacer()
                        if memory["status"]?.stringValue == "proposed", let id = memory["id"]?.stringValue {
                            Button("接受") { state.resolveMemory(id: id, status: "accepted") }.controlSize(.mini)
                            Button("拒绝") { state.resolveMemory(id: id, status: "rejected") }.controlSize(.mini)
                        }
                    }
                }.padding(11).frame(maxWidth: .infinity, alignment: .leading)
                    .background(NWInk.panel, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
            }
            ForEach(Array(state.snapshot.longTermMemories.enumerated()), id: \.offset) { _, value in
                let memory = value.objectValue ?? [:]
                VStack(alignment: .leading, spacing: 6) {
                    Text(memory["content"]?.stringValue ?? "长期记忆").font(.system(size: 11)).fixedSize(horizontal: false, vertical: true)
                    if let id = memory["id"]?.stringValue {
                        HStack {
                            Text(memory["scope"]?.stringValue ?? "project").font(NWInk.mono(9)).foregroundStyle(NWInk.muted)
                            Spacer()
                            Button("撤销") { state.revokeMemory(id: id) }.controlSize(.mini)
                        }
                    }
                }.padding(11).frame(maxWidth: .infinity, alignment: .leading)
                    .background(NWInk.cyan.opacity(0.06), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
            }
        }
    }

    private var timelineList: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("协作时间线").font(.system(size: 13, weight: .semibold))
            ForEach(Array(state.snapshot.events.reversed().enumerated()), id: \.offset) { _, value in CollaborationEventCard(value: value) }
            Text("运行记录").font(.system(size: 13, weight: .semibold)).padding(.top, 10)
            ForEach(Array(state.snapshot.runs.reversed().enumerated()), id: \.offset) { _, value in
                let run = value.objectValue ?? [:]
                HStack(spacing: 8) {
                    Text(run["status"]?.stringValue ?? "未知").font(.system(size: 10, weight: .medium))
                    Text(run["taskId"]?.stringValue ?? "未关联任务").font(NWInk.mono(9)).foregroundStyle(NWInk.muted).lineLimit(1)
                    Spacer()
                    if ["failed", "interrupted"].contains(run["status"]?.stringValue ?? ""),
                       let id = run["id"]?.stringValue {
                        Button("重试") { state.retryRun(id: id) }.controlSize(.mini)
                    }
                }
                .padding(10).background(NWInk.panel, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
            }
        }
    }

    private var pluginList: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    Text("内部能力包").font(.system(size: 13, weight: .semibold))
                    Text("登记 Agent、工具和策略能力，保留不可变版本并检查依赖。")
                        .font(.system(size: 10)).foregroundStyle(NWInk.muted)
                }
                Spacer()
                Button("登记能力包") { showingPluginComposer = true }
                    .buttonStyle(.borderedProminent).tint(NWInk.cyan).controlSize(.small)
            }
            if state.plugins.isEmpty {
                Text("当前项目没有内部能力包。新增项可登记稳定 ID、版本、协议兼容范围和能力声明。")
                    .font(.system(size: 11)).foregroundStyle(NWInk.muted).padding(.vertical, 18)
            }
            ForEach(Array(state.plugins.enumerated()), id: \.offset) { _, value in
                let plugin = value.objectValue ?? [:]
                let manifest = plugin["manifest"]?.objectValue ?? [:]
                let id = plugin["id"]?.stringValue ?? "未知能力包"
                let versions = plugin["versions"]?.arrayValue ?? []
                let capabilities = manifest["capabilities"]?.arrayValue?.compactMap(\.stringValue) ?? []
                let taskCapabilities = plugin["taskCapabilities"]?.arrayValue?.compactMap(\.stringValue) ?? []
                VStack(alignment: .leading, spacing: 7) {
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(manifest["name"]?.stringValue ?? id).font(.system(size: 12, weight: .semibold))
                            Text("\(id) · v\(manifest["version"]?.stringValue ?? "未知")")
                                .font(NWInk.mono(9)).foregroundStyle(NWInk.muted)
                        }
                        Spacer()
                        Toggle("启用", isOn: Binding(
                            get: { plugin["enabled"]?.boolValue ?? false },
                            set: { state.setPluginEnabled(id: id, enabled: $0) }
                        )).toggleStyle(.switch).controlSize(.small).labelsHidden()
                    }
                    if !capabilities.isEmpty {
                        Text("能力  " + capabilities.joined(separator: "、"))
                            .font(.system(size: 10)).foregroundStyle(NWInk.muted)
                    }
                    if let taskID = state.selectedTaskID {
                        HStack {
                            Text("任务范围").font(.system(size: 10, weight: .medium)).foregroundStyle(NWInk.muted)
                            Spacer()
                            Toggle("在当前任务启用", isOn: Binding(
                                get: { plugin["taskEnabled"]?.boolValue ?? false },
                                set: { state.configureTaskPlugin(id: id, enabled: $0, capabilities: taskCapabilities) }
                            )).toggleStyle(.switch).controlSize(.small)
                                .disabled(!(plugin["enabled"]?.boolValue ?? false))
                        }
                        Text("任务 \(taskID) 使用工作区已启用的能力范围。")
                            .font(.system(size: 9)).foregroundStyle(NWInk.muted).lineLimit(1)
                        ForEach(capabilities, id: \.self) { capability in
                            Toggle(capability, isOn: Binding(
                                get: { taskCapabilities.contains(capability) },
                                set: { enabled in
                                    var selected = taskCapabilities
                                    if enabled, !selected.contains(capability) {
                                        selected.append(capability)
                                    } else if !enabled {
                                        selected.removeAll { $0 == capability }
                                    }
                                    state.configureTaskPlugin(id: id,
                                                              enabled: plugin["taskEnabled"]?.boolValue ?? false,
                                                              capabilities: selected)
                                }
                            )).toggleStyle(.checkbox).font(.system(size: 10))
                                .disabled(!(plugin["enabled"]?.boolValue ?? false)
                                          || !(plugin["taskEnabled"]?.boolValue ?? false))
                        }
                    } else {
                        Text("选择任务后，可以收窄该任务可用的能力。")
                            .font(.system(size: 9)).foregroundStyle(NWInk.muted)
                    }
                    let dependencies = manifest["dependencies"]?.arrayValue ?? []
                    if !dependencies.isEmpty {
                        Text("依赖  " + dependencies.map { dependency in
                            let item = dependency.objectValue ?? [:]
                            return (item["id"]?.stringValue ?? "未知")
                                + (item["version"]?.stringValue.map { " @\($0)" } ?? "")
                        }.joined(separator: "、"))
                            .font(.system(size: 10)).foregroundStyle(NWInk.muted)
                    }
                    HStack {
                        Text("历史版本  " + (versions.compactMap { $0.objectValue?["version"]?.stringValue }.joined(separator: "、")))
                            .font(NWInk.mono(9)).foregroundStyle(NWInk.muted).lineLimit(2)
                        Spacer()
                        Button("回滚到上一版本") { state.rollbackPlugin(id: id) }
                            .buttonStyle(.bordered).controlSize(.mini).disabled(versions.count < 2)
                    }
                }
                .padding(12).frame(maxWidth: .infinity, alignment: .leading)
                .background(NWInk.panel, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(NWInk.edge))
            }
        }
    }

    private var taskGraphSummary: some View {
        HStack(spacing: 12) {
            Label("动态任务图", systemImage: "point.3.connected.trianglepath.dotted").font(.system(size: 11, weight: .semibold)).foregroundStyle(NWInk.cyan)
            Text("任务 \(state.snapshot.tasks.count)").font(.system(size: 10)).foregroundStyle(NWInk.muted)
            Text("关系 \(state.snapshot.relations.count)").font(.system(size: 10)).foregroundStyle(NWInk.muted)
            Spacer()
            Text("依赖和交接会在事件时间线中保留").font(.system(size: 9)).foregroundStyle(NWInk.muted)
        }.padding(11).background(NWInk.cyan.opacity(0.07), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(NWInk.cyan.opacity(0.22)))
    }

    private var rightColumn: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 15) {
                if pendingApprovals > 0 {
                    Text("人工收件箱").font(.system(size: 12, weight: .semibold))
                    ForEach(Array(state.snapshot.approvals.prefix(6).enumerated()), id: \.offset) { _, value in
                        CollaborationApprovalRow(value: value, onResolve: { id, status, response in
                            state.resolveApproval(id: id, status: status, response: response)
                        })
                    }
                } else {
                    Label("没有待处理事项", systemImage: "checkmark.circle").font(.system(size: 11)).foregroundStyle(NWInk.muted)
                }
                Divider().overlay(NWInk.edge)
                Text("最近活动").font(.system(size: 12, weight: .semibold))
                ForEach(Array(state.snapshot.events.suffix(12).reversed().enumerated()), id: \.offset) { _, value in
                    CollaborationEventRow(value: value)
                }
            }.padding(17)
        }
    }

    private func openAgentSession(agentID: String, explicitThreadID: String?) {
        guard workspace != nil else { return }
        let latestRun = state.snapshot.runs.compactMap(\.objectValue)
            .filter { $0["taskId"]?.stringValue == state.selectedTaskID && $0["agentId"]?.stringValue == agentID }
            .max { ($0["createdAt"]?.stringValue ?? "") < ($1["createdAt"]?.stringValue ?? "") }
        let threadID = explicitThreadID ?? latestRun?["input"]?.objectValue?["sessionThreadId"]?.stringValue
        let task = state.snapshot.tasks.first(where: { $0.id == state.selectedTaskID })
        if let threadID { onOpenAgentThread(threadID, task?.worktreePath) }
    }

    private func metric(_ title: String, _ value: String, _ symbol: String, _ tint: Color) -> some View {
        HStack(spacing: 9) {
            Image(systemName: symbol).font(.system(size: 12)).foregroundStyle(tint).frame(width: 18)
            Text(title).font(.system(size: 11)).foregroundStyle(NWInk.muted)
            Spacer()
            Text(value).font(NWInk.mono(12, .semibold))
        }
    }

    private func itemSymbol(_ item: String) -> String {
        switch item { case "任务": return "square.stack.3d.up"; case "讨论": return "bubble.left.and.bubble.right"; case "Agent": return "person.3"; case "产物": return "doc.richtext"; case "记忆": return "brain"; case "能力包": return "shippingbox"; default: return "clock.arrow.circlepath" }
    }
}

private struct CollaborationNavButton: ButtonStyle {
    let selected: Bool
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.font(.system(size: 11, weight: selected ? .semibold : .regular))
            .foregroundStyle(selected ? NWInk.cyan : NWInk.text)
            .padding(.horizontal, 9).frame(height: 30)
            .background(selected ? NWInk.cyan.opacity(0.12) : configuration.isPressed ? NWInk.edge : .clear, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
    }
}

private struct CollaborationTaskRow: View {
    let task: CollaborationTask
    let selected: Bool
    let onSelect: () -> Void
    let onStart: () -> Void
    let onPause: () -> Void
    let onResume: () -> Void
    let onCancel: () -> Void
    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: task.status.symbol).foregroundStyle(task.status == .completed ? NWInk.green : NWInk.cyan).frame(width: 22)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 7) { Text(task.title).font(.system(size: 13, weight: .semibold)); Text(task.kind.title).font(.system(size: 9)).foregroundStyle(NWInk.muted).padding(.horizontal, 5).padding(.vertical, 2).background(NWInk.edge, in: Capsule()) }
                Text(task.objective.isEmpty ? "未填写目标" : task.objective).font(.system(size: 10)).foregroundStyle(NWInk.muted).lineLimit(2)
            }
            Spacer()
            Text(task.status.title).font(.system(size: 10, weight: .medium)).foregroundStyle(NWInk.muted)
            if task.status == .planning { Button("开始", action: onStart).buttonStyle(.bordered).controlSize(.mini) }
            if task.status == .collaborating {
                Button("暂停", action: onPause).buttonStyle(.bordered).controlSize(.mini)
            }
            if task.status == .paused {
                Button("恢复", action: onResume).buttonStyle(.bordered).controlSize(.mini)
            }
            if [.collaborating, .waitingUser, .blocked, .converging, .paused].contains(task.status) {
                Button("停止", action: onCancel).buttonStyle(.bordered).controlSize(.mini)
            }
            Image(systemName: "chevron.right").font(.system(size: 10)).foregroundStyle(NWInk.muted)
        }.padding(13).contentShape(Rectangle())
        .onTapGesture(perform: onSelect)
            .background(selected ? NWInk.cyan.opacity(0.09) : NWInk.panel, in: RoundedRectangle(cornerRadius: 11, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 11, style: .continuous).strokeBorder(selected ? NWInk.cyan.opacity(0.5) : NWInk.edge))
    }
}

private struct CollaborationTaskDetail: View {
    let task: CollaborationTask
    let onBack: () -> Void
    let onPause: () -> Void
    let onResume: () -> Void
    let onCancel: () -> Void
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("任务详情").font(.system(size: 12, weight: .semibold))
                Button("返回任务列表", action: onBack).buttonStyle(.plain).font(.system(size: 10)).foregroundStyle(NWInk.cyan)
                Spacer()
                Text("revision \(task.revision)").font(NWInk.mono(9)).foregroundStyle(NWInk.muted)
            }
            Text(task.objective.isEmpty ? "未填写目标" : task.objective).font(.system(size: 11)).foregroundStyle(NWInk.muted)
            if !task.successConditions.isEmpty { Label("成功条件  " + task.successConditions.joined(separator: "、"), systemImage: "checklist").font(.system(size: 10)) }
            if !task.requiredArtifacts.isEmpty { Label("必需产物  " + task.requiredArtifacts.joined(separator: "、"), systemImage: "doc.badge.checkmark").font(.system(size: 10)) }
            HStack(spacing: 7) {
                Text("风险  \(task.riskLevel)").font(.system(size: 9)).foregroundStyle(NWInk.muted)
                Text(task.autoCompleteAllowed ? "允许低风险自动完成" : "需要用户最终确认").font(.system(size: 9)).foregroundStyle(NWInk.muted)
            }
            HStack(spacing: 7) {
                Text("工作区  \(task.workspaceMode)").font(.system(size: 9)).foregroundStyle(NWInk.muted)
                if let path = task.worktreePath { Text("Worktree · \(path)").font(.system(size: 9)).foregroundStyle(NWInk.muted).lineLimit(1) }
            }
            HStack(spacing: 7) {
                if task.status == .collaborating {
                    Button("暂停任务", action: onPause).buttonStyle(.bordered).controlSize(.mini)
                } else if task.status == .paused {
                    Button("恢复任务", action: onResume).buttonStyle(.borderedProminent).controlSize(.mini)
                }
                if [.planning, .collaborating, .waitingUser, .blocked, .converging, .paused].contains(task.status) {
                    Button("取消任务", action: onCancel).buttonStyle(.bordered).controlSize(.mini)
                }
            }
        }.padding(13).frame(maxWidth: .infinity, alignment: .leading).background(NWInk.raised, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(NWInk.cyan.opacity(0.32)))
    }
}

private struct CollaborationEventCard: View {
    let value: JSONValue
    var body: some View {
        let object = value.objectValue ?? [:]
        HStack(alignment: .top, spacing: 9) {
            Image(systemName: "circle.fill").font(.system(size: 6)).foregroundStyle(NWInk.cyan).padding(.top, 5)
            VStack(alignment: .leading, spacing: 4) {
                HStack { Text(object["eventType"]?.stringValue ?? "活动").font(.system(size: 11, weight: .semibold)); Spacer(); Text("r\(object["revision"]?.intValue ?? 0)").font(NWInk.mono(9)).foregroundStyle(NWInk.muted) }
                Text(object["reason"]?.stringValue ?? "系统记录").font(.system(size: 10)).foregroundStyle(NWInk.muted)
            }
        }.padding(11).frame(maxWidth: .infinity, alignment: .leading).background(NWInk.panel, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
    }
}

private struct CollaborationApprovalRow: View {
    let value: JSONValue
    let onResolve: (String, String, String?) -> Void
    @State private var response = ""
    var body: some View {
        let object = value.objectValue ?? [:]
        VStack(alignment: .leading, spacing: 6) {
            Text(object["title"]?.stringValue ?? "需要确认的操作").font(.system(size: 10, weight: .semibold)).lineLimit(2)
            Text(object["detail"]?.stringValue ?? "").font(.system(size: 9)).foregroundStyle(NWInk.muted).lineLimit(3)
            TextField("给 Agent 的补充信息", text: $response).textFieldStyle(.roundedBorder).font(.system(size: 9))
            HStack {
                Button("批准") { if let id = object["id"]?.stringValue { onResolve(id, "approved", nil) } }
                    .buttonStyle(.borderedProminent).tint(NWInk.green).controlSize(.mini)
                Button("补充信息") {
                    if let id = object["id"]?.stringValue {
                        onResolve(id, "needs_information", response.trimmingCharacters(in: .whitespacesAndNewlines))
                    }
                }.buttonStyle(.bordered).controlSize(.mini)
                    .disabled(response.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                Button("拒绝") { if let id = object["id"]?.stringValue { onResolve(id, "rejected", nil) } }
                    .buttonStyle(.bordered).controlSize(.mini)
            }
        }.padding(10).frame(maxWidth: .infinity, alignment: .leading).background(NWInk.panel, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(NWInk.amber.opacity(0.38)))
    }
}

private struct CollaborationEventRow: View {
    let value: JSONValue
    var body: some View {
        let object = value.objectValue ?? [:]
        HStack(alignment: .top, spacing: 7) {
            Circle().fill(NWInk.cyan).frame(width: 5, height: 5).padding(.top, 5)
            VStack(alignment: .leading, spacing: 2) {
                Text(object["eventType"]?.stringValue ?? "活动").font(.system(size: 10, weight: .medium))
                Text(object["reason"]?.stringValue ?? "系统记录").font(.system(size: 9)).foregroundStyle(NWInk.muted).lineLimit(2)
            }
        }
    }
}

private struct CollaborationAgentInviteSheet: View {
    @Binding var role: String
    @Binding var name: String
    @Binding var capability: String
    let templates: [CollaborationAgentTemplate]
    let onInviteTemplate: (CollaborationAgentTemplate) -> Void
    let onInvite: () -> Void
    let onCreateTemplate: (String, String, String) -> Void
    let onClose: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack { Text("邀请 Agent").font(.headline); Spacer(); Button("取消", action: onClose) }
            if !templates.isEmpty {
                Text("角色模板").font(.system(size: 11, weight: .semibold)).foregroundStyle(NWInk.muted)
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 7)], spacing: 7) {
                    ForEach(templates) { template in
                        Button { onInviteTemplate(template) } label: {
                            VStack(alignment: .leading, spacing: 3) {
                                Text(template.name).font(.system(size: 11, weight: .semibold))
                                Text(template.role).font(.system(size: 9)).foregroundStyle(NWInk.cyan)
                                Text(template.capability).font(.system(size: 8)).foregroundStyle(NWInk.muted).lineLimit(2)
                            }.frame(maxWidth: .infinity, alignment: .leading).padding(8)
                        }.buttonStyle(.plain).background(NWInk.base, in: RoundedRectangle(cornerRadius: 7))
                    }
                }
                Divider().overlay(NWInk.edge)
            }
            TextField("角色名称", text: $role).textFieldStyle(.roundedBorder)
            TextField("Agent 名称", text: $name).textFieldStyle(.roundedBorder)
            TextField("能力说明", text: $capability).textFieldStyle(.roundedBorder)
            HStack {
                Button("保存为新模板") {
                    onCreateTemplate(role, name, capability)
                }.buttonStyle(.bordered).disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                Spacer()
                Button("邀请", action: onInvite).buttonStyle(.borderedProminent)
                    .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }.padding(22).frame(width: 390).background(NWInk.panel, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }
}

private struct CollaborationAgentProfileSheet: View {
    let agent: CollaborationAgent
    let profile: CollaborationAgentProfile?
    let onSave: (String, String, String, String?) -> Void
    let onReset: () -> Void
    let onClose: () -> Void
    @State private var role: String
    @State private var name: String
    @State private var capability: String

    init(agent: CollaborationAgent, profile: CollaborationAgentProfile?,
         onSave: @escaping (String, String, String, String?) -> Void,
         onReset: @escaping () -> Void,
         onClose: @escaping () -> Void) {
        self.agent = agent
        self.profile = profile
        self.onSave = onSave
        self.onReset = onReset
        self.onClose = onClose
        _role = State(initialValue: profile?.role ?? agent.role)
        _name = State(initialValue: profile?.name ?? agent.name)
        _capability = State(initialValue: profile?.capability ?? agent.capability)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    Text("编辑当前频道角色").font(.headline)
                    Text("只对当前任务频道生效，不会修改全局 Agent 或其他频道。")
                        .font(.system(size: 10)).foregroundStyle(NWInk.muted)
                }
                Spacer()
                Button("取消", action: onClose)
            }
            TextField("角色", text: $role).textFieldStyle(.roundedBorder)
            TextField("显示名称", text: $name).textFieldStyle(.roundedBorder)
            TextField("能力说明", text: $capability).textFieldStyle(.roundedBorder)
            HStack {
                if profile != nil {
                    Button("恢复全局角色", action: onReset).buttonStyle(.bordered)
                }
                Spacer()
                Button("保存") { onSave(role, name, capability, profile?.templateID) }
                    .buttonStyle(.borderedProminent).tint(NWInk.cyan)
                    .disabled(role.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                              || name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }.padding(22).frame(width: 430).background(NWInk.panel, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }
}

private struct CollaborationPluginComposer: View {
    let onCreate: (String, String, String, [String]) -> Void
    let onClose: () -> Void
    @State private var id = "internal."
    @State private var name = ""
    @State private var version = "1.0.0"
    @State private var capabilities = "agent.developer"

    private var valid: Bool {
        !id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && version.split(separator: ".").count == 3
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 13) {
            HStack {
                Text("登记内部能力包").font(.system(size: 15, weight: .semibold))
                Spacer()
                Button("取消", action: onClose).keyboardShortcut(.cancelAction)
            }
            Text("同一版本的 manifest 不可修改。更改能力声明时请发布新的主次补丁版本。")
                .font(.system(size: 10)).foregroundStyle(NWInk.muted).fixedSize(horizontal: false, vertical: true)
            TextField("稳定 ID，例如 internal.security-review", text: $id).textFieldStyle(.roundedBorder)
            TextField("名称", text: $name).textFieldStyle(.roundedBorder)
            TextField("版本，例如 1.0.0", text: $version).textFieldStyle(.roundedBorder)
            TextField("能力 ID，用逗号分隔", text: $capabilities).textFieldStyle(.roundedBorder)
            HStack {
                Spacer()
                Button("登记") {
                    onCreate(id.trimmingCharacters(in: .whitespacesAndNewlines),
                             name.trimmingCharacters(in: .whitespacesAndNewlines),
                             version.trimmingCharacters(in: .whitespacesAndNewlines),
                             capabilities.split(separator: ",").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty })
                }
                .buttonStyle(.borderedProminent).tint(NWInk.cyan).keyboardShortcut(.defaultAction).disabled(!valid)
            }
        }
        .padding(21).frame(width: 440)
        .background(NWInk.panel, in: RoundedRectangle(cornerRadius: 15, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 15, style: .continuous).strokeBorder(NWInk.edge))
    }
}
