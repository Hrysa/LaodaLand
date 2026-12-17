import Foundation

/// 6091 MiLink 按键长连接；9093 的 ServerProvider 没有普通按键 RPC。
actor MiTVKeyClient {
    private let channel: MiTVTCPChannel
    private var nextID: UInt32 = 0
    init(host: String) {
        channel = MiTVTCPChannel(host: host, port: 6091, idleLimit: .seconds(4))
    }

    func send(_ key: MiTVKey) async throws {
        let code: Int32 = switch key {
        case .up: 19; case .down: 20; case .left: 21; case .right: 22
        case .confirm: 23; case .back: 4; case .home: 3; case .menu: 82
        case .volumeUp: 24; case .volumeDown: 25; case .power: 26
        }
        nextID &+= 1
        let downID = nextID
        nextID &+= 1
        let upID = nextID
        let packet = MiTVKeyWire.packet(code: code, action: 0, id: downID)
            + MiTVKeyWire.packet(code: code, action: 1, id: upID)
        _ = try await channel.exchange(packet) { socket in
            var waiting: Set<UInt32> = [downID, upID]
            for _ in 0..<8 {
                let header = [UInt8](try await MiTVTCPChannel.read(3, from: socket))
                let size = Int(header[1]) << 8 | Int(header[2])
                guard size <= 4096 else { throw MiTVError.invalidResponse }
                let body = try await MiTVTCPChannel.read(size, from: socket)
                if header[0] == 2, size == 0 {
                    try await MiTVTCPChannel.write(Data([2, 0, 0]), to: socket)
                } else if header[0] == 4 {
                    waiting.remove(try MiTVKeyWire.acknowledgement(body))
                    if waiting.isEmpty { return Data() }
                } else { throw MiTVError.invalidResponse }
            }
            throw MiTVError.invalidResponse
        }
    }
}

enum MiTVKeyWire {
    static func packet(code: Int32, action: Int32, id: UInt32) -> Data {
        func int32(_ tag: UInt8, _ value: Int32) -> [UInt8] {
            let n = UInt32(bitPattern: value)
            return [tag] + (0..<4).map { UInt8((n >> (24 - $0 * 8)) & 255) }
        }
        var data: [UInt8] = []
        for (tag, value): (UInt8, Int32) in [(1, 0), (2, action), (3, code), (4, 0), (5, 0), (6, 0)] {
            data += int32(tag, value)
        }
        // 使用电视自己的 uptime，不能发送手机时钟作为 Android 事件时间。
        data += [7] + Array(repeating: 0, count: 8) + [8] + Array(repeating: 0, count: 8)
        data += int32(10, -1) + int32(11, 0x101)
        let idBytes = (0..<4).map { UInt8((id >> (24 - $0 * 8)) & 255) }
        let body = [1] + idBytes + [UInt8(data.count >> 8), UInt8(data.count & 255)] + data
        return Data([4, UInt8(body.count >> 8), UInt8(body.count & 255)] + body)
    }
    static func acknowledgement(_ data: Data) throws -> UInt32 {
        let bytes = [UInt8](data)
        guard bytes.count >= 8, bytes[0] == 2,
              Int(bytes[5]) << 8 | Int(bytes[6]) == bytes.count - 7 else { throw MiTVError.invalidResponse }
        guard bytes[7] == 0 else {
            throw MiTVError.rejected(Int(bytes[7]), "电视拒绝了按键")
        }
        return bytes[1...4].reduce(UInt32(0)) { ($0 << 8) | UInt32($1) }
    }
}
