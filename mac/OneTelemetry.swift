import Foundation
import Combine
import Darwin

@MainActor
final class OneTelemetry: ObservableObject {
    @Published private(set) var cpu: Int?
    @Published private(set) var memoryGiB: Double?
    /// The 30 most recent valid system CPU measurements, normalized to 0...1.
    @Published private(set) var samples: [Double] = []

    private var sampling: Task<Void, Never>?
    private var previous: CPUTicks?

    func start() {
        guard sampling == nil else { return }
        previous = Self.readTicks()
        memoryGiB = Self.readMemory()
        sampling = Task { [weak self] in
            while !Task.isCancelled {
                do { try await Task.sleep(nanoseconds: 2_000_000_000) }
                catch { return }
                guard let self, !Task.isCancelled else { return }
                self.sample()
            }
        }
    }

    func stop() {
        sampling?.cancel()
        sampling = nil
        previous = nil
        cpu = nil
        memoryGiB = nil
        samples = []
    }

    deinit { sampling?.cancel() }

    private func sample() {
        memoryGiB = Self.readMemory()
        let current = Self.readTicks()
        defer { previous = current }
        guard let prior = previous, let current else { cpu = nil; return }
        // Mach tick fields are UInt32. Wrapping subtraction handles long uptimes.
        let user = UInt64(current.user &- prior.user)
        let system = UInt64(current.system &- prior.system)
        let idle = UInt64(current.idle &- prior.idle)
        let nice = UInt64(current.nice &- prior.nice)
        let active = user + system + nice, total = active + idle
        guard total > 0 else { cpu = nil; return }
        let fraction = Double(active) / Double(total)
        cpu = Int((fraction * 100).rounded())
        samples = Array((samples + [fraction]).suffix(30))
    }

    private struct CPUTicks {
        let user, system, idle, nice: UInt32
    }

    private static func readTicks() -> CPUTicks? {
        let host = mach_host_self()
        defer { mach_port_deallocate(mach_task_self_, host) }
        var info = host_cpu_load_info_data_t()
        let capacity = MemoryLayout.size(ofValue: info) / MemoryLayout<integer_t>.size
        var count = mach_msg_type_number_t(capacity)
        let result = withUnsafeMutablePointer(to: &info) { ptr in
            ptr.withMemoryRebound(to: integer_t.self, capacity: capacity) {
                host_statistics(host, HOST_CPU_LOAD_INFO, $0, &count)
            }
        }
        guard result == KERN_SUCCESS, count >= capacity else { return nil }
        return CPUTicks(user: info.cpu_ticks.0, system: info.cpu_ticks.1,
                        idle: info.cpu_ticks.2, nice: info.cpu_ticks.3)
    }

    // Active, wired, and physically compressed pages, system-wide. This is
    // a VM page counter, not the RSS of the selected Codex process.
    private static func readMemory() -> Double? {
        let host = mach_host_self()
        defer { mach_port_deallocate(mach_task_self_, host) }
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
        return Double(pages) * Double(vm_kernel_page_size) / 1_073_741_824
    }
}

func branchName(at project: URL) async -> String? {
    guard project.isFileURL, !Task.isCancelled else { return nil }
    let result = await Task.detached(priority: .utility) { () -> String? in
        func git(_ arguments: [String]) -> String? {
            let process = Process()
            process.executableURL = URL(fileURLWithPath: "/usr/bin/git")
            process.arguments = ["-C", project.path] + arguments
            let output = Pipe()
            process.standardOutput = output
            process.standardInput = FileHandle.nullDevice
            process.standardError = FileHandle.nullDevice
            do { try process.run() } catch { return nil }
            let data = output.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()
            guard process.terminationStatus == 0 else { return nil }
            let value = String(decoding: data, as: UTF8.self).trimmingCharacters(in: .newlines)
            return value.isEmpty ? nil : value
        }
        if let branch = git(["symbolic-ref", "--quiet", "--short", "HEAD"]) { return branch }
        return git(["rev-parse", "--verify", "--short", "HEAD"]).map { "HEAD · " + $0 }
    }.value
    return Task.isCancelled ? nil : result
}
