import AppKit
import SwiftUI

struct WeChatPluginCard: View {
    let theme: String
    @ObservedObject var controller: WeChatClawBotController
    @Binding var enabled: Bool
    @State private var showGuide = false
    @State private var showAccount = false
    @State private var message = ""

    private var accent: Color { OneStyle.accent(1, theme: theme) }
    private var muted: Color { OneStyle.mutedText(theme) }

    var body: some View {
        PluginSettingsCard(title: "微信 ClawBot", description: "仅限绑定账号私聊 · 沿用本机 Agent 权限",
                           symbol: "bubble.left.and.bubble.right.fill", enabled: $enabled,
                           theme: theme, initiallyExpanded: true) {
            if case .connected(let account) = controller.state {
                accountButton(account)
            }
            Button {
                showGuide.toggle()
            } label: {
                Label("指令指南", systemImage: "book")
                    .font(.system(size: 12, weight: .medium))
            }
            .buttonStyle(.plain)
            .foregroundStyle(muted)
            .help("查看和复制微信指令")
            .popover(isPresented: $showGuide) { WeChatCommandGuide(theme: theme) }
        } details: {
            if !enabled {
                Text("开启后用微信扫码连接，即可从手机新建会话、发送任务和查看结果。")
                    .font(.system(size: 12)).foregroundStyle(muted)
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else if case .connected = controller.state {
                VStack(alignment: .leading, spacing: 12) {
                    WeChatSessionRow(theme: theme, controller: controller, router: controller.router,
                                     shelf: controller.router.shelf)
                    WeChatComposer(theme: theme, controller: controller, message: $message)
                    if let error = controller.receiveError { warning(error) }
                    if let error = controller.sendError { warning(error) }
                }
            } else {
                WeChatPairingView(theme: theme, controller: controller)
            }
        }
        .onChange(of: controller.state) { _ in
            showAccount = false
            message = ""
        }
    }

    private func warning(_ message: String) -> some View {
        Label(message, systemImage: "exclamationmark.circle")
            .font(.system(size: 11)).foregroundStyle(Color.orange).textSelection(.enabled)
    }

    private func accountButton(_ account: String) -> some View {
        Button {
            showAccount.toggle()
        } label: {
            HStack(spacing: 5) {
                Circle().frame(width: 6, height: 6)
                Text(controller.receiveError == nil ? "已连接" : "重连中").font(.system(size: 11, weight: .medium))
                Image(systemName: "chevron.down").font(.system(size: 8, weight: .semibold))
            }
            .padding(.horizontal, 8).padding(.vertical, 4)
            .foregroundStyle(controller.receiveError == nil ? accent : Color.orange)
            .background((controller.receiveError == nil ? accent : Color.orange).opacity(0.09), in: Capsule())
        }
        .buttonStyle(.plain).help("查看账号和连接状态，或重新绑定微信")
        .popover(isPresented: $showAccount) {
            VStack(alignment: .leading, spacing: 10) {
                Text("微信 ClawBot 账号").font(.headline)
                Text(account).font(.system(.callout, design: .monospaced)).textSelection(.enabled)
                Text(controller.receiveError ?? (controller.canReply ? "正在接收微信私聊" : "等待微信发来第一条消息"))
                    .font(.callout).foregroundStyle(.secondary)
                Divider()
                Text("重新绑定会断开当前连接并清除微信的会话选择。Mac 上的任务会继续执行。")
                    .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                Button("重新绑定") {
                    showAccount = false
                    controller.refreshQRCode()
                }
            }
            .padding(16).frame(width: 268)
        }
    }
}

private struct WeChatSessionRow: View {
    let theme: String
    let controller: WeChatClawBotController
    @ObservedObject var router: WeChatAgentRouter
    @ObservedObject var shelf: ProjectShelf
    @State private var creating = false

    private var muted: Color { OneStyle.mutedText(theme) }

    @ViewBuilder private func projectLabel(_ project: WeChatProject) -> some View {
        Text(project.name).lineLimit(1).truncationMode(.middle)
            .frame(maxWidth: 160, alignment: .leading).fixedSize(horizontal: true, vertical: false)
            .help(project.url.path)
        Image(systemName: "chevron.right").font(.system(size: 9, weight: .medium)).foregroundStyle(muted)
    }

    var body: some View {
        HStack(spacing: 10) {
            if let target = router.target, let slot = target.resolve(in: shelf) {
                OneToolGlyph(tool: target.agent.tool, size: 16)
                projectLabel(target.project)
                Text(target.agent.name).foregroundStyle(muted).fixedSize()
                Text(slot.title).fontWeight(.regular).lineLimit(1).truncationMode(.tail)
                    .frame(maxWidth: .infinity, alignment: .leading).layoutPriority(-1)
                    .help(slot.title)
            } else {
                Image(systemName: "bubble.left").foregroundStyle(muted)
                if let project = router.project, project.resolve(in: shelf) != nil {
                    projectLabel(project)
                }
                Text(router.target == nil ? "未选择会话" : "原会话已失效").fixedSize()
                Text("在微信发 /n 新建，或发 /c 继续 Mac 当前会话")
                    .font(.system(size: 11)).foregroundStyle(muted).lineLimit(1)
                Spacer(minLength: 0)
            }
            Button {
                creating = true
            } label: {
                Label("新建会话", systemImage: "plus")
                    .font(.system(size: 12, weight: .medium))
            }
            .buttonStyle(.plain).foregroundStyle(OneStyle.accent(1, theme: theme)).fixedSize()
            .help("在已打开的项目中新建会话，供微信使用")
            .popover(isPresented: $creating) {
                WeChatNewSession(controller: controller)
            }
        }
        .font(.system(size: 12, weight: .medium))
        .frame(minHeight: 20)
    }
}

private struct WeChatComposer: View {
    let theme: String
    @ObservedObject var controller: WeChatClawBotController
    @Binding var message: String
    @FocusState private var focused: Bool
    @State private var sending = false
    @State private var sent = false

    private var accent: Color { OneStyle.accent(1, theme: theme) }
    private var tooLong: Bool { message.utf8.count > WeChatText.inputLimit }
    private var canSend: Bool {
        controller.canReply && !sending && !tooLong && !message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func send() {
        guard canSend else { return }
        let draft = message
        let queued = controller.sendToWeChat(draft) { success in
            sending = false
            sent = success
            if !success && message.isEmpty { message = draft }
        }
        if queued {
            sending = true
            sent = false
            message = ""
        }
    }

    var body: some View {
        HStack(spacing: 8) {
            TextField(controller.canReply ? "发到微信，回车发送" : "先在微信向 ClawBot 发送 /h，即可在这里回复",
                      text: $message)
                .font(.system(size: 12)).textFieldStyle(.plain).focused($focused)
                .disabled(!controller.canReply).onSubmit(send)
                .accessibilityLabel("发送到绑定微信的消息")
            if tooLong {
                Text("超过 8192 字节，请分开发送").foregroundStyle(Color.orange)
            } else if sending {
                ProgressView().controlSize(.small)
            } else if sent && message.isEmpty {
                Text("已发送").foregroundStyle(OneStyle.mutedText(theme))
            }
            Button(action: send) {
                Image(systemName: "arrow.up.circle.fill").font(.system(size: 22))
                    .foregroundStyle(canSend ? accent : OneStyle.mutedText(theme).opacity(0.42))
            }
            .buttonStyle(.plain).disabled(!canSend)
            .accessibilityLabel("发送到绑定微信").help("向绑定的微信账号发送消息")
        }
        .font(.system(size: 11))
        .padding(.leading, 12).padding(.trailing, 7).frame(height: 36)
        .background(OneStyle.background(theme).opacity(0.6), in: RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10)
            .strokeBorder(focused ? accent : OneStyle.edgeStroke(theme).opacity(0.7), lineWidth: 1)
            .allowsHitTesting(false))
        .task(id: sent) {
            guard sent else { return }
            try? await Task.sleep(nanoseconds: 1_600_000_000)
            if !Task.isCancelled { sent = false }
        }
    }
}

private struct WeChatPairingView: View {
    let theme: String
    @ObservedObject var controller: WeChatClawBotController
    @State private var copied = false
    @State private var digits = ""

    private var accent: Color { OneStyle.accent(1, theme: theme) }
    private var muted: Color { OneStyle.mutedText(theme) }

    var body: some View {
        HStack(spacing: 18) {
            qrPanel
            VStack(alignment: .leading, spacing: 12) {
                status
                if case .verifying = controller.state {
                    HStack {
                        SecureField("微信配对码", text: $digits).textFieldStyle(.roundedBorder)
                        Button("确认") { controller.verify(digits); digits = "" }
                            .disabled(!(1...12).contains(digits.utf8.count) || !digits.utf8.allSatisfy { (48...57).contains($0) })
                    }
                }
                Text("用微信扫一扫，在手机上确认连接。凭据保存在本机钥匙串。连接后，向 ClawBot 发送 /h 查看用法。")
                    .font(.system(size: 12)).foregroundStyle(muted).fixedSize(horizontal: false, vertical: true)
                HStack(spacing: 8) {
                    switch controller.state {
                    case .waiting, .scanned, .verifying:
                        Button("刷新二维码") { controller.refreshQRCode() }
                    case .expired, .failed, .idle:
                        Button("生成二维码") { controller.refreshQRCode() }
                            .buttonStyle(.borderedProminent).tint(accent)
                    case .loading:
                        Button("取消") { controller.stop() }
                    case .connected: EmptyView()
                    }
                    if let content = controller.qrContent, !content.isEmpty {
                        Button(copied ? "已复制" : "复制扫码链接") {
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(content, forType: .string)
                            copied = true
                            DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { copied = false }
                        }
                    }
                }
                .controlSize(.small)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .onChange(of: controller.state) { _ in digits = ""; copied = false }
    }

    @ViewBuilder private var qrPanel: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 12, style: .continuous).fill(Color.white)
            if let image = controller.qrImage {
                Image(nsImage: image)
                    .resizable()
                    .interpolation(.none)
                    .scaledToFit()
                    .padding(8)
            } else if case .loading = controller.state {
                ProgressView().controlSize(.small)
            } else {
                Image(systemName: "qrcode")
                    .font(.system(size: 30, weight: .light))
                    .foregroundStyle(Color.black.opacity(0.3))
            }
        }
        .frame(width: 180, height: 180)
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(OneStyle.edgeStroke(theme), lineWidth: 1))
        .accessibilityLabel("微信 ClawBot 登录二维码")
    }

    @ViewBuilder private var status: some View {
        Group {
            switch controller.state {
            case .idle:
                Label("等待生成二维码", systemImage: "circle.dashed")
                    .foregroundStyle(muted)
            case .loading:
                Label("正在获取二维码", systemImage: "arrow.triangle.2.circlepath")
                    .foregroundStyle(accent)
            case .waiting:
                Label("请用微信扫码", systemImage: "qrcode.viewfinder")
                    .foregroundStyle(accent)
            case .scanned:
                Label("已扫码，请在微信确认", systemImage: "checkmark.circle")
                    .foregroundStyle(accent)
            case .verifying(let retry):
                Label(retry ? "配对码有误，请重试" : "等待微信配对码", systemImage: "lock")
                    .foregroundStyle(accent)
            case .connected: EmptyView()
            case .expired:
                Label("二维码已过期", systemImage: "clock")
                    .foregroundStyle(muted)
            case .failed(let message):
                Label(message, systemImage: "exclamationmark.circle")
                    .foregroundStyle(Color.orange)
                    .lineLimit(3)
                    .textSelection(.enabled)
            }
        }
        .font(.system(size: 12, weight: .semibold))
    }
}
