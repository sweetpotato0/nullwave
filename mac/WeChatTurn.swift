import Foundation

/// Tracks one WeChat submission independently of the visible project and tab.
@MainActor
final class WeChatTurn {
    private let target: WeChatTarget
    private let shelf: ProjectShelf
    private let prompt: String
    private var task: Task<Void, Never>?
    private var submission: UUID?
    private var initialRun: UInt?
    private var startIndex = 0
    private var stopped = false
    private var notified = false

    init(target: WeChatTarget, shelf: ProjectShelf, prompt: String) {
        self.target = target
        self.shelf = shelf
        self.prompt = prompt
    }

    func start(reply: @escaping (String, Bool) -> Void) {
        task = Task { [weak self] in
            guard let self else { return }
            let result = await self.perform { reply($0, false) }
            guard !Task.isCancelled else { return }
            reply(result, true)
        }
    }

    func cancel() { task?.cancel() }

    func stop() -> String {
        guard let slot = target.resolve(in: shelf) else { return Self.changed }
        guard !stopped else { return "已请求中断。" }
        if let submission {
            if let terminal = slot.terminal {
                guard terminal.localInputVersion == submission, terminal.isRunning else { return Self.changed }
                if terminal.runVersion != initialRun && slot.phase == .ready { return "任务已结束，正在整理回复。" }
                terminal.interruptAgent(inputVersion: submission)
            } else {
                guard ownsNativeTurn(slot), slot.phase == .running || slot.phase == .waiting else { return Self.changed }
                if let claude = slot.claude { claude.stop() }
                else { slot.session.stop() }
            }
        }
        stopped = true
        return submission == nil ? "已取消待发送的任务。" : "已请求中断 · \(target.label)"
    }

    private static let changed = "会话已切换或本机已接手，已停止跟踪。"
    private static let blocked = "需要登录、授权或补充信息，请在 Mac 处理。"
    private static let timedOut = "等待回复超时，已停止跟踪。请在 Mac 查看任务。"
    private static let failed = "Agent 执行失败，请在 Mac 查看详情。"

    private func perform(notify: (String) -> Void) async -> String {
        let deadline = Date().addingTimeInterval(30)
        while Date() < deadline {
            guard !Task.isCancelled, !stopped else { return "已取消发送。" }
            guard let slot = target.resolve(in: shelf) else { return Self.changed }
            guard slot.attention == nil, slot.phase != .waiting else { return Self.blocked }
            guard slot.phase != .running else { return "会话忙，本次消息未发送。" }
            target.project.resolve(in: shelf)?.prepareBackgroundAgent(slot)
            if let terminal = slot.terminal {
                if terminal.isStarting {
                    try? await Task.sleep(nanoseconds: 100_000_000)
                    continue
                }
                guard terminal.isRunning, terminal.badgePhase != .failed else { return "终端不可用，请在 Mac 检查或重启。" }
                if terminal.agentScreenReady, let last = terminal.lastTerminalOutput, Date().timeIntervalSince(last) > 0.6,
                   let frame = await terminal.agentFrame(), !frame.lines.isEmpty {
                    guard !stopped, target.resolve(in: shelf) != nil else { return Self.changed }
                    guard !frame.hasDraft, terminal.launchDraft == nil else { return "终端有未发送的草稿，请先在 Mac 处理。" }
                    guard !Self.needsAttention(frame.lines) else { return Self.blocked }
                    submission = frame.inputVersion
                    initialRun = frame.runVersion
                    guard await terminal.submitAgentText(prompt, after: frame) else { return "终端状态已变化，本次消息未发送。" }
                    return await trackTerminal(terminal, baseline: frame, notify: notify)
                }
            } else if slot.claude?.canSend ?? slot.session.canSend {
                startIndex = slot.messages.count
                if let claude = slot.claude {
                    claude.send(prompt)
                    submission = claude.submissionID
                } else {
                    slot.session.send(prompt)
                    submission = slot.session.submissionID
                }
                return await trackNative(notify: notify)
            } else if slot.phase == .failed || slot.phase == .readOnly || slot.phase == .idle {
                return "会话未取得写入连接，请在 Mac 检查后重试。"
            }
            try? await Task.sleep(nanoseconds: 300_000_000)
        }
        return "启动超时，本次消息未发送。请在 Mac 检查登录和终端状态。"
    }

    private func ownsNativeTurn(_ slot: WorkspaceSlot) -> Bool {
        guard submission == (slot.claude?.submissionID ?? slot.session.submissionID),
              slot.messages.indices.contains(startIndex) else { return false }
        let sent = slot.messages[startIndex]
        return sent.role == "user" && sent.text == prompt
    }

    private func reportAttention(_ waiting: Bool, notify: (String) -> Void) {
        if waiting && !notified { notify(Self.blocked) }
        notified = waiting
    }

    private func trackNative(notify: (String) -> Void) async -> String {
        let deadline = Date().addingTimeInterval(3600)
        while Date() < deadline, !Task.isCancelled {
            guard let slot = target.resolve(in: shelf) else { return Self.changed }
            if slot.phase == .failed { return Self.failed }
            guard ownsNativeTurn(slot) else { return Self.changed }
            reportAttention(slot.attention != nil, notify: notify)
            if slot.phase == .ready {
                if stopped { return "任务已结束。" }
                let messages = slot.messages.dropFirst(startIndex + 1)
                guard !messages.contains(where: { $0.role == "user" }) else { return Self.changed }
                if let answer = messages.last(where: { $0.role == "assistant" && !$0.text.isEmpty }) {
                    return WeChatText.chunks(answer.text).joined()
                }
                return "任务结束，没有文字回复。"
            }
            guard slot.phase == .running || slot.phase == .waiting else { return Self.changed }
            try? await Task.sleep(nanoseconds: 400_000_000)
        }
        return Self.timedOut
    }

    private func trackTerminal(_ terminal: ToolTerminal, baseline: ToolTerminal.AgentFrame,
                               notify: (String) -> Void) async -> String {
        let deadline = Date().addingTimeInterval(3600)
        var stableSince = Date()
        var previous = baseline.lines
        while Date() < deadline, !Task.isCancelled {
            try? await Task.sleep(nanoseconds: 650_000_000)
            guard !Task.isCancelled, let slot = target.resolve(in: shelf),
                  terminal.localInputVersion == submission else { return Self.changed }
            if stopped { return "已向 CLI 发送中断按键，请在 Mac 确认状态。" }
            if slot.phase == .failed { return Self.failed }
            if slot.phase == .running { continue }
            if slot.phase == .waiting { reportAttention(true, notify: notify); continue }
            guard let frame = await terminal.agentFrame(), frame.revision == baseline.revision,
                  frame.inputVersion == submission, target.resolve(in: shelf) != nil else { return Self.changed }
            guard !stopped, slot.phase != .running, slot.phase != .waiting, slot.phase != .failed,
                  frame.runVersion == terminal.runVersion else { continue }
            let blocked = Self.needsAttention(frame.lines)
            reportAttention(blocked, notify: notify)
            if blocked { continue }
            if frame.lines != previous {
                previous = frame.lines
                stableSince = Date()
            }
            let completed = frame.runVersion != baseline.runVersion || !terminal.isRunning
            let quiet = Date().timeIntervalSince(stableSince)
            guard quiet >= (completed ? 0.6 : 4) else { continue }
            let output = Self.excerpt(before: baseline.lines, after: frame.lines, prompt: prompt)
            if !output.isEmpty {
                return (completed ? "终端摘录\n" : "终端摘录（尚未确认执行结束）\n") + output
            }
            if !terminal.isRunning || (completed && quiet > 5) { return "终端未返回可提取的文字，请在 Mac 查看。" }
        }
        return Self.timedOut
    }

    static func needsAttention(_ lines: [String]) -> Bool {
        let bottom = lines.suffix(8).joined(separator: " ").lowercased()
        return ["do you trust", "trust this", "trust the files", "yes, allow", "yes, proceed", "requires approval",
                "would you like to", "press enter to confirm", "enter to confirm", "sign in to", "please log in",
                "login required", "enter your api key", "enter the code", "[y/n]", "(y/n)", "确认授权", "是否允许", "请登录"]
            .contains { bottom.contains($0) }
    }

    static func excerpt(before: [String], after: [String], prompt: String) -> String {
        // An append-only terminal can legitimately print the same answer twice.
        // For a redrawn TUI, exclude lines from the pre-submission screen.
        let appended = after.starts(with: before)
        let old = appended ? [] : Set(before)
        let lines = after.dropFirst(appended ? before.count : 0).filter { line in
            guard !line.isEmpty, !old.contains(line) else { return false }
            let cleaned = line.trimmingCharacters(in: CharacterSet(charactersIn: " >❯›│┃╰╭─"))
            return !cleaned.isEmpty && cleaned != prompt
        }
        return WeChatText.chunks(lines.suffix(80).joined(separator: "\n")).joined()
    }
}
