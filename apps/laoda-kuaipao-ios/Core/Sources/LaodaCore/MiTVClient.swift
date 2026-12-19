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
        parts.port = nil
        parts.path = ""
        guard let url = parts.url else { throw MiTVError.invalidAddress }
        origin = url
    }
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

public actor MiTVClient {
    private let sendKey: @Sendable (MiTVKey) async throws -> Void
    private let readVolume: @Sendable () async throws -> MiTVVolume
    private let directVolumeSetter: @Sendable (Int) async throws -> Void
    private var tail: Task<Void, Never>?
    private var pendingCount = 0
    private var generation = 0

    public init(address: String) throws {
        let endpoint = try MiTVEndpoint(address: address)
        let keys = MiTVKeyClient(host: endpoint.origin.host()!)
        let assistant = try MiTVAssistantClient(address: address)
        sendKey = { try await keys.send($0) }
        readVolume = {
            let result = try await assistant.call("getVolume")
            return try JSONDecoder().decode(MiTVVolume.self, from: result.data)
        }
        directVolumeSetter = { try await assistant.setVolume($0) }
    }

    @_spi(Testing) public init(sendKey: @escaping @Sendable (MiTVKey) async throws -> Void,
                               readVolume: @escaping @Sendable () async throws -> MiTVVolume,
                               setVolume: @escaping @Sendable (Int) async throws -> Void) {
        self.sendKey = sendKey
        self.readVolume = readVolume
        directVolumeSetter = setVolume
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
                try await self.sendKey(key)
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
        try await readVolume()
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
}
