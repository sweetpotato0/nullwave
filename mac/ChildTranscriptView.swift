import SwiftUI

/// The reader owns its scroll position and history cursor. The parent retains the Codex connection.
struct ChildTranscriptView: View {
    let session: Session
    let agentID: String
    let path: String
    var isActive = true
    var follow = true
    let onClose: () -> Void

    @StateObject private var reader = Session()
    @Environment(\.openChildThread) private var openChild
    @Environment(\.nativeTerminalType) private var typography
    @State private var windowVisible = false
    @State private var sourceAvailable: Bool?
    @State private var needsRead = true
    @FocusState private var transcriptFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ScrollViewReader { scroll in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: max(8, typography.pointSize * 0.6)) {
                        ForEach(reader.transcriptRows) { row in
                            TranscriptRowView(row: row)
                        }
                        if let problem = reader.errorMessage {
                            Text(verbatim: problem).foregroundStyle(TerminalInk.pink).textSelection(.enabled)
                            Button("重新读取", action: read)
                        } else if reader.messages.isEmpty {
                            if reader.followReady { Text("暂无会话记录").foregroundStyle(TerminalInk.subtle) }
                            else { ProgressView("正在读取子代理会话…").controlSize(.small) }
                        }
                        Color.clear.frame(height: 12).id("child-output-end")
                    }
                    .padding([.horizontal, .top], 12).frame(maxWidth: .infinity, alignment: .leading)
                }
                .focusable().focused($transcriptFocused)
                .onExitCommand { if isActive { onClose() } }
                .onAppear {
                    if isActive { transcriptFocused = true }
                    if isActive && !reader.messages.isEmpty { scrollToEnd(scroll) }
                }
                .onChange(of: reader.messages.last) { _ in
                    if isActive && follow { scrollToEnd(scroll) }
                }
                .onChange(of: isActive) { active in
                    if active && follow && !reader.messages.isEmpty { scrollToEnd(scroll) }
                }
                .onChange(of: follow) { active in
                    if isActive && active { scrollToEnd(scroll) }
                }
            }
        }
        .environment(\.transcriptSession, reader)
        .environment(\.openChildThread, { id, path in
            openChild?(reader.childThreadID(id, path: path) ?? id, path)
        })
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
                reader.setTranscriptVisible(visible && isActive)
            }
        }
        .accessibilityLabel("只读子会话，" + path)
        .accessibilityIdentifier("child-transcript")
        .onReceive(session.$phase.map { _ in session.canReadHistory }.removeDuplicates()) { connected in
            guard sourceAvailable != connected else { return }
            sourceAvailable = connected
            needsRead = true
            if isActive { read() }
        }
        .onChange(of: isActive) { visible in
            transcriptFocused = visible
            if !visible && !reader.followReady {
                // Drop an unfinished initial page walk before starting another tab's history.
                needsRead = true
                reader.close()
            } else if visible && needsRead {
                read()
            } else {
                reader.setTranscriptVisible(visible && windowVisible)
            }
        }
        .onDisappear {
            sourceAvailable = nil
            needsRead = true
            reader.close()
        }
    }

    private func read() {
        needsRead = false
        reader.watchChild(agentID, path: path, via: session, visible: windowVisible && isActive)
    }

    private func scrollToEnd(_ scroll: ScrollViewProxy) {
        scroll.scrollTo("child-output-end", anchor: .bottom)
        DispatchQueue.main.async {
            scroll.scrollTo("child-output-end", anchor: .bottom)
        }
    }
}
