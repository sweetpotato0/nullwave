import Foundation

enum ScheduledTaskFrequency: String, Codable, CaseIterable, Identifiable {
    case daily, weekdays, weekly, once

    var id: String { rawValue }
    var title: String {
        switch self {
        case .daily: return "每天"
        case .weekdays: return "工作日"
        case .weekly: return "每周"
        case .once: return "仅一次"
        }
    }
}

enum ScheduledTaskAgent: String, Codable, CaseIterable, Identifiable {
    case codex, claude

    var id: String { rawValue }
    var title: String { self == .codex ? "Codex" : "Claude Code" }
}

enum ScheduledTaskNotification: String, Codable, CaseIterable, Identifiable {
    case important, always, never

    var id: String { rawValue }
    var title: String {
        switch self {
        case .important: return "仅重要更新"
        case .always: return "每次完成后"
        case .never: return "不通知"
        }
    }
}

enum ScheduledTaskMissedRunBehavior: String, Codable, CaseIterable, Identifiable {
    case skip, catchUp

    var id: String { rawValue }
    var title: String { self == .skip ? "跳过，等待下次执行" : "恢复后补执行一次" }
}

struct ScheduledTaskSchedule: Codable, Equatable {
    var frequency: ScheduledTaskFrequency = .daily
    var hour: Int = 9
    var minute: Int = 0
    var timeZoneIdentifier: String = TimeZone.current.identifier
    /// Calendar weekday values, with Sunday = 1 and Saturday = 7.
    var weekdays: Set<Int> = [2]
    /// An absolute instant, composed from the selected local date, time and zone.
    var onceDate: Date?

    var timeZone: TimeZone? { TimeZone(identifier: timeZoneIdentifier) }

    var validationError: String? {
        guard timeZone != nil else { return "请选择有效的时区。" }
        guard (0...23).contains(hour), (0...59).contains(minute) else { return "请输入有效的执行时间。" }
        if frequency == .weekly, weekdays.isEmpty || weekdays.contains(where: { !(1...7).contains($0) }) {
            return "请至少选择一个有效的星期。"
        }
        if frequency == .once, onceDate == nil { return "请选择执行日期。" }
        return nil
    }

    /// Returns one occurrence per local calendar day. During a repeated DST hour
    /// the first occurrence is used, and a missing local time advances to the
    /// next available time on that day.
    func nextOccurrence(after date: Date) -> Date? {
        guard validationError == nil, let timeZone else { return nil }
        if frequency == .once { return onceDate.flatMap { $0 > date ? $0 : nil } }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        let firstDay = calendar.startOfDay(for: date)
        for dayOffset in 0...8 {
            guard let day = calendar.date(byAdding: .day, value: dayOffset, to: firstDay) else { return nil }
            let weekday = calendar.component(.weekday, from: day)
            if frequency == .weekdays, !(2...6).contains(weekday) { continue }
            if frequency == .weekly, !weekdays.contains(weekday) { continue }
            let components = DateComponents(hour: hour, minute: minute, second: 0)
            guard let occurrence = calendar.nextDate(after: day.addingTimeInterval(-1),
                                                      matching: components,
                                                      matchingPolicy: .nextTime,
                                                      repeatedTimePolicy: .first,
                                                      direction: .forward),
                  calendar.isDate(occurrence, inSameDayAs: day) else { continue }
            if occurrence > date { return occurrence }
        }
        return nil
    }

    func nextOccurrences(after date: Date, count: Int = 3) -> [Date] {
        var result: [Date] = []
        var cursor = date
        for _ in 0..<min(max(0, count), 100) {
            guard let next = nextOccurrence(after: cursor) else { break }
            result.append(next)
            cursor = next
        }
        return result
    }

    /// A bounded lookup used when the application resumes after a long gap.
    /// Recurring schedules need only the preceding week to find the newest due run.
    func latestOccurrence(after previous: Date, through now: Date) -> Date? {
        guard now > previous else { return nil }
        if frequency == .once {
            return onceDate.flatMap { $0 > previous && $0 <= now ? $0 : nil }
        }
        guard let timeZone else { return nil }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        let lookback = calendar.date(byAdding: .day, value: -8, to: now) ?? now.addingTimeInterval(-9 * 86_400)
        var cursor = max(previous, lookback)
        var latest: Date?
        for _ in 0..<10 {
            guard let next = nextOccurrence(after: cursor), next <= now else { break }
            latest = next
            cursor = next
        }
        return latest
    }
}

struct ScheduledTask: Codable, Equatable, Identifiable {
    var id: UUID = UUID()
    var projectPath: String
    var name: String
    var prompt: String
    var schedule: ScheduledTaskSchedule = ScheduledTaskSchedule()
    var agent: ScheduledTaskAgent = .codex
    var model: String?
    var effort: String?
    var newConversation: Bool = true
    var notification: ScheduledTaskNotification = .important
    var missedRunBehavior: ScheduledTaskMissedRunBehavior = .skip
    var isPaused: Bool = false
    var completedAt: Date?
    var conversationID: String?
    var createdAt: Date = Date()
    var updatedAt: Date = Date()
    var lastScheduledAt: Date?

    var projectName: String { URL(fileURLWithPath: projectPath).lastPathComponent }
    var isEnabled: Bool { !isPaused && completedAt == nil }

    func requiresSessionRetirement(comparedTo previous: ScheduledTask) -> Bool {
        previous.projectPath != projectPath
            || previous.agent != agent
            || (!previous.newConversation && newConversation)
    }

    func nextOccurrence(after date: Date) -> Date? {
        guard isEnabled else { return nil }
        return schedule.nextOccurrence(after: date)
    }

    func dueOccurrence(after previous: Date, through now: Date,
                       interrupted: Bool) -> ScheduledTaskDueOccurrence? {
        guard isEnabled, validationError(now: now, requireFutureDate: false) == nil else { return nil }
        let cursor = max(previous, createdAt, lastScheduledAt ?? .distantPast)
        guard let date = schedule.latestOccurrence(after: cursor, through: now) else { return nil }
        if interrupted, missedRunBehavior == .skip {
            return ScheduledTaskDueOccurrence(date: date, trigger: .scheduled, shouldRun: false)
        }
        let trigger: ScheduledTaskRunTrigger = interrupted ? .catchUp : .scheduled
        return ScheduledTaskDueOccurrence(date: date, trigger: trigger, shouldRun: true)
    }

    func validationError(now: Date = Date(), requireFutureDate: Bool = true) -> String? {
        let pathComponents = projectPath.split(separator: "/", omittingEmptySubsequences: false)
        guard projectPath.hasPrefix("/"), !projectPath.contains("\0"),
              !pathComponents.contains("."), !pathComponents.contains("..") else { return "请选择有效的项目。" }
        guard !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return "请输入任务名称。" }
        guard name.count <= 120 else { return "任务名称不能超过 120 个字符。" }
        guard !prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return "请输入执行指令。" }
        guard prompt.utf8.count <= 65_536 else { return "执行指令不能超过 64 KB。" }
        if let error = schedule.validationError { return error }
        if requireFutureDate, schedule.frequency == .once, schedule.onceDate.map({ $0 <= now }) ?? true {
            return "执行时间需要晚于当前时间。"
        }
        return nil
    }

    private enum CodingKeys: String, CodingKey {
        case id, projectPath, name, prompt, schedule, agent, model, effort, newConversation
        case notification, missedRunBehavior, isPaused, completedAt, conversationID
        case createdAt, updatedAt, lastScheduledAt
    }

    init(id: UUID = UUID(), projectPath: String, name: String, prompt: String,
         schedule: ScheduledTaskSchedule = ScheduledTaskSchedule(), agent: ScheduledTaskAgent = .codex,
         model: String? = nil, effort: String? = nil, newConversation: Bool = true,
         notification: ScheduledTaskNotification = .important,
         missedRunBehavior: ScheduledTaskMissedRunBehavior = .skip, isPaused: Bool = false,
         completedAt: Date? = nil, conversationID: String? = nil,
         createdAt: Date = Date(), updatedAt: Date = Date(), lastScheduledAt: Date? = nil) {
        self.id = id
        self.projectPath = projectPath
        self.name = name
        self.prompt = prompt
        self.schedule = schedule
        self.agent = agent
        self.model = model
        self.effort = effort
        self.newConversation = newConversation
        self.notification = notification
        self.missedRunBehavior = missedRunBehavior
        self.isPaused = isPaused
        self.completedAt = completedAt
        self.conversationID = conversationID
        self.createdAt = createdAt
        self.updatedAt = updatedAt
        self.lastScheduledAt = lastScheduledAt
    }

    init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decode(UUID.self, forKey: .id)
        projectPath = try values.decode(String.self, forKey: .projectPath)
        name = try values.decode(String.self, forKey: .name)
        prompt = try values.decode(String.self, forKey: .prompt)
        schedule = try values.decode(ScheduledTaskSchedule.self, forKey: .schedule)
        agent = try values.decodeIfPresent(ScheduledTaskAgent.self, forKey: .agent) ?? .codex
        model = try values.decodeIfPresent(String.self, forKey: .model)
        effort = try values.decodeIfPresent(String.self, forKey: .effort)
        newConversation = try values.decodeIfPresent(Bool.self, forKey: .newConversation) ?? true
        notification = try values.decodeIfPresent(ScheduledTaskNotification.self, forKey: .notification) ?? .important
        missedRunBehavior = try values.decodeIfPresent(ScheduledTaskMissedRunBehavior.self, forKey: .missedRunBehavior) ?? .skip
        isPaused = try values.decodeIfPresent(Bool.self, forKey: .isPaused) ?? false
        completedAt = try values.decodeIfPresent(Date.self, forKey: .completedAt)
        conversationID = try values.decodeIfPresent(String.self, forKey: .conversationID)
        createdAt = try values.decodeIfPresent(Date.self, forKey: .createdAt) ?? Date()
        updatedAt = try values.decodeIfPresent(Date.self, forKey: .updatedAt) ?? createdAt
        lastScheduledAt = try values.decodeIfPresent(Date.self, forKey: .lastScheduledAt)
    }
}

enum ScheduledTaskRunTrigger: String, Codable {
    case scheduled, manual, catchUp
}

struct ScheduledTaskDueOccurrence: Equatable {
    let date: Date
    let trigger: ScheduledTaskRunTrigger
    let shouldRun: Bool
}

enum ScheduledTaskRunStatus: String, Codable {
    case running, succeeded, failed, cancelled, skipped

    var title: String {
        switch self {
        case .running: return "执行中"
        case .succeeded: return "已完成"
        case .failed: return "执行失败"
        case .cancelled: return "已停止"
        case .skipped: return "已跳过"
        }
    }
}

struct ScheduledTaskRun: Codable, Equatable, Identifiable {
    var id: UUID = UUID()
    var taskID: UUID
    var projectPath: String
    var taskName: String
    var agent: ScheduledTaskAgent = .codex
    var trigger: ScheduledTaskRunTrigger
    var status: ScheduledTaskRunStatus = .running
    var scheduledAt: Date?
    var startedAt: Date = Date()
    var finishedAt: Date?
    var conversationID: String?
    var summary: String = ""
    var error: String?
}

struct ScheduledTaskSnapshot: Codable, Equatable {
    var version: Int = 1
    var tasks: [ScheduledTask] = []
    var runs: [ScheduledTaskRun] = []
    var lastCheckedAt: Date?
}

struct ScheduledTaskPersistence {
    static let saveKey = "scheduledTasks.v1"
    private let defaults: UserDefaults
    private let key: String
    private let usesAppDataDirectory: Bool
    static let maximumStoredBytes = 8 * 1_024 * 1_024
    static let maximumTasks = 100
    static let maximumRuns = 500

    init(defaults: UserDefaults = .standard, key: String = saveKey, usesAppDataDirectory: Bool = false) {
        self.defaults = defaults
        self.key = key
        self.usesAppDataDirectory = usesAppDataDirectory
    }

    static var applicationData: Self { Self(usesAppDataDirectory: true) }

    func load() throws -> ScheduledTaskSnapshot {
        let data: Data?
        if usesAppDataDirectory {
            data = try AppDataDirectory.readData(fileName: "scheduled-tasks.json", legacyKey: key, defaults: defaults)
        } else {
            data = defaults.data(forKey: key)
        }
        guard let data else { return ScheduledTaskSnapshot() }
        guard data.count <= Self.maximumStoredBytes else { throw ScheduledTaskStorageError.tooLarge }
        let snapshot = try JSONDecoder().decode(ScheduledTaskSnapshot.self, from: data)
        guard snapshot.version == 1 else { throw ScheduledTaskStorageError.unsupportedVersion }
        try Self.validate(snapshot)
        return snapshot
    }

    func save(_ snapshot: ScheduledTaskSnapshot) throws {
        try Self.validate(snapshot)
        let data = try JSONEncoder().encode(snapshot)
        guard data.count <= Self.maximumStoredBytes else { throw ScheduledTaskStorageError.tooLarge }
        if usesAppDataDirectory {
            try AppDataDirectory.writeData(data, fileName: "scheduled-tasks.json", legacyKey: key, defaults: defaults)
        } else {
            defaults.set(data, forKey: key)
        }
    }

    private static func validate(_ snapshot: ScheduledTaskSnapshot) throws {
        guard snapshot.tasks.count <= maximumTasks, snapshot.runs.count <= maximumRuns,
              Set(snapshot.tasks.map(\.id)).count == snapshot.tasks.count,
              Set(snapshot.runs.map(\.id)).count == snapshot.runs.count,
              snapshot.tasks.allSatisfy({ $0.validationError(requireFutureDate: false) == nil }) else {
            throw ScheduledTaskStorageError.invalidData
        }
    }
}

enum ScheduledTaskStorageError: LocalizedError {
    case tooLarge, unsupportedVersion, invalidData

    var errorDescription: String? {
        switch self {
        case .tooLarge: return "定时任务数据超过存储上限。"
        case .unsupportedVersion: return "定时任务数据版本暂不受支持。"
        case .invalidData: return "定时任务数据包含无效或重复记录。"
        }
    }
}
