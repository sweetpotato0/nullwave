import Combine
import Foundation

extension NWTokenEstimate {
    func adding(_ text: String, continuing: Bool = false) -> Self {
        var text = text
        return text.withUTF8 { nw_token_estimate(self, $0.baseAddress, $0.count, continuing) }
    }
}

// Serialize historical scans across rapid tab switches. Borrow the snapshot
// only for the scan, keeping no text or message arrays in the index.
private actor TranscriptTokenWorker {
    static let shared = TranscriptTokenWorker()

    func count(_ messages: ArraySlice<SessionMessage>, after prefix: NWTokenEstimate) -> [NWTokenEstimate]? {
        guard !Task.isCancelled else { return nil }
        var current = prefix
        var result = [NWTokenEstimate]()
        result.reserveCapacity(messages.count)
        for message in messages {
            guard !Task.isCancelled else { return nil }
            current = current.adding(message.text)
            result.append(current)
        }
        return result
    }
}

/// Owned by one session. Only the visible badge requests missing estimates.
@MainActor
final class TranscriptTokenIndex: ObservableObject {
    private var prefixes = [NWTokenEstimate]()
    @Published private(set) var revision: UInt64 = 0
    @Published private(set) var total: Int?

    func invalidate(from index: Int, delta: String? = nil) {
        // A small append to an indexed tail only needs the new UTF-8 bytes.
        if let delta, delta.utf8.count <= 4096, index == prefixes.count - 1 {
            prefixes[index] = prefixes[index].adding(delta, continuing: true)
            publishTotal()
            return
        }
        if index < prefixes.count { prefixes.removeSubrange(index...) }
        if index == 0 {
            if total != nil { total = nil }
        } else if total != nil {
            publishTotal()
        }
        revision &+= 1
    }

    func refresh(_ messages: [SessionMessage]) async {
        guard !Task.isCancelled else { return }
        let start = prefixes.count
        let request = revision
        if start < messages.count {
            let suffix = await TranscriptTokenWorker.shared.count(messages[start...], after: prefixes.last ?? NWTokenEstimate())
            guard let suffix, !Task.isCancelled, revision == request, prefixes.count == start else { return }
            prefixes.append(contentsOf: suffix)
        }
        publishTotal()
    }

    private func publishTotal() {
        let value = Int(clamping: prefixes.last?.total ?? 0)
        if total != value { total = value }
    }
}
