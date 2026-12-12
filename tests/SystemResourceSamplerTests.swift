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
        precondition(result.cpuPercent == 40 && result.memoryGiB == 2048.0 / 1_073_741_824)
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
        let first = sampler.snapshot()
        try await Task.sleep(nanoseconds: 1_000_000_000)
        let second = sampler.snapshot()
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
        try await wait { !telemetry.history.isEmpty }
        precondition(telemetry.history[0].uploadBytesPerSecond == nil && telemetry.history[0].downloadBytesPerSecond == nil)
        try await wait { telemetry.history.count >= 2 }
        precondition(telemetry.history[1].uploadBytesPerSecond != nil && telemetry.history[1].downloadBytesPerSecond != nil)
        let meter = SystemResourceMeter.shared
        let menu = UUID()
        meter.start(menu)

        for _ in 0..<3 {
            telemetry.setDetailsVisible(true)
            telemetry.setDetailsVisible(false)
        }
        telemetry.setDetailsVisible(true)
        let openedAt = telemetry.history.count
        try await wait { telemetry.history.count >= openedAt + 2 }
        let detailInterval = telemetry.history[openedAt + 1].timestamp.timeIntervalSince(telemetry.history[openedAt].timestamp)
        precondition((0.8..<1.9).contains(detailInterval))

        telemetry.setDetailsVisible(false)
        let closedAt = telemetry.history.count
        try await wait { telemetry.history.count >= closedAt + 2 }
        let summaryInterval = telemetry.history[closedAt + 1].timestamp.timeIntervalSince(telemetry.history[closedAt].timestamp)
        precondition(summaryInterval >= 1.9)
        precondition(telemetry.history.dropFirst().allSatisfy { $0.uploadBytesPerSecond != nil && $0.downloadBytesPerSecond != nil })
        precondition(zip(telemetry.history, telemetry.history.dropFirst()).allSatisfy { $1.timestamp.timeIntervalSince($0.timestamp) >= 0.8 })
        precondition(meter.latest?.timestamp == telemetry.history.last?.timestamp)
        precondition(meter.latest?.downloadBytesPerSecond == telemetry.history.last?.downloadBytesPerSecond)
        precondition(meter.latest?.cpuPercent == telemetry.cpu && meter.latest?.memoryGiB == telemetry.memoryGiB)

        let lastWindowSample = telemetry.history.last!.timestamp
        telemetry.stop()
        try await wait { meter.latest.map { $0.timestamp > lastWindowSample } == true }
        precondition(meter.latest?.uploadBytesPerSecond != nil && meter.latest?.downloadBytesPerSecond != nil)
        precondition(meter.latest?.cpuPercent.map { (0...100).contains($0) } == true)
        precondition((meter.latest?.memoryGiB ?? 0) > 0 && telemetry.history.isEmpty)
        meter.stop(menu)
        try await Task.sleep(nanoseconds: 1_200_000_000)
        precondition(meter.latest == nil && telemetry.history.isEmpty)
        meter.start(menu)
        try await wait { meter.latest != nil }
        let baseline = meter.latest!
        precondition(baseline.cpuPercent == nil && baseline.uploadBytesPerSecond == nil && baseline.downloadBytesPerSecond == nil)
        precondition((baseline.memoryGiB ?? 0) > 0)
        try await wait { meter.latest!.timestamp > baseline.timestamp }
        let menuOnly = meter.latest!
        let menuInterval = menuOnly.timestamp.timeIntervalSince(baseline.timestamp)
        precondition(menuInterval >= 1.9 && telemetry.history.isEmpty)
        precondition(menuOnly.cpuPercent.map { (0...100).contains($0) } == true && (menuOnly.memoryGiB ?? 0) > 0)
        precondition(menuOnly.uploadBytesPerSecond != nil && menuOnly.downloadBytesPerSecond != nil)
        meter.stop(menu)
        print(String(format: "PASS shared resources, %.2fs detail / %.2fs window, menu alone %.2fs: %d%% CPU, %.2f GiB, down %.0f / up %.0f B/s",
                     detailInterval, summaryInterval, menuInterval, menuOnly.cpuPercent!, menuOnly.memoryGiB!,
                     menuOnly.downloadBytesPerSecond!, menuOnly.uploadBytesPerSecond!))
    }
}
