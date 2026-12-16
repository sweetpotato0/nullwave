import Foundation

enum AgentPermissions {
    static let preference = "nullwave.agents.allowAllPermissions"

    static var allowAll: Bool {
        UserDefaults.standard.object(forKey: preference) == nil
            || UserDefaults.standard.bool(forKey: preference)
    }
}
