import AppKit
import Foundation
import SwiftUI

@MainActor @main enum WeChatTests {
    typealias Packet = [String: Any]
    struct Failure: Error, CustomStringConvertible { let description: String }

    static func check(_ result: Bool, _ why: String) throws {
        if !result { throw Failure(description: why) }
    }

    static func wait(_ why: String, _ ready: () -> Bool) async throws {
        let until = Date().addingTimeInterval(15)
        while !ready() {
            if Date() >= until { throw Failure(description: why) }
            try await Task.sleep(nanoseconds: 50_000_000)
        }
    }

    static func testProtocol() throws {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let account = WeChatClawBotCredentials(botToken: "fixture", baseURL: "https://ilinkai.weixin.qq.com",
                                               accountID: "test-bot", userID: "owner", savedAt: now)
        let raw: Packet = ["message_id": UInt64.max, "from_user_id": "owner", "to_user_id": "test-bot",
                           "message_type": 1, "message_state": 2, "create_time_ms": 1800000000000,
                           "context_token": "fixture-context", "item_list": [["type": 1, "text_item": ["text": "中文"]]]]
        func message(_ changes: Packet) throws -> WeChatUpdates.Message {
            let data = try JSONSerialization.data(withJSONObject: raw.merging(changes) { _, value in value })
            return try JSONDecoder().decode(WeChatUpdates.Message.self, from: data)
        }
        var inbox = WeChatInbox(started: now.addingTimeInterval(-2))
        for rejected in [["from_user_id": "other"], ["to_user_id": "other"], ["group_id": "test"],
                         ["message_state": 1], ["message_type": 2], ["create_time_ms": 1799999990000],
                         ["context_token": ""], ["delete_time_ms": 1]] as [Packet] {
            try check(inbox.accept(try message(rejected), for: account, now: now) == nil, "Accepted \(rejected)")
        }
        let letter = inbox.accept(try message([:]), for: account, now: now)
        try check(letter?.text == "中文" && letter?.context == "fixture-context"
                  && letter?.receivedAt == now, "Valid private text or source timestamp missing")
        try check(inbox.accept(try message(["message_id": String(UInt64.max)]), for: account, now: now) == nil, "Duplicate")
        let request = try WeChatClawBotAPI.messageRequest("答复", context: "fixture-context", account: account)
        let payload = try JSONSerialization.jsonObject(with: request.httpBody!) as! Packet
        let sent = payload["msg"] as! Packet
        try check(request.httpMethod == "POST" && request.url?.path == "/ilink/bot/sendmessage"
                  && request.value(forHTTPHeaderField: "Authorization") == "Bearer fixture"
                  && request.value(forHTTPHeaderField: "AuthorizationType") == "ilink_bot_token"
                  && sent["to_user_id"] as? String == "owner" && sent["context_token"] as? String == "fixture-context"
                  && sent["message_type"] as? Int == 2 && sent["message_state"] as? Int == 2, "Wrong reply envelope")
        let expired = try JSONDecoder().decode(WeChatUpdates.self, from: Data(#"{"ret":1,"errcode":-14}"#.utf8))
        do { try expired.validate(); throw Failure(description: "Expired account accepted") }
        catch WeChatClawBotError.sessionExpired {}
        for url in ["https://wx.weixin.qq.com.evil.example", "https://a@wx.weixin.qq.com", "http://wx.weixin.qq.com"] {
            try check(WeChatClawBotAPI.validatedBaseURL(url) == WeChatClawBotAPI.defaultBaseURL, "Untrusted host")
        }
        let content = String(repeating: "🌊中文", count: 1000)
        let parts = WeChatText.chunks(content)
        try check(parts.count > 1 && parts.allSatisfy { $0.utf8.count < 4000 } && parts.joined() == content, "UTF-8 split")
        try check(WeChatText.chunks(content + content).joined().contains("截断"), "Missing output limit")
        try check(WeChatTurn.needsAttention(["Do you trust this folder?"]), "Unrecognized trust prompt")
        try check(WeChatTurn.excerpt(before: ["old", "same"], after: ["old", "same", "prompt", "same"],
                                    prompt: "prompt") == "same", "Repeated answer lost")
        try check(WeChatText.label("a\n/s 1").contains("\n") == false, "Unsafe session title")
        print("PASS iLink validation, duplicate IDs, reply envelope and Unicode bounds")
    }

    actor Mailbox {
        var sent: [(String, String)] = []
        var cursors: [String] = []
        var canceled = false

        func next(_ cursor: String) async throws -> WeChatUpdates {
            cursors.append(cursor)
            if !cursor.isEmpty {
                do { try await Task.sleep(nanoseconds: 20_000_000_000) }
                catch { canceled = true; throw error }
                throw WeChatClawBotError.sessionExpired
            }
            let now = String(Int64(Date().timeIntervalSince1970 * 1000) + 10)
            func row(_ number: String, _ text: String) -> Packet {
                ["message_type": 1, "from_user_id": "owner", "context_token": "ctx-" + number,
                 "item_list": [["type": 1, "msg_id": number, "create_time_ms": now, "text_item": ["text": text]]]]
            }
            let task = row("2", "wechat-e2e")
            let data = try JSONSerialization.data(withJSONObject: [
                "get_updates_buf": "second-page", "msgs": [row("1", "/c"), task, task, row("3", "/i")]
            ])
            return try JSONDecoder().decode(WeChatUpdates.self, from: data)
        }

        func send(_ text: String, _ context: String) throws {
            if text == "expired context" { throw WeChatClawBotError.invalidContext }
            sent.append((text, context))
        }
    }

    static func testLogin() async throws {
        let host = "login.weixin.qq.com"
        var saved: WeChatClawBotCredentials?
        let channel = WeChatChannel(restore: { nil }, updates: { _, _, _ in
            throw WeChatClawBotError.sessionExpired
        }, send: { _, _, _ in throw Failure(description: "Unexpected message during login") }, fetchQRCode: {
            WeChatClawBotQRCode(identifier: "fixture", content: "https://example.invalid/fixture")
        }, pollStatus: { identifier, base, code in
            guard identifier == "fixture" else { throw Failure(description: "Wrong QR code") }
            if base == WeChatClawBotAPI.defaultBaseURL {
                return WeChatClawBotQRStatus(redirectHost: host, status: "scaned_but_redirect", botToken: nil,
                                             ilinkBotID: nil, baseURL: nil, ilinkUserID: nil)
            }
            guard base == "https://" + host else { throw Failure(description: "Wrong redirect") }
            if code != "2468" {
                return WeChatClawBotQRStatus(redirectHost: nil, status: "need_verifycode", botToken: nil,
                                             ilinkBotID: nil, baseURL: nil, ilinkUserID: nil)
            }
            return WeChatClawBotQRStatus(redirectHost: nil, status: "confirmed", botToken: "fixture",
                                         ilinkBotID: "test-bot", baseURL: base, ilinkUserID: "owner")
        }, save: { saved = $0 })
        let controller = WeChatClawBotController(shelf: ProjectShelf(), channel: channel)
        controller.setEnabled(true)
        try await wait("QR login never requested verification") { controller.state == .verifying(false) }
        try check(controller.qrImage != nil && controller.qrContent != nil, "QR was not rendered")
        controller.verify("x")
        try check(controller.state == .verifying(false), "Non-numeric verification")
        controller.verify("0000")
        try await wait("Incorrect code not reported") { controller.state == .verifying(true) }
        controller.verify("2468")
        try await wait("Expired session not reported") {
            controller.state == .failed(WeChatClawBotError.sessionExpired.localizedDescription)
        }
        try check(saved?.accountID == "test-bot" && saved?.userID == "owner" && saved?.baseURL == "https://" + host,
                  "Login not saved correctly")
        try check(controller.qrContent == nil && controller.qrImage == nil && !controller.canReply, "Expired QR state")
        print("PASS QR, redirect, verification, mock credential storage and session expiry")
    }

    // Render the actual controls with an isolated account, never the user's workspace.
    static func testSettings(_ controller: WeChatClawBotController) async throws {
        let destination = ProcessInfo.processInfo.environment["WECHAT_PREVIEW_DIRECTORY"]
        let window = NSWindow(contentRect: NSRect(x: -9000, y: 0, width: 700, height: 300),
                              styleMask: .borderless, backing: .buffered, defer: false)
        window.orderBack(nil)
        defer { window.orderOut(nil) }
        func render<V: View>(_ view: V, _ name: String, width: CGFloat, maxHeight: CGFloat) async throws {
            let host = NSHostingView(rootView: view.fixedSize(horizontal: false, vertical: true).frame(width: width))
            window.contentView = host
            window.setContentSize(NSSize(width: width, height: ceil(host.fittingSize.height)))
            try await Task.sleep(nanoseconds: 100_000_000)
            host.layoutSubtreeIfNeeded()
            host.displayIfNeeded()
            try check(host.fittingSize.width <= width && host.fittingSize.height <= maxHeight && host.fittingSize.height > 80,
                      "Unexpected \(name) layout \(host.fittingSize)")
            if let destination {
                guard let bitmap = host.bitmapImageRepForCachingDisplay(in: host.bounds) else {
                    throw Failure(description: "No bitmap for \(name)")
                }
                host.cacheDisplay(in: host.bounds, to: bitmap)
                let output = URL(fileURLWithPath: destination).appendingPathComponent(name + ".png")
                try bitmap.representation(using: .png, properties: [:])?.write(to: output)
            }
        }
        for theme in ["Alabaster", "Obsidian"] {
            let card = WeChatPluginCard(theme: theme, controller: controller, enabled: .constant(true))
                .foregroundStyle(OneStyle.text(theme)).padding(12).background(OneStyle.background(theme))
                .environment(\.colorScheme, OneStyle.isLight(theme) ? .light : .dark)
            try await render(card, theme, width: 719, maxHeight: 230)
        }
        try await render(WeChatNewSession(controller: controller).background(Color(nsColor: .windowBackgroundColor)),
                         "Create", width: 360, maxHeight: 300)
        try await render(WeChatCommandGuide(theme: "Alabaster").background(Color(nsColor: .windowBackgroundColor)),
                         "Guide", width: 444, maxHeight: 580)
        print("PASS light and dark settings, session picker and English command guide layout")
    }

    static func testChannel(_ shelf: ProjectShelf) async throws {
        let account = WeChatClawBotCredentials(botToken: "fixture", baseURL: WeChatClawBotAPI.defaultBaseURL,
                                               accountID: "test-bot", userID: "owner", savedAt: Date())
        let box = Mailbox()
        let channel = WeChatChannel(restore: { account }, updates: { _, cursor, _ in try await box.next(cursor) },
                                    send: { text, context, _ in try await box.send(text, context) })
        let controller = WeChatClawBotController(shelf: shelf, channel: channel)
        controller.setEnabled(true)
        controller.setEnabled(true)
        try await wait("Controller did not process the task") { shelf.current.selectedSlot?.messages.last?.text.contains("wechat-e2e") == true }
        try await Task.sleep(nanoseconds: 800_000_000)
        let sent = await box.sent
        try check(sent.count == 4 && sent[0].0.contains("已选中") && sent[1].0.contains("已收到")
                  && sent.last?.0.contains("native-codex-answer wechat-e2e") == true && sent.last?.1 == "ctx-2",
                  "Missing, duplicate or misrouted response \(sent)")
        try check(await box.cursors == ["", "second-page"], "More than one poller or cursor not advanced")
        var deliveries: [Bool] = []
        try check(!controller.sendToWeChat("   ") && controller.sendToWeChat("manual text") { deliveries.append($0) },
                  "Manual send state")
        try await wait("No manual delivery confirmation") { deliveries == [true] }
        let manual = await box.sent.last
        try check(manual?.0 == "manual text" && manual?.1 == "ctx-3", "Manual reply recipient")
        let selected = shelf.current.selectedID
        let localCount = shelf.current.slots.count
        try controller.createSession(WeChatAgent(tool: .claude, cli: false), in: WeChatProject(shelf.current)!)
        try check(shelf.current.slots.count == localCount + 1 && shelf.current.selectedID == selected
                  && controller.router.target?.id == shelf.current.slots.last?.id, "Settings did not create a background session")
        shelf.current.rename(slotID: controller.router.target?.id, nativeID: nil,
                             to: "优化微信 ClawBot 的消息提示和会话界面，支持在不同项目里创建和切换会话") { _ in }
        try await testSettings(controller)
        controller.sendToWeChat("expired context") { deliveries.append($0) }
        try await wait("Expired context still allowed replies") { !controller.canReply }
        try check(deliveries == [true, false] && controller.sendError?.contains("已失效") == true
                  && controller.state == .connected("test-bot"),
                  "Expired context caused a logout")
        controller.setEnabled(false)
        try check(!controller.sendToWeChat("must not send"), "Manual send accepted while disabled")
        do {
            try controller.createSession(WeChatAgent(tool: .claude, cli: false), in: WeChatProject(shelf.current)!)
            throw Failure(description: "Disconnected picker created a session")
        } catch is WeChatAgentRouter.CreationError {}
        try await Task.sleep(nanoseconds: 100_000_000)
        let count = await box.sent.count
        try check(await box.canceled && count == 5 && !controller.canReply && controller.state == .idle, "Stop leaked state")
        print("PASS simulated WeChat → selected session → WeChat, deduplication, cursor, manual send and shutdown")
    }

    nonisolated static func serveCodex() throws {
        let thread = UUID().uuidString
        var turn = ""
        func emit(_ packet: Packet) throws {
            var data = try JSONSerialization.data(withJSONObject: packet)
            data.append(10)
            try FileHandle.standardOutput.write(contentsOf: data)
        }
        while let line = readLine(), let packet = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? Packet {
            guard let method = packet["method"] as? String, let id = packet["id"] else { continue }
            let params = packet["params"] as? Packet ?? [:]
            var result: Packet = [:]
            switch method {
            case "thread/start":
                result = ["thread": ["id": thread, "cwd": CommandLine.arguments.last!, "turns": [], "status": ["type": "idle"]]]
            case "turn/start":
                turn = UUID().uuidString
                let prompt = (params["input"] as? [Packet])?.first?["text"] as? String ?? ""
                if prompt == "hold" {
                    try emit(["id": id, "result": ["turn": ["id": turn, "status": "inProgress"]]])
                    try emit(["method": "turn/started", "params": ["threadId": thread, "turn": ["id": turn, "status": "inProgress"]]])
                    continue
                }
                let items: [Packet] = [
                    ["id": "request", "type": "userMessage", "clientId": params["clientUserMessageId"]!,
                     "content": [["type": "text", "text": prompt]]],
                    ["id": "result", "type": "agentMessage", "text": "native-codex-answer " + prompt]
                ]
                result = ["turn": ["id": turn, "status": "completed", "items": items]]
            case "turn/interrupt":
                try emit(["method": "turn/completed", "params": ["threadId": thread, "turn": ["id": turn, "status": "interrupted"]]])
            default: break
            }
            try emit(["id": id, "result": result])
        }
    }

    static func testAgents(_ directory: URL) async throws {
        let shelf = ProjectShelf()
        let router = WeChatAgentRouter(shelf: shelf)
        defer { router.reset(); for workspace in shelf.projects { workspace.closeForArchiving() } }
        var replies: [String] = []
        func send(_ text: String) -> String { router.handle(text) { replies.append($0) } }

        try check(send("/p").contains("先在 Mac") && send("/n").contains("/p"), "Empty shelf")
        let help = send("/h")
        let guide = WeChatCommand.sections.flatMap(\.commands)
        try check(guide.count == WeChatCommand.allCases.count && Set(guide) == Set(WeChatCommand.allCases)
                  && guide.allSatisfy { help.contains($0.example) && help.contains($0.detail) }
                  && Set(guide.map(\.token)) == ["/n", "/a", "/c", "/s", "/p", "/m", "/i", "/r", "/x",
                                                 "/q", "/ok", "/no", "/more", "/h"],
                  "Incomplete guide")
        let retired = ["/帮助", "/当前", "/项目 1", "/工具", "/会话", "/切换 2", "/发送 内容", "/新建 kimi",
                       "/停止", "/最近", "/状态", "/start", "/tools", "/N", "/nclaude", "/s1", "/p1",
                       "/new", "/new kimi", "/agents", "/current", "/sessions", "/use 2", "/projects",
                       "/project 1", "/send hello", "/status", "/last", "/stop", "/help"]
        for command in retired {
            let response = send(command)
            try check(response.contains("未知指令") && response.contains("/h"), "Retired command \(command)")
        }
        let first = directory.appendingPathComponent("CodexWorkbench")
        let second = directory.appendingPathComponent("second")
        for path in [first, second] {
            try FileManager.default.createDirectory(at: path, withIntermediateDirectories: false)
            shelf.open(path)
        }
        let workspace = shelf.projects[0]
        for prompt in ["总结目录结构", "/a"] {
            shelf.activate(workspace)
            try check(send(prompt).contains("CodexWorkbench"), "Missing default project")
            shelf.activate(shelf.projects[1])
            try check(send("/s").contains("CodexWorkbench") && router.project?.resolve(in: shelf) === workspace,
                      "Switched away from the advertised project")
            router.reset()
        }
        try check(send("/p").contains("CodexWorkbench") && send("/p 1").contains("CodexWorkbench"), "Project selection")
        let noTarget = send("hello")
        try check(["/c", "/n", "CodexWorkbench", "/s", "/s 1", "/a", "/p", "/h", "重新发送任务"].allSatisfy {
            noTarget.contains($0)
        }, "Incomplete onboarding \(noTarget)")
        try check(!send("/i").contains("重新发送任务"), "Status asked to resend a task")
        try check(send("/n shell").contains("未识别") && send("/x").contains("/c"), "Shell exposure")
        try check(send("/n Kimi").contains("未识别") && send("/n kimi please").contains("/a")
                  && workspace.slots.isEmpty, "Invalid Agent created a session")
        try check(send("/p 0").contains("/p") && send("/p 1 2").contains("/p")
                  && send("/s 1").contains("无效") && send("/s +1").contains("无效")
                  && send("/h 1").contains("单独") && send("/a 1").contains("单独"), "Invalid arguments")
        print("PASS single-letter command guide, onboarding and strict argument handling")
        try check(send("/不存在").contains("未知") && send("abc\u{1b}").contains("控制字符"), "Untrusted command")
        try check(send(String(repeating: "a", count: 8200)).contains("过长"), "Prompt limit")
        try check(Set(WeChatAgent.all.map(\.tool)) == Set(WorkbenchTool.agentTools), "Agent coverage")
        let commands = send("/a")
        for agent in WeChatAgent.all {
            let command = agent.name == "codex" ? "/n" : "/n " + agent.name
            try check(commands.contains(command + "  " + agent.displayName), "Missing agent \(agent.name)")
            let created = send(command)
            try check(created.contains("已新建并选中") && created.contains("CodexWorkbench"), "\(agent.name) creation failed \(created)")
            try check(workspace.selectedID == nil && shelf.current !== workspace, "Desktop selection was stolen")
            let slot = workspace.slots.last!
            try check(WeChatAgent.forSlot(slot) == agent, "Wrong agent")
            replies.removeAll()
            if agent.cli {
                try check(send("/m !whoami").contains("普通文字"), "Command passed into CLI")
            }
            try check(send("native-prompt").contains("已收到"), "Did not accept \(agent.name)")
            try check(send("other").contains("正在执行"), "Turn collision")
            try await wait("Reply timed out \(agent.name)") { !replies.isEmpty }
            let result = replies.last!
            let expected = agent.cli ? "answer-\(agent.tool.rawValue.uppercased()) native-prompt" : "native-\(agent.name)-answer"
            try check(result.contains(expected) && !result.contains("local history"), "Wrong \(agent.name) result \(result)")
            try check(send("/r") == result, "Wrong last message")
            print("PASS \(agent.name) through \(agent.cli ? "PTY + WKWebView" : "native session")")
        }

        try check(send("/s").contains("kimi") && send("/s 1").contains("codex"), "Cannot switch by number")
        let previous = router.target?.id
        try check(retired.allSatisfy { send($0).contains("未知指令") } && previous == router.target?.id
                  && workspace.slots.count == WeChatAgent.all.count, "Retired syntax changed the target")
        try check(send("/m").contains("/m ") && send("/m 总结目录").contains("已收到"), "Explicit send")
        replies.removeAll()
        try await wait("Explicit send lost its payload") { replies.last?.contains("native-codex-answer 总结目录") == true }
        replies.removeAll()
        _ = send("hold")
        try await wait("Codex did not start") { workspace.slots[0].session.canSteer }
        try check(send("/停止").contains("/h") && send("/stop").contains("未知指令")
                  && send("/x 1").contains("单独"), "Invalid stop interrupted task")
        try check(send("/x").contains("请求中断"), "Stop failed")
        try await wait("Codex did not stop") { workspace.slots[0].session.canSend && !replies.isEmpty }
        replies.removeAll()
        _ = send("hold")
        let native = workspace.slots[0].session
        try await wait("Codex did not restart") { native.canSteer }
        native.steer("local follow-up") { _ in }
        try check(!send("/x").contains("请求中断"), "Interrupted a local turn")
        try await wait("Codex takeover not detected") { replies.last?.contains("本机已接手") == true }
        native.stop()
        try await wait("Codex did not stop after takeover") { native.canSend }
        try check(send("/s 2").contains("codex-cli"), "Cannot select CLI")
        replies.removeAll()
        _ = send("unconfirmed")
        try await wait("Second CLI turn timed out") { !replies.isEmpty }
        try check(replies.last?.contains("second answer without status") == true
                  && replies.last?.contains("尚未确认") == true, "Reused previous CLI completion \(replies)")
        workspace.slots[1].terminal?.paste("draft")
        try await Task.sleep(nanoseconds: 400_000_000)
        replies.removeAll()
        _ = send("remote")
        try await wait("Draft check timed out") { !replies.isEmpty }
        try check(replies.last?.contains("草稿") == true, "Overwrote draft")
        replies.removeAll()
        _ = send("/s 1")
        _ = send("canceled")
        router.reset()
        try await Task.sleep(nanoseconds: 800_000_000)
        try check(replies.isEmpty && send("/r").contains("/c"), "Cancellation leaked a reply")
        shelf.activate(workspace)
        workspace.selectSlot(workspace.slots[0].id)
        try await testChannel(shelf)
        _ = send("/p")
        _ = send("/p 1")
        _ = send("/s 1")
        let oldProject = WeChatProject(workspace)!
        let other = shelf.projects[1]
        let destination = WeChatProject(other)!
        let local = workspace.selectedID
        let newTarget = try router.createSession(WeChatAgent(tool: .claude, cli: false), in: destination)
        try check(router.target === newTarget && newTarget.project.url.path == second.resolvingSymlinksInPath().path && other.slots.count == 1
                  && other.selectedID == nil && shelf.current === workspace && workspace.selectedID == local
                  && send("/s 1").contains("无效"), "Local creation changed Mac selection or retained unrelated numbers")
        _ = send("/p 1")
        _ = send("/s 1")
        shelf.archive(workspace)
        do {
            try router.createSession(WeChatAgent(tool: .codex, cli: false), in: oldProject)
            throw Failure(description: "Stale picker launched a session")
        } catch is WeChatAgentRouter.CreationError {}
        try check(send("/n codex").contains("/p") && other.slots.count == 1, "Fallback to another project")
        try check(!send("stale").contains("已收到") && send("/s 1").contains("无效"), "Stale target accepted")
        print("PASS stop, draft protection, cancellation, stale selection and desktop isolation")
    }

    static func main() async throws {
        guard CommandLine.arguments.count > 1 else { return }
        if CommandLine.arguments[1] == "codex" { try serveCodex(); return }
        guard CommandLine.arguments[1].hasPrefix("/") else { return }
        _ = NSApplication.shared
        try testProtocol()
        try await testLogin()
        try await testAgents(URL(fileURLWithPath: CommandLine.arguments[1]))
    }
}
