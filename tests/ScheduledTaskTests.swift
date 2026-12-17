import Foundation

@main
struct ScheduledTaskTests {
    static func date(_ value: String) -> Date {
        guard let date = ISO8601DateFormatter().date(from: value) else { fatalError("Invalid fixture date \(value)") }
        return date
    }

    static func main() throws {
        var schedule = ScheduledTaskSchedule(frequency: .daily, hour: 9, minute: 30,
                                              timeZoneIdentifier: "Asia/Shanghai")
        let before = date("2026-12-17T01:29:59Z")
        let today = date("2026-12-17T01:30:00Z")
        let tomorrow = date("2026-12-18T01:30:00Z")
        precondition(schedule.nextOccurrence(after: before) == today)
        precondition(schedule.nextOccurrence(after: today) == tomorrow,
                     "the exclusive cursor must prevent duplicate executions")
        precondition(schedule.nextOccurrences(after: before) == [today, tomorrow, date("2026-12-19T01:30:00Z")])
        print("PASS daily schedules use their selected timezone and exclusive occurrence cursor")

        schedule.frequency = .weekdays
        precondition(schedule.nextOccurrence(after: date("2026-12-18T01:30:00Z")) == date("2026-12-21T01:30:00Z"))
        schedule.frequency = .weekly
        schedule.weekdays = [2, 4]
        precondition(schedule.nextOccurrence(after: before) == date("2026-12-21T01:30:00Z"))
        precondition(schedule.nextOccurrences(after: before, count: 2)
                     == [date("2026-12-21T01:30:00Z"), date("2026-12-23T01:30:00Z")])
        schedule.weekdays = []
        precondition(schedule.validationError != nil && schedule.nextOccurrence(after: before) == nil)
        schedule.weekdays = [0, 8]
        precondition(schedule.validationError != nil)
        print("PASS weekday and multiple-day weekly schedules validate and advance correctly")

        schedule = ScheduledTaskSchedule(frequency: .daily, hour: 2, minute: 30,
                                         timeZoneIdentifier: "America/New_York")
        precondition(schedule.nextOccurrence(after: date("2027-03-14T00:00:00Z")) == date("2027-03-14T07:00:00Z"),
                     "a missing 02:30 during spring DST should advance to 03:00")
        schedule.hour = 1
        let repeatedFirst = date("2027-11-07T05:30:00Z")
        precondition(schedule.nextOccurrence(after: date("2027-11-07T00:00:00Z")) == repeatedFirst)
        precondition(schedule.nextOccurrence(after: repeatedFirst) == date("2027-11-08T06:30:00Z"),
                     "the repeated DST hour should not run the same task twice")
        print("PASS DST gaps advance and repeated hours run once")

        schedule = ScheduledTaskSchedule(frequency: .daily, hour: 9, minute: 30,
                                         timeZoneIdentifier: "Asia/Shanghai")
        precondition(schedule.latestOccurrence(after: before, through: today) == today)
        precondition(schedule.latestOccurrence(after: today, through: today) == nil)
        precondition(schedule.latestOccurrence(after: date("2020-01-01T00:00:00Z"), through: before)
                     == date("2026-12-16T01:30:00Z"),
                     "long offline gaps should find only the newest due occurrence")
        schedule.frequency = .weekly
        schedule.weekdays = [2]
        precondition(schedule.latestOccurrence(after: date("2020-01-01T00:00:00Z"), through: before)
                     == date("2026-12-14T01:30:00Z"))
        print("PASS bounded missed-run lookup handles years offline and sparse weekly schedules")

        schedule.frequency = .once
        schedule.onceDate = today
        precondition(schedule.nextOccurrences(after: before, count: 3) == [today])
        precondition(schedule.nextOccurrence(after: today) == nil)
        precondition(schedule.latestOccurrence(after: before, through: tomorrow) == today)
        precondition(schedule.latestOccurrence(after: today, through: tomorrow) == nil)
        var task = ScheduledTask(projectPath: "/tmp/project", name: "项目巡检", prompt: "检查项目状态", schedule: schedule)
        precondition(task.validationError(now: before) == nil)
        precondition(task.validationError(now: today) != nil)
        precondition(task.validationError(now: today, requireFutureDate: false) == nil)
        task.isPaused = true
        precondition(task.nextOccurrence(after: before) == nil)
        task.isPaused = false
        task.completedAt = today
        precondition(task.nextOccurrence(after: before) == nil)
        task.completedAt = nil
        print("PASS one-time schedules terminate and paused or completed tasks have no next execution")

        var previousTask = ScheduledTask(projectPath: "/tmp/project", name: "会话复用", prompt: "检查项目",
                                          newConversation: false)
        var editedTask = previousTask
        precondition(!editedTask.requiresSessionRetirement(comparedTo: previousTask))
        editedTask.agent = .claude
        precondition(editedTask.requiresSessionRetirement(comparedTo: previousTask),
                     "changing agents must retire the prior task-owned session")
        editedTask = previousTask
        editedTask.projectPath = "/tmp/other-project"
        precondition(editedTask.requiresSessionRetirement(comparedTo: previousTask),
                     "changing projects must retire the prior task-owned session")
        editedTask = previousTask
        editedTask.newConversation = true
        precondition(editedTask.requiresSessionRetirement(comparedTo: previousTask),
                     "switching to a fresh conversation must retire the reused slot")
        previousTask.newConversation = true
        precondition(!previousTask.requiresSessionRetirement(comparedTo: editedTask),
                     "switching to reuse mode can continue the most recent scheduled conversation")
        print("PASS session retirement follows task project, agent and conversation settings")

        let runThrough = date("2026-12-18T12:00:00Z")
        var dueTask = ScheduledTask(projectPath: "/tmp/project", name: "日报", prompt: "生成日报",
                                    schedule: ScheduledTaskSchedule(frequency: .daily, hour: 9, minute: 30,
                                                                    timeZoneIdentifier: "Asia/Shanghai"),
                                    createdAt: date("2026-12-16T00:00:00Z"))
        let latestDue = date("2026-12-18T01:30:00Z")
        dueTask.missedRunBehavior = .skip
        let skippedDue = dueTask.dueOccurrence(after: before, through: runThrough, interrupted: true)
        precondition(skippedDue == ScheduledTaskDueOccurrence(date: latestDue, trigger: .scheduled, shouldRun: false))
        dueTask.missedRunBehavior = .catchUp
        let catchUpDue = dueTask.dueOccurrence(after: before, through: runThrough, interrupted: true)
        precondition(catchUpDue == ScheduledTaskDueOccurrence(date: latestDue, trigger: .catchUp, shouldRun: true))
        let normalDue = dueTask.dueOccurrence(after: before, through: runThrough, interrupted: false)
        precondition(normalDue == ScheduledTaskDueOccurrence(date: latestDue, trigger: .scheduled, shouldRun: true))
        dueTask.lastScheduledAt = latestDue
        precondition(dueTask.dueOccurrence(after: before, through: runThrough, interrupted: false) == nil,
                     "a persisted last scheduled occurrence must not be evaluated twice")
        dueTask.lastScheduledAt = nil
        dueTask.isPaused = true
        precondition(dueTask.dueOccurrence(after: before, through: runThrough, interrupted: true) == nil)
        dueTask.isPaused = false
        dueTask.completedAt = runThrough
        precondition(dueTask.dueOccurrence(after: before, through: runThrough, interrupted: true) == nil)
        dueTask.completedAt = nil
        dueTask.createdAt = date("2020-01-01T00:00:00Z")
        precondition(dueTask.dueOccurrence(after: date("2020-01-01T00:00:00Z"), through: runThrough,
                                           interrupted: true)?.date == latestDue)
        dueTask.schedule.frequency = .once
        dueTask.schedule.onceDate = latestDue
        dueTask.schedule.hour = 1
        dueTask.schedule.minute = 30
        let oneTimeDue = dueTask.dueOccurrence(after: before, through: runThrough, interrupted: true)
        precondition(oneTimeDue?.shouldRun == true && oneTimeDue?.trigger == .catchUp)
        dueTask.lastScheduledAt = latestDue
        precondition(dueTask.dueOccurrence(after: before, through: runThrough, interrupted: true) == nil)
        print("PASS due evaluation handles missed-run policy, cursor deduplication and task state")

        task.schedule.timeZoneIdentifier = "Invalid/Zone"
        precondition(task.validationError(now: before) != nil)
        task.schedule.timeZoneIdentifier = "Asia/Shanghai"
        task.projectPath = "../outside"
        precondition(task.validationError(now: before) != nil)
        task.projectPath = "/tmp/project/../outside"
        precondition(task.validationError(now: before) != nil)
        task.projectPath = "/tmp/invalid\0path"
        precondition(task.validationError(now: before) != nil)
        task.projectPath = "/tmp/project"
        task.name = String(repeating: "a", count: 121)
        precondition(task.validationError(now: before) != nil)
        task.name = "项目巡检"
        task.prompt = String(repeating: "a", count: 65_537)
        precondition(task.validationError(now: before) != nil)
        task.prompt = "检查项目状态"
        print("PASS task input bounds and invalid paths or zones are rejected")

        let encoded = try JSONEncoder().encode(task)
        var object = try JSONSerialization.jsonObject(with: encoded) as! [String: Any]
        for key in ["agent", "newConversation", "notification", "missedRunBehavior", "isPaused", "createdAt", "updatedAt"] {
            object[key] = nil
        }
        let olderData = try JSONSerialization.data(withJSONObject: object)
        let olderTask = try JSONDecoder().decode(ScheduledTask.self, from: olderData)
        precondition(olderTask.agent == .codex && olderTask.newConversation && olderTask.notification == .important
                     && olderTask.missedRunBehavior == .skip && !olderTask.isPaused)
        print("PASS omitted optional settings restore safe scheduling defaults")

        let suiteName = "local.nullwave.tests.scheduled-tasks.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }
        let persistence = ScheduledTaskPersistence(defaults: defaults)
        let empty = try persistence.load()
        precondition(empty == ScheduledTaskSnapshot())
        let run = ScheduledTaskRun(taskID: task.id, projectPath: task.projectPath, taskName: task.name,
                                   trigger: .scheduled, status: .succeeded, scheduledAt: today,
                                   startedAt: today, finishedAt: today.addingTimeInterval(60),
                                   conversationID: "conversation-fixture", summary: "已完成检查")
        let snapshot = ScheduledTaskSnapshot(tasks: [task], runs: [run], lastCheckedAt: today)
        try persistence.save(snapshot)
        let restored = try persistence.load()
        precondition(restored == snapshot)
        var unsupported = snapshot
        unsupported.version = 2
        try persistence.save(unsupported)
        do {
            _ = try persistence.load()
            fatalError("unsupported versions must be reported")
        } catch ScheduledTaskStorageError.unsupportedVersion {}
        try persistence.save(snapshot)
        let validData = defaults.data(forKey: ScheduledTaskPersistence.saveKey)
        var oversized = snapshot
        oversized.runs[0].summary = String(repeating: "a", count: ScheduledTaskPersistence.maximumStoredBytes + 1)
        do {
            try persistence.save(oversized)
            fatalError("oversized storage must be rejected")
        } catch ScheduledTaskStorageError.tooLarge {}
        precondition(defaults.data(forKey: ScheduledTaskPersistence.saveKey) == validData,
                     "a failed save must preserve the previous snapshot")
        defaults.set(Data("broken".utf8), forKey: ScheduledTaskPersistence.saveKey)
        do {
            _ = try persistence.load()
            fatalError("corrupt storage must be reported")
        } catch is DecodingError {}
        try persistence.save(snapshot)
        let validatedData = defaults.data(forKey: ScheduledTaskPersistence.saveKey)
        var duplicateTask = snapshot
        duplicateTask.tasks.append(task)
        do {
            try persistence.save(duplicateTask)
            fatalError("duplicate task IDs must be rejected")
        } catch ScheduledTaskStorageError.invalidData {}
        var excessiveTasks = snapshot
        excessiveTasks.tasks = (0..<ScheduledTaskPersistence.maximumTasks + 1).map { index in
            ScheduledTask(projectPath: "/tmp/project", name: "任务 \(index)", prompt: "检查",
                          schedule: schedule, createdAt: before)
        }
        do {
            try persistence.save(excessiveTasks)
            fatalError("task limit must be explicit and enforced")
        } catch ScheduledTaskStorageError.invalidData {}
        var excessiveRuns = snapshot
        excessiveRuns.runs = (0..<ScheduledTaskPersistence.maximumRuns + 1).map { index in
            ScheduledTaskRun(taskID: task.id, projectPath: task.projectPath, taskName: "任务 \(index)", trigger: .manual)
        }
        do {
            try persistence.save(excessiveRuns)
            fatalError("run history limit must be explicit and enforced")
        } catch ScheduledTaskStorageError.invalidData {}
        var invalidTaskSnapshot = snapshot
        invalidTaskSnapshot.tasks[0].projectPath = "/tmp/project/../outside"
        do {
            try persistence.save(invalidTaskSnapshot)
            fatalError("invalid tasks must be rejected")
        } catch ScheduledTaskStorageError.invalidData {}
        precondition(defaults.data(forKey: ScheduledTaskPersistence.saveKey) == validatedData,
                     "validation failures must preserve the previous snapshot")
        print("PASS persistence round-trips history and preserves data when storage fails")
    }
}
