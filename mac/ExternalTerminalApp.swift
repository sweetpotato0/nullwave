import AppKit

enum ExternalTerminalApp: String, CaseIterable, Identifiable {
    case iTerm2, terminal
    static let preferenceKey = "oneExternalTerminalApp"
    var id: Self { self }
    var title: String { self == .iTerm2 ? "iTerm2" : "Terminal.app" }
    private var bundleID: String { self == .iTerm2 ? "com.googlecode.iterm2" : "com.apple.Terminal" }
    var applicationURL: URL? { NSWorkspace.shared.urlForApplication(withBundleIdentifier: bundleID) }
    var isInstalled: Bool { applicationURL != nil }
    var effective: Self { self == .iTerm2 && !isInstalled ? .terminal : self }
    static var preferred: Self {
        UserDefaults.standard.string(forKey: preferenceKey).flatMap(Self.init(rawValue:)) ?? .iTerm2
    }

    struct Window: Codable {
        let id: String
        let session: String
    }

    private enum ScriptFailure: Error {
        case automationDenied, failed(String)
    }

    private func script(_ arguments: [String]) async throws -> String {
        let name = self == .iTerm2 ? "iterm-window" : "terminal-window"
        guard let url = Bundle.main.url(forResource: name, withExtension: "applescript", subdirectory: "ExternalTerminal") else {
            throw CocoaError(.fileNoSuchFile)
        }
        return try await Task.detached(priority: .userInitiated) {
            let process = Process(), pipe = Pipe()
            process.executableURL = URL(fileURLWithPath: "/usr/bin/osascript")
            process.arguments = [url.path] + arguments
            process.standardOutput = pipe
            process.standardError = pipe
            try process.run()
            let bytes = pipe.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()
            let message = String(decoding: bytes, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
            guard process.terminationStatus == 0 else {
                if message.contains("(-1743)") { throw ScriptFailure.automationDenied }
                throw ScriptFailure.failed(message)
            }
            return message
        }.value
    }

    @MainActor func launch(_ launcher: URL) async throws -> Window? {
        guard let app = applicationURL else { throw CocoaError(.fileNoSuchFile) }
        do {
            // /bin/bash receives the launcher filename as an argv item. iTerm's profile command
            // parser accepts double-quoted arguments; Terminal's normal shell uses POSIX quoting.
            let command: String
            if self == .iTerm2 {
                let path = launcher.path.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"")
                command = "/bin/bash \"" + path + "\""
            } else {
                command = "/bin/bash " + ExternalTerminalLaunch.quote(launcher.path)
            }
            let output = try await script(["open", command])
            let fields = output.components(separatedBy: "\t")
            return fields.count == 2 ? Window(id: fields[0], session: fields[1]) : nil
        } catch ScriptFailure.automationDenied {
            // Opening a document in a specific app does not require Apple Events permission.
            let config = NSWorkspace.OpenConfiguration()
            config.activates = true
            _ = try await NSWorkspace.shared.open([launcher], withApplicationAt: app, configuration: config)
            return nil
        } catch ScriptFailure.failed(let error) {
            throw NSError(domain: "Workbench.Terminal", code: 1, userInfo: [NSLocalizedDescriptionKey: error])
        }
    }

    func focus(_ tty: String, window: Window?) async -> Window? {
        guard let answer = try? await script(["focus", tty, window?.id ?? "", window?.session ?? ""]),
              !answer.isEmpty else { return nil }
        let fields = answer.components(separatedBy: "\t")
        return fields.count == 2 ? Window(id: fields[0], session: fields[1]) : nil
    }
}
