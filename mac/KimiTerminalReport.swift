import CryptoKit
import Foundation

/// Kimi Code 2 reports a resumable session to the terminal via authenticated OSC 7577.
enum KimiTerminalReport: Equatable {
    case session(String), clear

    static func validID(_ value: String) -> Bool {
        guard value.hasPrefix("session_") else { return false }
        let tail = String(value.dropFirst("session_".count))
        return UUID(uuidString: tail)?.uuidString.lowercased() == tail.lowercased()
    }

    static func normalizedID(_ value: String) -> String? {
        if let id = UUID(uuidString: value) { return id.uuidString.lowercased() }
        return validID(value) ? value : nil
    }

    static func parse(_ value: String, token: String, pid: Int32, project: URL, now: Date = Date()) -> Self? {
        guard !token.isEmpty, value.utf8.count <= 2048,
              let split = value.range(of: ":mac=", options: .backwards) else { return nil }
        let body = value[..<split.lowerBound]
        let digest = SHA256.hash(data: Data((body + ":" + token).utf8)).map { String(format: "%02x", $0) }.joined()
        guard digest == value[split.upperBound...] else { return nil }
        var fields: [String: String] = [:]
        for field in body.split(separator: ":") {
            guard let i = field.firstIndex(of: "="), fields.updateValue(String(field[field.index(after: i)...]), forKey: String(field[..<i])) == nil else { return nil }
        }
        guard fields["pid"].flatMap(Int32.init) == pid, let stamp = fields["time"].flatMap(Double.init),
              abs(now.timeIntervalSince1970 - stamp) <= 60 else { return nil }
        if fields.count == 3, fields["clear"] == "1" { return .clear }
        func decode(_ s: String) -> String? { Data(base64Encoded: s).flatMap { String(data: $0, encoding: .utf8) } }
        guard fields.count == 4, let cwd = fields["cwd"].flatMap(decode),
              URL(fileURLWithPath: cwd).standardizedFileURL.resolvingSymlinksInPath().path == project.standardizedFileURL.resolvingSymlinksInPath().path,
              let args = fields["argv"]?.components(separatedBy: ","), args.count == 3,
              let command = decode(args[0]), ["kimi", "kimi-code", "kimi-cli"].contains((command as NSString).lastPathComponent),
              let option = decode(args[1]), ["-r", "-S", "--session"].contains(option),
              let id = decode(args[2]), validID(id) || option == "--session" && UUID(uuidString: id) != nil else { return nil }
        return .session(id)
    }

    /// Release builds also record the actual provider model in this session's diagnostic log
    /// when llm.request wire logging is disabled. Only the config line enters the badge.
    static func lastModelRequest(log: URL) -> (Date, String, String?)? {
        guard let file = try? FileHandle(forReadingFrom: log) else { return nil }
        defer { try? file.close() }
        do {
            let end = try file.seekToEnd()
            try file.seek(toOffset: end > 262_144 ? end - 262_144 : 0)
            guard let data = try file.read(upToCount: 262_144) else { return nil }
            let lines = String(decoding: data, as: UTF8.self).split(separator: "\n")
            let formatter = ISO8601DateFormatter()
            formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
            for line in lines.reversed() where line.contains(" INFO  llm config  turnStep=") {
                let fields = line.split(separator: " ")
                guard let timestamp = fields.first, let date = formatter.date(from: String(timestamp)),
                      let field = fields.first(where: { $0.hasPrefix("model=") }) else { continue }
                let model = String(field.dropFirst(6))
                guard !model.isEmpty, model.count <= 200 else { continue }
                let effort = fields.first(where: { $0.hasPrefix("thinkingEffort=") }).map { String($0.dropFirst(15)) }
                return (date, model, effort)
            }
        } catch {}
        return nil
    }

    static func transcript(home: URL, id: String, project: URL) -> URL? {
        guard validID(id) else { return nil }
        let buckets = home.appendingPathComponent("sessions", isDirectory: true)
        for bucket in (try? FileManager.default.contentsOfDirectory(at: buckets, includingPropertiesForKeys: nil, options: .skipsHiddenFiles)) ?? [] {
            let directory = bucket.appendingPathComponent(id).resolvingSymlinksInPath()
            guard directory.pathComponents.starts(with: buckets.resolvingSymlinksInPath().pathComponents),
                  let handle = try? FileHandle(forReadingFrom: directory.appendingPathComponent("state.json")) else { continue }
            defer { try? handle.close() }
            guard let data = try? handle.read(upToCount: 4_194_305), data.count <= 4_194_304,
                  let state = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  state["id"] as? String == id, let cwd = state["cwd"] as? String,
                  URL(fileURLWithPath: cwd).standardizedFileURL.resolvingSymlinksInPath().path == project.standardizedFileURL.resolvingSymlinksInPath().path else { continue }
            return directory.appendingPathComponent("agents/main/wire.jsonl")
        }
        return nil
    }
}
