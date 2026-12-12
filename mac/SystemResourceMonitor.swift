import SwiftUI

/// The toolbar keeps its lightweight system meters. Process inspection belongs to the open card.
struct SystemResourceMonitor: View {
    let telemetry: OneTelemetry
    let windowVisible: Bool
    @State private var rankings: ResourceProcessRankings?

    var body: some View {
        SystemResourcePanel(telemetry: telemetry, rankings: rankings)
            .task(id: windowVisible) {
                telemetry.setDetailsVisible(windowVisible)
                guard windowVisible else {
                    rankings = nil
                    return
                }
                // A new baseline excludes time spent with the panel closed or the window hidden.
                let sampler = ResourceProcessSampler()
                while !Task.isCancelled {
                    let next = await sampler.sample()
                    guard !Task.isCancelled else { return }
                    rankings = next
                    do { try await Task.sleep(nanoseconds: 1_000_000_000) }
                    catch { return }
                }
            }
            .onDisappear { telemetry.setDetailsVisible(false) }
    }
}
