import AppKit
import CoreImage
import Foundation
import Security
import SwiftUI

enum WeChatClawBotConnectionState: Equatable {
    case idle
    case loading
    case waiting
    case scanned
    case verifying(Bool)
    case connected(String)
    case expired
    case failed(String)
}

struct WeChatChannel {
    let restore: () async throws -> WeChatClawBotCredentials?
    let updates: (WeChatClawBotCredentials, String, TimeInterval) async throws -> WeChatUpdates
    let send: (String, String, WeChatClawBotCredentials) async throws -> Void
    var fetchQRCode: () async throws -> WeChatClawBotQRCode = WeChatClawBotAPI.fetchQRCode
    var pollStatus: (String, String, String?) async throws -> WeChatClawBotQRStatus = WeChatClawBotAPI.pollStatus
    var save: (WeChatClawBotCredentials) async throws -> Void = { try await WeChatClawBotCredentialStore.shared.save($0) }

    static let live = Self(restore: { try await WeChatClawBotCredentialStore.shared.load() },
                           updates: WeChatClawBotAPI.updates, send: WeChatClawBotAPI.send)
}

@MainActor
final class WeChatClawBotController: ObservableObject {
    static let preference = "nullwave.plugin.wechatClawBot.enabled"

    @Published private(set) var state: WeChatClawBotConnectionState = .idle
    @Published private(set) var qrImage: NSImage?
    @Published private(set) var qrContent: String?
    @Published private(set) var receiveError: String?
    @Published private(set) var sendError: String?
    @Published private(set) var canReply = false

    let router: WeChatAgentRouter
    private let channel: WeChatChannel
    private var connection: Task<Void, Never>?
    private var sender: Task<Void, Never>?
    private var generation = UUID()
    private var verificationCode: String?
    private var credentials: WeChatClawBotCredentials?
    private var context: String?
    private var outbox: [(text: String, context: String, completion: ((Bool) -> Void)?)] = []

    init(shelf: ProjectShelf, collaboration: CollaborationState? = nil, channel: WeChatChannel = .live) {
        router = WeChatAgentRouter(shelf: shelf, collaboration: collaboration)
        self.channel = channel
        setEnabled(UserDefaults.standard.bool(forKey: Self.preference))
    }

    deinit {
        connection?.cancel()
        sender?.cancel()
    }

    func setEnabled(_ enabled: Bool) {
        if !enabled { stop() }
        else if state == .idle { start(restore: true) }
    }

    func refreshQRCode() { start(restore: false) }

    func createSession(_ agent: WeChatAgent, in project: WeChatProject) throws {
        guard case .connected = state else {
            throw WeChatAgentRouter.CreationError(message: "微信连接已断开，请重新连接后再试。")
        }
        try router.createSession(agent, in: project)
    }

    func verify(_ digits: String) {
        guard case .verifying = state, (1...12).contains(digits.utf8.count),
              digits.utf8.allSatisfy({ (48...57).contains($0) }) else { return }
        verificationCode = digits
        state = .scanned
    }

    func stop() {
        generation = UUID()
        connection?.cancel()
        connection = nil
        sender?.cancel()
        sender = nil
        outbox.removeAll()
        router.reset()
        verificationCode = nil
        credentials = nil
        context = nil
        qrImage = nil
        qrContent = nil
        canReply = false
        receiveError = nil
        sendError = nil
        state = .idle
    }

    private func start(restore: Bool) {
        stop()
        state = .loading
        let id = generation
        connection = Task { [weak self, channel] in
            do {
                let stored = restore ? try await channel.restore() : nil
                try Task.checkCancellation()
                let account: WeChatClawBotCredentials
                if let stored, !stored.accountID.isEmpty, !stored.botToken.isEmpty, stored.userID?.isEmpty == false {
                    account = stored
                } else {
                    guard let saved = try await self?.login() else { return }
                    account = saved
                }
                try Task.checkCancellation()
                guard self?.generation == id else { return }
                self?.credentials = account
                self?.state = .connected(account.accountID)
                self?.qrContent = nil
                self?.qrImage = nil
                var inbox = WeChatInbox()
                var cursor = ""
                var timeout = 40.0
                var backoff: UInt64 = 1
                while !Task.isCancelled, self?.generation == id {
                    do {
                        let page = try await channel.updates(account, cursor, timeout)
                        try Task.checkCancellation()
                        guard self?.generation == id else { return }
                        backoff = 1
                        if let next = page.get_updates_buf, !next.isEmpty { cursor = next }
                        if let ms = page.longpolling_timeout_ms { timeout = min(90, max(10, Double(ms) / 1000 + 5)) }
                        if self?.receiveError != nil { self?.receiveError = nil }
                        for message in page.msgs ?? [] {
                            guard let letter = inbox.accept(message, for: account) else { continue }
                            self?.receive(letter, generation: id)
                            await Task.yield()
                            guard self?.generation == id else { return }
                        }
                        try await Task.sleep(nanoseconds: 250_000_000)
                    } catch let error as URLError where error.code == .timedOut {
                        guard self?.generation == id else { return }
                        if self?.receiveError != nil { self?.receiveError = nil }
                        continue
                    } catch WeChatClawBotError.sessionExpired {
                        throw WeChatClawBotError.sessionExpired
                    } catch {
                        try Task.checkCancellation()
                        self?.receiveError = "接收失败，\(backoff) 秒后重试"
                        try await Task.sleep(nanoseconds: backoff * 1_000_000_000)
                        backoff = min(60, backoff * 2)
                    }
                }
            } catch {
                guard self?.generation == id else { return }
                self?.stop()
                if error as? WeChatClawBotError == .qrExpired { self?.state = .expired }
                else { self?.state = .failed(Self.describe(error)) }
            }
        }
    }

    private func login() async throws -> WeChatClawBotCredentials {
        let qr = try await channel.fetchQRCode()
        try Task.checkCancellation()
        qrContent = qr.content
        qrImage = WeChatClawBotQRCodeImage.make(from: qr.content)
        state = .waiting
        var base = WeChatClawBotAPI.defaultBaseURL
        let deadline = Date().addingTimeInterval(5 * 60)
        var attempts = 0
        while Date() < deadline {
            try Task.checkCancellation()
            let status: WeChatClawBotQRStatus
            let code = verificationCode
            do {
                status = try await channel.pollStatus(qr.identifier, base, code)
                attempts = 0
            } catch let error as URLError where error.code == .timedOut {
                continue
            } catch {
                attempts += 1
                guard attempts < 3 else { throw error }
                try await Task.sleep(nanoseconds: 2_000_000_000)
                continue
            }
            try Task.checkCancellation()
            verificationCode = nil
            switch status.status.lowercased() {
            case "scaned", "scanned": state = .scanned
            case "scaned_but_redirect":
                if let host = status.redirectHost { base = WeChatClawBotAPI.validatedBaseURL("https://" + host) }
                state = .scanned
            case "need_verifycode":
                state = .verifying(code != nil)
                while verificationCode == nil, Date() < deadline {
                    try await Task.sleep(nanoseconds: 200_000_000)
                }
            case "verify_code_blocked": throw WeChatClawBotError.verifyBlocked
            case "binded_redirect": throw WeChatClawBotError.alreadyBound
            case "expired": throw WeChatClawBotError.qrExpired
            case "confirmed":
                guard let token = status.botToken, !token.isEmpty,
                      let bot = status.ilinkBotID, !bot.isEmpty,
                      let user = status.ilinkUserID, !user.isEmpty else { throw WeChatClawBotError.missingCredentials }
                let saved = WeChatClawBotCredentials(botToken: token, baseURL: WeChatClawBotAPI.validatedBaseURL(status.baseURL ?? base),
                                                     accountID: bot, userID: user, savedAt: Date())
                try await channel.save(saved)
                return saved
            default: state = .waiting
            }
            try await Task.sleep(nanoseconds: 500_000_000)
        }
        throw WeChatClawBotError.qrExpired
    }

    private func receive(_ letter: WeChatInbox.Letter, generation id: UUID) {
        context = letter.context
        canReply = true
        guard outbox.count < 30 else { sendError = "消息过多，已暂停接收新指令"; return }
        guard let text = letter.text else {
            enqueue("仅支持私聊文字。发送 /h 查看指令和示例。", context: letter.context)
            return
        }
        let result = router.handle(text, messageID: letter.messageID, receivedAt: letter.receivedAt,
                                  senderID: letter.senderID) { [weak self] reply in
            guard let self, self.generation == id else { return }
            self.enqueue(reply, context: letter.context)
        }
        enqueue(result, context: letter.context)
    }

    @discardableResult
    func sendToWeChat(_ text: String, completion: @escaping (Bool) -> Void = { _ in }) -> Bool {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let context, !trimmed.isEmpty, trimmed.utf8.count <= WeChatText.inputLimit else { return false }
        return enqueue(trimmed, context: context, completion: completion)
    }

    @discardableResult
    private func enqueue(_ text: String, context: String, completion: ((Bool) -> Void)? = nil) -> Bool {
        guard let credentials, outbox.count < 40 else { sendError = "发送队列已满"; return false }
        outbox.append((text, context, completion))
        guard sender == nil else { return true }
        let id = generation
        sender = Task { [weak self, channel] in
            while let message = self?.outbox.first, self?.generation == id {
                self?.outbox.removeFirst()
                do {
                    try await channel.send(message.text, message.context, credentials)
                    guard self?.generation == id else { return }
                    if self?.sendError != nil { self?.sendError = nil }
                    message.completion?(true)
                } catch {
                    guard self?.generation == id else { return }
                    if error as? WeChatClawBotError == .sessionExpired {
                        self?.stop()
                        self?.state = .failed(Self.describe(error))
                        return
                    }
                    if error as? WeChatClawBotError == .invalidContext, self?.context == message.context {
                        self?.context = nil
                        self?.canReply = false
                    }
                    self?.sendError = "发送失败 · " + Self.describe(error)
                    message.completion?(false)
                }
            }
            if self?.generation == id { self?.sender = nil }
        }
        return true
    }

    private static func describe(_ error: Error) -> String {
        (error as? WeChatClawBotError)?.localizedDescription ?? "连接微信失败，请检查网络后重试。"
    }
}

struct WeChatClawBotCredentials: Codable {
    let botToken: String
    let baseURL: String
    let accountID: String
    let userID: String?
    let savedAt: Date
}

private actor WeChatClawBotCredentialStore {
    static let shared = WeChatClawBotCredentialStore()
    private static let service = "local.nullwave.wechat-clawbot"
    private static let account = "default"

    func load() throws -> WeChatClawBotCredentials? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.service,
            kSecAttrAccount as String: Self.account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne
        ]
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data else {
            throw WeChatClawBotError.keychain(status)
        }
        return try JSONDecoder().decode(WeChatClawBotCredentials.self, from: data)
    }

    func save(_ credentials: WeChatClawBotCredentials) throws {
        try Task.checkCancellation()
        let data = try JSONEncoder().encode(credentials)
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.service,
            kSecAttrAccount as String: Self.account
        ]
        let updated = SecItemUpdate(query as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        if updated == errSecSuccess { return }
        guard updated == errSecItemNotFound else { throw WeChatClawBotError.keychain(updated) }
        var item = query
        item[kSecValueData as String] = data
        item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let status = SecItemAdd(item as CFDictionary, nil)
        guard status == errSecSuccess else { throw WeChatClawBotError.keychain(status) }
    }
}

private struct WeChatClawBotQRCodeResponse: Decodable {
    let qrcode: String?
    let qrcodeImageContent: String?
    let qrcodeURL: String?
    let data: Payload?

    struct Payload: Decodable {
        let qrcodeID: String?
        let qrcodeImageContent: String?
        let qrcodeURL: String?

        enum CodingKeys: String, CodingKey {
            case qrcodeID = "qrcode_id"
            case qrcodeImageContent = "qrcode_img_content"
            case qrcodeURL = "qrcode_url"
        }
    }

    enum CodingKeys: String, CodingKey {
        case qrcode
        case qrcodeImageContent = "qrcode_img_content"
        case qrcodeURL = "qrcode_url"
        case data
    }

    var identifier: String? {
        qrcode ?? data?.qrcodeID
    }

    var content: String? {
        qrcodeImageContent ?? qrcodeURL ?? data?.qrcodeImageContent ?? data?.qrcodeURL
    }
}

private struct WeChatClawBotQRStatusResponse: Decodable {
    let redirect_host: String?
    let status: String?
    let botToken: String?
    let ilinkBotID: String?
    let baseURL: String?
    let ilinkUserID: String?
    let data: Payload?

    struct Payload: Decodable {
        let status: String?
        let botToken: String?
        let ilinkBotID: String?
        let baseURL: String?
        let ilinkUserID: String?

        enum CodingKeys: String, CodingKey {
            case status
            case botToken = "bot_token"
            case ilinkBotID = "ilink_bot_id"
            case baseURL = "baseurl"
            case ilinkUserID = "ilink_user_id"
        }
    }

    enum CodingKeys: String, CodingKey {
        case redirect_host
        case status
        case botToken = "bot_token"
        case ilinkBotID = "ilink_bot_id"
        case baseURL = "baseurl"
        case ilinkUserID = "ilink_user_id"
        case data
    }

    var resolvedStatus: String { status ?? data?.status ?? "wait" }
    var resolvedBotToken: String? { botToken ?? data?.botToken }
    var resolvedILinkBotID: String? { ilinkBotID ?? data?.ilinkBotID }
    var resolvedBaseURL: String? { baseURL ?? data?.baseURL }
    var resolvedILinkUserID: String? { ilinkUserID ?? data?.ilinkUserID }
}

struct WeChatClawBotQRStatus {
    let redirectHost: String?
    let status: String
    let botToken: String?
    let ilinkBotID: String?
    let baseURL: String?
    let ilinkUserID: String?
}

struct WeChatClawBotQRCode {
    let identifier: String
    let content: String
}

enum WeChatClawBotAPI {
    static let defaultBaseURL = "https://ilinkai.weixin.qq.com"
    private static let qrEndpoint = "ilink/bot/get_bot_qrcode"
    private static let statusEndpoint = "ilink/bot/get_qrcode_status"

    static func fetchQRCode() async throws -> WeChatClawBotQRCode {
        var components = URLComponents(string: defaultBaseURL + "/" + qrEndpoint)!
        components.queryItems = [URLQueryItem(name: "bot_type", value: "3")]
        let response: WeChatClawBotQRCodeResponse = try await get(components.url!, timeout: 30)
        guard let identifier = response.identifier, !identifier.isEmpty, identifier.utf8.count <= 4096,
              let content = response.content, !content.isEmpty, content.utf8.count <= 2048 else {
            throw WeChatClawBotError.invalidQRCodeResponse
        }
        return WeChatClawBotQRCode(identifier: identifier, content: content)
    }

    static func pollStatus(for identifier: String, base: String, code: String?) async throws -> WeChatClawBotQRStatus {
        var components = URLComponents(string: validatedBaseURL(base) + "/" + statusEndpoint)!
        components.queryItems = [URLQueryItem(name: "qrcode", value: identifier)]
        if let code { components.queryItems?.append(URLQueryItem(name: "verify_code", value: code)) }
        let response: WeChatClawBotQRStatusResponse = try await get(components.url!, timeout: 45)
        return WeChatClawBotQRStatus(
            redirectHost: response.redirect_host,
            status: response.resolvedStatus,
            botToken: response.resolvedBotToken,
            ilinkBotID: response.resolvedILinkBotID,
            baseURL: response.resolvedBaseURL,
            ilinkUserID: response.resolvedILinkUserID
        )
    }

    static func validatedBaseURL(_ raw: String?) -> String {
        guard let raw, let url = URL(string: raw), url.scheme == "https",
              url.user == nil, url.password == nil, url.port == nil,
              url.query == nil, url.fragment == nil, url.path.isEmpty || url.path == "/",
              let host = url.host, host.hasSuffix(".weixin.qq.com"),
              host.utf8.allSatisfy({ (97...122).contains($0) || (48...57).contains($0) || $0 == 45 || $0 == 46 }) else {
            return defaultBaseURL
        }
        return "https://" + host
    }

    private final class NoRedirect: NSObject, URLSessionTaskDelegate {
        func urlSession(_ session: URLSession, task: URLSessionTask,
                        willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
                        completionHandler: @escaping (URLRequest?) -> Void) { completionHandler(nil) }
    }
    private static let session = URLSession(configuration: .ephemeral, delegate: NoRedirect(), delegateQueue: nil)

    private static func get<T: Decodable>(_ url: URL, timeout: TimeInterval) async throws -> T {
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.timeoutInterval = timeout
        return try await execute(request)
    }

    static func execute<T: Decodable>(_ original: URLRequest) async throws -> T {
        var request = original
        request.setValue("bot", forHTTPHeaderField: "iLink-App-Id")
        request.setValue(String(0x02040A), forHTTPHeaderField: "iLink-App-ClientVersion")
        request.cachePolicy = .reloadIgnoringLocalCacheData
        let (bytes, response) = try await session.bytes(for: request)
        defer { bytes.task.cancel() }
        guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            let status = (response as? HTTPURLResponse)?.statusCode ?? 0
            if status == 401 || status == 403 { throw WeChatClawBotError.sessionExpired }
            throw WeChatClawBotError.http(status)
        }
        var data = Data()
        for try await byte in bytes {
            guard data.count < 1_048_576 else { throw WeChatClawBotError.responseTooLarge }
            data.append(byte)
        }
        do {
            return try JSONDecoder().decode(T.self, from: data)
        } catch {
            throw WeChatClawBotError.invalidResponse
        }
    }
}

private enum WeChatClawBotQRCodeImage {
    static func make(from content: String) -> NSImage? {
        guard let filter = CIFilter(name: "CIQRCodeGenerator") else { return nil }
        filter.setValue(Data(content.utf8), forKey: "inputMessage")
        filter.setValue("M", forKey: "inputCorrectionLevel")
        guard let output = filter.outputImage else { return nil }
        let extent = output.extent.integral
        let scale = max(1, floor(260 / max(extent.width, extent.height)))
        let scaled = output.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
        let context = CIContext(options: nil)
        guard let cgImage = context.createCGImage(scaled, from: scaled.extent) else { return nil }
        let representation = NSBitmapImageRep(cgImage: cgImage)
        let image = NSImage(size: NSSize(width: cgImage.width, height: cgImage.height))
        image.addRepresentation(representation)
        return image
    }
}

enum WeChatClawBotError: LocalizedError, Equatable {
    case sessionExpired, invalidContext, verifyBlocked, alreadyBound
    case service(Int)
    case invalidQRCodeResponse
    case invalidResponse
    case responseTooLarge
    case http(Int)
    case qrExpired
    case missingCredentials
    case keychain(OSStatus)

    var errorDescription: String? {
        switch self {
        case .sessionExpired: return "微信登录已失效，请重新扫码绑定。"
        case .invalidContext: return "回复凭据已失效，请在微信中重新发一条消息。"
        case .verifyBlocked: return "配对码错误次数过多，请稍后重新扫码。"
        case .alreadyBound: return "微信已绑定，请关闭后重新开启插件以恢复连接。"
        case .service(let code): return "微信服务返回错误 \(code)。"
        case .invalidQRCodeResponse: return "微信没有返回有效的二维码，请稍后重试。"
        case .invalidResponse: return "微信返回的数据无法识别，请稍后重试。"
        case .responseTooLarge: return "微信返回的数据超过大小限制。"
        case .http(let status): return status == 0 ? "无法连接微信服务。" : "微信服务返回 HTTP \(status)。"
        case .qrExpired: return "二维码已过期，请刷新后重新扫描。"
        case .missingCredentials: return "微信确认成功，但没有返回完整的连接凭据。"
        case .keychain: return "无法访问钥匙串中的微信连接凭据。"
        }
    }
}
