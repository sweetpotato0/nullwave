import AppKit
import SwiftUI

struct SkillMention: Equatable {
    let name: String
    let range: NSRange

    /// Cocoa selection offsets are UTF-16 indices. Convert once and scan whole Characters.
    static func atCaret(in text: String, selection: NSRange) -> SkillMention? {
        guard selection.length == 0, let cursor = Range(selection, in: text)?.lowerBound else { return nil }
        var start = cursor
        while start > text.startIndex {
            let previous = text.index(before: start)
            guard isNameCharacter(text[previous]) else { break }
            start = previous
        }
        guard start > text.startIndex else { return nil }
        let dollar = text.index(before: start)
        guard text[dollar] == "$", mayStart(in: text, at: dollar) else { return nil }
        // Replace the whole name if the user moved back into an already typed mention.
        var end = cursor
        while end < text.endIndex && isNameCharacter(text[end]) { end = text.index(after: end) }
        return SkillMention(name: String(text[start..<cursor]), range: NSRange(dollar..<end, in: text))
    }

    private static func isNameCharacter(_ character: Character) -> Bool {
        character.isLetter || character.isNumber || "-_.:".contains(character)
    }

    private static func mayStart(in text: String, at dollar: String.Index) -> Bool {
        guard dollar > text.startIndex else { return true }
        let previous = text[text.index(before: dollar)]
        return previous.isWhitespace || "([{（【，,;；:：、".contains(previous)
    }

    static func referencedSkills(in text: String, chosen: [String: InlineSkill]) -> [InlineSkill] {
        var result: [InlineSkill] = []
        var used = Set<String>()
        var index = text.startIndex
        while index < text.endIndex {
            let dollar = index
            index = text.index(after: index)
            guard text[dollar] == "$", mayStart(in: text, at: dollar) else { continue }
            let start = index
            while index < text.endIndex && isNameCharacter(text[index]) { index = text.index(after: index) }
            var name = String(text[start..<index])
            if chosen[name] == nil { name = name.trimmingCharacters(in: CharacterSet(charactersIn: ".:")) }
            if let skill = chosen[name], used.insert(skill.path).inserted { result.append(skill) }
        }
        return result
    }
}

struct OneWorkingLine: View {
    @OneTypographyPreference private var typography
    let started: Date
    let pointSize: CGFloat
    var operation: String? = nil

    static func seconds(from started: Date, to date: Date) -> Int {
        max(0, Int(date.timeIntervalSince(started)))
    }

    var body: some View {
        TimelineView(.periodic(from: started, by: 1)) { context in
            let seconds = Self.seconds(from: started, to: context.date)
            VStack(alignment: .leading, spacing: max(2, typography.lineSpacing(size: pointSize))) {
                HStack(spacing: pointSize * 0.65) {
                    SessionStatusMark(phase: .running, tint: TerminalInk.cyan, dotSize: 5)
                    (Text(verbatim: operation ?? "Working") + Text(" (\(seconds)s • ") + Text("esc").bold().foregroundColor(Color(red: 0.82, green: 0.84, blue: 0.94)) + Text(" to interrupt)"))
                        .lineLimit(2).truncationMode(.middle)
                }
                if seconds >= 30 {
                    (Text("└ ") + Text("Tip:").bold().foregroundColor(Color(red: 0.94, green: 0.55, blue: 0.71))
                     + Text(" Type ") + Text("$").foregroundColor(Color(red: 0.66, green: 0.86, blue: 0.65))
                     + Text(" to mention a skill inline."))
                        .padding(.leading, pointSize)
                }
            }.font(typography.font(size: pointSize)).lineSpacing(typography.lineSpacing(size: pointSize)).foregroundColor(Color(red: 0.51, green: 0.53, blue: 0.62))
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 3).padding(.vertical, pointSize * 0.75)
        }
    }
}

@MainActor
final class TerminalSkillCompletion: ObservableObject {
    @Published private(set) var mention: ComposerToken?
    @Published private(set) var matches: [ComposerRow] = []
    @Published private(set) var selected = 0
    @Published private(set) var filter = 0
    @Published private(set) var menu: String?
    @Published private(set) var loading = false
    @Published var notice: String?
    @Published var vimNormal = false
    @Published var feedbackOpen = false
    private weak var editor: NSTextView?
    private var skills: [ComposerRow]?, plugins: [ComposerRow]?, files: [ComposerRow] = [], tasks: [ComposerRow] = []
    private var skillRequest = false, pluginRequest = false
    private var lifetime = UUID(), fileRevision = UUID(), menuRevision = UUID()
    private let fuzzyID = UUID().uuidString
    private var delayedFileSearch: Task<Void, Never>?
    private var dismissed: ComposerToken?
    private var menuDraftSnapshot: String?
    private var userMovedSelection = false
    private var commandModel: String?
    private var commandServiceTier: String?
    private var modelRecords: [String: [[String: Any]]] = [:]
    private var modelRequests = Set<String>()
    private var experimentalFeatureOverrides: [String: Bool] = [:]
    private var experimentalFeatureProjectPath: String?
    private var mcpServersByRowID: [String: [String: Any]] = [:]
    private var activeMcpOAuthServer: String?
    private var activeMcpOAuthThreadID: String?
    private var activeMcpOAuthLoginID: String?
    var openMcpAuthorizationURL: (URL) -> Bool = { NSWorkspace.shared.open($0) }

    func update(editor: NSTextView, session: Session) {
        self.editor = editor
        if menu != nil, menuDraftSnapshot == editor.string { return }
        if menu != nil { menu = nil; menuDraftSnapshot = nil }
        guard !editor.hasMarkedText(), editor.isEditable, let token = ComposerToken.atCaret(editor.string, editor.selectedRange()) else {
            if mention != nil { dismiss() }; dismissed = nil; return
        }
        guard token != dismissed, token != mention else { return }
        let previous = mention?.kind
        mention = token; menu = nil; menuRevision = UUID(); selected = 0; userMovedSelection = false; notice = nil
        if previous != token.kind { filter = 0 }
        if token.kind == .command {
            commandModel = session.model
            commandServiceTier = session.serviceTier
        }
        if token.kind == .mention {
            let revision = UUID(); fileRevision = revision; files = []
            delayedFileSearch?.cancel()
            delayedFileSearch = Task { [weak self] in
                if !token.query.isEmpty { try? await Task.sleep(nanoseconds: 85_000_000) }
                guard let self, !Task.isCancelled, self.fileRevision == revision else { return }
                ComposerCatalog.files(session, query: token.query, token: fuzzyID) { [weak self] rows in
                    guard let self, self.fileRevision == revision else { return }; self.files = rows; self.refresh()
                }
            }
        }
        refresh()
        if token.kind == .command { loadServiceTierCommands(session) }
        let version = lifetime
        if token.kind != .command, skills == nil, !skillRequest {
            skillRequest = true; loading = true
            session.loadSkills { [weak self] list in
                guard let self, self.lifetime == version else { return }
                self.skills = ComposerCatalog.skills(list); self.skillRequest = false; self.refresh()
            }
        }
        if token.kind == .mention, !pluginRequest {
            pluginRequest = true
            ComposerCatalog.tasks(session) { [weak self] rows in
                guard let self, self.lifetime == version else { return }; self.tasks = rows; self.refresh()
            }
            ComposerCatalog.plugins(session) { [weak self] rows in
                guard let self, self.lifetime == version else { return }; self.plugins = rows; self.refresh()
            }
        }
    }

    private func refresh() {
        guard let mention, menu == nil else { return }
        let previous = userMovedSelection && matches.indices.contains(selected) ? matches[selected].id : nil
        switch mention.kind {
        case .command:
            let serviceTierCommands = commandModel.flatMap { modelRecords[$0] }.map {
                ComposerCatalog.serviceTierCommands($0, currentModel: commandModel, currentTier: commandServiceTier)
            } ?? []
            let commands = ComposerCatalog.commands + serviceTierCommands
            var seen = Set<String>()
            matches = ComposerCatalog.ranked(commands, mention.query).filter { seen.insert($0.id).inserted }
            loading = commandModel.map(modelRequests.contains) ?? false
        case .skill: matches = ComposerCatalog.ranked(skills ?? [], mention.query); loading = skillRequest
        case .mention:
            let resources = ComposerCatalog.ranked(plugins ?? [], mention.query)
            let items = filter == 1 ? files : filter == 2 ? resources : resources + files + ComposerCatalog.ranked((skills ?? []) + tasks, mention.query)
            var seen = Set<String>(); matches = items.filter { seen.insert($0.id).inserted }; loading = plugins == nil && files.isEmpty
        }
        selected = previous.flatMap { id in matches.firstIndex { $0.id == id } } ?? min(selected, max(0, matches.count - 1))
    }

    private func loadServiceTierCommands(_ session: Session) {
        guard let model = session.model else { return }
        if modelRecords[model] != nil { refresh(); return }
        guard modelRequests.insert(model).inserted else { return }
        session.composerRequest("model/list", ["limit": 100]) { [weak self] result, _ in
            guard let self else { return }
            self.modelRequests.remove(model)
            guard session.model == model else { return }
            self.modelRecords[model] = result?["data"] as? [[String: Any]] ?? []
            if self.commandModel == model { self.refresh() }
        }
    }
    func selectFilter(_ index: Int) { filter = (index + 3) % 3; selected = 0; userMovedSelection = false; refresh() }
    func dismiss() {
        dismissed = mention; mention = nil; menu = nil; menuDraftSnapshot = nil
        menuRevision = UUID(); delayedFileSearch?.cancel(); matches = []; loading = false
    }
    func invalidate() { dismiss(); lifetime = UUID(); skills = nil; plugins = nil; skillRequest = false; pluginRequest = false; editor = nil }

    func key(_ code: UInt16, session: Session) -> Bool {
        guard mention != nil else { return false }
        if code == 53 { dismiss(); return true }
        if menu == nil, mention?.kind == .mention, code == 123 || code == 124 { selectFilter(filter + (code == 123 ? -1 : 1)); return true }
        if code == 49, menu == "/experimental" {
            guard !loading, matches.indices.contains(selected), case .feature = matches[selected].action else { return true }
            choose(matches[selected], session: session)
            return true
        }
        guard !matches.isEmpty else { return [36, 48, 76].contains(code) }
        switch code {
        case 125: userMovedSelection = true; selected = (selected + 1) % matches.count
        case 126: userMovedSelection = true; selected = (selected + matches.count - 1) % matches.count
        case 36, 48, 76: choose(matches[selected], session: session)
        default: return false
        }
        return true
    }

    private func replace(_ text: String) {
        guard let editor, let mention else { return }
        dismiss(); editor.insertText(text, replacementRange: mention.range); editor.window?.makeFirstResponder(editor)
    }
    func submitCommand(_ text: String, session: Session) -> Bool {
        guard let command = CodexTUICommandCatalog.parse(text), let editor else { return false }
        editor.setSelectedRange(NSRange(location: (editor.string as NSString).length, length: 0))
        dismissed = nil
        update(editor: editor, session: session)

        if command.normalizedName == "mcp" {
            loadMcpServers(session, filter: command.arguments)
            return true
        }
        if !command.isKnown || !command.arguments.isEmpty {
            openCodexTUI(text, session: session)
            return true
        }
        let entry = matches.first { $0.name.caseInsensitiveCompare("/" + command.normalizedName) == .orderedSame }
        if let entry {
            choose(entry, session: session)
        } else {
            openCodexTUI(text, session: session)
        }
        return true
    }

    private func openCodexTUI(_ command: String, session: Session) {
        guard let editor else { return }
        guard let openCodexTUI = session.onOpenCodexTUI else {
            notice = "此工作台视图暂时无法切换到 Codex CLI。"
            return
        }
        editor.insertText("", replacementRange: NSRange(location: 0, length: (editor.string as NSString).length))
        editor.window?.makeFirstResponder(editor)
        openCodexTUI(command)
    }
    func choose(_ row: ComposerRow, session: Session) {
        guard let editor, editor.isEditable, !editor.hasMarkedText() else { return }
        if menu != nil {
            guard menuDraftSnapshot == editor.string, matches.contains(where: { $0.id == row.id }) else { return }
        } else {
            guard let mention, ComposerToken.atCaret(editor.string, editor.selectedRange()) == mention else { return }
        }
        switch row.action {
        case .task(let reference): replace(reference + " ")
        case .file(let path): replace(ComposerFileReference.text(path) + " ")
        case .skill(let skill): session.draftSkillSelections[skill.name] = skill; replace("$" + skill.name + " ")
        case .plugin(let reference):
            let token = ComposerFileReference.text(row.name); session.draftAppSelections[token] = reference; replace(token + " ")
        case .command(let name): run(name, session: session)
        case .model(let id, let efforts, let currentEffort, let canChangeDefault):
            if efforts.isEmpty {
                set(["model": id], session: session)
            } else {
                choices("Reasoning effort · " + row.name,
                        ComposerCatalog.reasoningEffortChoices(model: id, efforts: efforts,
                                                               currentEffort: currentEffort,
                                                               canChangeDefault: canChangeDefault))
            }
        case .modelMoreReasoning(let id, let efforts, let currentEffort, let canChangeDefault):
            choices("More reasoning",
                    ComposerCatalog.advancedReasoningEffortChoices(model: id, efforts: efforts,
                                                                  currentEffort: currentEffort,
                                                                  canChangeDefault: canChangeDefault))
        case .modelEffort(let id, let effort, let canChangeDefault):
            chooseModelScope(model: id, effort: effort, canChangeDefault: canChangeDefault, session: session)
        case .modelScope(let id, let effort, let scope):
            applyModelSelection(model: id, effort: effort, scope: scope, session: session)
        case .deleteCurrentThread(let threadID):
            replace("")
            session.deleteCurrentThread { [weak self] error in
                if error == nil {
                    NotificationCenter.default.post(name: Notification.Name("local.codexworkbench.deleteThread"), object: threadID)
                }
                self?.notice = error ?? "会话已删除"
            }
        case .settings(let params): set(params, session: session)
        case .feature(let name, let value):
            if menu == "/experimental" {
                guard !loading else { return }
                synchronizeExperimentalFeatureOverrides(for: session)
                loading = true
                let menuTitle = menu ?? "/experimental"
                let requestRevision = UUID()
                menuRevision = requestRevision
                var params: [String: Any] = ["limit": 100]
                if let threadID = session.threadID { params["threadId"] = threadID }
                let previousEnabled = experimentalFeatureOverrides[name] ?? !value
                updateExperimentalFeatureRow(name, enabled: value)
                session.composerRequest("experimentalFeature/enablement/set", ["enablement": [name: value]]) { [weak self] response, problem in
                    guard let self else { return }
                    if problem == nil {
                        let updated = response?["enablement"] as? [String: Bool] ?? [:]
                        let enabled = updated[name] ?? value
                        self.experimentalFeatureOverrides[name] = enabled
                        self.updateExperimentalFeatureRow(name, enabled: enabled)
                    } else {
                        self.updateExperimentalFeatureRow(name, enabled: previousEnabled)
                    }
                    guard self.menu == menuTitle, self.menuRevision == requestRevision else { return }
                    ComposerCatalog.pages(session, "experimentalFeature/list", params) { records, error in
                        guard self.menu == menuTitle, self.menuRevision == requestRevision else { return }
                        let selectedID = self.matches.indices.contains(self.selected) ? self.matches[self.selected].id : nil
                        if error == nil {
                            let rows = self.experimentalFeatureRows(records)
                            self.matches = rows
                            self.selected = selectedID.flatMap { id in rows.firstIndex { $0.id == id } }
                                ?? min(self.selected, max(0, rows.count - 1))
                        }
                        self.loading = false
                        self.notice = problem ?? error ?? (name + (value ? " · enabled" : " · disabled"))
                    }
                }
            } else {
                replace("")
                session.composerRequest("experimentalFeature/enablement/set", ["enablement": [name: value]]) { [weak self] _, problem in
                    self?.notice = problem ?? (name + (value ? " · enabled" : " · disabled"))
                }
            }
        case .preset(let text): replace(text)
        case .savePreset: savePreset()
        case .ideFiles: includeFiles(session)
        case .ideSelection:
            guard let value = NSPasteboard.general.string(forType: .string), !value.isEmpty else { notice = "剪贴板中没有文本选区"; return }
            replace(value)
        case .keymap(let commandReturn):
            UserDefaults.standard.set(commandReturn, forKey: "oneComposerCommandReturn"); replace(""); notice = commandReturn ? "⌘Return 发送 · Return 换行" : "Return 发送 · Shift-Return 换行"
        case .detail:
            if row.id == "mcp-back" {
                loadMcpServers(session)
            } else if row.id == "mcp-refresh" {
                loadMcpServers(session)
            } else if row.id.hasPrefix("mcp-login:"),
                      let server = mcpServersByRowID[String(row.id.dropFirst("mcp-login:".count))] {
                beginMcpOAuthLogin(server, session: session)
            } else if menu == "/mcp", let server = mcpServersByRowID[row.id] {
                if server["authStatus"] as? String == "notLoggedIn"
                    || server["runtimeStatus"] as? String == "authenticationRequired" {
                    beginMcpOAuthLogin(server, session: session)
                } else {
                    showMcpServer(server, rowID: row.id)
                }
            } else if menu?.hasPrefix("/mcp") == true {
                notice = row.detail
            } else {
                replace(""); notice = row.detail
            }
        }
    }

    private func loadMcpServers(_ session: Session, filter: String = "", completionNotice: String? = nil) {
        choices("/mcp", [])
        loading = true
        let revision = UUID()
        menuRevision = revision
        var params: [String: Any] = ["limit": 100, "detail": "toolsAndAuthOnly"]
        if let threadID = session.threadID { params["threadId"] = threadID }
        ComposerCatalog.pages(session, "mcpServerStatus/list", params) { [weak self] records, error in
            guard let self, self.menu == "/mcp", self.menuRevision == revision else { return }
            self.mcpServersByRowID = [:]
            var rows = records.enumerated().compactMap { index, server -> ComposerRow? in
                guard let name = server["name"] as? String else { return nil }
                let rowID = "mcp-server:\(index)"
                self.mcpServersByRowID[rowID] = server
                let auth = Self.mcpAuthLabel(server["authStatus"] as? String)
                let runtime = Self.mcpRuntimeLabel(server["runtimeStatus"] as? String)
                let toolCount = (server["tools"] as? [String: Any])?.count ?? 0
                let resourceCount = (server["resources"] as? [[String: Any]])?.count ?? 0
                let detail = ([runtime, auth, "\(toolCount) 个工具", resourceCount > 0 ? "\(resourceCount) 个资源" : nil]
                    .compactMap { $0 }).joined(separator: " · ")
                let info = server["serverInfo"] as? [String: Any]
                let title = info?["title"] as? String ?? name
                let description = info?["description"] as? String
                return ComposerRow(title, [detail, description].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · "),
                                   .detail, id: rowID)
            }
            rows = ComposerCatalog.ranked(rows, filter)
            if rows.isEmpty {
                let message = records.isEmpty ? "当前没有配置 MCP 服务" : "没有匹配的 MCP 服务"
                rows = [ComposerRow(message, "", .detail, id: "mcp-empty")]
            }
            rows.append(ComposerRow("刷新 MCP 服务", "重新读取当前会话的工具和登录状态", .detail, id: "mcp-refresh"))
            self.matches = rows
            self.selected = min(self.selected, max(0, rows.count - 1))
            self.loading = false
            self.notice = error ?? completionNotice
        }
    }

    private func showMcpServer(_ server: [String: Any], rowID: String) {
        let name = server["name"] as? String ?? "MCP"
        var rows = [ComposerRow("所有 MCP 服务", "返回服务器列表", .detail, id: "mcp-back")]
        if ["oAuth", "notLoggedIn"].contains(server["authStatus"] as? String ?? "") {
            rows.append(ComposerRow("重新登录", "在浏览器中完成此服务器的授权", .detail, id: "mcp-login:" + rowID))
        }
        let tools = server["tools"] as? [String: Any] ?? [:]
        rows.append(contentsOf: tools.keys.sorted { $0.localizedStandardCompare($1) == .orderedAscending }.map { toolName in
            let tool = tools[toolName] as? [String: Any]
            let description = tool?["description"] as? String ?? ""
            return ComposerRow(toolName, description, .detail, id: "mcp-tool:\(rowID):\(toolName)")
        })
        if let error = server["toolsError"] as? String, !error.isEmpty {
            rows.append(ComposerRow("工具读取失败", error, .detail, id: "mcp-tools-error:" + rowID))
        }
        if tools.isEmpty && rows.count == 1 {
            rows.append(ComposerRow("没有可用工具", "服务器未返回工具列表", .detail, id: "mcp-empty-tools:" + rowID))
        }
        choices("/mcp · " + name, rows)
        notice = nil
    }

    private func beginMcpOAuthLogin(_ server: [String: Any], session: Session) {
        guard let name = server["name"] as? String else { return }
        let threadID = session.threadID
        var params: [String: Any] = ["name": name]
        if let threadID { params["threadId"] = threadID }
        if let environmentID = server["environmentId"] as? String { params["environmentId"] = environmentID }
        activeMcpOAuthServer = name
        activeMcpOAuthThreadID = threadID
        activeMcpOAuthLoginID = nil
        session.mcpOAuthLoginDidComplete = { [weak self, weak session] completedName, completedThreadID, loginID, success, error in
            guard let self, let session,
                  self.activeMcpOAuthServer == completedName,
                  self.activeMcpOAuthThreadID == nil || completedThreadID == nil
                    || self.activeMcpOAuthThreadID == completedThreadID,
                  self.activeMcpOAuthLoginID == nil || loginID == nil || self.activeMcpOAuthLoginID == loginID else { return }
            self.activeMcpOAuthServer = nil
            self.activeMcpOAuthThreadID = nil
            self.activeMcpOAuthLoginID = nil
            let result = success ? "\(completedName) 已完成登录" : "\(completedName) 登录失败：\(error ?? "请重试")"
            if self.menu?.hasPrefix("/mcp") == true {
                self.loadMcpServers(session, completionNotice: result)
            } else {
                self.notice = result
            }
        }
        session.composerRequest("mcpServer/oauth/login", params) { [weak self] response, problem in
            guard let self else { return }
            if let problem {
                self.activeMcpOAuthServer = nil
                self.activeMcpOAuthThreadID = nil
                self.activeMcpOAuthLoginID = nil
                self.notice = "无法启动 MCP 登录：" + problem
                return
            }
            guard let value = response?["authorizationUrl"] as? String,
                  let url = URL(string: value), let scheme = url.scheme?.lowercased(),
                  ["https", "http"].contains(scheme), url.host != nil else {
                self.notice = "Codex 未返回有效的 MCP 授权地址。"
                return
            }
            self.activeMcpOAuthLoginID = response?["loginId"] as? String
            guard self.openMcpAuthorizationURL(url) else {
                self.notice = "无法打开 MCP 授权页面：" + (url.host ?? name)
                return
            }
            self.notice = "已打开 \(name) 的登录页面，完成授权后状态会自动更新。"
        }
    }

    private static func mcpAuthLabel(_ value: String?) -> String {
        switch value {
        case "oAuth": return "OAuth 已授权"
        case "bearerToken": return "令牌认证"
        case "notLoggedIn": return "未登录"
        case "unsupported": return "不支持登录"
        default: return "身份状态未知"
        }
    }

    private static func mcpRuntimeLabel(_ value: String?) -> String? {
        switch value {
        case "starting": return "启动中"
        case "connected": return "已连接"
        case "authenticationRequired": return "需要登录"
        case "failed": return "连接失败"
        case "cancelled": return "已取消"
        case "disabled": return "已停用"
        case "notStarted": return "尚未启动"
        default: return nil
        }
    }
    private func chooseModelScope(model: String, effort: String, canChangeDefault: Bool, session: Session) {
        guard canChangeDefault else {
            applyModelSelection(model: model, effort: effort, scope: .session, session: session)
            return
        }
        let isPlanMode = session.collaborationMode?["mode"] as? String == "plan" && session.model == model
        if isPlanMode {
            choices("Choose where to apply " + effort + " reasoning", [
                ComposerRow("仅应用到 Plan 模式", "更新当前 Plan 模式并保存 Plan 档位", .modelScope(model, effort, .plan), id: "model-scope:plan"),
                ComposerRow("应用到所有模式和 Plan", "更新当前会话、全局默认和 Plan 档位", .modelScope(model, effort, .allModesAndPlan), id: "model-scope:all"),
                ComposerRow("仅当前会话", "不更改全局默认", .modelScope(model, effort, .session), id: "model-scope:session")
            ])
        } else {
            choices("Apply reasoning change", [
                ComposerRow("默认模型和档位", "应用到当前会话并更新全局默认", .modelScope(model, effort, .defaults), id: "model-scope:defaults"),
                ComposerRow("仅当前会话", "不更改全局默认", .modelScope(model, effort, .session), id: "model-scope:session")
            ])
        }
    }

    private func applyModelSelection(model: String, effort: String, scope: ComposerModelScope, session: Session) {
        var settings: [String: Any] = ["model": model, "effort": effort]
        if scope == .plan || scope == .allModesAndPlan {
            var collaborationMode = session.collaborationMode ?? [:]
            collaborationMode["mode"] = "plan"
            var modeSettings = collaborationMode["settings"] as? [String: Any] ?? [:]
            modeSettings["model"] = model
            modeSettings["reasoning_effort"] = effort
            collaborationMode["settings"] = modeSettings
            settings["collaborationMode"] = collaborationMode
        }
        replace("")
        session.updateComposerSettings(settings) { [weak self] error in
            guard let self else { return }
            if let error { self.notice = error; return }
            switch scope {
            case .session:
                self.notice = "已更新当前会话的模型和推理档位"
            case .defaults:
                session.updateGlobalModelDefaults(model, effort: effort) { problem in
                    self.notice = problem.map { "当前会话已更新，全局默认保存失败：" + $0 }
                        ?? "已更新当前会话和全局模型默认设置"
                }
            case .plan:
                session.updateGlobalPlanEffort(effort) { problem in
                    self.notice = problem.map { "当前会话已更新，Plan 档位保存失败：" + $0 }
                        ?? "已更新 Plan 模式推理档位"
                }
            case .allModesAndPlan:
                session.updateGlobalModelDefaults(model, effort: effort, planEffort: effort) { problem in
                    self.notice = problem.map { "当前会话已更新，全局和 Plan 默认保存失败：" + $0 }
                        ?? "已更新当前会话、全局默认和 Plan 档位"
                }
            }
        }
    }

    private func choices(_ title: String, _ items: [ComposerRow]) {
        menu = title
        menuDraftSnapshot = editor?.string
        matches = items
        selected = 0
        loading = false
    }

    private func experimentalFeatureRows(_ records: [[String: Any]]) -> [ComposerRow] {
        records.compactMap { item in
            guard let id = item["name"] as? String, let enabled = item["enabled"] as? Bool,
                  item["stage"] as? String == "beta" else { return nil }
            let currentValue = experimentalFeatureOverrides[id] ?? enabled
            return ComposerRow((currentValue ? "[x] " : "[ ] ") + (item["displayName"] as? String ?? id),
                               item["description"] as? String ?? id, .feature(id, !currentValue), id: id)
        }
    }

    private func synchronizeExperimentalFeatureOverrides(for session: Session) {
        let projectPath = session.projectURL?.path
        if experimentalFeatureProjectPath != projectPath {
            experimentalFeatureProjectPath = projectPath
            experimentalFeatureOverrides.removeAll()
        }
    }

    private func updateExperimentalFeatureRow(_ feature: String, enabled: Bool) {
        guard let index = matches.firstIndex(where: { $0.id == feature }) else { return }
        let currentName = matches[index].name
        let displayName = currentName.hasPrefix("[x] ") || currentName.hasPrefix("[ ] ")
            ? String(currentName.dropFirst(4)) : currentName
        matches[index] = ComposerRow((enabled ? "[x] " : "[ ] ") + displayName, matches[index].detail,
                                     .feature(feature, !enabled), id: feature)
    }

    private func set(_ values: [String: Any], session: Session) {
        var params = values
        if var collaborationMode = params["collaborationMode"] as? [String: Any] {
            var settings = collaborationMode["settings"] as? [String: Any] ?? [:]
            if settings["model"] == nil {
                guard let model = session.model else {
                    notice = "Codex 尚未返回当前模型，暂时无法切换协作模式。"
                    return
                }
                settings["model"] = model
            }
            if settings["reasoning_effort"] == nil, let effort = session.effort {
                settings["reasoning_effort"] = effort
            }
            collaborationMode["settings"] = settings
            params["collaborationMode"] = collaborationMode
        }
        replace("")
        session.updateComposerSettings(params) { [weak self] error in
            self?.notice = error ?? "已更新当前会话设置"
        }
    }
    private func run(_ name: String, session: Session) {
        let revision = UUID(); menuRevision = revision
        func list(_ method: String, params: [String: Any] = [:], rows: @escaping ([[String: Any]]) -> [ComposerRow]) {
            choices("/" + name, []); loading = true
            ComposerCatalog.pages(session, method, params) { [weak self] records, error in
                guard let self, self.menuRevision == revision else { return }
                self.choices("/" + name, rows(records)); self.notice = error
            }
        }
        switch name {
        case "model":
            choices("/model", [])
            loading = true
            session.composerRequest("modelProvider/list", [:]) { [weak self] providers, providerError in
                guard let self, self.menuRevision == revision else { return }
                let defaultProviderID = providers?["defaultProviderId"] as? String
                let canChangeDefault = providers?["canChangeDefault"] as? Bool == true
                    && session.modelProviderID != nil
                    && session.modelProviderID == defaultProviderID
                var params: [String: Any] = ["limit": 100]
                if let providerID = session.modelProviderID { params["modelProvider"] = providerID }
                ComposerCatalog.pages(session, "model/list", params) { [weak self] records, modelError in
                    guard let self, self.menuRevision == revision else { return }
                    self.choices("/model", ComposerCatalog.models(records, currentModel: session.model,
                                                                      currentEffort: session.effort,
                                                                      canChangeDefault: canChangeDefault))
                    self.notice = modelError ?? providerError.map {
                        "无法确认默认模型提供方，仅显示当前会话范围：" + $0
                    }
                }
            }
        case "plan":
            list("collaborationMode/list", params: [:]) { records in
                let current = session.collaborationMode?["mode"] as? String ?? "default"
                let rows = records.compactMap { item -> ComposerRow? in
                    guard let mode = item["mode"] as? String ?? item["id"] as? String else { return nil }
                    let title = item["name"] as? String ?? (mode == "plan" ? "Plan" : "Default")
                    let description = item["description"] as? String ?? ""
                    let detail = mode == current ? (["当前模式", description].filter { !$0.isEmpty }.joined(separator: " · ")) : description
                    return ComposerRow(title, detail, .settings(["collaborationMode": ["mode": mode]]), id: "collaboration-mode:" + mode)
                }
                if rows.isEmpty {
                    return [ComposerRow("Default", current == "default" ? "当前模式" : "", .settings(["collaborationMode": ["mode": "default"]]), id: "collaboration-mode:default"),
                            ComposerRow("Plan", current == "plan" ? "当前模式" : "", .settings(["collaborationMode": ["mode": "plan"]]), id: "collaboration-mode:plan")]
                }
                return rows
            }
        case "permissions": list("permissionProfile/list", params: ["cwd": session.projectURL?.path ?? "", "limit": 100]) { records in
            records.compactMap { item in
                guard let id = item["id"] as? String, item["allowed"] as? Bool != false else { return nil }
                let description = item["description"] as? String ?? ""
                let detail = id == session.permissions
                    ? (["当前权限配置", description].filter { !$0.isEmpty }.joined(separator: " · "))
                    : description
                return ComposerRow(id, detail, .settings(["permissions": id]))
            }
        }
        case "mcp": loadMcpServers(session)
        case "experimental":
            var params: [String: Any] = ["limit": 100]; if let id = session.threadID { params["threadId"] = id }
            synchronizeExperimentalFeatureOverrides(for: session)
            list("experimentalFeature/list", params: params) { self.experimentalFeatureRows($0) }
        case "presets": choices("/presets", ComposerCatalog.presets())
        case "ide":
            let current = ComposerCatalog.currentFile(in: session.projectURL).map { [ComposerRow("Current file", $0, .file($0))] } ?? []
            choices("/ide", current + [ComposerRow("Project files…", "选择项目文件并引用到输入框", .ideFiles), ComposerRow("Clipboard selection", "插入从 IDE 复制的选区", .ideSelection)])
        case "keymap": choices("/keymap", [ComposerRow("Return", "发送 · Shift-Return 换行", .keymap(false)), ComposerRow("⌘Return", "发送 · Return 换行", .keymap(true))])
        case "vim":
            let next = !UserDefaults.standard.bool(forKey: "oneComposerVim"); UserDefaults.standard.set(next, forKey: "oneComposerVim"); replace(""); vimNormal = false; notice = next ? "Vim INSERT · Esc 切换 NORMAL" : "Vim mode off"
        case "new", "diff": replace(""); NotificationCenter.default.post(name: Notification.Name("local.codexworkbench.performAction"), object: name == "new" ? "new" : "files")
        case "review": guard session.canSend else { notice = "当前会话正在运行"; return }; replace(""); session.startReviewOfWorkingTree()
        case "compact": guard let id = session.threadID, session.canSend else { notice = "当前会话正在运行"; return }; replace(""); session.composerRequest("thread/compact/start", ["threadId": id]) { [weak self] _, error in self?.notice = error ?? "开始压缩会话上下文" }
        case "archive":
            guard let threadID = session.threadID else { notice = "当前会话尚未保存"; return }
            session.archiveCurrentThread { [weak self] error in
                if error == nil {
                    NotificationCenter.default.post(name: Notification.Name("local.codexworkbench.archiveThread"), object: threadID)
                }
                self?.notice = error ?? "会话已归档"
            }
            replace("")
        case "delete":
            guard let threadID = session.threadID else { notice = "当前会话尚未保存"; return }
            choices("删除当前会话？", [
                ComposerRow("永久删除会话", "此操作无法撤销", .deleteCurrentThread(threadID), id: "delete-current-thread"),
                ComposerRow("取消", "保留当前会话", .detail, id: "cancel-delete-current-thread")
            ])
        case "pwd":
            replace(""); notice = session.workingDirectory?.path ?? session.projectURL?.path ?? "当前项目目录未知"
        case "usage":
            replace(""); NotificationCenter.default.post(name: Notification.Name("local.codexworkbench.performAction"), object: "dashboard")
        case "stop":
            replace("")
            guard let threadID = session.threadID else { notice = "当前会话尚未保存"; return }
            session.composerRequest("thread/backgroundTerminals/clean", ["threadId": threadID]) { [weak self] _, error in
                self?.notice = error ?? "已停止后台终端"
            }
        case "ps":
            guard let threadID = session.threadID else { replace(""); notice = "当前会话尚未保存"; return }
            session.composerRequest("thread/backgroundTerminals/list", ["threadId": threadID, "limit": 100]) { [weak self] response, error in
                guard let self else { return }
                let records = response?["data"] as? [[String: Any]] ?? []
                let rows = records.map { item in
                    ComposerRow(item["command"] as? String ?? "Background terminal",
                                item["cwd"] as? String ?? "",
                                .detail, id: item["processId"] as? String ?? UUID().uuidString)
                }
                self.choices("/ps", rows.isEmpty ? [ComposerRow("No background terminals", "", .detail)] : rows)
                self.notice = error
            }
        case "feedback": replace(""); feedbackOpen = true
        case "status": replace(""); notice = [session.model, session.effort, session.threadID].compactMap { $0 }.joined(separator: " · ")
        default:
            openCodexTUI("/" + name, session: session)
        }
    }
    private func savePreset() {
        guard let window = editor?.window else { return }
        let alert = NSAlert(); alert.messageText = "保存提示词预设"; alert.addButton(withTitle: "保存"); alert.addButton(withTitle: "取消")
        let name = NSTextField(), body = NSTextView(); name.placeholderString = "预设名称"; body.isRichText = false; body.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        let scroll = NSScrollView(); scroll.hasVerticalScroller = true; scroll.documentView = body; body.isVerticallyResizable = true; body.textContainer?.widthTracksTextView = true
        let form = NSView(frame: NSRect(x: 0, y: 0, width: 360, height: 150)); name.frame = NSRect(x: 0, y: 122, width: 360, height: 24); scroll.frame = NSRect(x: 0, y: 0, width: 360, height: 115); body.frame = scroll.bounds; form.addSubview(name); form.addSubview(scroll); alert.accessoryView = form
        alert.beginSheetModal(for: window) { [weak self] result in
            guard result == .alertFirstButtonReturn, let self else { return }
            let title = name.stringValue.trimmingCharacters(in: .whitespacesAndNewlines), text = body.string.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !title.isEmpty, !text.isEmpty else { self.notice = "请输入名称和预设内容"; return }
            var values = UserDefaults.standard.dictionary(forKey: ComposerCatalog.presetKey) as? [String: String] ?? [:]; values[title] = text
            UserDefaults.standard.set(values, forKey: ComposerCatalog.presetKey); self.choices("/presets", ComposerCatalog.presets()); self.notice = "预设已保存"
        }
    }
    private func includeFiles(_ session: Session) {
        guard let root = session.projectURL, let window = editor?.window else { return }
        let panel = NSOpenPanel(); panel.directoryURL = root; panel.canChooseDirectories = true; panel.allowsMultipleSelection = true
        panel.beginSheetModal(for: window) { [weak self] result in
            guard result == .OK, let self else { return }
            let prefix = root.path + "/"
            let paths = panel.urls.map { $0.standardizedFileURL.path }.map { $0.hasPrefix(prefix) ? String($0.dropFirst(prefix.count)) : $0 }
            self.replace(paths.map(ComposerFileReference.text).joined(separator: " ") + " ")
        }
    }
}

struct TerminalSkillPicker: View {
    @OneTypographyPreference private var typography
    @ObservedObject var completion: TerminalSkillCompletion
    let pointSize: CGFloat
    let choose: (ComposerRow) -> Void
    private let blue = Color(red: 0.28, green: 0.66, blue: 1)
    private let quiet = Color(white: 0.62)
    private var isMention: Bool { completion.mention?.kind == .mention && completion.menu == nil }
    private var isSlash: Bool { completion.mention?.kind == .command && completion.menu == nil }
    private var menuSize: CGFloat { max(10, pointSize * (isMention ? 0.84 : 0.92)) }
    private var lineHeight: CGFloat { max(18, typography.lineHeight(size: menuSize)) }
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if isMention {
                Text("Mentions").bold().padding(.horizontal, 14)
                Text("Files, directories, plugins, skills and tasks").foregroundStyle(quiet).padding(.horizontal, 14)
                HStack(spacing: 12) {
                    ForEach(Array(["All Results", "Filesystem Only", "Plugins"].enumerated()), id: \.offset) { index, name in
                        Button { completion.selectFilter(index) } label: {
                            Text(name).padding(.horizontal, 4).foregroundColor(completion.filter == index ? .white : quiet).background(completion.filter == index ? Color.white.opacity(0.18) : .clear)
                        }.buttonStyle(.plain)
                    }
                }.padding(.horizontal, 14).padding(.vertical, 9)
                Text(completion.mention.flatMap { $0.query.isEmpty ? nil : $0.query } ?? "Type to search mentions").foregroundStyle(quiet).padding(.horizontal, 14).padding(.bottom, 8)
            } else if let menu = completion.menu {
                Text(menu).fontWeight(.bold).padding(.horizontal, 8).padding(.vertical, 3)
            } else if !isSlash { Text("Skills").bold().padding(.horizontal, 8).padding(.bottom, 3) }
            if completion.matches.isEmpty {
                Text(completion.loading ? "Loading…" : "No matching results").foregroundStyle(quiet).padding(.horizontal, 10).frame(height: lineHeight)
            } else {
                ScrollViewReader { scroll in
                    GeometryReader { geo in
                        ScrollView(.vertical, showsIndicators: false) {
                            LazyVStack(alignment: .leading, spacing: 0) {
                                ForEach(Array(completion.matches.enumerated()), id: \.element.id) { index, row in
                                    let chosen = completion.selected == index
                                    Button { choose(row) } label: {
                                        HStack(spacing: 0) {
                                            Text(chosen ? "›" : " ").frame(width: pointSize * 1.25, alignment: .center)
                                            Text(verbatim: row.name).lineLimit(1).frame(width: min(geo.size.width * (isMention ? 0.24 : 0.28), pointSize * (isSlash ? 9 : 16)), alignment: .leading).foregroundStyle(chosen ? Color.black : (isSlash ? Color.white : blue))
                                            Text(verbatim: row.detail).foregroundStyle(chosen ? Color.black : quiet).lineLimit(1).truncationMode(.tail)
                                            Spacer(minLength: 0)
                                        }.frame(height: lineHeight).foregroundColor(chosen ? .black : quiet).background(chosen ? blue : .clear).contentShape(Rectangle())
                                    }.buttonStyle(.plain).help(row.detail)
                                        .accessibilityIdentifier("composer-choice-" + row.id)
                                        .id(row.id)
                                }
                            }
                        }
                    }.frame(height: CGFloat(min(8, completion.matches.count)) * lineHeight)
                    .onChange(of: completion.selected) { index in
                        guard completion.matches.indices.contains(index) else { return }
                        scroll.scrollTo(completion.matches[index].id)
                    }
                }
            }
            if isMention { Text("enter/tab insert · esc close · ↑/↓ select · ←/→ filter").foregroundStyle(quiet).padding(.horizontal, 14).padding(.vertical, 3) }
        }.font(typography.font(size: menuSize)).lineSpacing(typography.lineSpacing(size: menuSize)).frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(red: 0.154, green: 0.159, blue: 0.204))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("composer-suggestion-picker")
    }
}
