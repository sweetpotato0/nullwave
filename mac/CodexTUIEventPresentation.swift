import Foundation

struct CodexTUIEvent: Equatable {
    let id: String
    let role: String
    let text: String
}

enum CodexTUIEventPresentation {
    static func isSessionGlobalNotification(_ method: String) -> Bool {
        ["warning", "deprecationNotice", "configWarning", "mcpServer/oauthLogin/completed"].contains(method)
    }

    static func event(method: String, params: [String: Any]) -> CodexTUIEvent? {
        switch method {
        case "warning":
            return notice(role: "warning", title: "Codex warning", message: params["message"] as? String)
        case "guardianWarning":
            return notice(role: "warning", title: "Security warning", message: params["message"] as? String)
        case "deprecationNotice":
            return notice(role: "notice", title: "Deprecated setting", message: params["summary"] as? String,
                          details: params["details"] as? String)
        case "configWarning":
            var details = [String]()
            if let path = nonempty(params["path"] as? String) { details.append(path) }
            if let range = params["range"] as? [String: Any],
               let start = range["start"] as? [String: Any],
               let line = start["line"] as? Int {
                let column = start["column"] as? Int
                details.append(column.map { "Line \(line), column \($0)" } ?? "Line \(line)")
            }
            return notice(role: "warning", title: "Configuration warning", message: params["summary"] as? String,
                          details: details.joined(separator: "\n"))
        case "model/rerouted":
            guard let from = nonempty(params["fromModel"] as? String),
                  let to = nonempty(params["toModel"] as? String),
                  let turn = nonempty(params["turnId"] as? String) else { return nil }
            let reason = params["reason"] as? String == "highRiskCyberActivity"
                ? "Model changed for a high risk cybersecurity request."
                : "Model changed during this turn."
            return CodexTUIEvent(id: "model-rerouted:\(turn)", role: "notice",
                                 text: "Model changed · \(from) → \(to)\n\(reason)")
        case "model/verification":
            guard let turn = nonempty(params["turnId"] as? String),
                  let verifications = params["verifications"] as? [String], !verifications.isEmpty else { return nil }
            let labels = verifications.map { value -> String in
                switch value {
                case "trustedAccessForCyber": return "Trusted access enabled for cybersecurity work."
                default: return value
                }
            }
            return CodexTUIEvent(id: "model-verification:\(turn)", role: "notice",
                                 text: "Model verification\n" + labels.joined(separator: "\n"))
        case "hook/started", "hook/completed":
            guard let run = params["run"] as? [String: Any],
                  let id = nonempty(run["id"] as? String),
                  let eventName = nonempty(run["eventName"] as? String) else { return nil }
            let status = run["status"] as? String ?? (method == "hook/started" ? "running" : "completed")
            let title = "Hook · \(displayName(eventName)) · \(displayName(status))"
            var details = [String]()
            if let statusMessage = nonempty(run["statusMessage"] as? String) { details.append(statusMessage) }
            let entries = run["entries"] as? [[String: Any]] ?? []
            details.append(contentsOf: entries.compactMap { entry in
                guard let text = nonempty(entry["text"] as? String) else { return nil }
                let kind = entry["kind"] as? String
                return kind.map { "\(displayName($0)): \(text)" } ?? text
            })
            return CodexTUIEvent(id: "hook:\(id)", role: "notice",
                                 text: ([title] + details).joined(separator: "\n"))
        default:
            return nil
        }
    }

    private static func notice(role: String, title: String, message: String?, details: String? = nil) -> CodexTUIEvent? {
        guard let message = nonempty(message) else { return nil }
        let suffix = nonempty(details).map { "\n\($0)" } ?? ""
        return CodexTUIEvent(id: "notice:\(UUID().uuidString)", role: role, text: "\(title)\n\(message)\(suffix)")
    }

    private static func nonempty(_ value: String?) -> String? {
        guard let value = value?.trimmingCharacters(in: .whitespacesAndNewlines), !value.isEmpty else { return nil }
        return value
    }

    private static func displayName(_ value: String) -> String {
        value
            .replacingOccurrences(of: "([a-z])([A-Z])", with: "$1 $2", options: .regularExpression)
            .lowercased()
            .capitalized
    }
}
