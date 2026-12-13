import Foundation

enum CodexTUISwitchState: Equatable {
    case idle
    case waitingForTurn
    case handingOff
    case active
    case returning
    case restoringWorkbench
    case failed(String)

    var message: String? {
        switch self {
        case .idle: return nil
        case .waitingForTurn: return "等待当前 Codex 回合完成后切换到 CLI。"
        case .handingOff: return "正在将会话 writer 交给 Codex CLI。"
        case .active: return "Codex CLI 正在使用此会话。"
        case .returning: return "正在退出 Codex CLI。"
        case .restoringWorkbench: return "正在将会话 writer 交还给工作台。"
        case .failed(let message): return message
        }
    }
}

struct CodexTUICommandHint: Equatable {
    let text: String

    init?(_ command: String?) {
        guard let command else { return nil }
        let trimmed = command.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        text = trimmed
    }
}
