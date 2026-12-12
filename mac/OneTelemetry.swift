import Foundation
import Combine

@MainActor
final class SystemResourceMeter: ObservableObject {
    enum Cadence: UInt64 {
        case summary = 2_000_000_000
        case detail = 1_000_000_000
    }
    static let shared = SystemResourceMeter()

    @Published private(set) var latest: SystemResourceReading?
    private var observers: [UUID: Cadence] = [:]
    private var sampling: Task<Void, Never>?
    private var generation = 0

    func start(_ observer: UUID, cadence: Cadence = .summary) {
        observers[observer] = cadence
        guard sampling == nil else { return }
        let run = generation
        sampling = Task.detached(priority: .utility) { [weak self] in
            var sampler = SystemResourceSampler()
            var previous: SystemResourceSampler.Snapshot?
            while !Task.isCancelled {
                let snapshot = sampler.snapshot()
                let reading = snapshot.reading(since: previous)
                previous = snapshot
                guard !Task.isCancelled, let cadence = await self?.publish(reading, for: run) else { return }
                do { try await Task.sleep(nanoseconds: cadence.rawValue) }
                catch { return }
            }
        }
    }

    func stop(_ observer: UUID) {
        guard observers.removeValue(forKey: observer) != nil, observers.isEmpty else { return }
        generation += 1
        sampling?.cancel()
        sampling = nil
        latest = nil
    }

    private func publish(_ reading: SystemResourceReading, for run: Int) -> Cadence? {
        guard generation == run else { return nil }
        latest = reading
        return observers.values.contains(.detail) ? .detail : .summary
    }

    deinit { sampling?.cancel() }
}

@MainActor
final class OneTelemetry: ObservableObject {
    @Published private(set) var history: [SystemResourceReading] = []
    var cpu: Int? { history.last?.cpuPercent }
    var memoryGiB: Double? { history.last?.memoryGiB }
    var samples: [Double] { Array(history.compactMap(\.cpuFraction).suffix(30)) }

    private let meter = SystemResourceMeter.shared
    private let observer = UUID()
    private var subscription: AnyCancellable?
    private var detailsVisible = false

    func start() {
        guard subscription == nil else { return }
        subscription = meter.$latest.compactMap { $0 }.sink { [weak self] reading in self?.record(reading) }
        meter.start(observer, cadence: detailsVisible ? .detail : .summary)
    }

    func setDetailsVisible(_ visible: Bool) {
        guard visible != detailsVisible else { return }
        detailsVisible = visible
        if subscription != nil { meter.start(observer, cadence: visible ? .detail : .summary) }
    }

    func stop() {
        subscription = nil
        meter.stop(observer)
        if !history.isEmpty { history = [] }
    }

    private func record(_ reading: SystemResourceReading) {
        let cutoff = reading.timestamp.addingTimeInterval(-60)
        history = Array(history.filter { $0.timestamp >= cutoff && $0.timestamp < reading.timestamp }.suffix(60)) + [reading]
    }

    deinit {
        let meter = meter, observer = observer
        Task { @MainActor in meter.stop(observer) }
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
