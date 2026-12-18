import AppKit
import ImageIO
import QuickLook
import SwiftUI
import UniformTypeIdentifiers

private struct TranscriptImageDirectory: EnvironmentKey {
    static let defaultValue: URL? = nil
}
private struct AddConversationImage: EnvironmentKey {
    static let defaultValue: ((URL) -> Void)? = nil
}

extension EnvironmentValues {
    var addConversationImage: ((URL) -> Void)? {
        get { self[AddConversationImage.self] }
        set { self[AddConversationImage.self] = newValue }
    }
    var transcriptImageDirectory: URL? {
        get { self[TranscriptImageDirectory.self] }
        set { self[TranscriptImageDirectory.self] = newValue }
    }
}

final class LoadedTranscriptImage: @unchecked Sendable {
    let thumbnail: CGImage
    let url: URL
    private let temporaryDirectory: URL?

    init(data: Data, url: URL?) throws {
        let type = CGImageSourceCreateWithData(data as CFData, nil)
            .flatMap(CGImageSourceGetType).flatMap { UTType($0 as String) }
        let name = url?.lastPathComponent ?? "Image." + (type?.preferredFilenameExtension ?? "png")
        thumbnail = try FileImagePreview.decode(data, path: name, maxDimension: 640)
        if let url { self.url = url; temporaryDirectory = nil }
        else {
            let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false,
                                                   attributes: [.posixPermissions: 0o700])
            let original = directory.appendingPathComponent(name)
            do { try data.write(to: original, options: .atomic) }
            catch { try? FileManager.default.removeItem(at: directory); throw error }
            self.url = original
            temporaryDirectory = directory
        }
    }

    deinit {
        if let temporaryDirectory { try? FileManager.default.removeItem(at: temporaryDirectory) }
    }
}

actor TranscriptImageLoader {
    static let shared = TranscriptImageLoader()
    // NSCache supports concurrent reads and writes. Its limits are set before the cache is shared.
    private final class ImageCache: NSCache<WrappedKey, LoadedTranscriptImage>, @unchecked Sendable {}
    private nonisolated let cache = ImageCache()
    private let maximumBytes = 64 * 1024 * 1024
    private let remoteSession: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.httpShouldSetCookies = false
        config.urlCredentialStorage = nil
        return URLSession(configuration: config, delegate: HTTPSRedirects(), delegateQueue: nil)
    }()

    private final class HTTPSRedirects: NSObject, URLSessionTaskDelegate {
        func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                        newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
            let url = request.url
            completionHandler(url?.scheme?.lowercased() == "https" && url?.user == nil && url?.password == nil ? request : nil)
        }
    }

    private final class WrappedKey: NSObject {
        let source: TranscriptImage
        init(_ source: TranscriptImage) { self.source = source }
        override var hash: Int { source.hashValue }
        override func isEqual(_ object: Any?) -> Bool { (object as? WrappedKey)?.source == source }
    }

    init() {
        cache.countLimit = 80
        cache.totalCostLimit = 64 * 1024 * 1024
    }

    nonisolated func cached(_ image: TranscriptImage) -> LoadedTranscriptImage? {
        cache.object(forKey: WrappedKey(image))
    }

    func load(_ image: TranscriptImage) async throws -> LoadedTranscriptImage {
        let key = WrappedKey(image)
        if let cached = cache.object(forKey: key) { return cached }
        try Task.checkCancellation()
        let result: LoadedTranscriptImage
        switch image {
        case .local(let url):
            result = try local(url)
        case .generated(let path, let base64):
            if let path, let localImage = try? local(path) { result = localImage }
            else { result = try embedded(base64, dataURL: base64.hasPrefix("data:")) }
        case .url(let source):
            if source.hasPrefix("data:") { result = try embedded(source, dataURL: true) }
            else if image.remote, let url = URL(string: source), url.scheme?.lowercased() == "https", url.user == nil, url.password == nil {
                let (file, response) = try await remoteSession.download(from: url)
                defer { try? FileManager.default.removeItem(at: file) }
                guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                    throw URLError(.badServerResponse)
                }
                result = try LoadedTranscriptImage(data: fileData(file), url: nil)
            } else { throw URLError(.unsupportedURL) }
        case .fileID:
            throw URLError(.resourceUnavailable)
        }
        try Task.checkCancellation()
        let thumbnail = result.thumbnail
        var retainedBytes = thumbnail.bytesPerRow * thumbnail.height
        switch image {
        case .url(let value), .generated(_, let value): retainedBytes += value.utf8.count
        case .local, .fileID: break
        }
        cache.setObject(result, forKey: key, cost: retainedBytes)
        return result
    }

    private func fileData(_ url: URL) throws -> Data {
        guard url.isFileURL else { throw URLError(.unsupportedURL) }
        let values = try url.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey])
        guard values.isRegularFile == true, let size = values.fileSize, size <= maximumBytes else {
            throw CocoaError(.fileReadTooLarge)
        }
        return try Data(contentsOf: url, options: .mappedIfSafe)
    }

    private func local(_ url: URL) throws -> LoadedTranscriptImage {
        try LoadedTranscriptImage(data: fileData(url), url: url)
    }

    private func embedded(_ value: String, dataURL: Bool) throws -> LoadedTranscriptImage {
        var body = value[...]
        if dataURL {
            guard let comma = body.firstIndex(of: ","), body[..<comma].lowercased().hasPrefix("data:image/"),
                  body[..<comma].lowercased().hasSuffix(";base64") else { throw URLError(.cannotDecodeContentData) }
            body = body[body.index(after: comma)...]
        }
        guard body.utf8.count <= (maximumBytes + 2) / 3 * 4,
              let data = Data(base64Encoded: String(body)) else { throw URLError(.cannotDecodeContentData) }
        return try LoadedTranscriptImage(data: data, url: nil)
    }
}

struct TranscriptImageTile: View {
    let image: TranscriptImage
    var maxDimension: CGFloat = 240
    var stripHeight: CGFloat?
    var caption = "图片"
    var onPreview: ((LoadedTranscriptImage) -> Void)?
    @Environment(\.isOverviewPreview) private var overview
    @Environment(\.addConversationImage) private var addToConversation
    @State private var loaded: LoadedTranscriptImage?
    @State private var previewImage: LoadedTranscriptImage?
    @State private var showingPreview = false
    @State private var failed = false
    @State private var attempt = 0

    @ViewBuilder private func thumbnail(_ artwork: CGImage) -> some View {
        let image = Image(decorative: artwork, scale: 1).resizable()
        if let stripHeight {
            let ratio = CGFloat(artwork.width) / CGFloat(artwork.height)
            let shape = RoundedRectangle(cornerRadius: 9, style: .continuous)
            image.scaledToFill()
                .frame(width: stripHeight * min(3, max(0.55, ratio)), height: stripHeight)
                .clipShape(shape)
                .overlay(shape.strokeBorder(TerminalInk.text.opacity(0.18)))
                .contentShape(shape)
        } else {
            image.scaledToFit()
                .frame(maxWidth: min(maxDimension, CGFloat(artwork.width)),
                       maxHeight: min(maxDimension, CGFloat(artwork.height)), alignment: .leading)
                .fixedSize(horizontal: false, vertical: true)
                .clipShape(RoundedRectangle(cornerRadius: 7))
        }
    }

    var body: some View {
        Group {
            if overview {
                if let cached = TranscriptImageLoader.shared.cached(image) {
                    thumbnail(cached.thumbnail)
                } else { Label(caption, systemImage: "photo").font(.caption) }
            } else if let loaded {
                Button {
                    if let onPreview { onPreview(loaded) }
                    else {
                        previewImage = loaded
                        showingPreview = true
                    }
                } label: {
                    thumbnail(loaded.thumbnail)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("预览" + caption)
                .help("预览" + caption)
                .contextMenu {
                    Button("预览图片") {
                        if let onPreview { onPreview(loaded) }
                        else {
                            previewImage = loaded
                            showingPreview = true
                        }
                    }
                    if let addToConversation {
                        Button("添加到会话") { addToConversation(loaded.url) }
                    }
                    Button("复制图片") {
                        if let bitmap = NSImage(contentsOf: loaded.url) {
                            let pasteboard = NSPasteboard.general
                            pasteboard.clearContents()
                            pasteboard.writeObjects([bitmap])
                        }
                    }
                    Button("存储副本…") {
                        let panel = NSSavePanel()
                        panel.nameFieldStringValue = loaded.url.lastPathComponent
                        if panel.runModal() == .OK, let url = panel.url {
                            do { try Data(contentsOf: loaded.url, options: .mappedIfSafe).write(to: url, options: .atomic) }
                            catch { NSApp.presentError(error) }
                        }
                    }
                }
            } else if case .fileID = image {
                Label("此图片仅在 Codex 中可用", systemImage: "photo").font(.caption)
            } else if failed {
                Button { attempt += 1 } label: {
                    Label("图片不可用 · 重试", systemImage: "photo")
                }.buttonStyle(.plain).help(caption)
            } else {
                ProgressView().controlSize(.small).frame(width: min(maxDimension, 76), height: 46)
            }
        }
        .popover(isPresented: $showingPreview, arrowEdge: .bottom) {
            if let previewImage {
                TranscriptImagePopover(images: [previewImage], selection: .constant(0))
            }
        }
        .task(id: attempt) {
            guard !overview else { return }
            if case .fileID = image { return }
            do { loaded = try await TranscriptImageLoader.shared.load(image); failed = false }
            catch { if !Task.isCancelled { failed = true } }
        }
    }
}

/// The image stays in a compact native popover; SwiftUI dismisses it when the user clicks outside.
struct TranscriptImageGallery: View {
    let images: [TranscriptImage]
    var compact = false
    @Environment(\.isOverviewPreview) private var overview
    @State private var showingPreview = false
    @State private var originals: [LoadedTranscriptImage] = []
    @State private var selection = 0
    @State private var galleryTask: Task<Void, Never>?

    var body: some View {
        Group {
            if overview {
                // ImageRenderer cannot draw native scroll views in the session overview.
                HStack(spacing: 5) { tiles(height: 54) }
                    .fixedSize().frame(maxWidth: .infinity, alignment: .leading).clipped()
            } else if images.count == 1 && !compact {
                tiles(height: nil)
            } else {
                let height: CGFloat = 82
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(spacing: 5) { tiles(height: height) }
                }.frame(height: height)
            }
        }
        .popover(isPresented: $showingPreview, arrowEdge: .bottom) {
            if !originals.isEmpty {
                TranscriptImagePopover(images: originals, selection: $selection)
            }
        }
        .onDisappear { galleryTask?.cancel() }
    }

    private func tiles(height: CGFloat?) -> some View {
        ForEach(images.indices, id: \.self) { index in
            TranscriptImageTile(image: images[index], stripHeight: height, caption: "图片 \(index + 1)") { selected in
                galleryTask?.cancel()
                originals = [selected]
                selection = 0
                showingPreview = true
                galleryTask = Task {
                    var items: [(Int, LoadedTranscriptImage)] = [(index, selected)]
                    for (position, image) in images.enumerated() {
                        if position != index,
                           let loaded = try? await TranscriptImageLoader.shared.load(image) {
                            items.append((position, loaded))
                        }
                        if Task.isCancelled { return }
                    }
                    let sorted = items.sorted { $0.0 < $1.0 }
                    originals = sorted.map(\.1)
                    selection = sorted.firstIndex { $0.0 == index } ?? 0
                }
            }
            .id(images[index])
        }
    }
}

struct TranscriptImagePopover: View {
    let images: [LoadedTranscriptImage]
    @Binding var selection: Int
    @State private var artwork: CGImage?
    @State private var failed = false

    private var selected: LoadedTranscriptImage? {
        guard images.indices.contains(selection) else { return nil }
        return images[selection]
    }

    private var loadKey: String {
        guard let selected else { return "empty" }
        return selected.url.absoluteString
    }

    var body: some View {
        VStack(spacing: 0) {
            Group {
                if let artwork {
                    Image(decorative: artwork, scale: 1)
                        .resizable().interpolation(.high).scaledToFit()
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else if failed {
                    Label("图片无法显示", systemImage: "exclamationmark.triangle")
                        .foregroundStyle(TerminalInk.subtle)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    ProgressView().controlSize(.small)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .padding(12)

            Divider().overlay(TerminalInk.line)
            HStack(spacing: 10) {
                if let selected {
                    Text(verbatim: selected.url.lastPathComponent)
                        .font(NWInk.mono(10)).foregroundStyle(TerminalInk.subtle)
                        .lineLimit(1).truncationMode(.middle)
                }
                Spacer(minLength: 4)
                if images.count > 1 {
                    Button { selection = max(0, selection - 1) } label: {
                        Image(systemName: "chevron.left").frame(width: 22, height: 22)
                    }
                    .buttonStyle(.plain).disabled(selection == 0)
                    Text("\(selection + 1) / \(images.count)")
                        .font(NWInk.mono(10)).foregroundStyle(TerminalInk.subtle).monospacedDigit()
                    Button { selection = min(images.count - 1, selection + 1) } label: {
                        Image(systemName: "chevron.right").frame(width: 22, height: 22)
                    }
                    .buttonStyle(.plain).disabled(selection >= images.count - 1)
                }
            }
            .foregroundStyle(TerminalInk.text)
            .padding(.horizontal, 11).frame(height: 34)
        }
        .frame(width: 640, height: 460)
        .background(TerminalInk.panel)
        .task(id: loadKey) { await loadSelectedImage() }
    }

    @MainActor private func loadSelectedImage() async {
        artwork = nil
        failed = false
        guard let selected else { return }
        let url = selected.url
        let result = await Task.detached(priority: .userInitiated) {
            Result { try FileImagePreview.decode(Data(contentsOf: url, options: .mappedIfSafe),
                                                  path: url.lastPathComponent, maxDimension: 3072) }
        }.value
        guard !Task.isCancelled else { return }
        switch result {
        case .success(let image): artwork = image
        case .failure: failed = true
        }
    }
}

/// Foundation supplies imageURL runs when parsing Markdown. Preserve the original attributed text around them.
struct TranscriptMarkdownImages: View {
    let value: AttributedString
    @Environment(\.transcriptImageDirectory) private var directory

    private var segments: [AttributedString] {
        var sections: [AttributedString] = []
        var text = AttributedString()
        for run in value.runs {
            let part = AttributedString(value[run.range])
            if run.imageURL != nil {
                if !text.characters.isEmpty { sections.append(text); text = AttributedString() }
                sections.append(part)
            } else { text.append(part) }
        }
        if !text.characters.isEmpty { sections.append(text) }
        return sections
    }

    var body: some View {
        let parts = segments
        VStack(alignment: .leading, spacing: 4) {
            ForEach(parts.indices, id: \.self) { index in
                let part = parts[index]
                if let url = part.runs.first?.imageURL, let image = TranscriptImage.markdown(url, directory: directory) {
                    TranscriptImageTile(image: image, caption: String(part.characters)).id(image)
                } else { Text(part) }
            }
        }
    }
}
