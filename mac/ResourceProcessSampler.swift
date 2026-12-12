import Darwin
import Foundation

struct ResourceProcessRow: Identifiable, Equatable, Sendable {
    var id: Int32 { pid }
    let pid: Int32
    let name: String
    /// 100% is one fully occupied core. A new process needs a second observation.
    let cpuPercent: Double?
    let memoryBytes: UInt64
}

struct ResourceProcessRankings: Equatable, Sendable {
    var byCPU: [ResourceProcessRow] = []
    var byMemory: [ResourceProcessRow] = []
    var restrictedCount = 0
}

/// Each open monitor owns a sampler, so reopening starts a new CPU interval.
actor ResourceProcessSampler {
    struct Counters {
        let startTicks: UInt64
        let cpuTicks: UInt64
        let footprint: UInt64
    }

    private var previous: [Int32: Counters] = [:]
    private var previousTime: UInt64?
    // Only retain names for executables in the latest two sets of ten.
    private var namesByPath: [String: String] = [:]

    func sample() -> ResourceProcessRankings {
        let now = mach_absolute_time()
        let elapsed = previousTime.map { now - $0 } ?? 0
        let pids = Self.processIDs()
        var current: [Int32: Counters] = [:]
        current.reserveCapacity(pids.count)
        var restricted = 0
        for pid in pids where pid > 0 {
            if Task.isCancelled { return ResourceProcessRankings() }
            var usage = rusage_info_v0()
            // libproc declares this out parameter as a pointer to an opaque pointer,
            // but writes the selected rusage_info_v0 structure directly into it.
            let result = withUnsafeMutablePointer(to: &usage) {
                proc_pid_rusage(pid, RUSAGE_INFO_V0, UnsafeMutableRawPointer($0).assumingMemoryBound(to: rusage_info_t?.self))
            }
            if result == 0 {
                current[pid] = Counters(startTicks: usage.ri_proc_start_abstime,
                                        cpuTicks: usage.ri_user_time + usage.ri_system_time,
                                        footprint: usage.ri_phys_footprint)
            } else if errno == EPERM || errno == EACCES {
                restricted += 1
            }
        }
        var nextNames: [String: String] = [:]
        var buffer = [CChar](repeating: 0, count: Int(MAXPATHLEN) * 4)
        let result = Self.rank(current, previous: previous, elapsed: elapsed, restricted: restricted) { pid in
            if proc_pidpath(pid, &buffer, UInt32(buffer.count)) > 0 {
                let path = String(cString: buffer)
                let name = nextNames[path] ?? namesByPath[path] ?? Self.displayName(for: path)
                nextNames[path] = name
                return name
            }
            if proc_name(pid, &buffer, UInt32(buffer.count)) > 0 { return String(cString: buffer) }
            return "PID \(pid)"
        }
        namesByPath = nextNames
        previous = current
        previousTime = now
        return result
    }

    private static func processIDs() -> [Int32] {
        var capacity = max(128, Int(proc_listallpids(nil, 0)) + 64)
        while true {
            var pids = [Int32](repeating: 0, count: capacity)
            let count = pids.withUnsafeMutableBytes { Int(proc_listallpids($0.baseAddress, Int32($0.count))) }
            guard count > 0 else { return [] }
            if count < capacity {
                pids.removeLast(capacity - count)
                return pids
            }
            capacity *= 2
        }
    }

    static func rank(_ current: [Int32: Counters], previous: [Int32: Counters], elapsed: UInt64,
                     restricted: Int, name: (Int32) -> String) -> ResourceProcessRankings {
        // mach_absolute_time and ri_{user,system}_time use the same Mach ticks.
        typealias Entry = (pid: Int32, footprint: UInt64, cpu: Double?)
        let entries = current.map { pid, value -> Entry in
            var cpu: Double?
            if elapsed > 0, let prior = previous[pid], prior.startTicks == value.startTicks,
               value.cpuTicks >= prior.cpuTicks {
                cpu = 100 * Double(value.cpuTicks - prior.cpuTicks) / Double(elapsed)
            }
            return (pid, value.footprint, cpu)
        }
        func memoryOrder(_ lhs: Entry, _ rhs: Entry) -> Bool {
            lhs.footprint == rhs.footprint ? lhs.pid < rhs.pid : lhs.footprint > rhs.footprint
        }
        let byMemory = entries.sorted(by: memoryOrder).prefix(10)
        let byCPU = entries.sorted { lhs, rhs in
            let left = lhs.cpu ?? -1, right = rhs.cpu ?? -1
            return left == right ? memoryOrder(lhs, rhs) : left > right
        }.prefix(10)
        var rows: [Int32: ResourceProcessRow] = [:]
        func row(_ entry: Entry) -> ResourceProcessRow {
            if let cached = rows[entry.pid] { return cached }
            let record = ResourceProcessRow(pid: entry.pid, name: name(entry.pid), cpuPercent: entry.cpu,
                                           memoryBytes: entry.footprint)
            rows[entry.pid] = record
            return record
        }
        return ResourceProcessRankings(byCPU: byCPU.map(row), byMemory: byMemory.map(row),
                                      restrictedCount: restricted)
    }

    static func displayName(for path: String) -> String {
        let executable = URL(fileURLWithPath: path).lastPathComponent
        guard let extensionRange = path.range(of: ".app/", options: .caseInsensitive) else { return executable }
        let appURL = URL(fileURLWithPath: String(path[..<extensionRange.upperBound].dropLast()), isDirectory: true)
        let bundle = Bundle(url: appURL)
        let appName = (bundle?.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String)
            ?? (bundle?.object(forInfoDictionaryKey: "CFBundleName") as? String)
            ?? appURL.deletingPathExtension().lastPathComponent
        if bundle?.executableURL?.path == path || executable.caseInsensitiveCompare(appName) == .orderedSame {
            return appName
        }
        // Chromium helpers already include the owning application in their name.
        if executable.hasPrefix(appName + " ") { return executable }
        return appName + " · " + executable
    }
}
