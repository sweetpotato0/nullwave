import AppKit
import Darwin
import ImageIO
import SwiftUI
import UniformTypeIdentifiers

@main
struct FileResourceTests {
    @MainActor static func checkFileIcons() {
        let examples: [(String, FileIcon)] = [
            ("Sources/App.SWIFT", .swift), ("main.rs", .rust), ("api.py", .python), ("main.go", .go),
            ("app.js", .javascript), ("lib.d.ts", .typescript), ("App.tsx", .react), ("App.vue", .vue),
            ("Main.java", .java), ("main.c", .c), ("main.cpp", .cpp), ("notes.md", .markdown),
            ("docs/README.md", .info), (".gitignore", .git), (".env.local", .config), ("Dockerfile", .docker),
            ("web/package.json", .npm), ("data.json", .json), ("style.less", .css),
            ("IMG.PNG", .image), ("icon.svg", .svg),
            ("file.unrecognized", .document)
        ]
        for (path, expected) in examples {
            precondition(FileIcon.resolve(path) == expected, "Incorrect icon for \(path)")
        }
        precondition(FileIcon.resolve("bundle.swift", directory: true) == .folder)
        precondition(FileIcon.resolve("alias.py", link: true) == .link)

        let systemIcons: Set<FileIcon> = [.folder, .link, .document, .diff]
        for icon in FileIcon.allCases where !systemIcons.contains(icon) {
            precondition(icon.outline?.boundingRect.isEmpty == false, "Missing Seti glyph for \(icon)")
        }
        var outlines: [Path] = []
        for (_, icon) in examples where !systemIcons.contains(icon) {
            guard let outline = icon.outline else { preconditionFailure("Missing icon for \(icon)") }
            precondition(!outlines.contains(outline), "Repeated icon shape for \(icon)")
            outlines.append(outline)
        }
        print("PASS bundled file icons, distinct language shapes, special names, links and directories")
    }

    static func footprintMiB() -> Double {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
        let status = withUnsafeMutablePointer(to: &info) { pointer in
            pointer.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
            }
        }
        precondition(status == KERN_SUCCESS)
        return Double(info.phys_footprint) / 1_048_576
    }

    @MainActor static func measureImageWindows(in root: URL) async throws {
        let fm = FileManager.default
        let jpeg = root.appendingPathComponent("sample.jpg")
        autoreleasepool {
            let context = CGContext(data: nil, width: 2600, height: 1500, bitsPerComponent: 8, bytesPerRow: 0,
                                    space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
            context.setFillColor(NSColor.systemPink.cgColor)
            context.fill(CGRect(x: 0, y: 0, width: 2600, height: 1500))
            let sink = CGImageDestinationCreateWithURL(jpeg as CFURL, UTType.jpeg.identifier as CFString, 1, nil)!
            CGImageDestinationAddImage(sink, context.makeImage()!, nil)
            precondition(CGImageDestinationFinalize(sink))
        }
        let projects = (1...8).map { root.appendingPathComponent("Project-\($0)", isDirectory: true) }
        for project in projects {
            try fm.createDirectory(at: project, withIntermediateDirectories: true)
            try fm.copyItem(at: jpeg, to: project.appendingPathComponent("sample.jpg"))
        }
        let state = StationInspectorState(), changes = GitChanges()
        let host = NSHostingView(rootView: AnyView(Color.clear))
        let window = NSWindow(contentRect: NSRect(x: -8000, y: 0, width: 550, height: 480),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView = host
        window.orderBack(nil)
        defer { window.orderOut(nil) }
        let start = footprintMiB()
        for project in projects {
            let browser = state.files(for: project)
            host.rootView = AnyView(OneFiles(project: project, changes: changes, browser: browser,
                                             onClose: {}, onReference: { _ in }).id(project))
            let deadline = ProcessInfo.processInfo.systemUptime + 10
            while browser.image == nil {
                precondition(ProcessInfo.processInfo.systemUptime < deadline, "File window failed to show its image")
                try await Task.sleep(nanoseconds: 10_000_000)
            }
            precondition(browser.image?.width == 2600)
            host.rootView = AnyView(Color.clear)
            try await Task.sleep(nanoseconds: 120_000_000)
        }
        let images = projects.compactMap { state.files(for: $0).image }
        let retained = images.reduce(0) { $0 + $1.bytesPerRow * $1.height }
        print(String(format: "8 closed image previews: %d decoded images, %.1f MiB of pixels, process %.1f → %.1f MiB",
                     images.count, Double(retained) / 1_048_576, start, footprintMiB()))
        precondition(images.isEmpty)
    }

    @MainActor static func main() async throws {
        _ = NSApplication.shared
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        if CommandLine.arguments.contains("--project-images") {
            try await measureImageWindows(in: root)
            return
        }
        checkFileIcons()
        let line = "One line of representative console output with several fields: 67%, 8:30:13, completed.\n"
        let body = String(repeating: line, count: 6500)
        let names = (1...56).map { "long-\($0).txt" }
        for name in names {
            try (name + "\n" + body).write(to: root.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }

        let state = FileBrowserState(), first = UUID(), second = UUID()
        state.show(in: first)
        func open(_ name: String) async throws {
            state.select(name, root: root)
            let deadline = ProcessInfo.processInfo.systemUptime + 10
            while state.reading {
                precondition(ProcessInfo.processInfo.systemUptime < deadline, "Timed out while loading file")
                try await Task.sleep(nanoseconds: 500_000)
            }
            precondition(state.error == nil && state.preview.hasPrefix(name))
        }
        try await open(names[0])
        let start = footprintMiB()
        var peak = start
        for name in names {
            try await open(name)
            peak = max(peak, footprintMiB())
        }
        let end = footprintMiB()
        print(String(format: "56 previews: footprint %.1f → %.1f MiB, sampled peak %.1f, delta %.1f",
                     start, end, peak, end - start))

        // Recent hits are synchronous. Old entries have been evicted even though the browser stayed open.
        state.select(names[54], root: root)
        precondition(!state.reading && state.preview.hasPrefix(names[54]))
        state.select(names[0], root: root)
        precondition(state.reading)
        state.show(in: second)
        state.hide(from: first)
        try await open(names[0])
        state.original = state.preview
        state.draft = "Unsaved edit"
        state.hide(from: second)
        precondition(state.selection == names[0] && state.draft == "Unsaved edit" && state.original.hasPrefix(names[0]))
        state.show(in: first)
        state.draft = nil
        state.hide(from: first)
        precondition(state.image == nil && state.preview.isEmpty && state.code.isEmpty && state.selection == names[0])
        state.show(in: second)
        try await open(names[0])
        state.select(names[1], root: root)
        state.hide(from: second)
        try await Task.sleep(nanoseconds: 80_000_000)
        precondition(!state.reading && state.code.isEmpty && state.preview.isEmpty)

        let swift = String(repeating: "func sample(_ value: Int) -> Int { value + 1 }\n", count: 3)
        let firstPass = FileSourceSyntax.lines(for: swift, path: "source.swift")
        precondition(firstPass.first?.spans.contains { $0.role == .keyword } == true)
        var timings: [Double] = []
        for _ in 0..<28 {
            let began = ProcessInfo.processInfo.systemUptime
            let lines = FileSourceSyntax.lines(for: swift, path: "source.swift")
            precondition(lines.count == firstPass.count)
            timings.append((ProcessInfo.processInfo.systemUptime - began) * 1000)
        }
        timings.sort()
        print(String(format: "28 small Swift files after warm-up: median %.2f ms, P95 %.2f ms", timings[14], timings[26]))
        print("PASS cache eviction, shared views, hidden previews, preserved draft, late-result cancellation and syntax highlighting")
    }
}
