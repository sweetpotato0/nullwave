import Foundation

struct StartupDiskUsage: Sendable {
    let name: String
    let total: Int
    let used: Int

    static func read() -> Self? {
        let root = URL(fileURLWithPath: "/", isDirectory: true)
        guard let values = try? root.resourceValues(forKeys: [.volumeNameKey, .volumeTotalCapacityKey, .volumeAvailableCapacityKey]),
              let total = values.volumeTotalCapacity, total > 0,
              let free = values.volumeAvailableCapacity, (0...total).contains(free) else { return nil }
        // APFS volumes share space. Subtract the currently available bytes once at the startup volume.
        return Self(name: values.volumeName ?? "启动盘", total: total, used: total - free)
    }
}

struct HardwareResourceReading: Sendable {
    let disk: StartupDiskUsage?
    let thermal: HardwareThermalReading?
    let thermalResolved: Bool
}

actor HardwareResourceSampler {
    static let shared = HardwareResourceSampler()

    private let sensors = HardwareThermalSensors()
    private var thermalTask: Task<HardwareThermalReading, Never>?
    private var thermalTimedOut = false

    func sampleDisk() -> StartupDiskUsage? {
        StartupDiskUsage.read()
    }

    func sampleThermal(timeout: TimeInterval = 3) async -> HardwareThermalReading? {
        guard !thermalTimedOut else { return nil }
        let task = thermalTask ?? Task.detached(priority: .utility) { [sensors] in sensors.read() }
        thermalTask = task
        let result = await Self.withTimeout(seconds: timeout, task: task)
        if result == nil {
            thermalTimedOut = true
        } else {
            thermalTask = nil
        }
        return result
    }

    private static func withTimeout(seconds: TimeInterval,
                                    task: Task<HardwareThermalReading, Never>) async -> HardwareThermalReading? {
        await withCheckedContinuation { continuation in
            let gate = HardwareThermalCompletion()
            let timer = Task.detached(priority: .utility) {
                try? await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
                if gate.resolve(nil, continuation: continuation) { task.cancel() }
            }
            Task.detached(priority: .utility) {
                let reading = await task.value
                if gate.resolve(reading, continuation: continuation) { timer.cancel() }
            }
        }
    }
}

private final class HardwareThermalCompletion: @unchecked Sendable {
    private let lock = NSLock()
    private var didResolve = false

    func resolve(_ reading: HardwareThermalReading?,
                 continuation: CheckedContinuation<HardwareThermalReading?, Never>) -> Bool {
        lock.lock()
        guard !didResolve else {
            lock.unlock()
            return false
        }
        didResolve = true
        lock.unlock()
        continuation.resume(returning: reading)
        return true
    }
}
