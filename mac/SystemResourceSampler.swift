import Darwin
import Foundation
import SystemConfiguration

struct SystemResourceReading: Sendable {
    let timestamp: Date
    let cpuFraction: Double?
    let memoryUsedBytes: UInt64?
    let memoryTotalBytes: UInt64
    let uploadBytesPerSecond: Double?
    let downloadBytesPerSecond: Double?
    var cpuPercent: Int? { cpuFraction.map { Int(($0 * 100).rounded()) } }
    var memoryGiB: Double? { memoryUsedBytes.map { Double($0) / 1_073_741_824 } }
}

/// One instance belongs to one sampling task. All kernel queries and hardware discovery run off the UI thread.
struct SystemResourceSampler {
    struct CPUTicks: Sendable {
        let user, system, idle, nice: UInt32

        func fraction(since previous: Self) -> Double? {
            let active = UInt64(user &- previous.user) + UInt64(system &- previous.system) + UInt64(nice &- previous.nice)
            let total = active + UInt64(idle &- previous.idle)
            return total > 0 ? Double(active) / Double(total) : nil
        }
    }

    struct Traffic: Sendable {
        var received: UInt64
        var sent: UInt64
    }

    struct Snapshot: Sendable {
        let timestamp: Date
        let uptime: TimeInterval
        let ticks: CPUTicks?
        let used: UInt64?
        let total: UInt64
        // Interface index changes when the hardware is detached and reattached.
        let traffic: [UInt32: Traffic]?

        func reading(since previous: Self?) -> SystemResourceReading {
            var upload: Double?, download: Double?
            if let previous, uptime > previous.uptime, let traffic, let prior = previous.traffic {
                let elapsed = uptime - previous.uptime
                for (id, counter) in traffic {
                    guard let old = prior[id] else { continue }
                    if counter.received >= old.received {
                        download = (download ?? 0) + Double(counter.received - old.received) / elapsed
                    }
                    if counter.sent >= old.sent {
                        upload = (upload ?? 0) + Double(counter.sent - old.sent) / elapsed
                    }
                }
                if traffic.isEmpty { download = 0; upload = 0 }
            }
            return SystemResourceReading(timestamp: timestamp,
                cpuFraction: previous?.ticks.flatMap { ticks?.fraction(since: $0) },
                memoryUsedBytes: used, memoryTotalBytes: total,
                uploadBytesPerSecond: upload, downloadBytesPerSecond: download)
        }
    }

    private let totalMemory = ProcessInfo.processInfo.physicalMemory
    private var ports: [UInt32: String] = [:]
    private var nextDiscovery: TimeInterval = 0
    private static let hardwareTypes: Set<String> = [
        kSCNetworkInterfaceTypeEthernet as String, kSCNetworkInterfaceTypeIEEE80211 as String,
        kSCNetworkInterfaceTypeWWAN as String, kSCNetworkInterfaceTypeFireWire as String
    ]

    mutating func snapshot() -> Snapshot {
        let host = mach_host_self()
        defer { mach_port_deallocate(mach_task_self_, host) }
        let uptime = ProcessInfo.processInfo.systemUptime
        return Snapshot(timestamp: Date(), uptime: uptime, ticks: Self.cpuTicks(host), used: Self.usedMemory(host),
                        total: totalMemory, traffic: networkTraffic(at: uptime))
    }

    private static func cpuTicks(_ host: mach_port_t) -> CPUTicks? {
        var info = host_cpu_load_info_data_t()
        let capacity = MemoryLayout.size(ofValue: info) / MemoryLayout<integer_t>.size
        var count = mach_msg_type_number_t(capacity)
        let result = withUnsafeMutablePointer(to: &info) { ptr in
            ptr.withMemoryRebound(to: integer_t.self, capacity: capacity) {
                host_statistics(host, HOST_CPU_LOAD_INFO, $0, &count)
            }
        }
        guard result == KERN_SUCCESS, count >= capacity else { return nil }
        return CPUTicks(user: info.cpu_ticks.0, system: info.cpu_ticks.1, idle: info.cpu_ticks.2, nice: info.cpu_ticks.3)
    }

    /// Preserve the station's system memory measure: active, wired and physically compressed pages.
    private static func usedMemory(_ host: mach_port_t) -> UInt64? {
        var info = vm_statistics64_data_t()
        let capacity = MemoryLayout.size(ofValue: info) / MemoryLayout<integer_t>.size
        var count = mach_msg_type_number_t(capacity)
        let result = withUnsafeMutablePointer(to: &info) { ptr in
            ptr.withMemoryRebound(to: integer_t.self, capacity: capacity) {
                host_statistics64(host, HOST_VM_INFO64, $0, &count)
            }
        }
        guard result == KERN_SUCCESS, count >= capacity else { return nil }
        let pages = UInt64(info.active_count) + UInt64(info.wire_count) + UInt64(info.compressor_page_count)
        return pages * UInt64(vm_kernel_page_size)
    }

    private mutating func networkTraffic(at uptime: TimeInterval) -> [UInt32: Traffic]? {
        // Consult hardware ports to avoid counting both a tunnel/bridge and its underlying NIC.
        // Refresh occasionally so hot-plugged adapters participate without reopening the popover.
        if uptime >= nextDiscovery {
            ports.removeAll(keepingCapacity: true)
            for interface in SCNetworkInterfaceCopyAll() as? [SCNetworkInterface] ?? [] {
                guard let type = SCNetworkInterfaceGetInterfaceType(interface) as String?,
                      Self.hardwareTypes.contains(type), let name = SCNetworkInterfaceGetBSDName(interface) as String? else { continue }
                let id = if_nametoindex(name)
                if id > 0 { ports[id] = name }
            }
            nextDiscovery = uptime + 5
        }
        var result: [UInt32: Traffic] = [:]
        for (id, name) in ports {
            var mib = [CTL_NET, PF_LINK, NETLINK_GENERIC, IFMIB_IFDATA, Int32(bitPattern: id), IFDATA_GENERAL]
            var data = ifmibdata()
            var size = MemoryLayout<ifmibdata>.size
            guard sysctl(&mib, UInt32(mib.count), &data, &size, nil, 0) == 0,
                  size >= MemoryLayout<ifmibdata>.size else { continue }
            // A detached adapter's old index could have been reused before the next discovery.
            let samePort = withUnsafeBytes(of: &data.ifmd_name) { bytes in
                bytes.prefix(while: { $0 != 0 }).elementsEqual(name.utf8)
            }
            if samePort { result[id] = Traffic(received: data.ifmd_data.ifi_ibytes, sent: data.ifmd_data.ifi_obytes) }
        }
        return result.isEmpty && !ports.isEmpty ? nil : result
    }
}
