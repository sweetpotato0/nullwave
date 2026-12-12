import Foundation
import Combine

@MainActor
final class OneTelemetry: ObservableObject {
    @Published private(set) var history: [SystemResourceReading] = []
    var cpu: Int? { history.last?.cpuFraction.map { Int(($0 * 100).rounded()) } }
    var memoryGiB: Double? { history.last?.memoryUsedBytes.map { Double($0) / 1_073_741_824 } }
    var samples: [Double] { Array(history.compactMap(\.cpuFraction).suffix(30)) }

    private var sampling: Task<Void, Never>?
    private var previous: SystemResourceSampler.Snapshot?
    private var generation = 0
    private var detailsVisible = false

    func start() {
        if sampling == nil { startSampling() }
    }

    func setDetailsVisible(_ visible: Bool) {
        guard detailsVisible != visible else { return }
        detailsVisible = visible
        // Opening the panel starts a fresh bandwidth interval even after a quick close/reopen.
        previous?.traffic = nil
        if sampling != nil { startSampling() }
    }

    func stop() {
        generation += 1
        sampling?.cancel()
        sampling = nil
        previous = nil
        if !history.isEmpty { history = [] }
    }

    private func startSampling() {
        sampling?.cancel()
        generation += 1
        let run = generation, detailed = detailsVisible
        sampling = Task.detached(priority: .utility) { [weak self] in
            var sampler = SystemResourceSampler()
            while !Task.isCancelled {
                let sample = sampler.snapshot(includeNetwork: detailed)
                guard !Task.isCancelled, await self?.record(sample, for: run) == true else { return }
                do { try await Task.sleep(nanoseconds: detailed ? 1_000_000_000 : 2_000_000_000) }
                catch { return }
            }
        }
    }

    private func record(_ snapshot: SystemResourceSampler.Snapshot, for run: Int) -> Bool {
        guard generation == run else { return false }
        let reading = snapshot.reading(since: previous)
        previous = snapshot
        let cutoff = snapshot.timestamp.addingTimeInterval(-60)
        history = Array(history.filter { $0.timestamp >= cutoff && $0.timestamp < snapshot.timestamp }.suffix(60)) + [reading]
        return true
    }

    deinit { sampling?.cancel() }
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
