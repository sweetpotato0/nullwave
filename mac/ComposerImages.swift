import AppKit
import ImageIO
import SwiftUI
import UniformTypeIdentifiers

struct ComposerImage: Identifiable {
    let id = UUID()
    let name: String
    let dataURL: String
    let sourceURL: URL?

    init(name: String, data: Data, sourceURL: URL? = nil) throws {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              CGImageSourceGetCount(source) > 0, let identifier = CGImageSourceGetType(source),
              let type = UTType(identifier as String), type.conforms(to: .image) else {
            throw CocoaError(.fileReadCorruptFile)
        }
        self.name = name
        self.sourceURL = sourceURL
        if [.png, .jpeg, .gif, .webP].contains(type), let mime = type.preferredMIMEType {
            dataURL = "data:" + mime + ";base64," + data.base64EncodedString()
        } else {
            // macOS screenshots on the clipboard often arrive as TIFF. Codex accepts PNG.
            let png = NSMutableData()
            guard let destination = CGImageDestinationCreateWithData(png, UTType.png.identifier as CFString, 1, nil) else {
                throw CocoaError(.fileWriteUnknown)
            }
            CGImageDestinationAddImageFromSource(destination, source, 0, nil)
            guard CGImageDestinationFinalize(destination) else { throw CocoaError(.fileWriteUnknown) }
            dataURL = "data:image/png;base64," + (png as Data).base64EncodedString()
        }
    }
}

@MainActor
final class ComposerImageDraft: ObservableObject {
    @Published private(set) var images: [ComposerImage] = []
    @Published private(set) var preparing = 0
    @Published var error: String?
    private var pending: Task<Void, Never>?

    func remove(_ ids: Set<UUID>) {
        images.removeAll { ids.contains($0.id) }
    }

    func restore(_ sent: [ComposerImage]) {
        let current = Set(images.map(\.id))
        images.insert(contentsOf: sent.filter { !current.contains($0.id) }, at: 0)
    }

    func chooseFiles() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.image]
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.begin { [weak self] result in
            if result == .OK { self?.addFiles(panel.urls) }
        }
    }

    func addFiles(_ urls: [URL]) {
        guard !urls.isEmpty else { return }
        prepare {
            try urls.map { url in
                try ComposerImage(name: url.lastPathComponent, data: Data(contentsOf: url, options: .mappedIfSafe),
                                  sourceURL: url)
            }
        }
    }

    private static func imageFiles(_ pasteboard: NSPasteboard) -> [URL] {
        let urls = pasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
        guard urls.allSatisfy({ UTType(filenameExtension: $0.pathExtension)?.conforms(to: .image) == true }) else { return [] }
        return urls
    }

    static func accepts(_ pasteboard: NSPasteboard) -> Bool {
        pasteboard.availableType(from: [.png, .tiff]) != nil || !imageFiles(pasteboard).isEmpty
    }

    func paste(from pasteboard: NSPasteboard) -> Bool {
        let urls = Self.imageFiles(pasteboard)
        if !urls.isEmpty { addFiles(urls); return true }
        guard let type = pasteboard.availableType(from: [.png, .tiff]), let data = pasteboard.data(forType: type) else { return false }
        prepare { [try ComposerImage(name: "剪贴板图片", data: data)] }
        return true
    }

    func capture() {
        prepare {
            let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false,
                                                   attributes: [.posixPermissions: 0o700])
            defer { try? FileManager.default.removeItem(at: directory) }
            let output = directory.appendingPathComponent("Screenshot.png")
            let capture = Process()
            let diagnostic = Pipe()
            capture.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
            capture.arguments = ["-i", "-x", "-t", "png", output.path]
            capture.standardError = diagnostic
            try capture.run()
            let detail = String(decoding: diagnostic.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            capture.waitUntilExit()
            if FileManager.default.fileExists(atPath: output.path) {
                return [try ComposerImage(name: "屏幕截图", data: Data(contentsOf: output))]
            }
            if detail.isEmpty || detail.localizedCaseInsensitiveContains("cancel") { return [] }
            throw NSError(domain: "Nullwave.ScreenCapture", code: Int(capture.terminationStatus),
                          userInfo: [NSLocalizedDescriptionKey: "截图失败，请检查系统设置中的屏幕录制权限。\n" + detail])
        }
    }

    private func prepare(_ load: @escaping @Sendable () throws -> [ComposerImage]) {
        preparing += 1
        error = nil
        let previous = pending
        pending = Task { [weak self] in
            await previous?.value
            let result = await Task.detached(priority: .userInitiated) { Result { try load() } }.value
            guard let self else { return }
            switch result {
            case .success(let items): images.append(contentsOf: items)
            case .failure(let problem): error = problem.localizedDescription
            }
            preparing -= 1
            if preparing == 0 { pending = nil }
        }
    }
}

struct ComposerImageMenu: View {
    let draft: ComposerImageDraft

    var body: some View {
        Menu {
            Button("截取屏幕区域…", systemImage: "camera.viewfinder", action: draft.capture)
            Button("添加图片…", systemImage: "photo", action: draft.chooseFiles)
        } label: {
            Image(systemName: "plus.circle").frame(width: 24, height: 24)
        }
        .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
        .accessibilityLabel("添加图片或截图").help("添加图片或截取屏幕区域")
    }
}

struct ComposerImageArea<Content: View>: View {
    @ObservedObject var draft: ComposerImageDraft
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !draft.images.isEmpty {
                ScrollView(.horizontal) {
                    HStack(spacing: 8) {
                        ForEach(draft.images) { image in
                            TranscriptImageTile(image: .url(image.dataURL), maxDimension: 76)
                                .overlay(alignment: .topTrailing) {
                                    Button { draft.remove([image.id]) } label: {
                                        Image(systemName: "xmark.circle.fill").symbolRenderingMode(.palette)
                                            .foregroundStyle(.white, .black.opacity(0.8))
                                    }
                                    .buttonStyle(.plain).help("移除" + image.name).accessibilityLabel("移除" + image.name)
                                }
                        }
                    }
                }
                .padding(.horizontal, 12).padding(.top, 8)
            }
            if let error = draft.error {
                HStack {
                    Text(verbatim: error).font(.caption).foregroundStyle(.secondary)
                    Button { draft.error = nil } label: { Image(systemName: "xmark") }.help("收起提示")
                }.padding(.horizontal, 12)
            }
            if draft.preparing > 0 { ProgressView().controlSize(.small).padding(.horizontal, 12) }
            content()
        }
    }
}
