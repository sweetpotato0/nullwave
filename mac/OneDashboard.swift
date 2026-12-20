import Foundation
import SwiftUI

private enum DashInk {
    static var panel: Color { NWInk.panel }
    static var line: Color { NWInk.edge }
    static var quiet: Color { NWInk.muted }
    static var ink: Color { NWInk.text }
    static var blue: Color { NWInk.cyan }
    static var mint: Color { NWInk.emerald }
    static var peach: Color { NWInk.amber }
    static var violet: Color { OneStyle.accent(0, theme: ThemeAppearance.shared.effectiveTheme) }
}

struct UsageSample {
    let date: Date
    let model: String
    let total: Int
    let input: Int?
    let cached: Int?
    let written: Int?
    let output: Int?
}

struct DayKey: Hashable {
    let date: Date
    let model: String
}

struct Meter {
    var total = 0
    var count = 0
    var input = 0
    var cached = 0
    var written = 0
    var writtenCount = 0
    var output = 0
    var inputCount = 0
    var cachedCount = 0
    var outputCount = 0

    mutating func add(_ sample: UsageSample) {
        count += 1
        total += sample.total
        if let value = sample.input { input += value; inputCount += 1 }
        if let value = sample.cached { cached += value; cachedCount += 1 }
        if let value = sample.written { written += value; writtenCount += 1 }
        if let value = sample.output { output += value; outputCount += 1 }
    }

    mutating func merge(_ other: Meter) {
        total += other.total; count += other.count
        input += other.input; cached += other.cached; output += other.output
        written += other.written; writtenCount += other.writtenCount
        inputCount += other.inputCount; cachedCount += other.cachedCount; outputCount += other.outputCount
    }

    var fullInput: Bool { count > 0 && inputCount == count }
    var fullCache: Bool { count > 0 && cachedCount == count }
    var fullWrites: Bool { count > 0 && writtenCount == count }
    var fullOutput: Bool { count > 0 && outputCount == count }
}

private struct QuotaWindow {
    let name: String
    let used: Double
    let reset: Date?
}

private struct AccountQuota {
    let stamp: Date
    let windows: [QuotaWindow]
}

struct LogSummary {
    var activity: [DayKey: Set<String>] = [:]
    var usage: [DayKey: Meter] = [:]
    fileprivate var quota: AccountQuota?
    var totalUsage: SessionUsage?
    var lastUsage: SessionUsage?
    var contextWindow: Int?
    var latestEffort: String?
    var latestModel: String?
    var latestTotal: Int?
    var hasUsageGap = false
}

private struct RustRolloutActivity: Decodable {
    let date: Double
    let model: String
    let turn: String
}

private struct RustRolloutUsage: Decodable {
    let date: Double
    let model: String
    let total: Int
    let input: Int?
    let cached: Int?
    let written: Int?
    let output: Int?
}

private struct RustRolloutQuotaWindow: Decodable {
    let name: String
    let used: Double
    let reset: Double?
}

private struct RustRolloutEntry: Decodable {
    let id: String
    let activity: [RustRolloutActivity]
    let usage: [RustRolloutUsage]
    let quotaStamp: Double?
    let quota: [RustRolloutQuotaWindow]
    let latestModel: String?
    let latestEffort: String?
    let latestTotal: Int?
    let contextWindow: Int?
    let lastUsage: RustRolloutUsage?
    let totalUsage: RustRolloutUsage?
    let hasGap: Bool
}

private struct RolloutFileIdentity: Equatable {
    let device: UInt64?
    let inode: UInt64?

    init(_ attributes: [FileAttributeKey: Any]) {
        device = (attributes[.systemNumber] as? NSNumber)?.uint64Value
        inode = (attributes[.systemFileNumber] as? NSNumber)?.uint64Value
    }

    var isStable: Bool { device != nil && inode != nil }
}

private struct RolloutRevision: Equatable {
    let identity: RolloutFileIdentity
    let size: UInt64
    let modified: Date
    let path: String
    let forked: Bool
    let createdAt: Date?

    init?(_ thread: SessionThread) {
        guard let path = thread.rolloutPath,
              let attrs = try? FileManager.default.attributesOfItem(atPath: path),
              attrs[.type] as? FileAttributeType == .typeRegular,
              let size = (attrs[.size] as? NSNumber)?.uint64Value,
              let modified = attrs[.modificationDate] as? Date else { return nil }
        identity = RolloutFileIdentity(attrs)
        self.size = size
        self.modified = modified
        self.path = path
        forked = thread.forkedFromID != nil
        createdAt = forked ? thread.createdAt : nil
    }
}

private struct RolloutCacheEntry {
    let revision: RolloutRevision
    let value: LogSummary
}

// Rollout JSONL is scanned by workbench-core. Swift only receives compact,
// already aggregated activity and token samples for presentation.
actor DashboardIndex {
    static let shared = DashboardIndex(scanRollouts: invoke)
    private let scanRollouts: ([SessionThread]) async throws -> Data
    private typealias Request = (thread: SessionThread, revision: RolloutRevision)
    private var cache: [String: RolloutCacheEntry] = [:]
    private var currentScan: (requests: [String: Request], task: Task<[String: LogSummary], Never>)?

    init(scanRollouts: @escaping ([SessionThread]) async throws -> Data) {
        self.scanRollouts = scanRollouts
    }

    func read(_ threads: [SessionThread]) async -> [String: LogSummary] {
        guard !threads.isEmpty, !Task.isCancelled else { return [:] }
        var result: [String: LogSummary] = [:]
        var pending: [String: Request] = [:]
        for thread in threads {
            guard !Task.isCancelled else { return [:] }
            guard let revision = RolloutRevision(thread) else { continue }
            if let old = cache[thread.id], old.revision == revision {
                result[thread.id] = old.value
            } else {
                pending[thread.id] = (thread, revision)
            }
        }
        // Readers of the same revision share success and failure. The scanning
        // task clears its slot before waking them: awaiting a completed task
        // can otherwise retry synchronously and starve the cache writer.
        while !pending.isEmpty, let active = currentScan {
            let scanned = await active.task.value
            guard !Task.isCancelled else { return [:] }
            for (id, item) in pending where active.requests[id]?.revision == item.revision {
                result[id] = scanned[id]
                pending.removeValue(forKey: id)
            }
        }
        guard !pending.isEmpty, !Task.isCancelled else { return result }
        let task = Task { [pending] in
            defer { currentScan = nil }
            return await scan(pending)
        }
        currentScan = (pending, task)
        let scanned = await task.value
        guard !Task.isCancelled else { return [:] }
        result.merge(scanned) { _, new in new }
        return result
    }

    private func scan(_ pending: [String: Request]) async -> [String: LogSummary] {
        guard let data = try? await scanRollouts(pending.values.map(\.thread)),
              let entries = try? JSONDecoder().decode([RustRolloutEntry].self, from: data) else { return [:] }
        var result: [String: LogSummary] = [:]
        for entry in entries {
            guard let item = pending[entry.id], let current = RolloutRevision(item.thread),
                  current.identity == item.revision.identity,
                  current == item.revision || current.size > item.revision.size else { continue }
            let value = Self.logSummary(from: entry)
            // A running session may append while Rust reads. Return the snapshot,
            // but only cache an unchanged file so the next read sees new tokens.
            if current.identity.isStable && current == item.revision {
                if cache.count >= 256, cache[entry.id] == nil, let evicted = cache.keys.first {
                    cache.removeValue(forKey: evicted)
                }
                cache[entry.id] = RolloutCacheEntry(revision: current, value: value)
            }
            result[entry.id] = value
        }
        return result
    }

    private static func encodeField(_ value: Data, into output: inout Data) {
        output.append(Data("\(value.count):".utf8))
        output.append(value)
    }

    // Match the byte-count-prefixed fields and limits in src/rollout.rs.
    private static func encode(_ threads: [SessionThread]) throws -> Data {
        var data = Data()
        for thread in threads {
            encodeField(Data(thread.id.utf8), into: &data)
            encodeField(Data((thread.rolloutPath ?? "").utf8), into: &data)
            encodeField(Data((thread.forkedFromID == nil ? "0" : "1").utf8), into: &data)
            let created = thread.createdAt.map { String($0.timeIntervalSince1970) } ?? ""
            encodeField(Data(created.utf8), into: &data)
            guard data.count <= 2 * 1024 * 1024 else { throw CocoaError(.fileReadTooLarge) }
        }
        return data
    }

    private nonisolated static func invoke(_ threads: [SessionThread]) async throws -> Data {
        try await Task.detached(priority: .utility) {
            guard let binary = Bundle.main.executableURL?.deletingLastPathComponent()
                .appendingPathComponent("workbench-core") else {
                throw CocoaError(.fileNoSuchFile)
            }
            let request = try encode(threads)
            let process = Process()
            process.executableURL = binary
            process.arguments = ["rollout-usage", "--project", NSHomeDirectory()]
            let output = Pipe()
            let input = Pipe()
            process.standardOutput = output
            process.standardError = output
            process.standardInput = input
            try process.run()
            let writer = input.fileHandleForWriting
            let reader = output.fileHandleForReading
            defer {
                try? writer.close()
                try? reader.close()
                if process.isRunning { process.terminate() }
                process.waitUntilExit()
            }
            // rollout-usage consumes the entire bounded request before emitting JSON.
            try writer.write(contentsOf: request)
            try writer.close()
            var data = Data()
            while let chunk = try reader.read(upToCount: 64 * 1024), !chunk.isEmpty {
                guard data.count + chunk.count <= 8 * 1024 * 1024 + 1 else { throw CocoaError(.fileReadTooLarge) }
                data.append(chunk)
            }
            process.waitUntilExit()
            guard process.terminationStatus == 0 else { throw CocoaError(.fileReadUnknown) }
            return data
        }.value
    }

    private static func sessionUsage(_ value: RustRolloutUsage?) -> SessionUsage? {
        guard let value else { return nil }
        var fields: [String: Any] = ["total_tokens": value.total]
        if let input = value.input { fields["input_tokens"] = input }
        if let cached = value.cached { fields["cached_input_tokens"] = cached }
        if let written = value.written { fields["cache_write_input_tokens"] = written }
        if let output = value.output { fields["output_tokens"] = output }
        return SessionUsage(fields, nativeLog: true)
    }

    private static func logSummary(from entry: RustRolloutEntry) -> LogSummary {
        var summary = LogSummary()
        let calendar = Calendar.current
        for activity in entry.activity {
            let date = Date(timeIntervalSince1970: activity.date)
            let hour = calendar.dateInterval(of: .hour, for: date)?.start ?? date
            summary.activity[DayKey(date: hour, model: activity.model), default: []].insert(activity.turn)
        }
        for sample in entry.usage {
            let date = Date(timeIntervalSince1970: sample.date)
            let value = UsageSample(date: date, model: sample.model, total: sample.total,
                                    input: sample.input, cached: sample.cached,
                                    written: sample.written, output: sample.output)
            summary.usage[DayKey(date: calendar.dateInterval(of: .hour, for: date)?.start ?? date,
                                 model: sample.model), default: Meter()].add(value)
        }
        if let stamp = entry.quotaStamp {
            let windows = entry.quota.map {
                QuotaWindow(name: $0.name, used: $0.used,
                            reset: $0.reset.map { Date(timeIntervalSince1970: $0) })
            }
            summary.quota = AccountQuota(stamp: Date(timeIntervalSince1970: stamp), windows: windows)
        }
        summary.totalUsage = sessionUsage(entry.totalUsage)
        summary.lastUsage = sessionUsage(entry.lastUsage)
        summary.contextWindow = entry.contextWindow
        summary.latestEffort = entry.latestEffort
        summary.latestModel = entry.latestModel
        summary.latestTotal = entry.latestTotal
        summary.hasUsageGap = entry.hasGap
        return summary
    }
}

private enum DashPeriod: String, CaseIterable {
    case overview = "概览", today = "今天", yesterday = "昨天", week = "7 天", month = "30 天", year = "1 年"

    func range(in calendar: Calendar, now: Date) -> DateInterval {
        let today = calendar.startOfDay(for: now)
        let end = self == .yesterday ? today : calendar.date(byAdding: .day, value: 1, to: today)!
        let past: Date
        switch self {
        case .today, .yesterday: past = calendar.date(byAdding: .day, value: -1, to: end)!
        case .week: past = calendar.date(byAdding: .day, value: -7, to: end)!
        case .month: past = calendar.date(byAdding: .day, value: -30, to: end)!
        case .overview, .year: past = calendar.date(byAdding: .year, value: -1, to: end)!
        }
        return DateInterval(start: past, end: end)
    }
}

private struct DashboardTotals {
    var byBucket: [Date: Meter] = [:]
    var sessions: [Date: Set<String>] = [:]
    var byModel: [String: Meter] = [:]
    var byProject: [String: Meter] = [:]
    var projectSessions: [String: Set<String>] = [:]
    var modelSessions: [String: Set<String>] = [:]
    var allSessions = Set<String>()
    var total = Meter()
    var knownUsage = Set<String>()
    var days = Set<Date>()
    var quota: AccountQuota?
    var partial = false
}

private final class DashboardTotalsCache {
    var key: Int?
    var value: DashboardTotals?
}

private enum DashMeasure: String, CaseIterable {
    case requests = "请求数", tokens = "Tokens", sessions = "活跃会话"
}
private enum DashGroup: String, CaseIterable { case model = "按模型", project = "按项目" }

@MainActor
struct OneDashboard: View {
    @ObservedObject var shelf: ProjectShelf
    @ObservedObject var workspace: Workspace
    @State private var period: DashPeriod = .overview
    @State private var measure: DashMeasure = .requests
    @State private var group: DashGroup = .model
    @State private var filterModel: String?
    @State private var filterProject: URL?
    @State private var selectedBucket: Date?
    @State private var showComposition = false
    @State private var showingAllGroups = false
    @State private var loading = false
    @State private var refresh = 0
    @State private var indexedOnce = false
    @State private var logs: [String: LogSummary] = [:]
    @State private var logsRevision = 0
    @State private var totalsCache = DashboardTotalsCache()

    private var calendar: Calendar { .current }
    private var range: DateInterval {
        if period == .overview {
            let today = calendar.startOfDay(for: Date())
            let firstSeen = sourceRows.compactMap { $0.createdAt ?? $0.updatedAt }.min() ?? today
            let start = min(today, calendar.startOfDay(for: firstSeen))
            return DateInterval(start: start, end: calendar.date(byAdding: .day, value: 1, to: today)!)
        }
        return period.range(in: calendar, now: Date())
    }
    private var hourly: Bool { period == .today || period == .yesterday }
    private var visibleProjects: [Workspace] {
        shelf.projects.filter { filterProject == nil || filterProject == $0.projectURL }
    }
    private func rows(in owner: Workspace) -> [SessionThread] {
        var rows = Dictionary(uniqueKeysWithValues: owner.history.map { ($0.id, $0) })
        for slot in owner.slots {
            guard let id = slot.session.threadID, rows[id]?.rolloutPath == nil,
                  let row = slot.session.threads.first(where: { $0.id == id }) else { continue }
            rows[id] = row
        }
        return Array(rows.values)
    }
    private var sourceRows: [SessionThread] { visibleProjects.flatMap { rows(in: $0) } }
    private var updateKey: Int {
        var h = Hasher(); h.combine(refresh)
        for owner in shelf.projects {
            h.combine(owner.projectURL)
            for row in owner.history { h.combine(row.id); h.combine(row.updatedAt) }
            for slot in owner.slots { h.combine(slot.session.threadID) }
        }
        return h.finalize()
    }
    private var liveUsageKey: Int {
        var h = Hasher()
        for owner in visibleProjects {
            for slot in owner.slots {
                let session = slot.session
                h.combine(session.threadID)
                h.combine(session.tokens)
                h.combine(session.liveUsage.count)
                h.combine(session.lastUsage?.input)
                h.combine(session.lastUsage?.cachedInput)
                h.combine(session.lastUsage?.cacheWriteInput)
                h.combine(session.lastUsage?.output)
                h.combine(session.liveUsage.last?.date)
                h.combine(session.liveUsage.last?.model)
            }
        }
        return h.finalize()
    }
    private var models: [String] {
        var values = Set(sourceRows.compactMap(\.model))
        for row in sourceRows {
            guard let log = logs[row.id] else { continue }
            values.formUnion(log.usage.keys.map(\.model))
            for (key, ids) in log.activity where !ids.isEmpty { values.insert(key.model) }
        }
        return values.sorted()
    }

    private func aggregate(dataKey: Int, liveKey: Int) -> DashboardTotals {
        var keyHasher = Hasher()
        keyHasher.combine(dataKey)
        keyHasher.combine(liveKey)
        keyHasher.combine(logsRevision)
        keyHasher.combine(period.rawValue)
        keyHasher.combine(calendar.startOfDay(for: Date()))
        keyHasher.combine(calendar.timeZone.identifier)
        keyHasher.combine(filterModel)
        keyHasher.combine(filterProject)
        let key = keyHasher.finalize()
        if totalsCache.key == key, let cached = totalsCache.value { return cached }

        let bounds = range, cal = calendar
        var values = DashboardTotals()
        var projectsByThread: [String: String] = [:]
        for owner in visibleProjects {
            if let path = owner.projectURL?.path {
                for row in rows(in: owner) { projectsByThread[row.id] = path }
            }
        }
        func matches(_ date: Date, _ model: String) -> Bool {
            date >= bounds.start && date < bounds.end && (filterModel == nil || filterModel == model)
        }
        func bucket(_ date: Date) -> Date {
            hourly ? (cal.dateInterval(of: .hour, for: date)?.start ?? date) : cal.startOfDay(for: date)
        }
        func addActivity(_ date: Date, _ model: String, _ id: String) {
            guard matches(date, model) else { return }
            values.sessions[bucket(date), default: []].insert(id)
            values.modelSessions[model, default: []].insert(id)
            if let path = projectsByThread[id] { values.projectSessions[path, default: []].insert(id) }
            values.allSessions.insert(id)
            values.days.insert(cal.startOfDay(for: date))
        }
        let live = Dictionary(visibleProjects.flatMap(\.slots).compactMap { slot -> (String, Session)? in
            guard let id = slot.session.threadID else { return nil }
            return (id, slot.session)
        }, uniquingKeysWith: { first, _ in first })
        for row in sourceRows {
            let log = logs[row.id]
            if let q = log?.quota, q.stamp > (values.quota?.stamp ?? .distantPast) { values.quota = q }
            if let log {
                for (key, ids) in log.activity where !ids.isEmpty { addActivity(key.date, key.model, row.id) }
            } else if let date = row.updatedAt {
                addActivity(date, row.model ?? "未标记模型", row.id)
                if matches(date, row.model ?? "未标记模型") { values.partial = true }
            }
            for (key, data) in log?.usage ?? [:] where matches(key.date, key.model) {
                values.total.merge(data)
                values.byBucket[bucket(key.date), default: Meter()].merge(data)
                values.byModel[key.model, default: Meter()].merge(data)
                if let path = projectsByThread[row.id] { values.byProject[path, default: Meter()].merge(data) }
                values.knownUsage.insert(row.id)
                addActivity(key.date, key.model, row.id)
            }
            // Live and persisted events report the same cumulative counters. Only
            // include responses beyond the last on-disk sample to avoid double counting.
            for sample in live[row.id]?.liveUsage ?? [] where sample.cumulativeTotal > (log?.latestTotal ?? 0) {
                guard matches(sample.date, sample.model) else { continue }
                let part = UsageSample(date: sample.date, model: sample.model, total: sample.usage.total,
                                       input: sample.usage.input, cached: sample.usage.cachedInput,
                                       written: sample.usage.cacheWriteInput, output: sample.usage.output)
                var meter = Meter()
                meter.add(part)
                values.total.add(part)
                values.byBucket[bucket(part.date), default: Meter()].add(part)
                values.byModel[part.model, default: Meter()].add(part)
                if let path = projectsByThread[row.id] { values.byProject[path, default: Meter()].add(part) }
                values.knownUsage.insert(row.id)
                addActivity(part.date, part.model, row.id)
            }
            if log?.hasUsageGap == true { values.partial = true }
        }
        totalsCache.key = key
        totalsCache.value = values
        return values
    }

    var body: some View {
        let dataKey = updateKey
        let stats = aggregate(dataKey: dataKey, liveKey: liveUsageKey)
        GeometryReader { geometry in
            let inset: CGFloat = geometry.size.width < 540 ? 12 : 24
            let contentWidth = min(1432, max(0, geometry.size.width - inset * 2))
            let wide = contentWidth >= 830
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    header
                    filters
                    HStack(spacing: 8) {
                        Circle().fill(stats.partial ? DashInk.peach : DashInk.mint).frame(width: 5, height: 5)
                        Text("\(period == .overview ? "All" : dateText(range.start)) – \(dateText(range.end.addingTimeInterval(-1)))")
                        if stats.partial { Text("部分记录") }
                        Spacer()
                        if loading { ProgressView().controlSize(.small) }
                        Text("\(stats.knownUsage.count) / \(stats.allSessions.count) 个会话已计入")
                    }
                    .font(.system(size: 10)).foregroundColor(DashInk.quiet).padding(.top, 3)
                    kpis(stats, compact: contentWidth < 650).padding(.top, 4)
                    if wide {
                        HStack(alignment: .top, spacing: 20) {
                            trend(stats, tall: true).frame(width: (contentWidth - 20) * 0.578)
                            distribution(stats, tall: true)
                        }
                        HStack(alignment: .top, spacing: 20) { composition(stats); quota(stats) }
                    } else {
                        trend(stats, tall: false); distribution(stats, tall: false)
                        if contentWidth >= 600 {
                            HStack(alignment: .top, spacing: 12) { composition(stats); quota(stats) }
                        } else { composition(stats); quota(stats) }
                    }
                    if period == .overview { heatmap(stats) }
                }
                .frame(width: contentWidth)
                .padding(.vertical, 29)
                .frame(maxWidth: .infinity)
            }
        }
        .foregroundColor(DashInk.ink)
        .task(id: dataKey) {
            loading = true
            if indexedOnce {
                try? await Task.sleep(nanoseconds: 180_000_000)
                guard !Task.isCancelled else { return }
            }
            indexedOnce = true
            let threads = shelf.projects.flatMap { rows(in: $0) }
            let entries = await DashboardIndex.shared.read(threads)
            guard !Task.isCancelled else { return }
            logs = entries
            logsRevision &+= 1
            loading = false
        }
        .onChange(of: filterProject) { _ in filterModel = nil; selectedBucket = nil }
        .onChange(of: period) { _ in selectedBucket = nil }
        .onChange(of: filterModel) { _ in selectedBucket = nil }
    }

    private var header: some View {
        HStack(spacing: 10) {
            Text("用量分析").font(.system(size: 30, weight: .bold)).tracking(-1.2)
            HStack(spacing: 5) {
                Circle().fill(sourceRows.isEmpty ? DashInk.quiet : DashInk.mint).frame(width: 6, height: 6)
                Text("\(sourceRows.count) 个会话").font(.system(size: 11))
            }.padding(.horizontal, 8).padding(.vertical, 4).foregroundColor(DashInk.quiet)
            Spacer()
            Button { for owner in visibleProjects { owner.refreshHistory() }; refresh += 1 } label: {
                Label("刷新", systemImage: "arrow.clockwise").font(.system(size: 11))
            }.buttonStyle(.plain).dashControl()
        }
    }

    private var filters: some View {
        VStack(alignment: .leading, spacing: 5) {
            ViewThatFits(in: .horizontal) {
                HStack { periodBar; Spacer(); menus }
                VStack(alignment: .leading, spacing: 8) { periodBar; menus }
            }
            Rectangle().fill(DashInk.line).frame(height: 1)
        }
    }

    private var periodBar: some View {
        HStack(spacing: 14) { ForEach(DashPeriod.allCases, id: \.rawValue) { selection in
            Button { period = selection } label: {
                VStack(spacing: 6) {
                    Text(selection.rawValue).fixedSize().font(.system(size: 13, weight: .medium))
                        .foregroundColor(period == selection ? DashInk.ink : DashInk.quiet)
                    Rectangle().fill(period == selection ? DashInk.blue : .clear).frame(height: 2)
                }.fixedSize(horizontal: true, vertical: false)
            }.buttonStyle(.plain)
        } }
    }

    private var menus: some View {
        HStack(spacing: 6) {
            Menu {
                Button("全部项目") { filterProject = nil }
                ForEach(shelf.projects, id: \.projectURL) { owner in
                    if let url = owner.projectURL {
                        Button(projectLabel(url.path)) { filterProject = url }
                    }
                }
            } label: { Text(filterProject.map { projectLabel($0.path) } ?? "全部项目") }
                .menuStyle(.borderlessButton).fixedSize().dashControl()
            Menu {
                Button("全部模型") { filterModel = nil }
                ForEach(models, id: \.self) { model in Button(model) { filterModel = model } }
            } label: { Text(filterModel ?? "全部模型") }
            .menuStyle(.borderlessButton).fixedSize().dashControl()
        }
    }

    private func kpis(_ stats: DashboardTotals, compact: Bool) -> some View {
        let meter = stats.total
        let hit = meter.fullInput && meter.fullCache && meter.input > 0 ? String(format: "%.1f%%", 100 * Double(meter.cached) / Double(meter.input)) : "—"
        let cols = Array(repeating: GridItem(.flexible(), spacing: 9, alignment: .leading), count: compact ? 2 : 4)
        return LazyVGrid(columns: cols, alignment: .leading, spacing: 9) {
            kpi("arrow.up.right.circle.fill", "请求次数", meter.count.formatted(), "本周期已记录请求", DashInk.blue)
            kpi("circle.hexagongrid.fill", "累计 Token", meter.count > 0 ? abbreviated(meter.total) : "—", "输入、缓存与输出总量", DashInk.violet)
            kpi("square.3.layers.3d.fill", "活跃会话", "\(stats.allSessions.count)", "\(stats.days.count) 个活跃日期", DashInk.mint)
            kpi("gauge.with.dots.needle.67percent", "缓存命中率", hit, "缓存读取 / 输入 Token", DashInk.peach)
        }
    }

    private func kpi(_ icon: String, _ title: String, _ value: String, _ note: String, _ color: Color) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Image(systemName: icon).font(.system(size: 12, weight: .semibold)).foregroundStyle(color)
                    .frame(width: 27, height: 27)
                    .background(color.opacity(0.12), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                Text(title).font(.system(size: 11, weight: .medium)).foregroundStyle(DashInk.quiet)
                Spacer(minLength: 0)
                Circle().fill(color.opacity(0.72)).frame(width: 4, height: 4)
            }
            Text(verbatim: value).font(.system(size: 25, weight: .semibold, design: .rounded))
                .monospacedDigit().tracking(-0.8).foregroundStyle(DashInk.ink).lineLimit(1).minimumScaleFactor(0.72)
            Text(note).font(.system(size: 9.5)).foregroundStyle(DashInk.quiet).lineLimit(1)
        }
        .padding(13).frame(minHeight: 104, alignment: .leading)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            LinearGradient(colors: [color.opacity(0.075), DashInk.panel.opacity(0.96), DashInk.panel],
                           startPoint: .topLeading, endPoint: .bottomTrailing),
            in: RoundedRectangle(cornerRadius: 12, style: .continuous)
        )
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous)
            .strokeBorder(color.opacity(0.13), lineWidth: 0.8))
    }

    private func heatmap(_ stats: DashboardTotals) -> some View {
        let heatRange = DashPeriod.year.range(in: calendar, now: Date())
        let start = calendar.dateInterval(of: .weekOfYear, for: heatRange.start)!.start
        let days = calendar.dateComponents([.day], from: start, to: heatRange.end).day ?? 365
        let weeks = Int(ceil(Double(days) / 7))
        let today = calendar.startOfDay(for: Date())
        let counts = stats.byBucket.mapValues(\.count)
        let peak = max(1, counts.values.max() ?? 1)
        let selection = selectedBucket
        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                HStack(spacing: 10) {
                    Text("每日请求活动").dashTitle()
                    Text("按本地自然日查看请求量").dashSub()
                }
                Spacer()
                Text("少").dashSub()
                ForEach(0..<5, id: \.self) { level in
                    RoundedRectangle(cornerRadius: 2).fill(heatColor(level)).frame(width: 9, height: 9)
                }
                Text("多").dashSub()
            }
            HStack(spacing: 5) {
                VStack(spacing: 0) {
                    Spacer().frame(height: 23)
                    ForEach(0..<7, id: \.self) { row in
                        Text(["日","一","二","三","四","五","六"][(calendar.component(.weekday, from: start) - 1 + row) % 7])
                            .font(.system(size: 8)).foregroundColor(DashInk.quiet).frame(height: 16)
                    }
                }
                GeometryReader { geo in
                    let cellW = geo.size.width / CGFloat(weeks)
                    ZStack(alignment: .topLeading) {
                        Canvas { context, size in
                            var lastMonth = -1
                            for col in 0..<weeks {
                                for row in 0..<7 {
                                    let offset = col * 7 + row
                                    guard let day = calendar.date(byAdding: .day, value: offset, to: start), day >= heatRange.start, day <= today else { continue }
                                    let month = calendar.component(.month, from: day)
                                    if month != lastMonth && row == 0 {
                                        lastMonth = month
                                        context.draw(Text("\(month) 月").font(.system(size: 8)).foregroundColor(DashInk.quiet), at: CGPoint(x: CGFloat(col) * cellW, y: 4), anchor: .leading)
                                    }
                                    let count = counts[day] ?? 0
                                    let level = count == 0 ? 0 : max(1, Int(ceil(Double(count) / Double(peak) * 4)))
                                    let rect = CGRect(x: CGFloat(col) * cellW, y: CGFloat(row) * 16 + 23, width: max(1, cellW - 3), height: 13)
                                    context.fill(Path(roundedRect: rect, cornerRadius: 1.4), with: .color(heatColor(level)))
                                    if day == selection { context.stroke(Path(roundedRect: rect, cornerRadius: 1.4), with: .color(.white), lineWidth: 1) }
                                }
                            }
                        }
                        .contentShape(Rectangle()).gesture(SpatialTapGesture().onEnded { value in
                            guard value.location.y >= 23 else { return }
                            let col = min(weeks - 1, max(0, Int(value.location.x / cellW)))
                            let row = min(6, Int((value.location.y - 23) / 16))
                            if let day = calendar.date(byAdding: .day, value: col * 7 + row, to: start), day >= heatRange.start, day <= today { selectedBucket = day }
                        })
                    }
                }
            }.frame(height: 135)
        }.dashPanel()
    }

    private func heatColor(_ level: Int) -> Color {
        [DashInk.line, OneStyle.ink(0x324f31), OneStyle.ink(0x557b41), OneStyle.ink(0x7ba94d), DashInk.blue][level]
    }

    private func trend(_ stats: DashboardTotals, tall: Bool) -> some View {
        let interval = range, step: Calendar.Component = hourly ? .hour : .day
        let count = calendar.dateComponents([step], from: interval.start, to: interval.end).value(for: step) ?? 1
        let dates = (0..<count).compactMap { calendar.date(byAdding: step, value: $0, to: interval.start) }
        let vals = dates.map { date -> Double in
            switch measure {
            case .requests: return Double(stats.byBucket[date]?.count ?? 0)
            case .tokens: return Double(stats.byBucket[date]?.total ?? 0)
            case .sessions: return Double(stats.sessions[date]?.count ?? 0)
            }
        }
        let maximum = vals.max() ?? 0
        return VStack(alignment: .leading, spacing: 8) {
            ViewThatFits(in: .horizontal) {
                HStack { trendTitle; Spacer(); measureSelector }
                VStack(alignment: .leading, spacing: 7) { trendTitle; measureSelector }
            }
            HStack(alignment: .top, spacing: 6) {
                VStack(alignment: .trailing) {
                    Text(maximum == 0 ? "—" : (measure == .tokens ? abbreviated(Int(maximum)) : Int(maximum).formatted()))
                    Spacer(); Text("0")
                }.font(.system(size: 9, design: .monospaced)).foregroundColor(DashInk.quiet)
                GeometryReader { geo in
                    Canvas { context, size in
                        for tick in 0...3 {
                            let y = CGFloat(tick) * (size.height - 1) / 3
                            var p = Path(); p.move(to: CGPoint(x: 0, y: y)); p.addLine(to: CGPoint(x: size.width, y: y))
                            context.stroke(p, with: .color(DashInk.line), style: StrokeStyle(lineWidth: 0.8, dash: [3,4]))
                        }
                        let unit = size.width / CGFloat(max(1, dates.count))
                        for (i, value) in vals.enumerated() where value > 0 && maximum > 0 {
                            let height = CGFloat(value) / CGFloat(maximum) * (size.height - 5)
                            let width = min(23, max(1, unit * 0.72))
                            let rect = CGRect(x: CGFloat(i) * unit + (unit - width) / 2, y: size.height - height, width: width, height: height)
                            if showComposition && measure == .tokens, let d = stats.byBucket[dates[i]],
                               d.fullInput && d.fullOutput && d.fullCache && d.total > 0 {
                                let writeCount = d.fullWrites ? d.written : 0
                                let segments: [(Int, Color)] = [(max(0, d.input - d.cached - writeCount), DashInk.blue),
                                    (d.cached, DashInk.blue.opacity(0.68)), (writeCount, DashInk.violet),
                                    (d.output, DashInk.mint), (max(0, d.total - d.input - d.output), DashInk.quiet)]
                                var bottom = rect.maxY
                                for (value, color) in segments where value > 0 {
                                    let height = rect.height * CGFloat(value) / CGFloat(d.total)
                                    bottom -= height
                                    context.fill(Path(CGRect(x: rect.minX, y: bottom, width: rect.width, height: height)), with: .color(color))
                                }
                            } else {
                                let color = measure == .tokens ? DashInk.blue : (measure == .requests ? DashInk.mint : DashInk.violet)
                                context.fill(Path(roundedRect: rect, cornerRadius: min(2, width / 2)), with: .color(color))
                            }
                        }
                        if let selectedBucket, let i = dates.firstIndex(of: selectedBucket) {
                            let x = (CGFloat(i) + 0.5) * unit
                            var p = Path(); p.move(to: CGPoint(x: x, y: 0)); p.addLine(to: CGPoint(x: x, y: size.height))
                            context.stroke(p, with: .color(DashInk.mint), style: StrokeStyle(lineWidth: 1, dash: [2, 2]))
                        }
                    }
                    .overlay { if maximum == 0 { Text(measure == .requests ? "此周期暂无请求记录" : "此周期暂无记录").dashSub().allowsHitTesting(false) } }
                    .contentShape(Rectangle()).gesture(SpatialTapGesture().onEnded { value in
                        guard !dates.isEmpty && geo.size.width > 0 else { return }
                        let i = min(dates.count - 1, max(0, Int(value.location.x / geo.size.width * CGFloat(dates.count))))
                        selectedBucket = dates[i]
                    })
                }
            }.frame(height: tall ? 244 : 146)
            HStack {
                Text(dates.first.map { bucketLabel($0) } ?? "").dashSub()
                Spacer()
                Text(dates.last.map { bucketLabel($0) } ?? "").dashSub()
            }
            if let day = selectedBucket {
                let n = stats.byBucket[day].map { abbreviated($0.total) } ?? "—"
                let requests = stats.byBucket[day]?.count ?? 0
                Text("\(bucketLabel(day))  ·  \(requests.formatted()) 次请求  ·  \(stats.sessions[day]?.count ?? 0) 个会话  ·  \(n) Tokens").dashSub()
            }
        }.frame(minHeight: tall ? 322 : 205, alignment: .topLeading).dashPanel()
    }
    private var trendTitle: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(hourly ? "小时分布" : "每日记录").dashTitle()
            Text(hourly ? "本地自然日的每小时记录" : "点击柱状图，查看当天数据").dashSub()
        }
    }
    private var measureSelector: some View {
        HStack(spacing: 7) {
            HStack(spacing: 3) {
                ForEach(DashMeasure.allCases, id: \.rawValue) { m in
                    Button(m.rawValue) { measure = m }.buttonStyle(.plain).dashSegment(m == measure)
                }
            }
            .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(DashInk.line))
            Button(showComposition ? "单色显示" : "Token 构成") {
                showComposition.toggle()
                if showComposition { measure = .tokens }
            }.buttonStyle(.plain).dashControl()
        }
    }
    private func distribution(_ stats: DashboardTotals, tall: Bool) -> some View {
        let rows: [(String, Meter, Int)]
        switch group {
        case .project:
            rows = stats.projectSessions.keys.map {
                (projectLabel($0), stats.byProject[$0] ?? Meter(), stats.projectSessions[$0]?.count ?? 0)
            }.sorted { $0.1.count == $1.1.count ? $0.1.total > $1.1.total : $0.1.count > $1.1.count }
        case .model:
            rows = Set(stats.byModel.keys).union(stats.modelSessions.keys).map {
                ($0, stats.byModel[$0] ?? Meter(), stats.modelSessions[$0]?.count ?? 0)
            }.sorted { $0.1.count == $1.1.count ? $0.1.total > $1.1.total : $0.1.count > $1.1.count }
        }
        return VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 2) {
                ForEach(DashGroup.allCases, id: \.rawValue) { g in
                    Button(g.rawValue) { group = g }.buttonStyle(.plain).dashSegment(group == g)
                }
                Spacer()
                Button(showingAllGroups ? "收起" : "查看全部") { showingAllGroups.toggle() }
                    .buttonStyle(.plain).font(.system(size: 10)).foregroundColor(DashInk.blue)
            }
            if rows.isEmpty { Text("当前筛选暂无记录").dashSub() }
            ForEach(Array(rows.prefix(showingAllGroups ? rows.count : 4).enumerated()), id: \.element.0) { _, row in
                VStack(alignment: .leading, spacing: 7) {
                    HStack {
                        Label(row.0, systemImage: group == .project ? "folder" : "sparkles").lineLimit(1)
                        Spacer()
                        Text("\(row.1.count.formatted()) 次请求")
                            .font(.system(size: 10, weight: .semibold, design: .rounded))
                            .monospacedDigit().foregroundStyle(DashInk.ink)
                    }.font(.system(size: 11))
                    HStack(spacing: 5) {
                        Text("\(abbreviated(row.1.total)) Tokens")
                        Text("·")
                        Text("\(row.2) 个会话")
                        Spacer(minLength: 0)
                    }
                    .font(.system(size: 9)).foregroundStyle(DashInk.quiet)
                    GeometryReader { geom in
                        Capsule().fill(DashInk.line).overlay(alignment: .leading) {
                            if let maxVal = rows.map({ $0.1.count }).max(), maxVal > 0 {
                                Capsule().fill(LinearGradient(colors: [DashInk.blue, DashInk.mint], startPoint: .leading, endPoint: .trailing))
                                    .frame(width: geom.size.width * CGFloat(row.1.count) / CGFloat(maxVal))
                            }
                        }
                    }.frame(height: 4)
                }
            }
            Spacer(minLength: 0)
        }.frame(minHeight: tall ? 300 : 180, alignment: .topLeading).dashPanel()
    }
    private func composition(_ stats: DashboardTotals) -> some View {
        let m = stats.total
        let remainder = m.fullInput && m.fullOutput ? max(0, m.total - m.input - m.output) : nil
        let parts: [(String, Int?, Color)] = [
            ("输入", m.fullInput && m.fullCache ? max(0, m.input - m.cached - (m.fullWrites ? m.written : 0)) : nil, DashInk.blue),
            ("缓存读取", m.fullCache ? m.cached : nil, DashInk.blue.opacity(0.68)),
            ("缓存写入", m.fullWrites ? m.written : nil, DashInk.violet),
            ("输出", m.fullOutput ? m.output : nil, DashInk.mint),
            ("其他", remainder, DashInk.quiet)]
        return VStack(alignment: .leading, spacing: 9) {
            HStack {
                Text("Token 构成").dashTitle(); Spacer()
                Text("\(m.count.formatted()) 次请求")
                    .font(.system(size: 10, weight: .medium, design: .rounded))
                    .monospacedDigit().foregroundStyle(DashInk.blue)
                    .padding(.horizontal, 8).padding(.vertical, 4)
                    .background(DashInk.blue.opacity(0.1), in: Capsule())
                if m.fullCache && m.fullInput && m.input > 0 {
                    Text(String(format: "缓存 %.1f%%", 100 * Double(m.cached) / Double(m.input)))
                        .font(.system(size: 10, weight: .medium)).foregroundColor(DashInk.mint)
                        .padding(.horizontal, 8).padding(.vertical, 4).background(DashInk.mint.opacity(0.09), in: Capsule())
                }
            }
            Text("输入、缓存与输出的 Token 分布").dashSub()
            GeometryReader { geo in
                HStack(spacing: 0) { ForEach(parts, id: \.0) { row in
                    if let value = row.1, value > 0, m.total > 0 {
                        row.2.frame(width: geo.size.width * min(1, CGFloat(value) / CGFloat(m.total)))
                    }
                } }
            }.frame(height: 14).background(DashInk.line).clipShape(RoundedRectangle(cornerRadius: 3))
            ForEach(parts, id: \.0) { row in
                HStack { RoundedRectangle(cornerRadius: 2).fill(row.2).frame(width: 7, height: 7)
                    Text(row.0); Spacer()
                    Text(row.1.map { value in
                        m.total > 0 ? abbreviated(value) + String(format: " (%.1f%%)", 100 * Double(value) / Double(m.total)) : abbreviated(value)
                    } ?? "—").monospacedDigit()
                }.font(.system(size: 11)).foregroundColor(DashInk.quiet).frame(minHeight: 20)
            }
        }.frame(minHeight: 238, alignment: .topLeading).dashPanel()
    }
    private func quota(_ stats: DashboardTotals) -> some View {
        VStack(alignment: .leading, spacing: 9) {
            HStack { Text("账号配额").dashTitle(); Spacer(); Text("当前快照，与上方历史日期独立").dashSub() }
            if let quota = stats.quota {
                Text("最近一次 Codex 快照 · " + quota.stamp.formatted(date: .abbreviated, time: .shortened)).dashSub()
                ForEach(Array(quota.windows.enumerated()), id: \.offset) { _, q in
                    HStack { Text("Codex · " + q.name); Spacer(); Text(String(format: "已用 %.0f%%", q.used)) }.font(.system(size: 11))
                    ProgressView(value: min(100, max(0, q.used)), total: 100).tint(DashInk.mint)
                    if let reset = q.reset { Text("重置 " + reset.formatted(date: .abbreviated, time: .shortened)).dashSub() }
                }
            } else {
                Spacer()
                VStack(spacing: 8) {
                    Image(systemName: "gauge.medium").font(.system(size: 15))
                    Text("当前没有可核对的账号配额快照").dashSub()
                }.foregroundColor(DashInk.quiet).frame(maxWidth: .infinity)
            }
            Spacer(minLength: 0)
        }.frame(minHeight: 238, alignment: .topLeading).dashPanel()
    }

    private func projectLabel(_ path: String) -> String {
        let url = URL(fileURLWithPath: path)
        let name = url.lastPathComponent
        let duplicate = shelf.projects.filter { $0.projectURL?.lastPathComponent == name }.count > 1
        return duplicate ? url.deletingLastPathComponent().lastPathComponent + "/" + name : name
    }

    private func dateText(_ date: Date) -> String {
        let f = DateFormatter(); f.locale = Locale(identifier: "en_US_POSIX"); f.calendar = calendar; f.dateFormat = "yyyy-MM-dd"
        return f.string(from: date)
    }
    private func bucketLabel(_ date: Date) -> String {
        hourly ? date.formatted(date: .omitted, time: .shortened) : date.formatted(.dateTime.month().day())
    }
    private func abbreviated(_ count: Int) -> String {
        if count >= 1_000_000_000 { return String(format: "%.2fB", Double(count) / 1_000_000_000) }
        if count >= 1_000_000 { return String(format: "%.1fM", Double(count) / 1_000_000) }
        if count >= 1_000 { return String(format: "%.1fK", Double(count) / 1_000) }
        return String(count)
    }
}

private extension View {
    func dashPanel() -> some View {
        padding(16).frame(maxWidth: .infinity, alignment: .leading)
            .background(DashInk.panel, in: RoundedRectangle(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(DashInk.line))
    }
    func dashTitle() -> some View { font(.system(size: 14, weight: .semibold)).foregroundColor(DashInk.ink) }
    func dashSub() -> some View { font(.system(size: 10)).foregroundColor(DashInk.quiet) }
    func dashControl() -> some View {
        font(.system(size: 11)).padding(.horizontal, 8).padding(.vertical, 5)
            .background(RoundedRectangle(cornerRadius: 7).fill(DashInk.panel))
            .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(DashInk.line))
    }
    func dashSegment(_ selected: Bool) -> some View {
        font(.system(size: 10, weight: selected ? .semibold : .regular))
            .foregroundColor(selected ? DashInk.ink : DashInk.quiet)
            .padding(.horizontal, 6).padding(.vertical, 4)
            .background(RoundedRectangle(cornerRadius: 7).fill(selected ? DashInk.line : .clear))
    }
}
