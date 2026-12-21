import Foundation

struct WeChatUpdates: Decodable {
    let ret: Int?
    let errcode: Int?
    let msgs: [Message]?
    let get_updates_buf: String?
    let longpolling_timeout_ms: Int?

    struct StringOrInteger: Decodable {
        let value: String
        init(from decoder: Decoder) throws {
            let field = try decoder.singleValueContainer()
            if let number = try? field.decode(UInt64.self) {
                value = String(number)
            } else if let signed = try? field.decode(Int64.self) {
                value = String(signed)
            } else {
                value = try field.decode(String.self)
            }
        }
    }

    struct Message: Decodable {
        let message_id: StringOrInteger?
        let from_user_id: String?
        let to_user_id: String?
        let group_id: String?
        let message_type: Int?
        let message_state: Int?
        let create_time_ms: StringOrInteger?
        let delete_time_ms: StringOrInteger?
        let context_token: String?
        let item_list: [Item]?
    }

    struct Item: Decodable {
        struct Text: Decodable { let text: String? }
        let type: Int?
        let msg_id: StringOrInteger?
        let create_time_ms: StringOrInteger?
        let text_item: Text?
    }

    func validate() throws {
        let codes = [ret, errcode].compactMap { $0 }.filter { $0 != 0 }
        if codes.contains(-14) { throw WeChatClawBotError.sessionExpired }
        if codes.contains(-2) { throw WeChatClawBotError.invalidContext }
        if let code = codes.first { throw WeChatClawBotError.service(code) }
    }
}

struct WeChatInbox {
    let started: Date
    private var seen: [String: Date] = [:]
    init(started: Date = Date()) { self.started = started }

    struct Letter {
        let context: String
        let text: String?
        let messageID: String
        let receivedAt: Date
        let senderID: String
    }

    mutating func accept(_ message: WeChatUpdates.Message, for account: WeChatClawBotCredentials,
                         now: Date = Date()) -> Letter? {
        guard let user = account.userID, !user.isEmpty, message.from_user_id == user,
              message.to_user_id?.isEmpty != false || message.to_user_id == account.accountID,
              message.message_type == 1, message.group_id?.isEmpty != false,
              message.message_state == nil || message.message_state == 2 || message.message_state == 0,
              (message.delete_time_ms?.value ?? "0") == "0",
              let context = message.context_token, !context.isEmpty, context.utf8.count <= 8192,
              let id = message.message_id?.value ?? message.item_list?.first?.msg_id?.value,
              !id.isEmpty, id.utf8.count <= 128, seen[id] == nil,
              let time = message.create_time_ms ?? message.item_list?.first?.create_time_ms,
              let timestamp = Int64(time.value) else { return nil }
        let date = Date(timeIntervalSince1970: Double(timestamp) / 1000)
        guard date >= started, (-30...300).contains(now.timeIntervalSince(date)) else { return nil }
        if seen.count >= 1024 {
            seen = seen.filter { now.timeIntervalSince($0.value) <= 300 }
            guard seen.count < 1024 else { return nil }
        }
        seen[id] = date
        guard let items = message.item_list, !items.isEmpty, items.allSatisfy({ $0.type == 1 }) else {
            return Letter(context: context, text: nil, messageID: id, receivedAt: date, senderID: user)
        }
        let text = items.compactMap { $0.text_item?.text }.joined(separator: "\n")
        return Letter(context: context, text: text, messageID: id, receivedAt: date, senderID: user)
    }
}

enum WeChatText {
    static let inputLimit = 8192
    static let replyLimit = 12000

    static func label(_ text: String) -> String {
        let clipped = text.unicodeScalars.prefix(40).filter { $0.properties.generalCategory != .control }
        return String(String.UnicodeScalarView(clipped)).split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }

    static func chunks(_ text: String) -> [String] {
        var result: [String] = []
        var part = ""
        var total = 0
        for character in text {
            let size = character.utf8.count
            if size > 3500 || total + size > replyLimit {
                part += "\n…内容已截断，请在 Mac 查看全文。"
                break
            }
            if part.utf8.count + size > 3500 {
                result.append(part)
                part = ""
            }
            part.append(character)
            total += size
        }
        if !part.isEmpty { result.append(part) }
        return result
    }
}

extension WeChatClawBotAPI {
    static func updates(_ account: WeChatClawBotCredentials, cursor: String, timeout: TimeInterval) async throws -> WeChatUpdates {
        let request = try post("getupdates", account: account, payload: ["get_updates_buf": cursor], timeout: timeout)
        let page: WeChatUpdates = try await execute(request)
        try page.validate()
        return page
    }

    static func messageRequest(_ text: String, context: String, account: WeChatClawBotCredentials) throws -> URLRequest {
        guard let user = account.userID, !user.isEmpty, !context.isEmpty else { throw WeChatClawBotError.invalidContext }
        let message: [String: Any] = [
            "from_user_id": "", "to_user_id": user, "client_id": "nullwave-" + UUID().uuidString,
            "message_type": 2, "message_state": 2, "context_token": context,
            "item_list": [["type": 1, "text_item": ["text": text]]]
        ]
        return try post("sendmessage", account: account, payload: ["msg": message], timeout: 20)
    }

    static func send(_ text: String, context: String, account: WeChatClawBotCredentials) async throws {
        for part in WeChatText.chunks(text) {
            try Task.checkCancellation()
            let request = try messageRequest(part, context: context, account: account)
            let result: WeChatUpdates = try await execute(request)
            try result.validate()
        }
    }

    private static func post(_ endpoint: String, account: WeChatClawBotCredentials,
                             payload: [String: Any], timeout: TimeInterval) throws -> URLRequest {
        let base = validatedBaseURL(account.baseURL)
        var request = URLRequest(url: URL(string: base + "/ilink/bot/" + endpoint)!)
        request.httpMethod = "POST"
        request.timeoutInterval = timeout
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.setValue("ilink_bot_token", forHTTPHeaderField: "AuthorizationType")
        request.setValue("Bearer " + account.botToken, forHTTPHeaderField: "Authorization")
        let nonce = String(UInt32.random(in: .min ... .max))
        request.setValue(Data(nonce.utf8).base64EncodedString(), forHTTPHeaderField: "X-WECHAT-UIN")
        var body = payload
        body["base_info"] = ["channel_version": "2.4.10", "bot_agent": "Nullwave"]
        request.httpBody = try JSONSerialization.data(withJSONObject: body)
        return request
    }
}
