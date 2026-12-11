import AppKit

enum CodexDesktopThread {
    private static let base = URL(string: "codex://threads")!
    private static let isInstalled = NSWorkspace.shared.urlForApplication(toOpen: base) != nil

    static func url(for id: String) -> URL? {
        guard isInstalled, UUID(uuidString: id) != nil else { return nil }
        return base.appendingPathComponent(id)
    }
}
