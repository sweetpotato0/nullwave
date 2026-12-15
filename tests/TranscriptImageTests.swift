import AppKit
import ImageIO
import SwiftUI
import UniformTypeIdentifiers

@main
enum TranscriptImageTests {
    @MainActor static func main() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let file = directory.appendingPathComponent("Screen Capture.png")
        let context = CGContext(data: nil, width: 1280, height: 640, bitsPerComponent: 8, bytesPerRow: 0,
                                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
        context.setFillColor(red: 1, green: 0, blue: 1, alpha: 1)
        context.fill(CGRect(x: 0, y: 0, width: context.width, height: context.height))
        let destination = CGImageDestinationCreateWithURL(file as CFURL, UTType.png.identifier as CFString, 1, nil)!
        CGImageDestinationAddImage(destination, context.makeImage()!, nil)
        precondition(CGImageDestinationFinalize(destination))
        let bytes = try Data(contentsOf: file)
        let dataURL = "data:image/png;base64," + bytes.base64EncodedString()
        let remote = "https://example.com/test.png"
        let local = TranscriptImage.local(url: file.standardizedFileURL)
        func message(_ type: String, _ fields: [String: Any]) -> SessionMessage {
            var item = fields
            item["type"] = type
            item["id"] = "item"
            return Session.project(item, turn: "turn", directory: directory)!
        }

        let user = message("userMessage", ["content": [["type": "text", "text": "Review"],
                                                         ["type": "localImage", "path": file.lastPathComponent],
                                                         ["type": "image", "url": dataURL]]])
        precondition(user.text == "Review" && user.images == [local, .url(dataURL)])
        let imageOnly = message("userMessage", ["content": [["type": "image", "url": dataURL]]])
        precondition(imageOnly.text.isEmpty && imageOnly.images == [.url(dataURL)])
        let prompt = "查看 @\"docs/First file.swift\"#L4-L8 和 @data.zip https://example.org/guide.swift。"
        let manifest = """
        # Files mentioned by the user:

        ## Screen Capture.png: \(file.path)
        Image attachment: true

        ## My request:
        \(prompt)
        """
        let mixed = message("userMessage", ["content": [["type": "text", "text": manifest],
                                                       ["type": "image", "url": dataURL]]])
        let older = SessionMessage(id: "older", role: "user", text: "[文档](https://example.org/docs) @data.zip")
        let reply = SessionMessage(id: "reply", role: "assistant", text: "https://example.org/reply @ignored.swift")
        let prompts = [older, mixed, reply]
        let sources = await ConversationSource.load(prompts, project: directory)
        precondition(mixed.text == prompt && mixed.images.count == 1)
        precondition(sources.map(\.title) == ["Screen Capture.png", "First file.swift · L4–8", "data.zip",
                                             "example.org", "example.org"])
        precondition(sources.first?.detail == file.path && sources[3].detail == "https://example.org/guide.swift")
        guard case .file(let link) = sources[1].target else { preconditionFailure("Missing file reference") }
        precondition(link.location?.line == 4 && link.location?.endLine == 8)
        let compact = await ConversationSource.load(prompts, project: directory, limit: 3)
        precondition(compact.map(\.id) == sources.prefix(3).map(\.id))
        let tabs = ConversationTabs(project: directory)
        tabs.openSources()
        tabs.openFile(link)
        tabs.openSources()
        precondition(tabs.items.count == 2 && tabs.selectedID == "sources")
        tabs.close("sources")
        precondition(tabs.selectedID == "file:docs/First file.swift")
        print("PASS conversation sources, image manifest, web links, file ranges, deduplication and tab reuse")
        precondition(message("imageView", ["path": file.path]).images == [local])
        let created = message("imageGeneration", ["status": "completed", "savedPath": file.path, "result": ""])
        precondition(created.images == [local])
        precondition(message("imageGeneration", ["status": "failed", "result": ""]).images.isEmpty)
        precondition(message("imageGeneration", ["fileId": "cloud"]).images == [.fileID("cloud")])
        let mcp: [String: Any] = ["type": "image", "mimeType": "image/png", "data": bytes.base64EncodedString()]
        precondition(message("mcpToolCall", ["result": ["content": [mcp]]]).images == [.url(dataURL)])
        precondition(message("dynamicToolCall", ["contentItems": [["type": "inputImage", "imageUrl": remote]]]).images == [.url(remote)])
        precondition(message("functionCallOutput", ["output": [["type": "input_image", "image_url": dataURL]]]).images == [.url(dataURL)])
        precondition(TranscriptImage.markdown(URL(string: "./Screen%20Capture.png")!, directory: directory) == local)
        let loaded = try await TranscriptImageLoader.shared.load(.url(dataURL))
        precondition(loaded.thumbnail.width == 640 && loaded.thumbnail.height == 320)
        let original = try Data(contentsOf: loaded.url)
        precondition(original == bytes)
        let cached = try await TranscriptImageLoader.shared.load(.url(dataURL))
        precondition(cached.thumbnail.width == loaded.thumbnail.width)
        if CommandLine.arguments.contains("--remote") {
            let remoteImage = try await TranscriptImageLoader.shared.load(.url("https://www.gstatic.com/webp/gallery/1.webp"))
            precondition(remoteImage.thumbnail.width > 0)
            print("PASS HTTPS WebP thumbnail and full-resolution original")
        }
        let fallback = try await TranscriptImageLoader.shared.load(.generated(path: directory.appendingPathComponent("removed.png"),
                                                                            result: bytes.base64EncodedString()))
        precondition(fallback.thumbnail.width == 640)
        do {
            _ = try await TranscriptImageLoader.shared.load(.url("data:image/png;base64,???"))
            preconditionFailure("Invalid image decoded")
        } catch { }

        // Exercise the production SwiftUI message and Markdown paths, including their asynchronous thumbnail tasks.
        _ = NSApplication.shared
        let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 560, height: 450), styleMask: [.titled],
                              backing: .buffered, defer: false)
        defer { window.orderOut(nil) }
        let host = NSHostingView(rootView: VStack(alignment: .leading) {
            TerminalItem(message: user)
            TerminalAnswer(source: "![Capture](<./Screen%20Capture.png>)")
        }.environment(\.transcriptImageDirectory, directory).frame(width: 560, height: 450))
        window.contentView = host
        window.orderBack(nil)
        var pixels = 0
        for _ in 0..<50 {
            host.layoutSubtreeIfNeeded()
            if let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) {
                host.cacheDisplay(in: host.bounds, to: rep)
                pixels = 0
                for y in stride(from: 0, to: rep.pixelsHigh, by: 5) {
                    for x in stride(from: 0, to: rep.pixelsWide, by: 5) {
                        if let c = rep.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB),
                           c.redComponent > 0.87 && c.greenComponent < 0.42 && c.blueComponent > 0.87 { pixels += 1 }
                    }
                }
            }
            if pixels > 1600 { break }
            try await Task.sleep(nanoseconds: 50_000_000)
        }
        precondition(pixels > 1600, "Conversation image tiles did not paint")
        print("PASS Codex image items, saved/embedded originals, cache, unavailable data, and rendered conversation images (\(pixels) sampled pixels)")
    }
}
