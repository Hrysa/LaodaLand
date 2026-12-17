import Foundation

public enum HubClientError: LocalizedError, Sendable {
    case invalidAddress
    case invalidResponse
    case http(Int)

    public var errorDescription: String? {
        switch self {
        case .invalidAddress: "请输入完整的 HTTP 或 HTTPS 中枢地址，不要包含路径、账号或查询参数。"
        case .invalidResponse: "中枢返回了无效响应。"
        case .http(let status): "中枢请求失败（HTTP \(status)）。"
        }
    }
}

/// 独立 actor 隔离网络与 JSON 解析，界面只在主 actor 更新状态。
public actor HubClient {
    private let baseURL: URL
    private let session: URLSession
    private let token: String?
    private static let pairingService = "com.laoda.hub.pairing"
    public var paired: Bool { token != nil }

    deinit {
        if token != nil { session.invalidateAndCancel() }
    }

    public init(address: String, session: URLSession = .shared) throws {
        let input = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let parts = URLComponents(string: input),
              ["http", "https"].contains(parts.scheme?.lowercased() ?? ""),
              let host = parts.host, !host.isEmpty,
              parts.user == nil, parts.password == nil,
              parts.query == nil, parts.fragment == nil,
              parts.path.isEmpty || parts.path == "/",
              parts.port.map({ (1...65535).contains($0) }) ?? true,
              let url = parts.url else {
            throw HubClientError.invalidAddress
        }
        self.baseURL = url
        if parts.scheme == "https", let pairing = try PairingCredential.read(url.absoluteString, service: Self.pairingService),
           let fingerprint = Data(base64Encoded: pairing.fingerprint) {
            self.token = pairing.token
            self.session = Self.pinnedSession(host: host, fingerprint: fingerprint)
        } else {
            self.token = nil
            self.session = session
        }
    }

    public func health() async throws -> Health {
        try await get("health")
    }

    public func devices() async throws -> [Device] {
        let response: DevicesResponse = try await get("v1/devices")
        return response.devices
    }

    public func xiaomiStatus() async throws -> XiaomiStatus { try await get("v1/integrations/xiaomi") }
    public func authorizeXiaomi() async throws -> XiaomiAuthorization {
        let authorization: XiaomiAuthorization = try await post("v1/integrations/xiaomi/authorize", EmptyBody())
        _ = try authorization.redirectURL
        return authorization
    }
    public func completeXiaomiLogin(_ callback: XiaomiCallback) async throws {
        let result: AuthenticationResult = try await post("v1/integrations/xiaomi/callback", callback)
        guard result.authenticated else { throw HubClientError.invalidResponse }
    }
    public func logoutXiaomi() async throws {
        let result: AuthenticationResult = try await post("v1/integrations/xiaomi/logout", EmptyBody())
        guard !result.authenticated else { throw HubClientError.invalidResponse }
    }
    public func xiaomiInventory() async throws -> MiotInventory { try await get("v1/integrations/xiaomi/inventory") }
    public func syncXiaomi() async throws -> MiotInventory { try await post("v1/integrations/xiaomi/sync", EmptyBody()) }
    public func specification(deviceID: String) async throws -> MiotSpecification {
        try await get(devicePath(deviceID) + "/specification")
    }
    public func readProperties(deviceID: String, properties: [MiotPropertyReference]) async throws -> MiotPropertiesResponse {
        try await post(devicePath(deviceID) + "/properties/read", PropertyRead(properties: properties))
    }
    public func writeProperties(deviceID: String, properties: [MiotPropertyWrite]) async throws -> MiotPropertiesResponse {
        try await post(devicePath(deviceID) + "/properties/write", PropertyWrites(properties: properties))
    }
    public func invokeAction(deviceID: String, siid: Int, aiid: Int, input: [JSONValue]) async throws -> MiotActionResponse {
        try await post(devicePath(deviceID) + "/actions", ActionBody(siid: siid, aiid: aiid, input: input))
    }

    private func devicePath(_ id: String) -> String {
        var allowed = CharacterSet.urlPathAllowed
        allowed.remove(charactersIn: "/%?#")
        return "v1/devices/" + (id.addingPercentEncoding(withAllowedCharacters: allowed) ?? id)
    }
    private struct EmptyBody: Encodable, Sendable {}
    private struct AuthenticationResult: Decodable, Sendable { let authenticated: Bool }
    private struct PropertyRead: Encodable, Sendable { let properties: [MiotPropertyReference] }
    private struct PropertyWrites: Encodable, Sendable { let properties: [MiotPropertyWrite] }
    private struct ActionBody: Encodable, Sendable {
        let siid: Int
        let aiid: Int
        let input: [JSONValue]
        enum CodingKeys: String, CodingKey { case siid, aiid; case input = "in" }
    }

    private func post<Input: Encodable & Sendable, Output: Decodable & Sendable>(_ path: String, _ input: Input) async throws -> Output {
        var request = URLRequest(url: endpoint(path))
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = try JSONEncoder().encode(input)
        return try JSONDecoder().decode(Output.self, from: await send(request))
    }

    private func endpoint(_ path: String) -> URL {
        // Preserve already-escaped device IDs, including IDs containing '/'.
        URL(string: path, relativeTo: baseURL.appendingPathComponent("/"))!.absoluteURL
    }

    public func submit(instruction: String, source: InstructionSource = .text) async throws -> InstructionReceipt {
        struct Input: Encodable { let instruction: String; let source: InstructionSource }
        return try await post("v1/agent/tasks", Input(instruction: instruction, source: source))
    }

    private func get<T: Decodable & Sendable>(_ path: String) async throws -> T {
        var request = URLRequest(url: endpoint(path))
        request.timeoutInterval = path == "health" ? 5 : 60
        let data = try await send(request)
        return try JSONDecoder().decode(T.self, from: data)
    }

    private func send(_ input: URLRequest) async throws -> Data {
        var request = input
        if let token { request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        request.timeoutInterval = min(input.timeoutInterval, 60)
        request.cachePolicy = .reloadIgnoringLocalCacheData
        let (data, response) = try await session.data(for: request)
        guard let http = response as? HTTPURLResponse else { throw HubClientError.invalidResponse }
        guard (200..<300).contains(http.statusCode) else {
            if let error = try? JSONDecoder().decode(APIError.self, from: data) {
                throw error
            }
            struct Failure: Decodable { let error: String }
            if let failure = try? JSONDecoder().decode(Failure.self, from: data) {
                throw APIError(code: "request_failed", message: failure.error)
            }
            throw HubClientError.http(http.statusCode)
        }
        return data
    }
}


extension HubClient {
    private static func pinnedSession(host: String, fingerprint: Data) -> URLSession {
        let config = URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        config.tlsMinimumSupportedProtocolVersion = .TLSv12
        return URLSession(configuration: config, delegate: PinnedTLS(host: host, fingerprint: fingerprint), delegateQueue: nil)
    }

    public static func pair(address: String, qr: String) async throws -> String {
        struct Code: Decodable { let v: Int; let hub: String; let code: String; let fingerprint: String }
        struct Result: Decodable { let token: String }
        guard qr.utf8.count <= 1024,
              let code = try? JSONDecoder().decode(Code.self, from: Data(qr.utf8)), code.v == 1,
              let fingerprint = Data(base64Encoded: code.fingerprint), fingerprint.count == 32,
              Data(base64Encoded: code.code)?.count == 32,
              var parts = URLComponents(string: code.hub.isEmpty ? address : code.hub),
              let host = parts.host, !host.isEmpty else {
            throw APIError(code: "invalid_pairing", message: "请扫描牢大中枢的配对二维码。")
        }
        parts.scheme = "https"
        parts.path = ""
        guard let url = parts.url else { throw HubClientError.invalidAddress }
        _ = try HubClient(address: url.absoluteString)
        let session = pinnedSession(host: host, fingerprint: fingerprint)
        defer { session.invalidateAndCancel() }
        var request = URLRequest(url: url.appendingPathComponent("v1/pair"))
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = try JSONEncoder().encode(["code": code.code])
        let (data, response) = try await session.data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 200 else {
            throw APIError(code: "pair_failed", message: "配对码无效或已使用，请重新生成。")
        }
        let result = try JSONDecoder().decode(Result.self, from: data)
        let credential = PairingCredential(v: 1, fingerprint: code.fingerprint, token: result.token)
        guard credential.valid else { throw HubClientError.invalidResponse }
        do { try credential.save(url.absoluteString, service: pairingService) }
        catch { throw APIError(code: "keychain", message: "无法保存中枢配对，请解锁手机后重试。") }
        return url.absoluteString
    }

    public func codexAccount() async throws -> CodexAccount {
        guard paired else { throw HubClientError.invalidAddress }
        return try await get("v1/agent/account")
    }

    public func loginToCodex() async throws -> CodexDeviceLogin {
        guard paired else { throw HubClientError.invalidAddress }
        return try await post("v1/agent/account/login", EmptyBody())
    }

    public func cancelCodexLogin() async throws {
        struct Ack: Decodable, Sendable { let cancelled: Bool }
        guard paired else { throw HubClientError.invalidAddress }
        let result: Ack = try await post("v1/agent/account/cancel", EmptyBody())
        guard result.cancelled else { throw HubClientError.invalidResponse }
    }

    public func agentModels() async throws -> AgentModels {
        guard paired else { throw HubClientError.invalidAddress }
        return try await get("v1/agent/models")
    }

    public func startRun(id: String, instruction: String, source: InstructionSource, homeID: String,
                         model: String? = nil) async throws -> InstructionReceipt {
        struct Input: Encodable {
            let id, instruction: String
            let source: InstructionSource
            let home_id: String
            let model: String?
        }
        return try await post("v1/agent/runs", Input(id: id, instruction: instruction, source: source, home_id: homeID, model: model))
    }

    public func run(_ id: String) async throws -> AgentRun {
        let run: AgentRun = try await get("v1/agent/runs/\(id)")
        guard run.id == id else { throw HubClientError.invalidResponse }
        return run
    }

    public func updateRun(_ run: AgentRun, accept: Bool?) async throws {
        struct Decision: Encodable { let revision: UInt64; let accept: Bool }
        struct Ack: Decodable { let id: String }
        let path = "v1/agent/runs/\(run.id)"
        let ack: Ack
        if let accept {
            ack = try await post(path + "/decision", Decision(revision: run.revision, accept: accept))
        } else {
            ack = try await post(path + "/cancel", EmptyBody())
        }
        guard ack.id == run.id else { throw HubClientError.invalidResponse }
    }
}
