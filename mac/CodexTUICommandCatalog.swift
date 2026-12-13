// Codex CLI 0.177.4, tui/src/slash_command.rs and bottom_pane/slash_commands.rs.
// Keep the macOS release order. The selected model supplies service tiers after /model.
nonisolated enum CodexTUICommandCatalog {
    static let commands: [(name: String, detail: String)] = [
        ("model", "choose a model and reasoning effort"),
        ("presets", "save and run prompts or slash commands"),
        ("daybreak", "manage Daybreak access for eligible accounts and models"),
        ("ide", "include the current IDE selection and open files"),
        ("permissions", "choose what Codex can do"),
        ("keymap", "customize TUI keyboard shortcuts"),
        ("vim", "toggle Vim mode in the composer"),
        ("experimental", "enable or disable experimental features"),
        ("approve", "allow one retry after a recent auto-review denial"),
        ("memories", "configure how Codex uses and creates memories"),
        ("skills", "choose a skill for this task"),
        ("import", "import Claude Code settings, project and recent chats"),
        ("hooks", "inspect and manage lifecycle hooks"),
        ("review", "choose changes or a commit to review"),
        ("rename", "rename this conversation"),
        ("new", "start a new conversation"),
        ("archive", "archive this conversation"),
        ("delete", "permanently delete this conversation"),
        ("resume", "continue a saved conversation"),
        ("fork", "branch off from this conversation"),
        ("worktree", "start or continue in a worktree when local worktrees are available"),
        ("app", "continue this conversation in the Codex desktop app"),
        ("init", "create project instructions in AGENTS.md"),
        ("compact", "summarize the conversation to free up context"),
        ("config", "edit Codex preferences"),
        ("recap", "summarize the current conversation"),
        ("plan", "switch to Plan mode when collaboration modes are enabled"),
        ("voice", "start, stop or configure voice in supported conversations"),
        ("goal", "set or inspect a long-running goal when goals are enabled"),
        ("agents", "open the agent command center"),
        ("dot", "open your Dot conversation when Dot is enabled"),
        ("side", "start a side conversation"),
        ("btw", "start a side conversation"),
        ("copy", "copy all or part of the last response"),
        ("export", "export this conversation as Markdown"),
        ("raw", "toggle raw scrollback for easier text selection"),
        ("tui", "set the TUI mode for the next launch"),
        ("diff", "show Git changes, including untracked files"),
        ("mention", "reference a file in your message"),
        ("status", "inspect session settings and token usage"),
        ("daemon", "manage the local background server"),
        ("rc", "configure remote control of the local server"),
        ("warnings", "inspect saved warnings and diagnostics"),
        ("cd", "change the working directory"),
        ("pwd", "show the working directory"),
        ("usage", "view usage and limit resets with a ChatGPT account"),
        ("debug-config", "inspect configuration layers and requirements"),
        ("title", "choose the fields shown in the terminal title"),
        ("statusline", "choose the fields shown in the status line"),
        ("theme", "select a syntax highlighting theme"),
        ("pets", "choose or hide a terminal pet when pets are enabled"),
        ("mcp", "list MCP tools or sign in to an MCP server"),
        ("apps", "manage apps when connectors are enabled"),
        ("plugins", "browse plugins when the plugins feature is enabled"),
        ("logout", "sign out of Codex"),
        ("quit", "exit Codex"),
        ("exit", "exit Codex"),
        ("feedback", "send diagnostic logs or save them as a ZIP"),
        ("ps", "list background terminals"),
        ("stop", "stop all background terminals"),
        ("clear", "clear the terminal and start a new conversation"),
        ("subagents", "switch between subagents in this conversation")
    ]

    static let aliases: [String: String] = [
        "remote": "rc",
        "cwd": "pwd",
        "pet": "pets",
        "clean": "stop"
    ]

    struct ParsedCommand: Equatable {
        let name: String
        let arguments: String
        let normalizedName: String
        let isKnown: Bool
    }

    static func parse(_ text: String) -> ParsedCommand? {
        let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard value.first == "/" else { return nil }
        let body = value.dropFirst()
        let name = String(body.prefix { !$0.isWhitespace }).lowercased()
        let normalized = aliases[name] ?? name
        let remainder = body.dropFirst(name.count)
        return ParsedCommand(name: name, arguments: remainder.trimmingCharacters(in: .whitespacesAndNewlines),
                             normalizedName: normalized, isKnown: commands.contains(where: { $0.name == normalized }))
    }

    // These commands accept direct input but the TUI omits them from the popup.
    static let hidden: Set<String> = ["apps", "debug-config"]

    static let supportsInlineArguments: Set<String> = [
        "review", "model", "permissions", "title", "statusline", "rename", "new", "clear",
        "fork", "plan", "goal", "voice", "ide", "keymap", "mcp", "export", "raw", "cd",
        "pwd", "usage", "pets", "side", "btw", "resume", "rc"
    ]
}
