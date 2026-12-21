import Foundation

/// One spelling per command. The Mac guide and WeChat replies use the same examples.
enum WeChatCommand: String, CaseIterable {
    case new = "n"
    case agents = "a"
    case current = "c"
    case sessions = "s"
    case projects = "p"
    case send = "m"
    case status = "i"
    case last = "r"
    case stop = "x"
    case inbox = "q"
    case approve = "ok"
    case reject = "no"
    case information = "more"
    case help = "h"

    struct Section {
        let title: String
        let commands: [WeChatCommand]
    }

    static let sections: [Section] = [
        Section(title: "新建会话", commands: [.new, .agents]),
        Section(title: "切换会话和项目", commands: [.current, .sessions, .projects]),
        Section(title: "发送和管理任务", commands: [.send, .status, .last, .stop, .inbox, .approve, .reject, .information, .help])
    ]

    var token: String { "/" + rawValue }

    var example: String {
        self == .send ? token + " 总结项目结构" : token
    }

    var detail: String {
        switch self {
        case .current: return "使用 Mac 当前选中的会话"
        case .sessions: return "列出会话，发 /s 1 选择第 1 个"
        case .new: return "新建 Codex 会话，换用 Claude 发 /n claude"
        case .agents: return "查看所有 Agent 的新建指令"
        case .projects: return "列出项目，发 /p 1 选择第 1 个"
        case .send: return "提交任务，也可以直接发文字"
        case .status: return "查看当前会话的进度和权限"
        case .last: return "重发当前会话上次微信任务的结果"
        case .stop: return "停止当前会话的微信任务"
        case .inbox: return "查看当前项目的协作审批"
        case .approve: return "批准审批，例如 /ok 1"
        case .reject: return "拒绝审批，例如 /no 1"
        case .information: return "补充审批信息，例如 /more 1 说明"
        case .help: return "查看全部指令"
        }
    }

    static let introduction = "在微信 ClawBot 私聊里发 /n 新建会话，再直接发文字交代任务。"
    static let note = "新会话会自动选中。首次使用 Mac 当前项目，之后沿用微信选中的项目。登录和审批请在 Mac 完成。"
    static let helpText = ([introduction] + sections.map { section in
        ([section.title] + section.commands.map { $0.example + "  " + $0.detail }).joined(separator: "\n")
    } + [note]).joined(separator: "\n\n")
}
