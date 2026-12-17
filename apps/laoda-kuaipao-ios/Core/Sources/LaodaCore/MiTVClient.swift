import Foundation

public enum MiTVKey: String, CaseIterable, Sendable {
    case up, down, left, right
    case confirm = "enter"
    case back, home, menu
    case volumeUp = "volumeup"
    case volumeDown = "volumedown"
    case power
}

public enum MiTVError: LocalizedError, Sendable {
    case invalidAddress
    case invalidResponse
    case http(Int)
    case rejected(Int, String)
    case busy
    case queueCancelled
    case invalidVolume
    case volumeUnchanged
    case volumeTimeout

    public var errorDescription: String? {
        switch self {
        case .invalidAddress: "请输入电视的 IP 地址或本地主机名，例如 192.168.100.12。"
        case .invalidResponse: "电视没有返回可识别的小米遥控响应。"
        case .http(let status): "电视接口返回 HTTP \(status)。"
        case .rejected(let code, let message): "电视拒绝了请求（\(code)）：\(message)"
        case .busy: "按键发送中，请稍后再试。"
        case .queueCancelled: "连接已变化，已取消未发送的按键。"
        case .invalidVolume: "目标音量超出电视支持的范围。"
        case .volumeUnchanged: "电视音量没有变化，已停止调节。"
        case .volumeTimeout: "音量调节超时，已停止；请重新拖动音量条。"
        }
    }
}

public struct MiTVEndpoint: Sendable {
    public let origin: URL

    public init(address: String) throws {
        let input = address.trimmingCharacters(in: .whitespacesAndNewlines)
        let text = input.contains("://") ? input : "http://\(input)"
        guard !input.isEmpty,
              var parts = URLComponents(string: text), parts.scheme == "http",
              let host = parts.host, !host.isEmpty,
              parts.user == nil, parts.password == nil,
              parts.query == nil, parts.fragment == nil,
              parts.path.isEmpty || parts.path == "/",
              parts.port.map({ (1...65535).contains($0) }) ?? true else {
            throw MiTVError.invalidAddress
        }
        parts.port = parts.port ?? 6095
        parts.path = ""
        guard let url = parts.url else { throw MiTVError.invalidAddress }
        origin = url
    }

    func url(path: String, query: [URLQueryItem]) -> URL {
        var parts = URLComponents(url: origin, resolvingAgainstBaseURL: false)!
        parts.path = path
        parts.queryItems = query
        return parts.url!
    }
}

public struct MiTVInfo: Decodable, Sendable {
    public let name: String

    enum CodingKeys: String, CodingKey { case name = "devicename" }
}

public struct MiTVVolume: Decodable, Sendable, Equatable {
    public let level: Int
    public let maximum: Int

    enum CodingKeys: String, CodingKey { case level = "volume", maximum = "maxVolume", assistantLevel = "volum", assistantMaximum = "maxVolum" }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        level = try container.decodeIfPresent(Int.self, forKey: .level) ?? container.decode(Int.self, forKey: .assistantLevel)
        maximum = try container.decodeIfPresent(Int.self, forKey: .maximum) ?? container.decode(Int.self, forKey: .assistantMaximum)
        guard (1...1000).contains(maximum), (0...maximum).contains(level) else {
            throw DecodingError.dataCorruptedError(forKey: .level, in: container,
                                                   debugDescription: "Invalid TV volume range")
        }
    }
}

private struct MiTVVolumeReply: Decodable {
    let data: MiTVVolume
}

private struct MiTVReply: Decodable {
    let status: Int
    let msg: String?
}

private struct MiTVAliveReply: Decodable {
    let data: MiTVInfo

    enum CodingKeys: String, CodingKey { case data }

    init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        if let info = try? container.decode(MiTVInfo.self, forKey: .data) {
            data = info
        } else {
            let json = try container.decode(String.self, forKey: .data)
            data = try JSONDecoder().decode(MiTVInfo.self, from: Data(json.utf8))
        }
    }
}

private final class MiTVSessionDelegate: NSObject, URLSessionTaskDelegate, Sendable {
    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest,
                    completionHandler: @escaping @Sendable (URLRequest?) -> Void) {
        completionHandler(nil)
    }
}

/// 默认使用 9093 助手及 6091 按键 TCP；HTTP 仅为显式选择的旧协议。按键失败不重放。
public enum MiTVTransport: Sendable { case assistant, legacyHTTP }

public actor MiTVClient {
    private let transport: MiTVTransport
    private let assistant: MiTVAssistantClient
    private let keyClient: MiTVKeyClient
    private let endpoint: MiTVEndpoint
    private let session: URLSession
    private let ownsSession: Bool
    private let directVolumeSetter: @Sendable (Int) async throws -> Void
    private var tail: Task<Void, Never>?
    private var pendingCount = 0
    private var generation = 0

    public init(address: String, session: URLSession? = nil,
                volumeSetter: (@Sendable (Int) async throws -> Void)? = nil,
                transport: MiTVTransport = .assistant) throws {
        endpoint = try MiTVEndpoint(address: address)
        let assistant = try MiTVAssistantClient(address: address)
        self.assistant = assistant
        self.transport = transport
        let keyClient = MiTVKeyClient(host: endpoint.origin.host()!)
        self.keyClient = keyClient
        directVolumeSetter = volumeSetter ?? { try await assistant.setVolume($0) }
        ownsSession = session == nil
        if let session {
            self.session = session
        } else {
            let configuration = URLSessionConfiguration.ephemeral
            configuration.urlCache = nil
            configuration.httpCookieStorage = nil
            configuration.httpMaximumConnectionsPerHost = 1
            configuration.timeoutIntervalForRequest = 3
            configuration.timeoutIntervalForResource = 5
            configuration.waitsForConnectivity = true
            configuration.allowsCellularAccess = false
            self.session = URLSession(configuration: configuration, delegate: MiTVSessionDelegate(), delegateQueue: nil)
        }
    }

    deinit {
        if ownsSession { session.invalidateAndCancel() }
    }

    public func probe() async throws -> MiTVInfo {
        if transport == .assistant {
            let result = try await assistant.call("getVersion")
            struct Version: Decodable { let code: Int }
            guard try JSONDecoder().decode(Version.self, from: result.data).code == 0 else { throw MiTVError.invalidResponse }
            return MiTVInfo(name: "小米电视")
        }
        let url = endpoint.url(path: "/request", query: [.init(name: "action", value: "isalive")])
        let data = try await request(url)
        do {
            let reply = try JSONDecoder().decode(MiTVAliveReply.self, from: data)
            guard !reply.data.name.isEmpty else { throw MiTVError.invalidResponse }
            return reply.data
        } catch {
            throw MiTVError.invalidResponse
        }
    }

    public func send(_ key: MiTVKey) async throws {
        try Task.checkCancellation()
        guard pendingCount < 4 else { throw MiTVError.busy }
        pendingCount += 1
        defer { pendingCount -= 1 }
        let previous = tail
        let expectedGeneration = generation
        let operation = Task {
            await previous?.value
            try Task.checkCancellation()
            guard self.generation == expectedGeneration else { throw MiTVError.queueCancelled }
            do {
                if self.transport == .assistant {
                    try await self.keyClient.send(key)
                    return
                }
                let url = self.endpoint.url(path: "/controller", query: [
                    .init(name: "action", value: "keyevent"),
                    .init(name: "keycode", value: key.rawValue)
                ])
                _ = try await self.request(url, allowEmpty: true)
            } catch {
                self.generation += 1
                throw error
            }
        }
        tail = Task { _ = try? await operation.value }
        try await withTaskCancellationHandler {
            try await operation.value
        } onCancel: {
            operation.cancel()
        }
    }

    public func volume() async throws -> MiTVVolume {
        if transport == .assistant {
            let result = try await assistant.call("getVolume")
            return try JSONDecoder().decode(MiTVVolume.self, from: result.data)
        }
        let url = endpoint.url(path: "/controller", query: [.init(name: "action", value: "getvolume")])
        let data = try await request(url)
        guard let reply = try? JSONDecoder().decode(MiTVVolumeReply.self, from: data) else {
            throw MiTVError.invalidResponse
        }
        return reply.data
    }

    /// 9093 直接设定目标后重新查询实际值，避免把 ACK 当作音量已生效。
    public func setVolume(_ target: Int, maximum: Int) async throws -> MiTVVolume {
        guard (1...1000).contains(maximum), (0...maximum).contains(target) else { throw MiTVError.invalidVolume }
        try Task.checkCancellation()
        try await directVolumeSetter(target)
        try Task.checkCancellation()
        let observed = try await volume()
        guard observed.level == target else { throw MiTVError.volumeUnchanged }
        return observed
    }

    /// 依据最新读数只调一步，随后读回；调用方每步重新决定最新目标。
    public func stepVolume(towards target: Int) async throws -> MiTVVolume {
        let before = try await volume()
        guard (0...before.maximum).contains(target) else { throw MiTVError.invalidVolume }
        guard before.level != target else { return before }
        try Task.checkCancellation()
        try await send(target > before.level ? .volumeUp : .volumeDown)
        var after = try await volume()
        if after.level == before.level {
            try await Task.sleep(for: .milliseconds(150))
            after = try await volume()
        }
        guard after.level != before.level else { throw MiTVError.volumeUnchanged }
        return after
    }

    private func request(_ url: URL, allowEmpty: Bool = false) async throws -> Data {
        try Task.checkCancellation()
        var request = URLRequest(url: url)
        request.timeoutInterval = 3
        request.cachePolicy = .reloadIgnoringLocalCacheData
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        let (data, response) = try await session.data(for: request)
        try Task.checkCancellation()
        guard let http = response as? HTTPURLResponse else { throw MiTVError.invalidResponse }
        guard http.statusCode == 200 else { throw MiTVError.http(http.statusCode) }
        if allowEmpty && data.isEmpty { return data }
        guard let reply = try? JSONDecoder().decode(MiTVReply.self, from: data) else {
            throw MiTVError.invalidResponse
        }
        guard reply.status == 0 else { throw MiTVError.rejected(reply.status, reply.msg ?? "未知错误") }
        return data
    }
}

