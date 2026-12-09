import AppKit
import SwiftUI

@MainActor
final class ComposerFeedback: ObservableObject {
    @Published var description = "" { didSet { if description != oldValue { resetPreview() } } }
    @Published var includeSessionID = false { didSet { if includeSessionID != oldValue { resetPreview() } } }
    @Published private(set) var preview: String?
    @Published private(set) var busy = false
    @Published private(set) var sent = false
    @Published private(set) var status: String?
    let version: String
    let threadID: String?
    private var revision = UUID()
    private var fields: [String: Any]? {
        let note = description.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !note.isEmpty else { return nil }
        var args: [String: Any] = ["classification": "bug", "reason": note, "includeLogs": false, "extraLogFiles": [String]()]
        if includeSessionID, let threadID { args["threadId"] = threadID }
        return args
    }

    init(session: Session) { version = session.cliVersion ?? "未知"; threadID = session.threadID }
    var identifiers: String { "Codex CLI " + version + "\nSession ID  " + (threadID ?? "—") }

    private func resetPreview() { revision = UUID(); preview = nil; status = nil; sent = false }
    func makePreview(session: Session) {
        guard !busy, !sent, var args = fields else { return }
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        do { try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700]) }
        catch { status = error.localizedDescription; return }
        let zip = directory.appendingPathComponent("feedback.zip"), id = revision
        args["savePath"] = zip.path; busy = true; preview = nil; status = nil
        session.composerRequest("feedback/save", args) { [weak self] reply, error in
            Task {
                let result: Result<String, Error> = await Task.detached(priority: .userInitiated) {
                    defer { try? FileManager.default.removeItem(at: directory) }
                    return Result {
                        if let error { throw CocoaError(.fileReadUnknown, userInfo: [NSLocalizedDescriptionKey: error]) }
                        guard reply?["savedPath"] as? String == zip.path else { throw CocoaError(.fileReadUnknown) }
                        return try Self.readReport(zip)
                    }
                }.value
                guard let self else { return }; self.busy = false
                guard self.revision == id else { return }
                switch result { case .success(let contents): self.preview = contents; case .failure(let error): self.status = error.localizedDescription }
            }
        }
    }

    private nonisolated static func readReport(_ zip: URL) throws -> String {
        // Read only named members through stdout. The archive never extracts paths onto disk.
        let tool = Process(), output = Pipe()
        tool.executableURL = URL(fileURLWithPath: "/usr/bin/unzip")
        tool.arguments = ["-p", zip.path, "report.json"]; tool.standardOutput = output; tool.standardError = FileHandle.nullDevice
        try tool.run(); try? output.fileHandleForWriting.close()
        var data = Data()
        while let chunk = try output.fileHandleForReading.read(upToCount: 16384), !chunk.isEmpty {
            guard data.count + chunk.count <= 1024 * 1024 else { tool.terminate(); throw CocoaError(.fileReadTooLarge) }; data.append(chunk)
        }
        tool.waitUntilExit(); guard tool.terminationStatus == 0 else { throw CocoaError(.fileReadCorruptFile) }
        let json = try JSONSerialization.jsonObject(with: data)
        let pretty = try JSONSerialization.data(withJSONObject: json, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
        return String(decoding: pretty, as: UTF8.self)
    }

    func submit(session: Session) {
        guard !busy, !sent, preview != nil, let args = fields else { return }
        busy = true; status = nil
        session.composerRequest("feedback/upload", args) { [weak self] reply, error in
            guard let self else { return }; self.busy = false
            if let error { self.status = error; return }
            self.sent = true; self.status = "反馈已发送" + ((reply?["threadId"] as? String).map { " · " + $0 } ?? "")
        }
    }
}

struct ComposerFeedbackView: View {
    @StateObject private var report: ComposerFeedback
    let session: Session
    let close: () -> Void
    @MainActor init(session: Session, close: @escaping () -> Void) {
        self.session = session; self.close = close; _report = StateObject(wrappedValue: ComposerFeedback(session: session))
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 11) {
            HStack {
                Text("Codex 反馈").font(.headline)
                Spacer()
                Button("关闭", action: close).keyboardShortcut(.cancelAction)
            }
            HStack {
                Text(report.identifiers).font(.system(size: 11, design: .monospaced)).textSelection(.enabled)
                Spacer()
                Button("复制标识") { NSPasteboard.general.clearContents(); NSPasteboard.general.setString(report.identifiers, forType: .string) }
            }
            Text("问题描述")
            TextEditor(text: $report.description).font(.body).frame(height: 67).border(.secondary.opacity(0.35)).accessibilityLabel("问题描述").disabled(report.busy || report.sent)
            Toggle("关联当前会话 ID", isOn: $report.includeSessionID).disabled(report.threadID == nil || report.busy || report.sent)
            Text("提交内容包括描述和 Codex 诊断元数据，日志与额外文件均关闭。可先在本机查看报告正文。").font(.caption).foregroundStyle(.secondary)
            if let preview = report.preview {
                Text("报告正文预览").fontWeight(.medium)
                ScrollView { Text(verbatim: preview).font(.system(size: 11, design: .monospaced)).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading) }.frame(height: 112)
            }
            if let status = report.status { Text(verbatim: status).font(.caption).textSelection(.enabled) }
            HStack {
                Link("Codex 官方问题反馈 ↗", destination: URL(string: "https://github.com/openai/codex/issues/new/choose")!)
                Spacer()
                Button("本地预览") { report.makePreview(session: session) }.disabled(report.description.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || report.busy || report.sent)
                Button("发送给 OpenAI") { report.submit(session: session) }.disabled(report.preview == nil || report.busy || report.sent)
            }
        }.padding(18).frame(width: 510)
    }
}
