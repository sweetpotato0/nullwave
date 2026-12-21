import Foundation
import CryptoKit
import Security

@MainActor
final class CollaborationCoreClient: ObservableObject {
    static let shared = CollaborationCoreClient(storeURL: AppDataDirectory.collaborationDatabaseURL)

    private let readQueue = DispatchQueue(label: "local.nullwave.collaboration-core.read", qos: .utility)
    private let writeQueue = DispatchQueue(label: "local.nullwave.collaboration-core.write", qos: .utility)
    private var process: Process?
    private var input: FileHandle?
    private var output: FileHandle?
    private var pending: [String: CheckedContinuation<JSONValue, Error>] = [:]
    private var buffer = Data()
    private var storeURL: URL?
    private var workerGeneration = 0
    private var workerSecret: String?

    init(storeURL: URL? = nil) { self.storeURL = storeURL }

    func configure(storeURL: URL) { self.storeURL = storeURL }

    var isRunning: Bool { process?.isRunning == true }

    func start(storeURL: URL) throws {
        if isRunning { return }
        let executable = Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/workbench-core")
        guard FileManager.default.isExecutableFile(atPath: executable.path) else {
            throw NSError(domain: "Nullwave.Collaboration", code: 1,
                          userInfo: [NSLocalizedDescriptionKey: "找不到 workbench-core。请重新构建 Nullwave。"])
        }
        let process = Process()
        process.executableURL = executable
        process.arguments = ["collaboration-worker", "--store", storeURL.path]
        var environment = ProcessInfo.processInfo.environment
        if workerSecret == nil { workerSecret = try Self.authorizationSecret() }
        environment["NULLWAVE_COLLABORATION_WEBHOOK_SECRET"] = workerSecret
        process.environment = environment
        let input = Pipe()
        let output = Pipe()
        process.standardInput = input
        process.standardOutput = output
        process.standardError = FileHandle.standardError
        try process.run()
        workerGeneration += 1
        let generation = workerGeneration
        self.process = process
        self.input = input.fileHandleForWriting
        self.output = output.fileHandleForReading
        self.storeURL = storeURL
        readOutput(output.fileHandleForReading, generation: generation)
    }

    func request(operation: String, workspaceID: String? = nil, projectPath: String? = nil,
                 payload: [String: Any] = [:]) async throws -> JSONValue {
        if !isRunning {
            guard let storeURL else { throw NSError(domain: "Nullwave.Collaboration", code: 2, userInfo: [NSLocalizedDescriptionKey: "协作核心尚未启动。"]) }
            try start(storeURL: storeURL)
        }
        guard let input = self.input else {
            throw NSError(domain: "Nullwave.Collaboration", code: 5,
                          userInfo: [NSLocalizedDescriptionKey: "协作核心输入管道不可用。"])
        }
        let requestID = "swift-\(UUID().uuidString)"
        var body: [String: Any] = ["schemaVersion": 1, "requestId": requestID, "operation": operation, "payload": payload]
        if let workspaceID { body["workspaceId"] = workspaceID }
        if let projectPath { body["projectPath"] = projectPath }
        let data = try JSONSerialization.data(withJSONObject: body, options: []) + Data([0x0A])
        return try await withTaskCancellationHandler(operation: {
            try await withCheckedThrowingContinuation { continuation in
                guard !Task.isCancelled else {
                    continuation.resume(throwing: CancellationError())
                    return
                }
                pending[requestID] = continuation
                writeQueue.async { [weak self, input] in
                    do { try input.write(contentsOf: data) }
                    catch { Task { @MainActor [weak self] in self?.finish(requestID: requestID, result: .failure(error)) } }
                }
                Task { @MainActor [weak self] in
                    try? await Task.sleep(nanoseconds: 120_000_000_000)
                    guard let self, self.pending[requestID] != nil else { return }
                    let timeout = NSError(domain: "Nullwave.Collaboration", code: 6,
                                          userInfo: [NSLocalizedDescriptionKey: "协作核心请求超时。"])
                    self.finish(requestID: requestID, result: .failure(timeout))
                }
            }
        }, onCancel: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, self.pending[requestID] != nil else { return }
                self.finish(requestID: requestID, result: .failure(CancellationError()))
                self.sendCancellation(for: requestID, workspaceID: workspaceID)
            }
        })
    }

    func cancel(requestID: String, workspaceID: String? = nil) {
        sendCancellation(for: requestID, workspaceID: workspaceID)
    }

    private func sendCancellation(for requestID: String, workspaceID: String?) {
        guard let input = self.input else { return }
        var body: [String: Any] = [
            "schemaVersion": 1,
            "requestId": "cancel-\(UUID().uuidString)",
            "operation": "cancel",
            "payload": ["requestId": requestID]
        ]
        if let workspaceID { body["workspaceId"] = workspaceID }
        guard let data = try? JSONSerialization.data(withJSONObject: body, options: []) else { return }
        writeQueue.async { [input] in
            try? input.write(contentsOf: data + Data([0x0A]))
        }
    }

    func shutdown() {
        let child = process
        input?.closeFile()
        output?.readabilityHandler = nil
        child?.terminate()
        process = nil
        input = nil
        output = nil
        let error = NSError(domain: "Nullwave.Collaboration", code: 3, userInfo: [NSLocalizedDescriptionKey: "协作核心已关闭。"])
        for (_, continuation) in pending { continuation.resume(throwing: error) }
        pending.removeAll()
    }

    func shutdownGracefully() async {
        guard let child = process else { return }
        input?.closeFile()
        input = nil
        output?.readabilityHandler = nil
        process = nil
        output = nil
        workerGeneration += 1
        await Task.detached(priority: .utility) { child.waitUntilExit() }.value
        let error = NSError(domain: "Nullwave.Collaboration", code: 3,
                            userInfo: [NSLocalizedDescriptionKey: "协作核心已关闭。"])
        for (_, continuation) in pending { continuation.resume(throwing: error) }
        pending.removeAll()
    }

    private func readOutput(_ handle: FileHandle, generation: Int) {
        readQueue.async { [weak self, handle] in
            do {
                while true {
                    guard let data = try handle.read(upToCount: 64 * 1024), !data.isEmpty else { break }
                    Task { @MainActor [weak self] in self?.consume(data) }
                }
                Task { @MainActor [weak self] in self?.coreExited(generation: generation) }
            } catch {
                Task { @MainActor [weak self] in self?.coreExited(generation: generation, error: error) }
            }
        }
    }

    private func consume(_ data: Data) {
        buffer.append(data)
        if buffer.count > 4 * 1024 * 1024 + 64 * 1024 {
            buffer.removeAll(keepingCapacity: true)
            let problem = NSError(domain: "Nullwave.Collaboration", code: 7,
                                  userInfo: [NSLocalizedDescriptionKey: "协作核心响应超过大小限制。"])
            for (id, _) in pending { finish(requestID: id, result: .failure(problem)) }
            return
        }
        while let newline = buffer.firstIndex(of: 0x0A) {
            let line = buffer.prefix(upTo: newline)
            buffer.removeSubrange(...newline)
            guard !line.isEmpty, let response = try? JSONDecoder().decode(CollaborationResponse.self, from: line) else { continue }
            if response.ok, let result = response.result { finish(requestID: response.requestID, result: .success(result)) }
            else { finish(requestID: response.requestID, result: .failure(response.error ?? CollaborationResponseError(code: "unknown", message: "协作核心返回错误。", currentRevision: nil, details: nil))) }
        }
    }

    private func finish(requestID: String, result: Result<JSONValue, Error>) {
        guard let continuation = pending.removeValue(forKey: requestID) else { return }
        continuation.resume(with: result)
    }

    private func coreExited(generation: Int, error: Error? = nil) {
        guard generation == workerGeneration else { return }
        process = nil
        let problem = error ?? NSError(domain: "Nullwave.Collaboration", code: 4, userInfo: [NSLocalizedDescriptionKey: "协作核心进程已退出。"])
        for (id, _) in pending { finish(requestID: id, result: .failure(problem)) }
    }

    static func externalAuthorization(source: String, subject: String, scopes: [String],
                                      issuedAt: Int64, expiresAt: Int64, nonce: String,
                                      action: String, workspaceID: String, taskID: String?,
                                      runID: String? = nil, approvalID: String? = nil,
                                      content: String = "") throws -> [String: Any] {
        let normalizedScopes = Array(Set(scopes)).sorted()
        let object: [String: Any?] = [
            "action": action,
            "approvalId": approvalID,
            "content": content,
            "expiresAt": expiresAt,
            "issuedAt": issuedAt,
            "nonce": nonce,
            "runId": runID,
            "schemaVersion": 1,
            "scopes": normalizedScopes,
            "source": source,
            "subject": subject,
            "taskId": taskID,
            "workspaceId": workspaceID
        ]
        let jsonObject = object.reduce(into: [String: Any]()) { result, pair in
            result[pair.key] = pair.value ?? NSNull()
        }
        // Rust's serde_json canonical form leaves forward slashes unescaped.
        // Keep the two sides byte-for-byte identical for signatures that contain
        // paths or URLs.
        let data = try JSONSerialization.data(withJSONObject: jsonObject,
                                              options: [.sortedKeys, .withoutEscapingSlashes])
        let digest = HMAC<SHA256>.authenticationCode(for: data, using: SymmetricKey(data: Data(try authorizationSecret().utf8)))
        var authorization: [String: Any] = [
            "subject": subject,
            "source": source,
            "scopes": normalizedScopes,
            "issuedAt": issuedAt,
            "expiresAt": expiresAt,
            "proof": "keychain-ticket",
            "signature": digest.map { String(format: "%02x", $0) }.joined(),
        ]
        if let taskID { authorization["taskId"] = taskID }
        return authorization
    }

    private static func authorizationSecret() throws -> String {
        let service = "local.nullwave.collaboration"
        let account = "webhook-secret"
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne
        ]
        var result: CFTypeRef?
        if SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess,
           let data = result as? Data, let value = String(data: data, encoding: .utf8), value.count >= 32 {
            return value
        }
        let value = Data((0..<48).map { _ in UInt8.random(in: 0...255) }).base64EncodedString()
        var item = query
        item[kSecReturnData as String] = nil
        item[kSecValueData as String] = Data(value.utf8)
        let status = SecItemAdd(item as CFDictionary, nil)
        if status == errSecDuplicateItem {
            var result: CFTypeRef?
            guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess,
                  let data = result as? Data, let stored = String(data: data, encoding: .utf8), stored.count >= 32 else {
                throw NSError(domain: "Nullwave.Collaboration", code: Int(status),
                              userInfo: [NSLocalizedDescriptionKey: "无法读取协作室授权密钥。"])
            }
            return stored
        }
        guard status == errSecSuccess else {
            throw NSError(domain: "Nullwave.Collaboration", code: Int(status),
                          userInfo: [NSLocalizedDescriptionKey: "无法保存协作室授权密钥。"])
        }
        return value
    }
}
