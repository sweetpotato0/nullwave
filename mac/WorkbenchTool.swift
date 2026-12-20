import Foundation
import Darwin

enum WorkbenchTool: String, CaseIterable, Identifiable, Codable {
    case codex, shell, claude, kimi, grok, antigravity, cursor, codebuddy

    static var agentTools: [WorkbenchTool] { allCases.filter { $0 != .shell } }

    var id: String { rawValue }
    var title: String {
        switch self {
        case .codex: return "Codex"
        case .shell: return "Shell"
        case .claude: return "Claude Code"
        case .kimi: return "Kimi Code"
        case .grok: return "Grok"
        case .antigravity: return "Antigravity"
        case .cursor: return "Cursor"
        case .codebuddy: return "CodeBuddy"
        }
    }

    var commandNames: [String] {
        switch self {
        case .antigravity: return ["agy", "antigravity-cli"]
        case .kimi: return ["kimi", "kimi-cli"]
        case .grok: return ["grok", "grok-cli"]
        case .cursor: return ["cursor-agent"]
        case .codebuddy: return ["codebuddy"]
        default: return [rawValue]
        }
    }

    var configurationVariable: String { "WORKBENCH_" + rawValue.uppercased() + "_BIN" }
    var pathPreferenceKey: String { "nullwave.agent.path." + rawValue }

    private static let searchDirectories: [URL] = {
        let env = ProcessInfo.processInfo.environment
        let home = FileManager.default.homeDirectoryForCurrentUser
        let userPaths = [".local/bin", ".cargo/bin", ".volta/bin", ".npm-global/bin", ".bun/bin", ".asdf/shims", ".kimi/bin", ".kimi-code/bin", ".antigravity/bin", ".cursor/bin", ".codebuddy/bin"]
        var paths = (env["PATH"] ?? "").split(separator: ":").map(String.init).filter { $0.hasPrefix("/") }
        paths += userPaths.map { home.appendingPathComponent($0).path }
        let nvm = env["NVM_DIR"].map { URL(fileURLWithPath: $0) } ?? home.appendingPathComponent(".nvm")
        if let nodes = try? FileManager.default.contentsOfDirectory(at: nvm.appendingPathComponent("versions/node"), includingPropertiesForKeys: nil) {
            paths += nodes.sorted { $0.lastPathComponent.localizedStandardCompare($1.lastPathComponent) == .orderedDescending }
                .map { $0.appendingPathComponent("bin").path }
        }
        paths += ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"]
        var found = Set<String>()
        return paths.filter { found.insert($0).inserted }.map { URL(fileURLWithPath: $0, isDirectory: true) }
    }()

    var executableURL: URL? {
        let env = ProcessInfo.processInfo.environment
        let candidates: [URL]
        if let configuredPath = UserDefaults.standard.string(forKey: pathPreferenceKey) {
            let path = (configuredPath as NSString).expandingTildeInPath
            guard path.hasPrefix("/") else { return nil }
            candidates = [URL(fileURLWithPath: path)]
        } else if let configured = env[configurationVariable], !configured.isEmpty {
            let path = (configured as NSString).expandingTildeInPath
            guard path.hasPrefix("/") else { return nil }
            candidates = [URL(fileURLWithPath: path)]
        } else if self == .shell {
            let login = getpwuid(getuid()).flatMap { $0.pointee.pw_shell }.map { String(cString: $0) }
            candidates = [env["SHELL"], login, "/bin/zsh"].compactMap { $0 }.filter { $0.hasPrefix("/") }.map { URL(fileURLWithPath: $0) }
        } else {
            candidates = discoveredExecutableURLs
        }
        return candidates.first { Self.isExecutable($0) }
    }

    var discoveredExecutableURLs: [URL] {
        guard self != .shell else { return [] }
        var urls = Self.searchDirectories.flatMap { directory in commandNames.map { directory.appendingPathComponent($0) } }
        if self == .codex {
            let folders = [URL(fileURLWithPath: "/Applications"), FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Applications")]
            for folder in folders {
                urls += ["Codex.app/Contents/Resources/codex", "ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex"].map { folder.appendingPathComponent($0) }
            }
        }
        var seen = Set<String>()
        return urls.filter { url in
            guard Self.isExecutable(url) else { return false }
            let identity = url.resolvingSymlinksInPath().standardizedFileURL.path
            return seen.insert(identity).inserted
        }
    }

    private static func isExecutable(_ url: URL) -> Bool {
            var directory: ObjCBool = false
            return FileManager.default.fileExists(atPath: url.path, isDirectory: &directory) && !directory.boolValue && FileManager.default.isExecutableFile(atPath: url.path)
    }

    var isAvailable: Bool { executableURL != nil }

    static func executable(named name: String) -> URL? {
        searchDirectories
            .map { $0.appendingPathComponent(name) }
            .first { url in
                var directory: ObjCBool = false
                return FileManager.default.fileExists(atPath: url.path, isDirectory: &directory)
                    && !directory.boolValue
                    && FileManager.default.isExecutableFile(atPath: url.path)
            }
    }

    static func path(for executable: URL) -> String {
        ([executable.deletingLastPathComponent()] + searchDirectories).map(\.path).joined(separator: ":")
    }
}
