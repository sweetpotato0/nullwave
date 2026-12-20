import Foundation

@main
enum AgentPermissionsTests {
    @MainActor
    static func main() {
        let defaults = UserDefaults.standard
        let legacyModeKeys = WorkbenchTool.agentTools.map {
            "nullwave.agents.permissionMode." + $0.rawValue
        }
        let keys = [AgentPermissions.modePreference, AgentPermissions.legacyPreference] + legacyModeKeys
        let previousValues = Dictionary(uniqueKeysWithValues: keys.map { ($0, defaults.object(forKey: $0)) })
        defer {
            for key in keys {
                if let value = previousValues[key] { defaults.set(value, forKey: key) }
                else { defaults.removeObject(forKey: key) }
            }
        }

        func clearPreferences() {
            keys.forEach(defaults.removeObject(forKey:))
        }

        clearPreferences()
        precondition(AgentPermissions.currentMode == .toolDefault,
                     "New installations should use the CLI's default permission policy")

        clearPreferences()
        defaults.set(true, forKey: AgentPermissions.legacyPreference)
        precondition(AgentPermissions.currentMode == .unrestricted,
                     "The previous allow-all setting should migrate")

        clearPreferences()
        defaults.set(false, forKey: AgentPermissions.legacyPreference)
        precondition(AgentPermissions.currentMode == .toolDefault,
                     "The previous default-permission setting should migrate")

        clearPreferences()
        defaults.set(AgentPermissionMode.workspace.rawValue, forKey: legacyModeKeys[0])
        for key in legacyModeKeys.dropFirst() {
            defaults.set(AgentPermissionMode.unrestricted.rawValue, forKey: key)
        }
        precondition(AgentPermissions.currentMode == .workspace,
                     "Mixed old settings should migrate to the most restrictive effective mode")

        clearPreferences()
        defaults.set(AgentPermissionMode.unrestricted.rawValue, forKey: legacyModeKeys[0])
        defaults.set(AgentPermissionMode.toolDefault.rawValue, forKey: legacyModeKeys[1])
        precondition(AgentPermissions.currentMode == .toolDefault,
                     "Migration should preserve the safer setting when old agents differed")

        AgentPermissions.setMode(.workspace)
        precondition(WorkbenchTool.agentTools.allSatisfy { _ in AgentPermissions.currentMode == .workspace },
                     "Every agent should read the same saved permission mode")
        AgentPermissions.setMode(.unrestricted)
        precondition(AgentPermissions.allowsAll,
                     "The shared unrestricted setting should be visible to all launch paths")

        precondition(ClaudeSession.permissionModeArgument(.toolDefault) == "default")
        precondition(ClaudeSession.permissionModeArgument(.workspace) == "acceptEdits")
        precondition(ClaudeSession.permissionModeArgument(.unrestricted) == "bypassPermissions")

        print("PASS unified agent permissions and legacy migration")
    }
}
