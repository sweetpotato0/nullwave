import SwiftUI

/// The reader owns its scroll position and history cursor. The parent retains the Codex connection.
struct ChildTranscriptView: View {
    let session: Session
    let agentID: String
    let path: String
    let onClose: () -> Void

    @StateObject private var reader = Session()
    @Environment(\.nativeTerminalType) private var typography
    @State private var windowVisible = false
    @State private var sourceAvailable: Bool?
    @State private var follow = true
    @FocusState private var transcriptFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                Image(systemName: "point.3.connected.trianglepath.dotted").foregroundStyle(TerminalInk.cyan)
                Text(verbatim: path.split(separator: "/").last.map(String.init) ?? path)
                    .fontWeight(.semibold).lineLimit(1).truncationMode(.middle).help(path)
                Spacer(minLength: 0)
                Text("只读").font(.caption).foregroundStyle(TerminalInk.subtle)
                Button { follow.toggle() } label: {
                    Image(systemName: follow ? "arrow.down.to.line" : "pause")
                }
                .help(follow ? "暂停跟随输出" : "跟随最新输出")
                .accessibilityLabel(follow ? "暂停跟随输出" : "跟随最新输出")
                Button(action: onClose) { Image(systemName: "xmark") }
                    .help("关闭子代理会话").accessibilityLabel("关闭子代理会话")
            }
            .buttonStyle(.plain).padding(.horizontal, 12).frame(height: 38)
            Divider()
            ScrollViewReader { scroll in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: max(8, typography.pointSize * 0.6)) {
                        ForEach(TranscriptRow.project(reader.messages)) { row in
                            switch row {
                            case .message(let message): TerminalItem(message: message)
                            case .commands(let commands): CommandSummaryRow(messages: commands)
                            }
                        }
                        if let problem = reader.errorMessage {
                            Text(verbatim: problem).foregroundStyle(TerminalInk.pink).textSelection(.enabled)
                            Button("重新读取", action: read)
                        } else if reader.messages.isEmpty {
                            if reader.followReady { Text("暂无会话记录").foregroundStyle(TerminalInk.subtle) }
                            else { ProgressView("正在读取子代理会话…").controlSize(.small) }
                        }
                        Color.clear.frame(height: 1).id("child-output-end")
                    }
                    .padding(12).frame(maxWidth: .infinity, alignment: .leading)
                }
                .focusable().focused($transcriptFocused)
                .onExitCommand(perform: onClose)
                .onAppear { transcriptFocused = true }
                .onChange(of: reader.messages.last) { _ in
                    if follow { scroll.scrollTo("child-output-end", anchor: .bottom) }
                }
                .onChange(of: follow) { active in
                    if active { scroll.scrollTo("child-output-end", anchor: .bottom) }
                }
            }
        }
        .environment(\.addConversationImage, session.isReadOnly ? nil : { url in
            session.imageDraft.addFiles([url])
        })
        .environment(\.transcriptImageDirectory, session.projectURL)
        .foregroundStyle(TerminalInk.text)
        .lineSpacing(typography.lineSpacing(size: typography.pointSize)).tracking(typography.tracking)
        .background(TerminalInk.panel)
        .background {
            BackdropWindowObserver { visible in
                windowVisible = visible
                reader.setTranscriptVisible(visible)
            }
        }
        .accessibilityIdentifier("child-transcript")
        .onReceive(session.$phase.map { _ in session.canReadHistory }.removeDuplicates()) { connected in
            guard sourceAvailable != connected else { return }
            sourceAvailable = connected
            read()
        }
        .onDisappear {
            sourceAvailable = nil
            reader.close()
        }
    }

    private func read() {
        reader.watchChild(agentID, path: path, via: session, visible: windowVisible)
    }
}
