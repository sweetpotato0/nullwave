import Combine
import Foundation

struct WeChatAgent: Hashable {
    let tool: WorkbenchTool
    let cli: Bool
    static let defaultAgent = Self(tool: .codex, cli: false)

    static var all: [WeChatAgent] {
        WorkbenchTool.agentTools.flatMap { tool in
            let terminal = Self(tool: tool, cli: true)
            return tool == .codex || tool == .claude ? [Self(tool: tool, cli: false), terminal] : [terminal]
        }
    }

    var name: String {
        cli && (tool == .codex || tool == .claude) ? tool.rawValue + "-cli" : tool.rawValue
    }

    var displayName: String {
        tool.title + (cli ? " CLI" : " · 原生")
    }

    var newCommand: String {
        let command = WeChatCommand.new.token
        return self == Self.defaultAgent ? command : "\(command) \(name)"
    }

    @MainActor static func forSlot(_ slot: WorkspaceSlot) -> Self? {
        guard slot.tool != .shell, slot.scheduledTaskID == nil else { return nil }
        return Self(tool: slot.tool, cli: slot.terminal != nil)
    }
}

/// A list number always refers to the exact project and session shown to the user.
/// An invalidated target must never fall back to the current desktop selection.
@MainActor
struct WeChatProject {
    private weak var owner: Workspace?
    let url: URL
    let name: String

    init?(_ workspace: Workspace) {
        guard let url = workspace.projectURL else { return nil }
        self.owner = workspace
        self.url = url
        self.name = WeChatText.label(url.lastPathComponent)
    }

    func resolve(in shelf: ProjectShelf) -> Workspace? {
        guard let owner, owner.projectURL == url, shelf.projects.contains(where: { $0 === owner }) else { return nil }
        return owner
    }
}

@MainActor
final class WeChatTarget {
    let project: WeChatProject
    let id: UUID
    let agent: WeChatAgent
    let title: String
    var label: String { "\(project.name) · \(title)" }
    private weak var session: AnyObject?
    private var conversation: String?
    private let launch: UUID?

    init?(_ slot: WorkspaceSlot, in project: WeChatProject) {
        guard let agent = WeChatAgent.forSlot(slot) else { return nil }
        self.project = project
        self.id = slot.id
        self.agent = agent
        self.session = Self.identity(slot)
        self.conversation = slot.conversationID
        self.launch = slot.terminal?.launchVersion
        title = "\(agent.name) · \(WeChatText.label(slot.title))"
    }

    private static func identity(_ slot: WorkspaceSlot) -> AnyObject {
        if let terminal = slot.terminal { return terminal }
        if let claude = slot.claude { return claude }
        return slot.session
    }

    func resolve(in shelf: ProjectShelf) -> WorkspaceSlot? {
        guard let workspace = project.resolve(in: shelf),
              let slot = workspace.slots.first(where: { $0.id == id }),
              Self.identity(slot) === session, slot.terminal?.launchVersion == launch, WeChatAgent.forSlot(slot) == agent,
              conversation == nil || slot.conversationID == conversation else { return nil }
        // Some clients only assign an ID on the first successful submission.
        if conversation == nil { conversation = slot.conversationID }
        return slot
    }
}

@MainActor
final class WeChatAgentRouter: ObservableObject {
    let shelf: ProjectShelf
    private let collaboration: CollaborationState?
    private var projects: [WeChatProject] = []
    private var sessions: [WeChatTarget] = []
    @Published private(set) var project: WeChatProject?
    @Published private(set) var target: WeChatTarget?
    private var turns: [UUID: WeChatTurn] = [:]
    private var recent: [(target: WeChatTarget, reply: String)] = []
    private let listLimit = 48
    private var inboxApprovals: [JSONValue] = []

    init(shelf: ProjectShelf, collaboration: CollaborationState? = nil) {
        self.shelf = shelf
        self.collaboration = collaboration
    }

    func reset() {
        for turn in turns.values { turn.cancel() }
        turns.removeAll()
        recent.removeAll()
        inboxApprovals.removeAll()
        projects.removeAll()
        sessions.removeAll()
        project = nil
        target = nil
    }

    private func chooseSession(resend: Bool = false) -> String {
        let reason = target == nil ? "还没选择会话。" : "原会话已关闭或发生变化。"
        let heading = reason + (resend ? "选好后，请重新发送任务。" : "")
        guard let active = activeProject(), active.resolve(in: shelf) != nil else {
            return heading + "\n" + chooseProject
        }
        return """
        \(heading)

        /n  在「\(active.name)」新建 Codex 会话
        /c  继续 Mac 当前会话
        /s  查看会话，发 /s 1 选第 1 个

        /a  其他 Agent    /p  切换项目    /h  帮助
        """
    }

    private var chooseProject: String {
        shelf.projects.isEmpty ? "请先在 Mac 打开一个项目，再发 /p 查看列表。"
            : "请先发 /p 查看项目编号，再发 /p 1 选择第 1 个项目。"
    }

    private var agentList: String {
        let items = WeChatAgent.all.map { "\($0.newCommand)  \($0.displayName)" }
        let destination: String
        if let active = activeProject(), active.resolve(in: shelf) != nil {
            destination = "在「\(active.name)」新建会话，发送下列任一指令。"
        } else {
            destination = chooseProject
        }
        return ([destination] + items + ["新会话会自动选中，直接发文字即可。"]).joined(separator: "\n")
    }

    struct CreationError: LocalizedError {
        let message: String
        var errorDescription: String? { message }
    }

    /// Both entry points bind the new background slot without activating it on the Mac.
    @discardableResult
    func createSession(_ agent: WeChatAgent, in destination: WeChatProject) throws -> WeChatTarget {
        guard let workspace = destination.resolve(in: shelf) else {
            throw CreationError(message: "项目已关闭，请重新选择项目。")
        }
        guard WeChatAgent.all.contains(agent), agent.tool.isAvailable else {
            throw CreationError(message: "未找到 \(agent.tool.title)，请在 Mac 的「Agent 管理」中安装或配置路径。")
        }
        guard let slot = workspace.openBackgroundAgent(agent.tool, cli: agent.cli),
              let item = WeChatTarget(slot, in: destination) else {
            throw CreationError(message: "创建会话失败，请检查 Mac 工作台。")
        }
        if project?.resolve(in: shelf) !== workspace { sessions.removeAll() }
        project = destination
        target = item
        return item
    }

    func handle(_ raw: String, messageID: String = UUID().uuidString, receivedAt: Date = Date(),
                senderID: String = "wechat-user",
                reply: @escaping (String) -> Void) -> String {
        guard raw.utf8.count <= WeChatText.inputLimit else { return "文字过长，请控制在 8192 字节内。" }
        guard !raw.unicodeScalars.contains(where: {
            $0.properties.generalCategory == .control && !["\n", "\r", "\t"].contains($0)
        }) else { return "文字中包含不支持的控制字符。" }
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return WeChatCommand.helpText }
        let command: WeChatCommand
        let argument: String
        if text.hasPrefix("/") {
            let parts = text.split(maxSplits: 1, whereSeparator: \.isWhitespace)
            guard let parsed = WeChatCommand(rawValue: String(parts[0].dropFirst())) else {
                return "未知指令。发送 /h 查看可用指令。"
            }
            command = parsed
            argument = parts.count == 2 ? parts[1].trimmingCharacters(in: .whitespacesAndNewlines) : ""
            switch command {
            case .send, .sessions, .projects, .new, .approve, .reject, .information: break
            default:
                guard argument.isEmpty else { return "请单独发送 \(command.token)。用 /h 查看示例。" }
            }
        } else {
            command = .send
            argument = text
        }
        switch command {
        case .help: return WeChatCommand.helpText
        case .agents: return agentList
        case .projects:
            if !argument.isEmpty {
                guard let item = numbered(argument, in: projects), item.resolve(in: shelf) != nil else { return chooseProject }
                project = item
                target = nil
                return listSessions()
            }
            projects = Array(shelf.projects.lazy.compactMap(WeChatProject.init).prefix(listLimit))
            guard !projects.isEmpty else { return chooseProject }
            let more = shelf.projects.count > projects.count ? "\n其余项目请在 Mac 选中会话后发送 /c。" : ""
            let rows = projects.enumerated().map { index, item in
                "\(index + 1). \(item.name)"
            }
            return "已打开的项目\n" + rows.joined(separator: "\n") + "\n\n发送 /p 1 选择第 1 个项目。" + more
        case .current:
            guard let current = WeChatProject(shelf.current), let slot = shelf.current.selectedSlot,
                  let item = WeChatTarget(slot, in: current) else {
                return "Mac 当前没有选中可用的 Agent 会话。\n" + (shelf.projects.isEmpty ? chooseProject : "发 /s 查看会话，或发 /n 新建。")
            }
            project = current
            sessions.removeAll()
            return select(item)
        case .sessions: return argument.isEmpty ? listSessions() : switchSession(argument)
        case .new:
            let name = argument.isEmpty ? WeChatAgent.defaultAgent.name : argument
            guard let agent = WeChatAgent.all.first(where: { $0.name == name }) else {
                return "未识别这个 Agent。发送 /a 查看选项，例如 /n claude。"
            }
            guard let destination = activeProject(), destination.resolve(in: shelf) != nil else {
                return chooseProject
            }
            do {
                let item = try createSession(agent, in: destination)
                return "已新建并选中 \(item.label)\n直接发文字开始任务，例如「总结项目结构」。"
            } catch { return error.localizedDescription }
        case .status:
            guard let target, let slot = target.resolve(in: shelf) else { return "微信已连接。\n" + chooseSession() }
            return target.label + "\n" + status(slot) + "\n权限 · " + AgentPermissions.currentMode.title
        case .last:
            guard let target, target.resolve(in: shelf) != nil else { return chooseSession() }
            return recent.last(where: { $0.target.id == target.id && $0.target.resolve(in: shelf) != nil })?.reply
                ?? "此会话还没有微信任务结果。"
        case .stop:
            guard let target, target.resolve(in: shelf) != nil else { return chooseSession() }
            guard let turn = turns[target.id] else { return "此会话没有正在跟踪的微信任务。" }
            return turn.stop()
        case .inbox:
            return loadCollaborationInbox(reply: reply)
        case .approve, .reject, .information:
            return resolveCollaborationApproval(command: command, argument: argument,
                                                messageID: messageID, receivedAt: receivedAt,
                                                senderID: senderID)
        case .send:
            guard !argument.isEmpty else { return "直接发文字即可，也可以发送 /m 总结项目结构。" }
            guard let target, let slot = target.resolve(in: shelf) else { return chooseSession(resend: true) }
            guard turns[target.id] == nil, slot.phase != .running else { return "会话正在执行，请稍后重试或发 /i 查看进度。" }
            guard slot.attention == nil, slot.phase != .waiting else { return "等待确认，请在 Mac 处理后重试。" }
            if target.agent.cli && (argument.hasPrefix("!") || argument.hasPrefix("/")) {
                return "CLI 仅接受普通文字。终端指令请在 Mac 执行。"
            }
            guard turns.count < 4 else { return "已有 4 个微信任务在执行，请稍后重试。" }
            let turn = WeChatTurn(target: target, shelf: shelf, prompt: argument)
            turns[target.id] = turn
            turn.start { [weak self, weak turn] message, finished in
                guard let self, let turn, self.turns[target.id] === turn else { return }
                let response = "【\(target.label)】\n" + message
                if finished {
                    self.turns[target.id] = nil
                    self.recent.removeAll { $0.target.id == target.id }
                    self.recent.append((target, response))
                    if self.recent.count > 20 { self.recent.removeFirst() }
                }
                reply(response)
            }
            return "已收到 · " + target.label
        }
    }

    private func loadCollaborationInbox(reply: @escaping (String) -> Void) -> String {
        guard let project = activeProject(), let workspace = project.resolve(in: shelf), let projectURL = workspace.projectURL else {
            return chooseProject
        }
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                guard let collaboration else { throw CollaborationJSONError.invalidValue }
                let (_, snapshot) = try await collaboration.externalSnapshot(for: projectURL)
                self.inboxApprovals = snapshot.objectValue?["approvals"]?.arrayValue ?? []
                reply(self.formattedCollaborationInbox())
            } catch {
                self.inboxApprovals = []
                reply("无法读取协作审批：\(error.localizedDescription)")
            }
        }
        return "正在读取当前项目的协作审批。"
    }

    private func formattedCollaborationInbox() -> String {
        guard !inboxApprovals.isEmpty else { return "当前项目没有待处理的协作审批。" }
        return "协作审批\n" + inboxApprovals.prefix(10).enumerated().map { index, value in
            let object = value.objectValue ?? [:]
            let title = object["title"]?.stringValue ?? "待处理事项"
            let detail = object["detail"]?.stringValue ?? ""
            return "\(index + 1). \(title) · \(detail)"
        }.joined(separator: "\n") + "\n\n/ok 编号 批准 · /no 编号 拒绝 · /more 编号 信息"
    }

    private func resolveCollaborationApproval(command: WeChatCommand, argument: String,
                                              messageID: String, receivedAt: Date,
                                              senderID: String) -> String {
        guard (-30...300).contains(Date().timeIntervalSince(receivedAt)) else {
            return "这条微信操作已过期，请重新发送。"
        }
        let parts = argument.split(maxSplits: 1, whereSeparator: \.isWhitespace)
        guard let index = parts.first.flatMap({ Int($0) }), index > 0,
              inboxApprovals.indices.contains(index - 1),
              let project = activeProject(), let workspace = project.resolve(in: shelf),
              let projectURL = workspace.projectURL,
              let approvalID = inboxApprovals[index - 1].objectValue?["id"]?.stringValue else {
            return "请先发送 /q 查看审批编号。"
        }
        let action: String
        switch command {
        case .approve: action = "approve"
        case .reject: action = "reject"
        default: action = "information"
        }
        let content = parts.count == 2 ? String(parts[1]) : ""
        if command == .information, content.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return "请在审批编号后补充信息，例如 /more 1 说明。"
        }
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                guard let collaboration else { throw CollaborationJSONError.invalidValue }
                _ = try await collaboration.resolveExternalApproval(
                    projectURL: projectURL, approvalID: approvalID, action: action,
                    subject: senderID, nonce: messageID, content: content)
                self.inboxApprovals.remove(at: index - 1)
            } catch {
                // The next /q refreshes the authoritative approval state and avoids
                // showing a stale external response as if it were committed.
            }
        }
        return action == "approve" ? "已提交批准请求，正在等待协作核心确认。" : action == "reject" ? "已提交拒绝请求。" : "已提交补充信息。"
    }

    private func activeProject() -> WeChatProject? {
        // Keep the project named in a prompt even if the desktop switches before /n.
        if project == nil { project = WeChatProject(shelf.current) }
        return project
    }

    private func listSessions() -> String {
        sessions.removeAll()
        guard let project = activeProject(), let workspace = project.resolve(in: shelf) else { return chooseProject }
        sessions = Array(workspace.slots.lazy.compactMap { WeChatTarget($0, in: project) }.prefix(listLimit + 1))
        let more = sessions.count > listLimit
        if more { sessions.removeLast() }
        let name = project.name
        guard !sessions.isEmpty else { return "\(name) 还没有会话。\n发 /n 新建 Codex 会话，或发 /a 查看其他 Agent。" }
        return "\(name) · 发送 /s 1 选择第 1 个会话\n" + sessions.enumerated().map { index, item in
            "\(index + 1). \(item.title)" + (item.id == target?.id ? " ✓" : "")
        }.joined(separator: "\n") + "\n\n发送 /n 新建会话。" + (more ? "\n其余会话请在 Mac 选中后发送 /c。" : "")
    }

    private func numbered<T>(_ argument: String, in list: [T]) -> T? {
        guard argument.utf8.allSatisfy({ (48...57).contains($0) }), let index = Int(argument), index > 0, index <= list.count else { return nil }
        return list[index - 1]
    }

    private func switchSession(_ argument: String) -> String {
        guard let item = numbered(argument, in: sessions), item.resolve(in: shelf) != nil else {
            return "编号无效或会话已关闭，请重新发送 /s。"
        }
        return select(item)
    }

    private func select(_ item: WeChatTarget) -> String {
        target = item
        return "已选中 \(item.label)\n直接发文字开始任务，发 /i 查看进度。"
    }

    private func status(_ slot: WorkspaceSlot) -> String {
        if slot.attention != nil { return "等待在 Mac 确认" }
        if turns[slot.id] != nil { return "正在跟踪微信任务" }
        switch slot.phase {
        case .idle: return "尚未启动或已退出"
        case .connecting: return "正在连接"
        case .ready: return "就绪"
        case .readOnly: return "只读"
        case .running: return "执行中"
        case .waiting: return "等待输入"
        case .failed: return "执行出错，请检查 Mac 工作台"
        }
    }
}
