import Foundation

@main @MainActor
enum AgentManagementTests {
    private struct Failure: Error, CustomStringConvertible {
        let description: String
    }

    private static func wait(_ label: String, timeout: TimeInterval = 6,
                             until ready: () -> Bool) async throws {
        let deadline = ProcessInfo.processInfo.systemUptime + timeout
        while !ready() {
            guard ProcessInfo.processInfo.systemUptime < deadline else {
                throw Failure(description: "Timed out waiting for \(label)")
            }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
    }

    static func main() async throws {
        let root = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
        let executable = root.appendingPathComponent("slow-version")
        let secondExecutable = root.appendingPathComponent("slow-version-two")
        try "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then /usr/bin/sleep 1; echo 'fixture version 9.8.7'; fi\n"
            .write(to: executable, atomically: true, encoding: .utf8)
        try "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then /usr/bin/sleep 1; echo 'fixture version 9.8.7'; fi\n"
            .write(to: secondExecutable, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: executable.path)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: secondExecutable.path)

        let defaults = UserDefaults.standard
        let tools = WorkbenchTool.agentTools
        let previousPaths = tools.map { (tool: $0, value: ProcessInfo.processInfo.environment[$0.configurationVariable]) }
        let previousPreferences = tools.map { (tool: $0, value: defaults.object(forKey: $0.pathPreferenceKey)) }
        let previousAdditionalPaths = tools.map { (tool: $0, value: defaults.object(forKey: "nullwave.agent.paths." + $0.rawValue)) }
        for tool in tools {
            unsetenv(tool.configurationVariable)
            defaults.removeObject(forKey: tool.pathPreferenceKey)
            defaults.removeObject(forKey: "nullwave.agent.paths." + tool.rawValue)
        }
        defer {
            for entry in previousPaths {
                if let value = entry.value { setenv(entry.tool.configurationVariable, value, 1) }
                else { unsetenv(entry.tool.configurationVariable) }
            }
            for entry in previousPreferences {
                if let value = entry.value { defaults.set(value, forKey: entry.tool.pathPreferenceKey) }
                else { defaults.removeObject(forKey: entry.tool.pathPreferenceKey) }
            }
            for entry in previousAdditionalPaths {
                if let value = entry.value { defaults.set(value, forKey: "nullwave.agent.paths." + entry.tool.rawValue) }
                else { defaults.removeObject(forKey: "nullwave.agent.paths." + entry.tool.rawValue) }
            }
            try? FileManager.default.removeItem(at: executable)
            try? FileManager.default.removeItem(at: secondExecutable)
        }
        for tool in tools { setenv(tool.configurationVariable, executable.path, 1) }
        defaults.set([secondExecutable.path], forKey: "nullwave.agent.paths.codex")
        defaults.set(secondExecutable.path, forKey: WorkbenchTool.codex.pathPreferenceKey)

        let manager = AgentToolManager()
        manager.scan()
        try await wait("Agent paths to be discovered") { manager.hasScanned && !manager.isScanning }
        guard tools.filter({ $0 != .codex }).allSatisfy({ manager.record(for: $0).executablePath == executable.path }),
              manager.record(for: .codex).executablePath == secondExecutable.path,
              manager.record(for: .codex).installations.count >= 2,
              tools.contains(where: {
                  if case .checking = manager.record(for: $0).operation { return true }
                  return false
              }) else {
            throw Failure(description: "Path discovery waited for the slower version commands")
        }
        try await wait("Agent versions to finish") {
            tools.allSatisfy { manager.record(for: $0).version == "9.8.7" }
        }
        print("PASS Multiple Agent versions are available before slower version checks finish")
    }
}
