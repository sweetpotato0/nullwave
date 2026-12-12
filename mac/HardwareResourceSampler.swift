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
    let thermal: HardwareThermalReading
}

actor HardwareResourceSampler {
    private lazy var sensors = HardwareThermalSensors()

    func sample() -> HardwareResourceReading {
        HardwareResourceReading(disk: StartupDiskUsage.read(), thermal: sensors.read())
    }
}
