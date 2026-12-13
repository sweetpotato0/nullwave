import AppKit
import Foundation

/// Both insertion surfaces preserve spaces, quotes and backslashes in paths.
enum ComposerFileReference {
    static func text(_ path: String) -> String {
        if path.contains(where: { $0.isWhitespace || $0 == "\"" || $0 == "\\" }) {
            return "@\"" + path.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"") + "\""
        }
        return "@" + path
    }

    static func range(_ path: String, startLine: Int, endLine: Int) -> String {
        let start = max(1, startLine)
        let end = max(start, endLine)
        return text(path) + "#L\(start)-L\(end)"
    }

    static func mentions(in text: String, selected: [String: InlineSkill]) -> [InlineSkill] {
        selected.compactMap { token, entry in
            var range = text.startIndex..<text.endIndex
            while let found = text.range(of: token, range: range) {
                let left = found.lowerBound == text.startIndex || text[text.index(before: found.lowerBound)].isWhitespace || "([{（【，,:：、".contains(text[text.index(before: found.lowerBound)])
                let right = found.upperBound == text.endIndex || text[found.upperBound].isWhitespace || ".,?!:;，。？！、；：)]}".contains(text[found.upperBound])
                if left && right { return entry }
                range = found.upperBound..<text.endIndex
            }
            return nil
        }.sorted { $0.path < $1.path }
    }
}

struct ComposerToken: Equatable {
    enum Kind { case command, mention, skill }
    let kind: Kind
    let query: String
    let range: NSRange

    static func atCaret(_ text: String, _ selection: NSRange) -> Self? {
        guard selection.length == 0, let pos = Range(selection, in: text)?.lowerBound else { return nil }
        if text.hasPrefix("/"), !text[..<pos].contains(where: \.isWhitespace), pos > text.startIndex {
            let end = text[pos...].firstIndex(where: \.isWhitespace) ?? text.endIndex
            guard end == text.endIndex else { return nil }
            return Self(kind: .command, query: String(text[text.index(after: text.startIndex)..<pos]), range: NSRange(text.startIndex..<end, in: text))
        }
        if let token = SkillMention.atCaret(in: text, selection: selection) { return Self(kind: .skill, query: token.name, range: token.range) }
        guard let at = text[..<pos].lastIndex(of: "@"), at == text.startIndex || text[text.index(before: at)].isWhitespace || "([{（【，,:：、".contains(text[text.index(before: at)]) else { return nil }
        let query = text[text.index(after: at)..<pos]
        guard !query.contains(where: { $0.isWhitespace || $0 == "\"" }) else { return nil }
        let end = text[pos...].firstIndex(where: { $0.isWhitespace || $0 == "\"" }) ?? text.endIndex
        return Self(kind: .mention, query: String(query), range: NSRange(at..<end, in: text))
    }
}

enum ComposerModelScope: Equatable {
    case session
    case defaults
    case plan
    case allModesAndPlan
}

struct ComposerReasoningEffort: Equatable {
    let id: String
    let description: String
}

enum ComposerAction {
    case command(String), file(String), task(String), plugin(InlineSkill), skill(InlineSkill)
    case model(String, [ComposerReasoningEffort], currentEffort: String?, canChangeDefault: Bool)
    case modelMoreReasoning(String, [ComposerReasoningEffort], currentEffort: String?, canChangeDefault: Bool)
    case modelEffort(String, String, canChangeDefault: Bool)
    case modelScope(String, String, ComposerModelScope)
    case deleteCurrentThread(String)
    case settings([String: Any]), feature(String, Bool), preset(String), savePreset, ideFiles, ideSelection, keymap(Bool), detail
}

struct ComposerRow: Identifiable {
    let name: String
    let detail: String
    let action: ComposerAction
    let id: String
    init(_ name: String, _ detail: String, _ action: ComposerAction, id: String? = nil) {
        self.name = name; self.detail = detail; self.action = action; self.id = id ?? name
    }
    var filesystem: Bool { if case .file = action { return true }; return false }
    var plugin: Bool { if case .plugin = action { return true }; return false }
}

@MainActor
enum ComposerCatalog {
    static let commands: [ComposerRow] = CodexTUICommandCatalog.commands
        .filter { !CodexTUICommandCatalog.hidden.contains($0.name) }
        .map { ComposerRow("/" + $0.name, $0.detail, .command($0.name)) }

    static func ranked(_ rows: [ComposerRow], _ query: String) -> [ComposerRow] {
        guard !query.isEmpty else { return rows }
        return rows.enumerated().compactMap { index, row -> (Int, Int, ComposerRow)? in
            let name = row.name.trimmingCharacters(in: CharacterSet(charactersIn: "/$")).lowercased(), q = query.lowercased()
            if name.hasPrefix(q) { return (0, index, row) }
            if name.contains(q) { return (1, index, row) }
            if row.detail.localizedCaseInsensitiveContains(q) { return (2, index, row) }
            return nil
        }.sorted { ($0.0, $0.1) < ($1.0, $1.1) }.map(\.2)
    }

    static func skills(_ skills: [InlineSkill]) -> [ComposerRow] {
        skills.map { ComposerRow("$" + $0.name, $0.detail, .skill($0), id: $0.path) }
    }

    static func files(_ session: Session, query: String, token: String, completion: @escaping ([ComposerRow]) -> Void) {
        guard let root = session.projectURL else { completion([]); return }
        func row(_ relative: String, directory: Bool) -> ComposerRow {
            ComposerRow(relative + (directory && !relative.hasSuffix("/") ? "/" : ""), directory ? "Directory" : "File", .file(relative), id: "file:" + relative)
        }
        if query.isEmpty {
            Task {
                let entries = await Task.detached(priority: .userInitiated) {
                    (try? FileManager.default.contentsOfDirectory(at: root, includingPropertiesForKeys: [.isDirectoryKey], options: .skipsHiddenFiles))?.map {
                        ($0.lastPathComponent, (try? $0.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true)
                    }.sorted { $0.0.localizedStandardCompare($1.0) == .orderedAscending } ?? []
                }.value
                completion(entries.map { row($0.0, directory: $0.1) })
            }
        } else {
            session.composerRequest("fuzzyFileSearch", ["query": query, "roots": [root.path], "cancellationToken": token]) { result, _ in
                let files = result?["files"] as? [[String: Any]] ?? []
                completion(files.compactMap { entry in
                    guard let path = entry["path"] as? String, let base = entry["root"] as? String,
                          URL(fileURLWithPath: base).standardizedFileURL == root.standardizedFileURL else { return nil }
                    let relative = path.hasPrefix(root.path + "/") ? String(path.dropFirst(root.path.count + 1)) : path
                    guard !relative.hasPrefix("/"), !relative.split(separator: "/").contains("..") else { return nil }
                    return row(relative, directory: (entry["match_type"] as? String)?.lowercased() == "directory")
                })
            }
        }
    }

    static func pages(_ session: Session, _ method: String, _ params: [String: Any], completion: @escaping ([[String: Any]], String?) -> Void) {
        var rows = [[String: Any]](), cursors = Set<String>()
        func page(_ arguments: [String: Any]) {
            session.composerRequest(method, arguments) { result, problem in
                if let problem { completion(rows, problem); return }
                rows += result?["data"] as? [[String: Any]] ?? []
                guard let next = result?["nextCursor"] as? String, cursors.insert(next).inserted else { completion(rows, nil); return }
                var nextArgs = params; nextArgs["cursor"] = next; page(nextArgs)
            }
        }
        page(params)
    }

    static func plugins(_ session: Session, completion: @escaping ([ComposerRow]) -> Void) {
        guard let cwd = session.projectURL?.path else { completion([]); return }
        var plugins = [ComposerRow](), apps = [ComposerRow]()
        func publish() {
            let names = Set(plugins.map { $0.name.lowercased() })
            completion((plugins + apps.filter { !names.contains($0.name.lowercased()) }).sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending })
        }
        session.composerRequest("plugin/installed", ["cwds": [cwd]]) { result, _ in
            for market in result?["marketplaces"] as? [[String: Any]] ?? [] {
                for plugin in market["plugins"] as? [[String: Any]] ?? [] {
                    guard plugin["enabled"] as? Bool == true, let id = plugin["id"] as? String, let name = plugin["name"] as? String else { continue }
                    let info = plugin["interface"] as? [String: Any], display = info?["displayName"] as? String ?? name
                    let item = InlineSkill(name: name, path: "plugin://" + id, detail: info?["shortDescription"] as? String ?? "Plugin")
                    plugins.append(ComposerRow(display, item.detail, .plugin(item), id: item.path))
                }
            }
            publish()
        }
        var params: [String: Any] = ["limit": 100]; if let id = session.threadID { params["threadId"] = id }
        pages(session, "app/list", params) { rows, _ in
            apps = rows.compactMap { entry in
                guard entry["isAccessible"] as? Bool == true, entry["isEnabled"] as? Bool == true,
                      let id = entry["id"] as? String, let name = entry["name"] as? String else { return nil }
                let item = InlineSkill(name: name, path: "app://" + id, detail: entry["description"] as? String ?? "App")
                return ComposerRow(name, item.detail, .plugin(item), id: item.path)
            }; publish()
        }
    }

    static func models(_ records: [[String: Any]], currentModel: String?, currentEffort: String?, canChangeDefault: Bool) -> [ComposerRow] {
        records.compactMap { item in
            guard item["hidden"] as? Bool != true,
                  let id = item["model"] as? String ?? item["id"] as? String else { return nil }
            let displayName = item["displayName"] as? String ?? id
            let advertised = item["supportedReasoningEfforts"] as? [[String: Any]] ?? []
            var efforts = advertised.compactMap { item -> ComposerReasoningEffort? in
                guard let id = item["reasoningEffort"] as? String, !id.isEmpty else { return nil }
                return ComposerReasoningEffort(id: id, description: item["description"] as? String ?? "")
            }
            if efforts.isEmpty, let fallback = item["defaultReasoningEffort"] as? String, !fallback.isEmpty {
                efforts = [ComposerReasoningEffort(id: fallback, description: "")]
            }
            let description = item["description"] as? String ?? ""
            let detail = id == currentModel
                ? (["当前模型", description].filter { !$0.isEmpty }.joined(separator: " · "))
                : description
            return ComposerRow(displayName, detail,
                               .model(id, efforts, currentEffort: id == currentModel ? currentEffort : nil,
                                      canChangeDefault: canChangeDefault), id: "model:" + id)
        }
    }

    static func reasoningEffortChoices(model: String, efforts: [ComposerReasoningEffort], currentEffort: String?,
                                       canChangeDefault: Bool) -> [ComposerRow] {
        let ordinary = efforts.filter { !["max", "ultra"].contains($0.id.lowercased()) }
        let advanced = efforts.filter { ["max", "ultra"].contains($0.id.lowercased()) }
        var rows = ordinary.map { effort in
            reasoningEffortRow(effort, model: model, currentEffort: currentEffort, canChangeDefault: canChangeDefault)
        }
        if !advanced.isEmpty {
            rows.append(ComposerRow("More reasoning", "Advanced reasoning choices",
                                    .modelMoreReasoning(model, advanced, currentEffort: currentEffort,
                                                        canChangeDefault: canChangeDefault),
                                    id: "effort:more-reasoning"))
        }
        return rows
    }

    static func advancedReasoningEffortChoices(model: String, efforts: [ComposerReasoningEffort], currentEffort: String?,
                                               canChangeDefault: Bool) -> [ComposerRow] {
        efforts.map { reasoningEffortRow($0, model: model, currentEffort: currentEffort, canChangeDefault: canChangeDefault) }
    }

    private static func reasoningEffortRow(_ effort: ComposerReasoningEffort, model: String, currentEffort: String?,
                                           canChangeDefault: Bool) -> ComposerRow {
        let isCurrent = effort.id.caseInsensitiveCompare(currentEffort ?? "") == .orderedSame
        let labels = ["low": "Low", "medium": "Medium", "high": "High", "xhigh": "Extra high", "max": "Max", "ultra": "Ultra"]
        let title = labels[effort.id.lowercased()] ?? (effort.id.prefix(1).uppercased() + effort.id.dropFirst())
        let detail = [effort.description, isCurrent ? "当前档位" : "应用到 " + model]
            .filter { !$0.isEmpty }.joined(separator: " · ")
        return ComposerRow(title, detail, .modelEffort(model, effort.id, canChangeDefault: canChangeDefault),
                           id: "effort:" + effort.id)
    }

    static func serviceTierCommands(_ records: [[String: Any]], currentModel: String?, currentTier: String?) -> [ComposerRow] {
        guard let currentModel,
              let model = records.first(where: { ($0["model"] as? String ?? $0["id"] as? String) == currentModel }) else { return [] }
        return (model["serviceTiers"] as? [[String: Any]] ?? []).compactMap { tier in
            guard let id = tier["id"] as? String, !id.isEmpty,
                  let rawName = tier["name"] as? String, !rawName.isEmpty else { return nil }
            let name = rawName.hasPrefix("/") ? rawName : "/" + rawName
            let detail = id == currentTier
                ? (["当前服务档位", tier["description"] as? String].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · "))
                : (tier["description"] as? String ?? "")
            return ComposerRow(name, detail, .settings(["serviceTier": id]), id: "service-tier:" + id)
        }
    }

    static func tasks(_ session: Session, completion: @escaping ([ComposerRow]) -> Void) {
        guard let cwd = session.projectURL?.path, let thread = session.threadID else { completion([]); return }
        var rows: [ComposerRow] = [], goal: [ComposerRow] = []
        session.composerRequest("thread/goal/get", ["threadId": thread]) { result, _ in
            if let entry = result?["goal"] as? [String: Any], let objective = entry["objective"] as? String {
                goal = [ComposerRow("Current goal", objective, .task("[Task " + thread + "] " + objective), id: "goal:" + thread)]
            }
            completion(goal + rows)
        }
        session.composerRequest("thread/list", ["cwd": cwd, "sourceKinds": ["subAgentThreadSpawn"], "limit": 50, "modelProviders": [String]()]) { result, _ in
            rows = (result?["data"] as? [[String: Any]] ?? []).compactMap { item in
                guard let id = item["id"] as? String else { return nil }
                let label = item["name"] as? String ?? item["agentNickname"] as? String ?? "Task"
                let summary = item["preview"] as? String ?? ""
                return ComposerRow(label, summary, .task("[Task " + id + "] " + label + (summary.isEmpty ? "" : " — " + summary)), id: "task:" + id)
            }; completion(goal + rows)
        }
    }

    private static var lastFiles: [URL: String] = [:]
    static func rememberFile(relative: String, project: URL) {
        guard !relative.isEmpty, !relative.hasPrefix("/"), !relative.split(separator: "/").contains("..") else { return }
        lastFiles[project.standardizedFileURL] = relative
    }
    static func currentFile(in project: URL?) -> String? {
        guard let root = project?.standardizedFileURL, let path = lastFiles[root], FileManager.default.fileExists(atPath: root.appendingPathComponent(path).path) else { return nil }
        return path
    }

    static let presetKey = "oneComposerSavedPresets"
    static func presets() -> [ComposerRow] {
        var values = UserDefaults.standard.dictionary(forKey: presetKey) as? [String: String] ?? [:]
        let home = ProcessInfo.processInfo.environment["CODEX_HOME"].map { URL(fileURLWithPath: $0) } ?? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".codex")
        let urls = (try? FileManager.default.contentsOfDirectory(at: home.appendingPathComponent("prompts"), includingPropertiesForKeys: [.fileSizeKey])) ?? []
        for url in urls where url.pathExtension.lowercased() == "md" {
            let name = url.deletingPathExtension().lastPathComponent
            guard values[name] == nil, let size = try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize, size <= 1024 * 1024,
                  var content = try? String(contentsOf: url, encoding: .utf8) else { continue }
            if content.hasPrefix("---\n"), let end = content.range(of: "\n---\n", range: content.index(content.startIndex, offsetBy: 3)..<content.endIndex) { content = String(content[end.upperBound...]) }
            values[name] = content.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        return [ComposerRow("+ Save preset…", "保存可重复使用的提示词", .savePreset)] + values.keys.sorted().map { name in
            let content = values[name] ?? ""
            return ComposerRow(name, String(content.prefix(120)), .preset(content))
        }
    }
}
