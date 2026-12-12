import Darwin
import Foundation

@main
struct SystemResourceSamplerTests {
    typealias Snapshot = SystemResourceSampler.Snapshot
    typealias Ticks = SystemResourceSampler.CPUTicks
    typealias Traffic = SystemResourceSampler.Traffic

    static func snapshot(_ uptime: Double, _ traffic: [UInt32: Traffic]?, ticks: Ticks? = nil) -> Snapshot {
        Snapshot(timestamp: Date(timeIntervalSince1970: uptime), uptime: uptime, ticks: ticks,
                 used: 2048, total: 8192, traffic: traffic)
    }

    static func checkDeltas() {
        let first = snapshot(100, [3: Traffic(received: 100, sent: 200), 4: Traffic(received: 90, sent: 300)],
                             ticks: Ticks(user: .max - 1, system: 4, idle: 100, nice: 0))
        let current = snapshot(102, [3: Traffic(received: 112, sent: 206), 4: Traffic(received: 1, sent: 310),
                                     5: Traffic(received: 1_000_000, sent: 1_000_000)],
                               ticks: Ticks(user: 1, system: 5, idle: 106, nice: 0))
        let result = current.reading(since: first)
        precondition(result.cpuFraction == 0.4)
        precondition(result.downloadBytesPerSecond == 6 && result.uploadBytesPerSecond == 8)
        precondition(current.reading(since: nil).cpuFraction == nil)
        precondition(current.reading(since: snapshot(98, nil)).downloadBytesPerSecond == nil)
        precondition(snapshot(101, [5: Traffic(received: 100, sent: 100)]).reading(since: first).uploadBytesPerSecond == nil)
        precondition(snapshot(101, [:]).reading(since: first).uploadBytesPerSecond == 0)
        precondition(snapshot(101, first.traffic).reading(since: first).downloadBytesPerSecond == 0)
        precondition(snapshot(99, first.traffic).reading(since: first).downloadBytesPerSecond == nil)
        print("PASS interval CPU including tick wrap, sum of physical interfaces, resets, hot-plug and monotonic timing")
    }

    @MainActor static func wait(_ condition: () -> Bool) async throws {
        let deadline = ProcessInfo.processInfo.systemUptime + 6
        while !condition() {
            precondition(ProcessInfo.processInfo.systemUptime < deadline, "Resource sampling did not converge")
            try await Task.sleep(nanoseconds: 30_000_000)
        }
    }

    @MainActor static func main() async throws {
        checkDeltas()
        var sampler = SystemResourceSampler()
        let cheap = sampler.snapshot(includeNetwork: false)
        precondition(cheap.traffic == nil)
        let first = sampler.snapshot(includeNetwork: true)
        try await Task.sleep(nanoseconds: 1_000_000_000)
        let second = sampler.snapshot(includeNetwork: true)
        let reading = second.reading(since: first)
        precondition(reading.memoryTotalBytes == ProcessInfo.processInfo.physicalMemory && reading.memoryTotalBytes > 0)
        precondition((reading.memoryUsedBytes ?? 0) > 0 && reading.memoryUsedBytes! <= reading.memoryTotalBytes)
        precondition(reading.cpuFraction.map { (0...1).contains($0) } == true)
        precondition(reading.downloadBytesPerSecond.map { $0 >= 0 } == true && reading.uploadBytesPerSecond.map { $0 >= 0 } == true)
        print(String(format: "Live: %.1f%% CPU, %.2f / %.2f GiB, down %.0f / up %.0f B/s, %d hardware ports",
                     reading.cpuFraction! * 100, Double(reading.memoryUsedBytes!) / 1_073_741_824,
                     Double(reading.memoryTotalBytes) / 1_073_741_824, reading.downloadBytesPerSecond!,
                     reading.uploadBytesPerSecond!, second.traffic?.count ?? 0))
        let telemetry = OneTelemetry()
        telemetry.start()
        try await wait { telemetry.history.last?.cpuFraction != nil }
        precondition(telemetry.history.allSatisfy { $0.uploadBytesPerSecond == nil })
        telemetry.setDetailsVisible(true)
        try await wait { telemetry.history.last?.uploadBytesPerSecond != nil }
        let measuredAt = telemetry.history.last!.timestamp
        telemetry.setDetailsVisible(false)
        try await wait { telemetry.history.last!.timestamp > measuredAt && telemetry.history.last?.uploadBytesPerSecond == nil }
        telemetry.setDetailsVisible(true)
        try await wait { telemetry.history.last?.uploadBytesPerSecond != nil }
        telemetry.stop()
        try await Task.sleep(nanoseconds: 1_200_000_000)
        precondition(telemetry.history.isEmpty)
        print("PASS summary / detailed rates, close and restart baseline, stopped task cannot publish")
    }
}
