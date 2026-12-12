import Darwin
import Foundation

@main
struct ResourceProcessSamplerTests {
    static func main() async throws {
        typealias Counters = ResourceProcessSampler.Counters
        var previous: [Int32: Counters] = [:]
        var current: [Int32: Counters] = [:]
        for pid: Int32 in 1...15 {
            previous[pid] = Counters(startTicks: 10, cpuTicks: 100, footprint: 0)
            current[pid] = Counters(startTicks: 10, cpuTicks: 100 + UInt64(pid) * 12,
                                    footprint: 500 - UInt64(pid))
        }
        previous[16] = Counters(startTicks: 5, cpuTicks: 200, footprint: 501)
        current[1] = Counters(startTicks: 25, cpuTicks: 400, footprint: 510) // reused PID
        current[2] = Counters(startTicks: 10, cpuTicks: 1, footprint: 509)  // reset counter
        current[3] = Counters(startTicks: 10, cpuTicks: 136, footprint: 496) // tie with PID 4 by memory
        current[17] = Counters(startTicks: 10, cpuTicks: 999, footprint: 0) // newly observed
        var lookups = Set<Int32>()
        let ranked = ResourceProcessSampler.rank(current, previous: previous, elapsed: 100, restricted: 2) { pid in
            precondition(lookups.insert(pid).inserted, "Each ranked PID should only need one name lookup")
            return "fixture-\(pid)"
        }
        precondition(ranked.byCPU.map(\.pid) == Array((6...15).reversed()).map(Int32.init))
        precondition(ranked.byCPU.first?.cpuPercent == 180)
        precondition(ranked.byMemory.map(\.pid) == (1...10).map(Int32.init))
        precondition(ranked.byMemory[0].cpuPercent == nil && ranked.byMemory[1].cpuPercent == nil)
        precondition(ranked.byMemory.first?.name == "fixture-1" && ranked.restrictedCount == 2)
        let cold = ResourceProcessSampler.rank(current, previous: [:], elapsed: 0, restricted: 0) { "PID \($0)" }
        precondition(cold.byCPU == cold.byMemory && cold.byCPU.allSatisfy { $0.cpuPercent == nil })
        let tiny = ResourceProcessSampler.rank([17: current[17]!], previous: previous, elapsed: 100, restricted: 0) { _ in "New process" }
        precondition(tiny.byCPU.count == 1 && tiny.byCPU[0].cpuPercent == nil)
        precondition(ResourceProcessSampler.displayName(for: "/usr/bin/git") == "git")
        precondition(ResourceProcessSampler.displayName(for: "/Example/Awesome.app/Contents/MacOS/Awesome") == "Awesome")
        precondition(ResourceProcessSampler.displayName(for: "/Example/Editor.app/Contents/Helpers/agent") == "Editor · agent")
        precondition(ResourceProcessSampler.displayName(for: "/Example/Browser.app/Contents/Frameworks/Browser Helper.app/Contents/MacOS/Browser Helper") == "Browser Helper")
        print("PASS interval CPU, Top 10 sorting, ties, unavailable counters, PID reuse, software and helper names")
        if CommandLine.arguments.contains("--live") { try await checkLive() }
    }

    static func checkLive() async throws {
        let sampler = ResourceProcessSampler()
        let first = await sampler.sample()
        precondition(!first.byCPU.isEmpty && first.byCPU == first.byMemory && first.byCPU.allSatisfy { $0.cpuPercent == nil })
        var costs: [Double] = []
        for _ in 0..<10 {
            try await Task.sleep(nanoseconds: 200_000_000)
            let began = ProcessInfo.processInfo.systemUptime
            let next = await sampler.sample()
            costs.append((ProcessInfo.processInfo.systemUptime - began) * 1000)
            precondition(next.byCPU.count == 10 && next.byMemory.count == 10)
            let percent = next.byCPU.compactMap(\.cpuPercent)
            precondition(!percent.isEmpty && percent == percent.sorted(by: >))
            precondition(next.byMemory.map(\.memoryBytes) == next.byMemory.map(\.memoryBytes).sorted(by: >))
            precondition(next.byMemory.allSatisfy { !$0.name.isEmpty && $0.memoryBytes > 0 })
        }
        costs.sort()
        print(String(format: "PASS live readings, %d restricted PIDs; 10 complete scans, median %.2f ms, max %.2f ms",
                     first.restrictedCount, (costs[4] + costs[5]) / 2, costs.last!))
    }
}
