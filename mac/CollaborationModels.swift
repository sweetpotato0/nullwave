import Foundation

enum CollaborationTaskKind: String, Codable, CaseIterable {
    case formal
    case exploration

    var title: String { self == .formal ? "正式任务" : "探索任务" }
}

enum CollaborationTaskStatus: String, Codable {
    case planning, collaborating, waitingUser = "waiting_user", blocked, converging
    case completed, paused, failed, cancelled

    var title: String {
        switch self {
        case .planning: return "待规划"
        case .collaborating: return "协作中"
        case .waitingUser: return "等待用户"
        case .blocked: return "被阻塞"
        case .converging: return "收敛中"
        case .completed: return "已完成"
        case .paused: return "已暂停"
        case .failed: return "失败"
        case .cancelled: return "已取消"
        }
    }

    var symbol: String {
        switch self {
        case .planning: return "square.dashed"
        case .collaborating: return "arrow.triangle.2.circlepath"
        case .waitingUser: return "person.crop.circle.badge.clock"
        case .blocked: return "exclamationmark.octagon"
        case .converging: return "checkmark.circle.badge.questionmark"
        case .completed: return "checkmark.circle.fill"
        case .paused: return "pause.circle"
        case .failed: return "xmark.circle"
        case .cancelled: return "slash.circle"
        }
    }
}

struct CollaborationTask: Codable, Identifiable, Hashable {
    let id: String
    let workspaceID: String
    let parentID: String?
    let title: String
    let objective: String
    let kind: CollaborationTaskKind
    let status: CollaborationTaskStatus
    let ownerAgentID: String?
    let successConditions: [String]
    let requiredArtifacts: [String]
    let riskLevel: String
    let autoCompleteAllowed: Bool
    let workspaceMode: String
    let worktreeEnabled: Bool
    let worktreePath: String?
    let revision: Int
    let createdAt: String
    let updatedAt: String

    enum CodingKeys: String, CodingKey {
        case id, workspaceID = "workspaceId", parentID = "parentId", title, objective, kind, status
        case ownerAgentID = "ownerAgentId", successConditions, requiredArtifacts, riskLevel
        case autoCompleteAllowed, workspaceMode, worktreeEnabled, worktreePath
        case revision, createdAt, updatedAt
    }
}

struct CollaborationAgent: Codable, Identifiable, Hashable {
    let id: String
    let workspaceID: String
    let scopeTaskID: String?
    let role: String
    let name: String
    let capability: String
    let status: String
    let policy: [String: JSONValue]
    let createdAt: String

    enum CodingKeys: String, CodingKey {
        case id, workspaceID = "workspaceId", scopeTaskID = "scopeTaskId", role, name, capability, status
        case policy = "policyJson", createdAt
    }
}

struct CollaborationAgentTemplate: Codable, Identifiable, Hashable {
    let id: String
    let workspaceID: String
    let role: String
    let name: String
    let capability: String
    let isBuiltin: Bool
    let createdAt: String
    let updatedAt: String

    enum CodingKeys: String, CodingKey {
        case id, workspaceID = "workspaceId", role, name, capability, isBuiltin, createdAt, updatedAt
    }
}

struct CollaborationAgentProfile: Codable, Identifiable, Hashable {
    let workspaceID: String
    let taskID: String
    let agentID: String
    let role: String
    let name: String
    let capability: String
    let templateID: String?
    let updatedAt: String

    var id: String { agentID }

    enum CodingKeys: String, CodingKey {
        case workspaceID = "workspaceId", taskID = "taskId", agentID = "agentId"
        case role, name, capability, templateID = "templateId", updatedAt
    }
}

struct CollaborationMessage: Codable, Identifiable, Hashable {
    let id: String
    let taskID: String
    let replyToID: String?
    let sessionThreadID: String?
    let senderID: String
    let recipientID: String?
    let messageType: String
    let status: String
    let content: String
    let expectedAction: String?
    let priority: String
    let dueAt: String?
    let evidence: JSONValue
    let createdAt: String
    let mentionedAgentIDs: [String]?

    enum CodingKeys: String, CodingKey {
        case id, taskID = "taskId", replyToID = "replyToId", sessionThreadID = "sessionThreadId"
        case mentionedAgentIDs = "mentionedAgentIds", senderID = "senderId"
        case recipientID = "recipientId", messageType, status, content, expectedAction
        case priority, dueAt, evidence, createdAt
    }
}

struct CollaborationWorkspace: Codable, Identifiable, Hashable {
    let id: String
    let projectPath: String
    let name: String
    let createdAt: String
    let updatedAt: String
    let revision: Int
}

enum CollaborationJSONError: LocalizedError {
    case invalidValue
    var errorDescription: String? { "协作数据格式无效。" }
}

indirect enum JSONValue: Codable, Hashable {
    case string(String)
    case number(Double)
    case bool(Bool)
    case object([String: JSONValue])
    case array([JSONValue])
    case null

    init(from decoder: Decoder) throws {
        let container = try decoder.singleValueContainer()
        if container.decodeNil() { self = .null }
        else if let value = try? container.decode(Bool.self) { self = .bool(value) }
        else if let value = try? container.decode(Double.self) { self = .number(value) }
        else if let value = try? container.decode(String.self) { self = .string(value) }
        else if let value = try? container.decode([String: JSONValue].self) { self = .object(value) }
        else if let value = try? container.decode([JSONValue].self) { self = .array(value) }
        else { throw CollaborationJSONError.invalidValue }
    }

    func encode(to encoder: Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .string(let value): try container.encode(value)
        case .number(let value): try container.encode(value)
        case .bool(let value): try container.encode(value)
        case .object(let value): try container.encode(value)
        case .array(let value): try container.encode(value)
        case .null: try container.encodeNil()
        }
    }

    var stringValue: String? { if case .string(let value) = self { return value }; return nil }
    var intValue: Int? { if case .number(let value) = self { return Int(value) }; return nil }
    var boolValue: Bool? { if case .bool(let value) = self { return value }; return nil }
    var objectValue: [String: JSONValue]? { if case .object(let value) = self { return value }; return nil }
    var arrayValue: [JSONValue]? { if case .array(let value) = self { return value }; return nil }

    init(_ value: Any) throws {
        switch value {
        case let value as String: self = .string(value)
        case let value as Int: self = .number(Double(value))
        case let value as Double: self = .number(value)
        case let value as Bool: self = .bool(value)
        case let value as [Any]: self = .array(try value.map(JSONValue.init))
        case let value as [String: Any]:
            self = .object(try value.mapValues(JSONValue.init))
        case _ as NSNull: self = .null
        default: throw CollaborationJSONError.invalidValue
        }
    }
}

struct CollaborationResponse: Codable {
    let schemaVersion: Int
    let requestID: String
    let ok: Bool
    let result: JSONValue?
    let error: CollaborationResponseError?

    enum CodingKeys: String, CodingKey {
        case schemaVersion, requestID = "requestId", ok, result, error
    }
}

struct CollaborationResponseError: Codable, LocalizedError {
    let code: String
    let message: String
    let currentRevision: Int?
    let details: JSONValue?

    var errorDescription: String? { message }
}

struct CollaborationSnapshot {
    var workspace: CollaborationWorkspace?
    var tasks: [CollaborationTask] = []
    var agents: [CollaborationAgent] = []
    var agentTemplates: [CollaborationAgentTemplate] = []
    var taskAgentProfiles: [CollaborationAgentProfile] = []
    var relations: [JSONValue] = []
    var messages: [JSONValue] = []
    var artifacts: [JSONValue] = []
    var approvals: [JSONValue] = []
    var runs: [JSONValue] = []
    var memories: [JSONValue] = []
    var longTermMemories: [JSONValue] = []
    var events: [JSONValue] = []
    var usage: [JSONValue] = []

    static let empty = CollaborationSnapshot()
}
