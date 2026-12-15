import AppKit
import SwiftUI

/// The attachment identifies a turn and a tool call. The destination can live
/// on the call instead. Never retain the attachment's screenshot or open it.
struct TranscriptWebPreview {
    typealias Object = [String: Any]
    let turn: String
    let item: String?
    let url: URL?

    init?(_ attachment: Object) {
        guard attachment["attachmentType"] as? String == "browser_preview",
              let payload = attachment["payload"] as? Object,
              let turn = payload["turnId"] as? String else { return nil }
        self.turn = turn
        item = payload["itemId"] as? String
        url = Self.webURL(payload["url"] as? String)
    }

    private static func webURL(_ value: String?) -> URL? {
        guard let value, let url = URL(string: value),
              ["http", "https"].contains(url.scheme?.lowercased() ?? ""),
              url.host?.isEmpty == false, url.user == nil, url.password == nil else { return nil }
        return url
    }

    static func isCompletion(_ item: Object) -> Bool {
        guard item["type"] as? String == "agentMessage", item["phase"] as? String == "commentary",
              let text = item["text"] as? String, text.contains("::browser-complete{") else { return false }
        return text.range(of: #"\A\s*::browser-complete\{title="(?:[^"\\\r\n]|\\.)*"\}\s*\z"#,
                          options: .regularExpression) != nil
    }

    static func isFinalAnswer(_ item: Object) -> Bool {
        guard item["type"] as? String == "agentMessage" else { return false }
        let phase = item["phase"] as? String
        return phase == "final_answer" || phase == "finalAnswer"
    }

    struct Turn {
        var answerID: String?
        private var callURLs: [String: URL] = [:]
        var urls: [URL]?

        mutating func recordCall(_ item: Object) {
            guard let id = item["id"] as? String, let result = item["result"] as? Object else { return }
            var metadata = result["_meta"] as? Object
            // Some history versions serialize a nested MCP result into one text part.
            if metadata == nil, let parts = result["content"] as? [Object],
               let text = parts.first?["text"] as? String, text.utf8.count <= 131_072,
               text.hasPrefix("{"), text.contains(#""browser_use""#),
               let nested = try? JSONSerialization.jsonObject(with: Data(text.utf8)) as? Object {
                metadata = nested["_meta"] as? Object
            }
            if let browser = metadata?["browser_use"] as? Object,
               let url = webURL(browser["url"] as? String) {
                callURLs[id] = url
            }
        }

        func destinations(_ previews: [TranscriptWebPreview], answer: String) -> [URL] {
            var links: [URL] = []
            for preview in previews {
                if let url = preview.url ?? preview.item.flatMap({ callURLs[$0] }), !links.contains(url) {
                    links.append(url)
                }
            }
            // A truncated result can lose its metadata. Only use a reply link
            // when both sides are unambiguous, never an arbitrary URL in tool output.
            if previews.count == 1, links.isEmpty,
               let markdown = try? AttributedString(markdown: answer, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)) {
                let candidates = Set(markdown.runs.compactMap { webURL($0.link?.absoluteString) })
                if candidates.count == 1 { return Array(candidates) }
            }
            return links
        }
    }
}

struct TranscriptWebPreviewCard: View {
    let url: URL
    var showDestination = false
    @Environment(\.openURL) private var openURL
    @State private var openFailed = false

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "globe").font(.system(size: 21, weight: .medium))
                .foregroundStyle(TerminalInk.cyan).frame(width: 40, height: 40)
                .background(TerminalInk.raised, in: RoundedRectangle(cornerRadius: 10))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text("网页预览").font(.system(size: 14, weight: .semibold))
                Text(verbatim: showDestination ? url.absoluteString : "网站")
                    .font(.system(size: 12)).foregroundStyle(TerminalInk.subtle)
                    .lineLimit(1).truncationMode(.middle)
            }
            Spacer(minLength: 0)
            HStack(spacing: 0) {
                Button {
                    openURL(url) { accepted in openFailed = !accepted }
                } label: {
                    Text("打开").font(.system(size: 13, weight: .medium))
                        .padding(.leading, 10).padding(.trailing, 5).frame(height: 28)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain).accessibilityHint(url.absoluteString)
                Menu {
                    ForEach(applications, id: \.self) { app in
                        Button {
                            NSWorkspace.shared.open([url], withApplicationAt: app, configuration: .init()) { _, error in
                                if error != nil { DispatchQueue.main.async { openFailed = true } }
                            }
                        } label: {
                            Label {
                                Text(verbatim: Self.name(of: app))
                            } icon: {
                                Image(nsImage: NSWorkspace.shared.icon(forFile: app.path))
                                    .resizable().frame(width: 16, height: 16)
                            }
                        }
                    }
                    Divider()
                    Button(action: copyLink) { Label("复制链接", systemImage: "link") }
                } label: {
                    Image(systemName: "chevron.down").font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(TerminalInk.subtle).frame(width: 23, height: 28)
                }
                .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                .accessibilityLabel("选择打开方式或复制链接")
            }
            .fixedSize()
            .background(TerminalInk.raised.opacity(0.5), in: RoundedRectangle(cornerRadius: 9))
            .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(TerminalInk.line))
        }
        .padding(12)
        .foregroundStyle(TerminalInk.text)
        .background(TerminalInk.input, in: RoundedRectangle(cornerRadius: 11))
        .overlay(RoundedRectangle(cornerRadius: 11).strokeBorder(TerminalInk.line))
        .help(url.absoluteString)
        .contextMenu {
            Button("在默认应用中打开") { openURL(url) { accepted in openFailed = !accepted } }
            Button(action: copyLink) { Label("复制链接", systemImage: "link") }
        }
        .alert("无法打开网页", isPresented: $openFailed) {
            Button("复制链接", action: copyLink)
            Button("关闭", role: .cancel) {}
        } message: { Text(verbatim: url.absoluteString) }
    }

    private var applications: [URL] {
        var seen = Set<String>()
        return NSWorkspace.shared.urlsForApplications(toOpen: url).filter {
            seen.insert(Self.name(of: $0)).inserted
        }
    }

    private static func name(of app: URL) -> String {
        let name = FileManager.default.displayName(atPath: app.path)
        return name.hasSuffix(".app") ? String(name.dropLast(4)) : name
    }

    private func copyLink() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(url.absoluteString, forType: .string)
    }
}
