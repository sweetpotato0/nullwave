import Foundation

enum AgentPermissionMode: String, CaseIterable, Identifiable {
    case toolDefault
    case workspace
    case unrestricted

    var id: String { rawValue }

    var title: String {
        switch self {
        case .toolDefault: return "遵循工具默认"
        case .workspace: return "工作区读写"
        case .unrestricted: return "全部允许"
        }
    }

    fileprivate var restrictionRank: Int {
        switch self {
        case .toolDefault: return 0
        case .workspace: return 1
        case .unrestricted: return 2
        }
    }
}

enum AgentPermissions {
    /// The old Boolean preference remains available for migration from earlier releases.
    static let legacyPreference = "nullwave.agents.allowAllPermissions"
    static let modePreference = "nullwave.agents.permissionMode"
    private static let legacyModePrefix = "nullwave.agents.permissionMode."
    private static let lock = NSLock()

    static var currentMode: AgentPermissionMode {
        lock.lock()
        defer { lock.unlock() }
        let defaults = UserDefaults.standard
        if let rawValue = defaults.string(forKey: modePreference),
           let mode = AgentPermissionMode(rawValue: rawValue) {
            return mode
        }

        let migrated = migrateLegacyMode(defaults: defaults)
        defaults.set(migrated.rawValue, forKey: modePreference)
        return migrated
    }

    static func setMode(_ mode: AgentPermissionMode) {
        lock.lock()
        defer { lock.unlock() }
        UserDefaults.standard.set(mode.rawValue, forKey: modePreference)
    }

    static var allowsAll: Bool { currentMode == .unrestricted }

    private static func migrateLegacyMode(defaults: UserDefaults) -> AgentPermissionMode {
        let hasLegacyModes = WorkbenchTool.agentTools.contains {
            defaults.object(forKey: legacyModePrefix + $0.rawValue) != nil
        }
        let hasLegacyPreference = defaults.object(forKey: legacyPreference) != nil
        guard hasLegacyModes || hasLegacyPreference else { return .toolDefault }

        let effectiveModes = WorkbenchTool.agentTools.map { tool -> AgentPermissionMode in
            if let rawValue = defaults.string(forKey: legacyModePrefix + tool.rawValue),
               let mode = AgentPermissionMode(rawValue: rawValue),
               mode != .workspace || tool == .codex {
                return mode
            }
            if hasLegacyPreference {
                return defaults.bool(forKey: legacyPreference) ? .unrestricted : .toolDefault
            }
            return .toolDefault
        }

        return effectiveModes.min { $0.restrictionRank < $1.restrictionRank } ?? .toolDefault
    }
}
