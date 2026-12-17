import Foundation
import Network

/// 共用的持久 TCP 通道。串行请求、3 秒超时、取消即断开，不重放失败操作。
actor MiTVTCPChannel {
    private let host: NWEndpoint.Host
    private let port: NWEndpoint.Port
    private let idleLimit: Duration
    private var connection: NWConnection?
    private var lastUse: ContinuousClock.Instant?
    private var busy = false
    private let queue = DispatchQueue(label: "com.laoda.tv.tcp")

    init(host: String, port: UInt16, idleLimit: Duration = .seconds(20)) {
        self.host = NWEndpoint.Host(host)
        self.port = NWEndpoint.Port(rawValue: port)!
        self.idleLimit = idleLimit
    }
    deinit { connection?.cancel() }

    func exchange(_ packet: Data, receive: @escaping @Sendable (NWConnection) async throws -> Data) async throws -> Data {
        try Task.checkCancellation()
        guard !busy else { throw MiTVError.busy }
        busy = true
        defer { busy = false; lastUse = .now }
        if let lastUse, lastUse.duration(to: .now) > idleLimit {
            connection?.cancel()
            connection = nil
        }
        let socket: NWConnection
        if let connection { socket = connection }
        else {
            let tcp = NWProtocolTCP.Options()
            tcp.noDelay = true
            let parameters = NWParameters(tls: nil, tcp: tcp)
            parameters.prohibitedInterfaceTypes = [.cellular]
            socket = NWConnection(host: host, port: port, using: parameters)
            connection = socket
            socket.start(queue: queue)
        }
        do {
            return try await withThrowingTaskGroup(of: Data.self) { group in
                group.addTask {
                    try await withTaskCancellationHandler {
                        try Task.checkCancellation()
                        try await Self.write(packet, to: socket)
                        let reply = try await receive(socket)
                        try Task.checkCancellation()
                        return reply
                    } onCancel: { socket.cancel() }
                }
                group.addTask {
                    try await Task.sleep(for: .seconds(3))
                    throw URLError(.timedOut)
                }
                defer { group.cancelAll() }
                guard let reply = try await group.next() else { throw MiTVError.invalidResponse }
                return reply
            }
        } catch {
            socket.cancel()
            connection = nil
            throw error
        }
    }

    static func write(_ data: Data, to socket: NWConnection) async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, any Error>) in
            socket.send(content: data, completion: .contentProcessed { error in
                if let error { continuation.resume(throwing: error) }
                else { continuation.resume() }
            })
        }
    }
    static func read(_ count: Int, from socket: NWConnection) async throws -> Data {
        try Task.checkCancellation()
        guard count > 0 else { return Data() }
        return try await withCheckedThrowingContinuation { continuation in
            socket.receive(minimumIncompleteLength: count, maximumLength: count) { data, _, _, error in
                if let error { continuation.resume(throwing: error) }
                else if let data, data.count == count { continuation.resume(returning: data) }
                else { continuation.resume(throwing: MiTVError.invalidResponse) }
            }
        }
    }
}

public struct MiTVAssistantResult: Sendable {
    public let data: Data
    public let attachment: Data
    public var text: String {
        if let json = try? JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed]),
           let pretty = try? JSONSerialization.data(withJSONObject: json, options: [.prettyPrinted, .sortedKeys, .fragmentsAllowed]),
           let text = String(data: pretty, encoding: .utf8) { return text }
        return String(data: data, encoding: .utf8) ?? "二进制数据：\(data.count) 字节"
    }
}

/// 电视助手 9093 UDT 消息协议；底层为 TCP。按实际电视解析器使用 0x58 保持连接。
public actor MiTVAssistantClient {
    private let channel: MiTVTCPChannel
    private var tail: Task<Void, Never>?
    private var pending = 0
    public init(address: String) throws {
        let endpoint = try MiTVEndpoint(address: address)
        channel = MiTVTCPChannel(host: endpoint.origin.host()!, port: 9093)
    }

    public func call(_ method: String, argumentsJSON: String = "[]") async throws -> MiTVAssistantResult {
        try Task.checkCancellation()
        guard pending < 8 else { throw MiTVError.busy }
        pending += 1
        defer { pending -= 1 }
        let requestID = UUID().uuidString
        let previous = tail
        let channel = channel
        let operation = Task {
            await previous?.value
            try Task.checkCancellation()
            if method == "startVoiceCommand" {
                guard let argsData = argumentsJSON.data(using: .utf8),
                      let args = try JSONSerialization.jsonObject(with: argsData) as? [Any], args.count == 2,
                      let base64 = args[0] as? String, let audio = Data(base64Encoded: base64),
                      !audio.isEmpty, audio.count <= 4_000_000,
                      let bundle = args[1] as? [String: Any], bundle.isEmpty else { throw MiTVError.invalidResponse }
                let count = UInt32(audio.count)
                let size = Data((0..<4).map { UInt8((count >> (24 - $0 * 8)) & 255) })
                let packet = Data([0x55, 0x58, 10, 0, 0, 0, 1, 16]) + size + Data([0, 1, 4, 1]) + audio
                let reply = try await channel.exchange(packet) { socket in
                    let header = try await MiTVTCPChannel.read(16, from: socket)
                    return try await MiTVTCPChannel.read(MiTVAssistantWire.replyLength(header, serviceID: 1025), from: socket)
                }
                return MiTVAssistantResult(data: reply, attachment: Data())
            }
            let packet = try MiTVAssistantWire.request(method, argumentsJSON: argumentsJSON, requestID: requestID)
            let body = try await channel.exchange(packet) { socket in
                let header = try await MiTVTCPChannel.read(16, from: socket)
                return try await MiTVTCPChannel.read(MiTVAssistantWire.replyLength(header), from: socket)
            }
            return try MiTVAssistantWire.decode(body, requestID: requestID, method: method)
        }
        tail = Task { _ = try? await operation.value }
        return try await withTaskCancellationHandler { try await operation.value } onCancel: { operation.cancel() }
    }

    func setVolume(_ level: Int) async throws {
        guard (0...1000).contains(level) else { throw MiTVError.invalidVolume }
        let result = try await call("setVolume", argumentsJSON: "[\(level)]")
        let reply = try JSONDecoder().decode(VolumeReply.self, from: result.data)
        guard reply.code == 0 else { throw MiTVError.rejected(reply.code, reply.message) }
    }
    private struct VolumeReply: Decodable { let code: Int; let message: String }
}

enum MiTVAssistantWire {
    static func volumeRequest(_ level: Int, requestID: String) throws -> Data {
        guard (0...1000).contains(level) else { throw MiTVError.invalidVolume }
        return try request("setVolume", argumentsJSON: "[\(level)]", requestID: requestID)
    }
    static func request(_ method: String, argumentsJSON: String, requestID: String) throws -> Data {
        guard let args = argumentsJSON.data(using: .utf8), args.count <= 65536,
              (try? JSONSerialization.jsonObject(with: args)) is [Any],
              !method.isEmpty, method.count <= 128 else { throw MiTVError.invalidResponse }
        let control: [String: Any] = [
            "request": true, "requestId": requestID, "id": 1,
            "control": ["method": ["methodName": method, "methodCall": ["args": []], "type": 0]]
        ]
        let template = try JSONSerialization.data(withJSONObject: control, options: [.sortedKeys])
        // 保留 1.0 等参数的 JSON 类型，避免 Double 被重写成 Integer。
        let text = String(decoding: template, as: UTF8.self).replacingOccurrences(of: "\"args\":[]", with: "\"args\":" + argumentsJSON)
        let json = Data(text.utf8), ending = Data(#"{"vercode":5}"#.utf8)
        let body = integer(json.count) + integer(0) + integer(ending.count) + json + ending
        return Data([0x55, 0x58, 0x0a]) + integer(1) + Data([16]) + integer(body.count) + Data([0, 1, 4, 2]) + body
    }
    static func replyLength(_ header: Data, serviceID: UInt16 = 1026) throws -> Int {
        let bytes = [UInt8](header)
        guard bytes.count == 16, bytes[0] == 0x55, bytes[1] >> 4 == 5,
              bytes[2] == 10, bytes[7] == 16,
              Array(bytes[12...15]) == [UInt8(serviceID >> 8), UInt8(serviceID & 255), 0, 1] else { throw MiTVError.invalidResponse }
        let count = number(header, at: 8)
        guard (12...4_194_304).contains(count) else { throw MiTVError.invalidResponse }
        return count
    }
    static func validate(_ body: Data, requestID: String) throws {
        let result = try decode(body, requestID: requestID, method: "setVolume")
        let reply = try JSONDecoder().decode(VolumeReply.self, from: result.data)
        guard reply.code == 0 else { throw MiTVError.rejected(reply.code, reply.message) }
    }
    static func decode(_ body: Data, requestID: String, method: String) throws -> MiTVAssistantResult {
        guard body.count >= 12 else { throw MiTVError.invalidResponse }
        let controlCount = number(body, at: 0), dataCount = number(body, at: 4), endingCount = number(body, at: 8)
        guard controlCount > 0, 12 + controlCount + dataCount + endingCount == body.count else { throw MiTVError.invalidResponse }
        let reply = try JSONDecoder().decode(Reply.self, from: body.subdata(in: 12..<12 + controlCount))
        let action = reply.control.method
        guard !reply.request, reply.requestId == requestID, action.methodName == method,
              action.methodReturn.finish else { throw MiTVError.invalidResponse }
        let start = 12 + controlCount
        let raw = body.subdata(in: start..<start + dataCount)
        guard action.methodReturn.status == 0 else {
            throw MiTVError.rejected(action.methodReturn.status, String(data: raw, encoding: .utf8) ?? "电视助手拒绝了请求")
        }
        if let info = action.methodReturn.dataInfo {
            guard (0...dataCount).contains(info.offset), (info.offset...dataCount).contains(info.divider) else { throw MiTVError.invalidResponse }
            return MiTVAssistantResult(data: raw.subdata(in: info.offset..<info.divider), attachment: raw.subdata(in: info.divider..<dataCount))
        }
        return MiTVAssistantResult(data: raw, attachment: Data())
    }
    private static func integer(_ value: Int) -> Data {
        Data((0..<4).map { UInt8((value >> (24 - $0 * 8)) & 255) })
    }
    private static func number(_ data: Data, at offset: Int) -> Int {
        data.dropFirst(offset).prefix(4).reduce(0) { ($0 << 8) | Int($1) }
    }
    private struct Reply: Decodable {
        let request: Bool
        let requestId: String
        let control: Control
        struct Control: Decodable {
            let method: Method
            struct Method: Decodable {
                let methodName: String
                let methodReturn: Return
                struct Return: Decodable {
                    let status: Int; let finish: Bool; let dataInfo: Info?
                    struct Info: Decodable { let offset: Int; let divider: Int }
                }
            }
        }
    }
    private struct VolumeReply: Decodable { let code: Int; let message: String }
}
