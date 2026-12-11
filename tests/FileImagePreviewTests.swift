import AppKit
import ImageIO
import UniformTypeIdentifiers

@MainActor
enum FileImagePreviewTests {
    static func run() async throws {
        let manager = FileManager.default
        let root = manager.temporaryDirectory.appendingPathComponent("Nullwave-images-" + UUID().uuidString, isDirectory: true)
        try manager.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? manager.removeItem(at: root) }

        let bitmap = root.appendingPathComponent("wide.bmp")
        // BMP stays larger than the text preview limit even when every pixel has the same color.
        let context = CGContext(data: nil, width: 4000, height: 500, bitsPerComponent: 8, bytesPerRow: 0,
                                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
        context.setFillColor(CGColor(gray: 0.5, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: 4000, height: 500))
        let sink = CGImageDestinationCreateWithURL(bitmap as CFURL, UTType.bmp.identifier as CFString, 1, nil)!
        CGImageDestinationAddImage(sink, context.makeImage()!, nil)
        precondition(CGImageDestinationFinalize(sink))
        let bitmapSize = try bitmap.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
        precondition(bitmapSize > 1024 * 1024)

        let svg = #"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10"><rect width="20" height="10" fill="red"/></svg>"#
        try Data(svg.utf8).write(to: root.appendingPathComponent("icon.svg"))
        let readme = "# Images\n"
        try Data(readme.utf8).write(to: root.appendingPathComponent("README.md"))

        let state = FileBrowserState()
        func tap(_ name: String) {
            guard let entry = state.rows.first(where: { $0.name == name }) else { preconditionFailure("Missing tree row " + name) }
            state.tap(entry, root: root)
        }

        state.browse("", root: root)
        try await wait("default preview") { state.selection == "README.md" && !state.reading && !state.rows.isEmpty }
        precondition(state.preview == readme && state.image == nil)

        tap("wide.bmp")
        try await wait("large bitmap") { state.image != nil && !state.reading }
        precondition(state.image?.width == 3072 && state.image?.height == 384 && state.preview.isEmpty)
        state.showingDiff = true
        precondition(!state.canEdit("wide.bmp"), "A Git diff must never offer an empty editor for binary images")
        state.showingDiff = false

        tap("README.md")
        tap("wide.bmp")
        tap("icon.svg")
        try await wait("latest selection") { state.selection == "icon.svg" && !state.reading }
        guard let image = state.image else { preconditionFailure("Missing SVG preview") }
        precondition(image.width == image.height * 2 && state.preview == svg && state.canEdit("icon.svg"))

        tap("wide.bmp")
        try await wait("reopened bitmap") { !state.reading && state.image?.width == 3072 }
        try Data("damaged".utf8).write(to: bitmap)
        state.refresh(root, preserve: true)
        try await wait("damaged image refresh") { state.error != nil && !state.reading }
        precondition(state.image == nil && !state.canEdit("wide.bmp"))

        tap("README.md")
        try await wait("return to text") { !state.reading }
        precondition(state.preview == readme && state.error == nil && state.image == nil && state.canEdit("README.md"))
        print("PASS image previews, editable SVG, rapid switching, Git binary edit guard and damaged-image refresh")
    }

    private static func wait(_ operation: String, until condition: () -> Bool) async throws {
        let deadline = ProcessInfo.processInfo.systemUptime + 5
        while !condition() {
            precondition(ProcessInfo.processInfo.systemUptime < deadline, "Timed out: " + operation)
            try await Task.sleep(nanoseconds: 10_000_000)
        }
    }
}
