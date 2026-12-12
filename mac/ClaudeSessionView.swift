import AppKit
import SwiftUI

struct ClaudeSessionView: View {
    @ObservedObject var session: ClaudeSession
    @Binding var draft: String
    @OneTypographyPreference private var typography
    private var fontSize: CGFloat { typography.pointSize }
    private let quiet = OneStyle.ink(0x98a99e)
    private let orange = OneStyle.ink(0xefad7c)

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ScrollViewReader { reader in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: fontSize * 0.5 + typography.lineSpacing(size: fontSize)) {
                        HStack(alignment: .top, spacing: 10) {
                            OneToolGlyph(tool: .claude, size: fontSize * 1.25)
                            VStack(alignment: .leading, spacing: 3) {
                                Text("Claude Code").bold().foregroundStyle(orange)
                                Text(verbatim: (session.projectURL.path as NSString).abbreviatingWithTildeInPath)
                                    .foregroundStyle(quiet)
                            }
                        }.padding(.horizontal, 4).padding(.top, 14).padding(.bottom, 7)
                        ForEach(session.messages) { message in
                            TerminalItem(message: message).id(message.id)
                        }
                        Color.clear.frame(height: 1).id("claude-end")
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }
                .onChange(of: typography) { _ in
                    if session.isRunning { DispatchQueue.main.async { reader.scrollTo("claude-end", anchor: .bottom) } }
                }
                .onChange(of: session.messages.count) { _ in reader.scrollTo("claude-end", anchor: .bottom) }
                .onChange(of: session.messages.last?.text) { _ in reader.scrollTo("claude-end", anchor: .bottom) }
            }
            if session.phase == .running, let start = session.runningSince {
                TimelineView(.periodic(from: start, by: 1)) { time in
                    HStack(spacing: 6) {
                        SessionStatusMark(phase: .running, tint: orange, dotSize: 5)
                        (Text("Working (\(max(0, Int(time.date.timeIntervalSince(start))))s • ") + Text("esc").bold()
                            + Text(" to interrupt)"))
                            .foregroundStyle(quiet)
                    }
                }.padding(.vertical, fontSize * 0.72)
            }
            if let approval = session.approval {
                VStack(alignment: .leading, spacing: 7) {
                    Text("Claude 请求使用 " + approval.name).bold().foregroundStyle(orange)
                    ScrollView {
                        Text(verbatim: approval.detail).textSelection(.enabled).frame(
                            maxWidth: .infinity, alignment: .leading)
                    }
                    .frame(maxHeight: 100)
                    HStack {
                        Button("允许本次") { session.respondToApproval(allow: true, id: approval.id) }
                        Button("拒绝") { session.respondToApproval(allow: false, id: approval.id) }
                    }
                }.font(typography.font(size: max(12, fontSize * 0.8)))
                    .lineSpacing(typography.lineSpacing(size: max(12, fontSize * 0.8)))
                    .padding(10).frame(maxWidth: .infinity, alignment: .leading)
                    .background(orange.opacity(0.08), in: RoundedRectangle(cornerRadius: 10)).id(approval.id)
            }
            HStack(spacing: 4) {
                Text("›").bold().foregroundColor(orange)
                ZStack(alignment: .leading) {
                    if draft.isEmpty { Text("向 Claude 发送消息").foregroundStyle(quiet).allowsHitTesting(false) }
                    ClaudeComposer(text: $draft, typography: typography, send: submit, stop: session.stop)
                }
                if session.phase == .running || session.phase == .waiting {
                    Button("停止", action: session.stop).controlSize(.small)
                } else if !draft.isEmpty {
                    Button(action: submit) { Image(systemName: "arrow.turn.down.left") }
                        .accessibilityLabel("发送消息").disabled(!session.canSend)
                }
            }.padding(.horizontal, 8).fixedSize(horizontal: false, vertical: true)
            .background(OneStyle.ink(0x152119), in: RoundedRectangle(cornerRadius: 11))
            .overlay(RoundedRectangle(cornerRadius: 11).strokeBorder(orange.opacity(0.18)))
            HStack(spacing: 7) {
                Text(verbatim: session.model ?? "Claude Code").foregroundStyle(orange)
                Text("·")
                Text(verbatim: session.badgeStatusText)
            }.font(typography.font(size: fontSize * 0.79)).foregroundStyle(quiet).padding(.horizontal, 8)
                .padding(.vertical, 6)
        }
        .font(typography.font(size: fontSize))
        .lineSpacing(typography.lineSpacing(size: fontSize))
        .environment(\.nativeTerminalType, typography)
        .padding(.leading, 3).padding(.trailing, 10)
        .onAppear { session.setTranscriptVisible(true) }
        .onDisappear { session.setTranscriptVisible(false) }
        .onExitCommand { if session.phase == .running || session.phase == .waiting { session.stop() } }
    }
    private func submit() {
        guard session.canSend, !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        let text = draft
        session.send(text)
        if session.isRunning { draft = "" }
    }
}

private struct ClaudeComposer: NSViewRepresentable {
    @Binding var text: String
    let typography: TerminalTypography
    let send: () -> Void
    let stop: () -> Void

    final class Input: NativeComposerInput {
        var send: (() -> Void)?
        var stop: (() -> Void)?
        override func keyDown(with event: NSEvent) {
            guard !hasMarkedText() else {
                super.keyDown(with: event)
                return
            }
            let modifiers = event.modifierFlags.intersection([.command, .control, .shift, .option])
            if event.keyCode == 53, modifiers.isEmpty {
                stop?()
                return
            }
            if event.keyCode == 36 || event.keyCode == 76 {
                if modifiers.isEmpty || modifiers == .command {
                    send?()
                    return
                }
                if modifiers == .shift || modifiers == .option {
                    insertNewline(nil)
                    return
                }
            }
            super.keyDown(with: event)
        }
    }
    final class Coordinator: NSObject, NSTextViewDelegate {
        var owner: ClaudeComposer
        var askedFocus = false
        init(_ owner: ClaudeComposer) { self.owner = owner }
        func textDidChange(_ notification: Notification) {
            if let view = notification.object as? NSTextView, !view.hasMarkedText() { owner.text = view.string }
        }
    }
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context) -> CGSize? {
        (nsView.documentView as? NativeComposerInput)?.proposedSize(proposal)
    }
    func makeCoordinator() -> Coordinator { Coordinator(self) }
    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        let view = Input()
        view.delegate = context.coordinator
        view.isRichText = false
        view.drawsBackground = false
        view.allowsUndo = true
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isAutomaticSpellingCorrectionEnabled = false
        view.isContinuousSpellCheckingEnabled = false
        view.textContainer?.lineFragmentPadding = 0
        view.textContainer?.widthTracksTextView = true
        view.isHorizontallyResizable = false
        view.isVerticallyResizable = true
        view.autoresizingMask = [.width]
        view.setAccessibilityLabel("Claude 消息输入框")
        scroll.documentView = view
        return scroll
    }
    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let view = scroll.documentView as? Input else { return }
        context.coordinator.owner = self
        view.textColor = .labelColor
        view.send = send
        view.stop = stop
        view.sync(text, typography: typography)
        if !context.coordinator.askedFocus, let window = view.window {
            context.coordinator.askedFocus = true
            DispatchQueue.main.async { [weak window, weak view] in
                if let window, let view, view.window === window { window.makeFirstResponder(view) }
            }
        }
    }
}
