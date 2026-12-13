import Combine
import CryptoKit
import Foundation

@MainActor
final class Sub2APIBillingMonitor: ObservableObject {
    static let shared = Sub2APIBillingMonitor()

    @Published private(set) var effectiveRateMultiplier: Double?

    private struct Credentials {
        let endpoint: URL
        let token: String
    }

    private struct BillingResponse: Decodable {
        let object: String
        let schemaVersion: Int
        let billingScope: String
        let effectiveRateMultiplier: Double

        enum CodingKeys: String, CodingKey {
            case object
            case schemaVersion = "schema_version"
            case billingScope = "billing_scope"
            case effectiveRateMultiplier = "effective_rate_multiplier"
        }
    }

    private let urlSession: URLSession
    private var providerFingerprint: Data?
    private var lastAttempt: Date?
    private var lastSuccess: Date?
    private let refreshInterval: TimeInterval = 300
    private let configurationPollNanoseconds: UInt64 = 15_000_000_000

    init() {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = 8
        configuration.timeoutIntervalForResource = 12
        configuration.httpShouldSetCookies = false
        urlSession = URLSession(configuration: configuration,
                                delegate: Sub2APIRedirectGuard(),
                                delegateQueue: nil)
    }

    func monitor() async {
        while !Task.isCancelled {
            await refreshIfNeeded()
            do {
                try await Task.sleep(nanoseconds: configurationPollNanoseconds)
            } catch {
                return
            }
        }
    }

    private func refreshIfNeeded() async {
        guard let credentials = Self.currentCredentials() else {
            clearProvider()
            return
        }

        let fingerprint = Self.fingerprint(for: credentials)
        if fingerprint != providerFingerprint {
            providerFingerprint = fingerprint
            effectiveRateMultiplier = nil
            lastAttempt = nil
            lastSuccess = nil
        }

        let now = Date()
        guard lastAttempt.map({ now.timeIntervalSince($0) >= refreshInterval }) ?? true else {
            expireStaleRate(at: now)
            return
        }
        lastAttempt = now

        var request = URLRequest(url: credentials.endpoint)
        request.httpMethod = "GET"
        request.timeoutInterval = 8
        request.setValue("Bearer \(credentials.token)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.cachePolicy = .reloadIgnoringLocalCacheData

        do {
            let (data, response) = try await urlSession.data(for: request)
            guard !Task.isCancelled,
                  let response = response as? HTTPURLResponse,
                  response.statusCode == 200,
                  Self.hasSameOrigin(response.url, as: credentials.endpoint),
                  let billing = try? JSONDecoder().decode(BillingResponse.self, from: data),
                  billing.object == "sub2api.key_billing",
                  billing.schemaVersion == 1,
                  billing.billingScope == "token",
                  billing.effectiveRateMultiplier.isFinite,
                  (0...1_000).contains(billing.effectiveRateMultiplier) else {
                expireStaleRate(at: Date())
                return
            }
            effectiveRateMultiplier = billing.effectiveRateMultiplier
            lastSuccess = Date()
        } catch {
            expireStaleRate(at: Date())
        }
    }

    private func expireStaleRate(at date: Date) {
        guard let lastSuccess, date.timeIntervalSince(lastSuccess) > 900 else { return }
        effectiveRateMultiplier = nil
    }

    private func clearProvider() {
        effectiveRateMultiplier = nil
        providerFingerprint = nil
        lastAttempt = nil
        lastSuccess = nil
    }

    private static func currentCredentials() -> Credentials? {
        let environment = ProcessInfo.processInfo.environment
        let configDirectory = environment["CLAUDE_CONFIG_DIR"].map { URL(fileURLWithPath: $0, isDirectory: true) }
            ?? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".claude", isDirectory: true)
        let settingsURL = configDirectory.appendingPathComponent("settings.json")
        guard let data = try? Data(contentsOf: settingsURL),
              let settings = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let values = settings["env"] as? [String: Any],
              let baseURL = values["ANTHROPIC_BASE_URL"] as? String,
              let tokenValue = (values["ANTHROPIC_AUTH_TOKEN"] as? String) ?? (values["ANTHROPIC_API_KEY"] as? String),
              let token = resolve(tokenValue, environment: environment),
              var components = URLComponents(string: baseURL.trimmingCharacters(in: .whitespacesAndNewlines)),
              let scheme = components.scheme?.lowercased(),
              let host = components.host?.lowercased(),
              components.user == nil, components.password == nil,
              scheme == "https" || (scheme == "http" && ["localhost", "127.0.0.1", "::1"].contains(host)) else {
            return nil
        }

        let rawBasePath = components.path.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        let basePath = rawBasePath.isEmpty ? "" : "/" + rawBasePath
        if basePath.lowercased().hasSuffix("/sub2api/billing") {
            components.path = basePath
        } else if basePath.lowercased().hasSuffix("/v1") {
            components.path = basePath + "/sub2api/billing"
        } else {
            components.path = basePath + "/v1/sub2api/billing"
        }
        components.query = nil
        components.fragment = nil
        guard let endpoint = components.url else { return nil }
        return Credentials(endpoint: endpoint, token: token)
    }

    private static func resolve(_ value: String, environment: [String: String]) -> String? {
        var token = value.trimmingCharacters(in: .whitespacesAndNewlines)
        if token.hasPrefix("${"), token.hasSuffix("}") {
            let name = String(token.dropFirst(2).dropLast())
            token = environment[name] ?? ""
        } else if token.hasPrefix("$") {
            token = environment[String(token.dropFirst())] ?? ""
        }
        if token.lowercased().hasPrefix("bearer ") {
            token = String(token.dropFirst(7)).trimmingCharacters(in: .whitespacesAndNewlines)
        }
        guard !token.isEmpty, !token.contains("\r"), !token.contains("\n") else { return nil }
        return token
    }

    private static func fingerprint(for credentials: Credentials) -> Data {
        let value = credentials.endpoint.absoluteString + "\u{0}" + credentials.token
        return Data(SHA256.hash(data: Data(value.utf8)))
    }

    private static func hasSameOrigin(_ responseURL: URL?, as endpoint: URL) -> Bool {
        guard let responseURL,
              let response = URLComponents(url: responseURL, resolvingAgainstBaseURL: false),
              let expected = URLComponents(url: endpoint, resolvingAgainstBaseURL: false) else { return false }
        return response.scheme == expected.scheme && response.host == expected.host && response.port == expected.port
    }
}

private final class Sub2APIRedirectGuard: NSObject, URLSessionTaskDelegate {
    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
                    completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }
}
