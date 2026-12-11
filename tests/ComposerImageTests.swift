import AppKit
import Foundation

@main
struct ComposerImageTests {
    @MainActor static func main() async throws {
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: directory) }

        let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 16, pixelsHigh: 12, bitsPerSample: 8,
                                      samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
                                      bytesPerRow: 0, bitsPerPixel: 0)!
        let png = bitmap.representation(using: .png, properties: [:])!
        let tiff = bitmap.representation(using: .tiff, properties: [:])!
        let file = directory.appendingPathComponent("图 1.png")
        try png.write(to: file)
        let draft = ComposerImageDraft()
        let other = ComposerImageDraft()
        board.setString("normal text", forType: .string)
        precondition(!draft.paste(from: board) && !ComposerImageDraft.accepts(board))
        board.clearContents()
        board.setData(png, forType: .png)
        precondition(draft.paste(from: board) && ComposerImageDraft.accepts(board))
        board.clearContents()
        board.setData(tiff, forType: .tiff)
        precondition(draft.paste(from: board))
        board.clearContents()
        board.writeObjects([file as NSURL])
        precondition(draft.paste(from: board))
        try await ready(draft)
        precondition(other.images.isEmpty && draft.images.count == 3 && draft.error == nil)
        for image in draft.images {
            precondition(image.dataURL.hasPrefix("data:image/png;base64,"))
            let bytes = Data(base64Encoded: String(image.dataURL.split(separator: ",")[1]))!
            let decoded = NSBitmapImageRep(data: bytes)!
            precondition(decoded.pixelsWide == 16 && decoded.pixelsHigh == 12)
        }
        let last = draft.images[2]
        precondition(last.name == "图 1.png")
        draft.remove([last.id])
        precondition(draft.images.count == 2)
        draft.restore([last])
        draft.restore([last])
        precondition(draft.images.count == 3 && draft.images[0].id == last.id)
        draft.addFiles([directory.appendingPathComponent("missing.png")])
        try await ready(draft)
        precondition(draft.images.count == 3 && draft.error != nil)
        print("Composer images passed: PNG / TIFF / Finder / text fallback / order / independent drafts / remove / retry / unreadable file")
    }

    @MainActor private static func ready(_ draft: ComposerImageDraft) async throws {
        let deadline = Date().addingTimeInterval(4)
        while draft.preparing > 0 && Date() < deadline {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        precondition(draft.preparing == 0)
    }
}
