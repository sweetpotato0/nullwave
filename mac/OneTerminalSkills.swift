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
                    Text("•").foregroundColor(Color(red: 0.53, green: 0.55, blue: 0.65).opacity(seconds.isMultiple(of: 2) ? 0.7 : 0.38))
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
    private var userMovedSelection = false

    func update(editor: NSTextView, session: Session) {
        self.editor = editor
        guard !editor.hasMarkedText(), editor.isEditable, let token = ComposerToken.atCaret(editor.string, editor.selectedRange()) else {
            if mention != nil { dismiss() }; dismissed = nil; return
        }
        guard token != dismissed, token != mention else { return }
        let previous = mention?.kind
        mention = token; menu = nil; menuRevision = UUID(); selected = 0; userMovedSelection = false; notice = nil
        if previous != token.kind { filter = 0 }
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
        case .command: matches = ComposerCatalog.ranked(ComposerCatalog.commands, mention.query); loading = false
        case .skill: matches = ComposerCatalog.ranked(skills ?? [], mention.query); loading = skillRequest
        case .mention:
            let resources = ComposerCatalog.ranked(plugins ?? [], mention.query)
            let items = filter == 1 ? files : filter == 2 ? resources : resources + files + ComposerCatalog.ranked((skills ?? []) + tasks, mention.query)
            var seen = Set<String>(); matches = items.filter { seen.insert($0.id).inserted }; loading = plugins == nil && files.isEmpty
        }
        selected = previous.flatMap { id in matches.firstIndex { $0.id == id } } ?? min(selected, max(0, matches.count - 1))
    }
    func selectFilter(_ index: Int) { filter = (index + 3) % 3; selected = 0; userMovedSelection = false; refresh() }
    func dismiss() {
        dismissed = mention; mention = nil; menu = nil; menuRevision = UUID(); delayedFileSearch?.cancel(); matches = []; loading = false
    }
    func invalidate() { dismiss(); lifetime = UUID(); skills = nil; plugins = nil; skillRequest = false; pluginRequest = false; editor = nil }

    func key(_ code: UInt16, session: Session) -> Bool {
        guard mention != nil else { return false }
        if code == 53 { dismiss(); return true }
        if menu == nil, mention?.kind == .mention, code == 123 || code == 124 { selectFilter(filter + (code == 123 ? -1 : 1)); return true }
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
        guard text.first == "/", !text.contains(where: \.isWhitespace), let editor else { return false }
        editor.setSelectedRange(NSRange(location: (editor.string as NSString).length, length: 0)); dismissed = nil
        update(editor: editor, session: session)
        guard let entry = ComposerCatalog.commands.first(where: { $0.name == text }) else { notice = "找不到此命令"; return true }
        choose(entry, session: session); return true
    }
    func choose(_ row: ComposerRow, session: Session) {
        guard let editor, let mention, editor.isEditable, !editor.hasMarkedText(), ComposerToken.atCaret(editor.string, editor.selectedRange()) == mention else { return }
        switch row.action {
        case .task(let reference): replace(reference + " ")
        case .file(let path): replace(ComposerFileReference.text(path) + " ")
        case .skill(let skill): session.draftSkillSelections[skill.name] = skill; replace("$" + skill.name + " ")
        case .plugin(let reference):
            let token = ComposerFileReference.text(row.name); session.draftAppSelections[token] = reference; replace(token + " ")
        case .command(let name): run(name, session: session)
        case .model(let id, let efforts):
            if efforts.isEmpty { set(["model": id], session: session) }
            else { choices("Reasoning effort · " + id, efforts.map { ComposerRow($0, id, .settings(["model": id, "effort": $0])) }) }
        case .settings(let params): set(params, session: session)
        case .feature(let name, let value):
            replace(""); session.composerRequest("experimentalFeature/enablement/set", ["enablement": [name: value]]) { [weak self] _, problem in self?.notice = problem ?? (name + (value ? " · enabled" : " · disabled")) }
        case .preset(let text): replace(text)
        case .savePreset: savePreset()
        case .ideFiles: includeFiles(session)
        case .ideSelection:
            guard let value = NSPasteboard.general.string(forType: .string), !value.isEmpty else { notice = "剪贴板中没有文本选区"; return }
            replace(value)
        case .keymap(let commandReturn):
            UserDefaults.standard.set(commandReturn, forKey: "oneComposerCommandReturn"); replace(""); notice = commandReturn ? "⌘Return 发送 · Return 换行" : "Return 发送 · Shift-Return 换行"
        case .detail: replace(""); notice = row.detail
        }
    }
    private func choices(_ title: String, _ items: [ComposerRow]) { menu = title; matches = items; selected = 0; loading = false }
    private func set(_ params: [String: Any], session: Session) {
        replace(""); session.updateComposerSettings(params) { [weak self] error in self?.notice = error ?? "已更新当前会话设置" }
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
        case "model": list("model/list", params: ["limit": 100]) { records in
            records.compactMap { item in
                guard let id = item["model"] as? String, item["hidden"] as? Bool != true else { return nil }
                let efforts = (item["supportedReasoningEfforts"] as? [[String: Any]] ?? []).compactMap { $0["reasoningEffort"] as? String }
                return ComposerRow(id, item["description"] as? String ?? "", .model(id, efforts))
            }
        }
        case "fast": list("model/list", params: ["limit": 100]) { records in
            let model = records.first { $0["model"] as? String == session.model }
            let tiers = model?["serviceTiers"] as? [[String: Any]] ?? []
            let available = tiers.compactMap { tier -> ComposerRow? in
                guard let id = tier["id"] as? String else { return nil }; return ComposerRow(tier["name"] as? String ?? id, tier["description"] as? String ?? "", .settings(["serviceTier": id]))
            }
            return [ComposerRow("Default", "Use the default processing tier", .settings(["serviceTier": NSNull()]))] + available
        }
        case "permissions": list("permissionProfile/list", params: ["cwd": session.projectURL?.path ?? "", "limit": 100]) { records in
            records.compactMap { item in
                guard let id = item["id"] as? String, item["allowed"] as? Bool != false else { return nil }
                return ComposerRow(id, item["description"] as? String ?? "", .settings(["permissions": id]))
            }
        }
        case "experimental":
            var params: [String: Any] = ["limit": 100]; if let id = session.threadID { params["threadId"] = id }
            list("experimentalFeature/list", params: params) { records in
                records.compactMap { item in
                    guard let id = item["name"] as? String, let enabled = item["enabled"] as? Bool, item["stage"] as? String == "beta" else { return nil }
                    return ComposerRow((enabled ? "[x] " : "[ ] ") + (item["displayName"] as? String ?? id), item["description"] as? String ?? id, .feature(id, !enabled), id: id)
                }
            }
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
        case "feedback": replace(""); feedbackOpen = true
        case "status": replace(""); notice = [session.model, session.effort, session.threadID].compactMap { $0 }.joined(separator: " · ")
        default: break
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
                                    }.buttonStyle(.plain).help(row.detail).id(index)
                                }
                            }
                        }
                    }.frame(height: CGFloat(min(8, completion.matches.count)) * lineHeight)
                    .onChange(of: completion.selected) { index in scroll.scrollTo(index) }
                }
            }
            if isMention { Text("enter/tab insert · esc close · ↑/↓ select · ←/→ filter").foregroundStyle(quiet).padding(.horizontal, 14).padding(.vertical, 3) }
        }.font(typography.font(size: menuSize)).lineSpacing(typography.lineSpacing(size: menuSize)).frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(red: 0.154, green: 0.159, blue: 0.204)).accessibilityElement(children: .contain)
    }
}
