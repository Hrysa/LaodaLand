import Foundation
import Testing
@testable import LaodaCore

struct MiTVAssistantTests {
    private func integer(_ value: Int) -> Data {
        Data((0..<4).map { UInt8((value >> (24 - $0 * 8)) & 255) })
    }
    private func reply(id: String = "test", code: Int = 0) -> Data {
        let control = Data("{\"request\":false,\"requestId\":\"\(id)\",\"control\":{\"method\":{\"methodName\":\"setVolume\",\"methodReturn\":{\"status\":0,\"finish\":true}}}}".utf8)
        let data = Data("{\"code\":\(code),\"message\":\"result\"}".utf8)
        return integer(control.count) + integer(data.count) + integer(0) + control + data
    }

    @Test func packetUsesAbsoluteTargetAndPersistentChannel() throws {
        let packet = try MiTVAssistantWire.volumeRequest(70, requestID: "test")
        #expect(Array(packet.prefix(8)) == [0x55, 0x58, 10, 0, 0, 0, 1, 16])
        #expect(Array(packet[12..<16]) == [0, 1, 4, 2])
        let text = String(decoding: packet.dropFirst(28), as: UTF8.self)
        #expect(text.contains(#""args":[70]"#))
        #expect(text.contains(#""methodName":"setVolume""#))
        #expect(text.hasSuffix(#"{"vercode":5}"#))
    }

    @Test func rejectsWrongReplyAndMalformedFrames() throws {
        try MiTVAssistantWire.validate(reply(), requestID: "test")
        #expect(throws: (any Error).self) { try MiTVAssistantWire.validate(reply(id: "stale"), requestID: "test") }
        #expect(throws: (any Error).self) { try MiTVAssistantWire.validate(reply(code: 1), requestID: "test") }
        #expect(throws: (any Error).self) { try MiTVAssistantWire.validate(Data(reply().dropLast()), requestID: "test") }
        let header = Data([0x55, 0x50, 10, 0, 0, 0, 1, 16]) + integer(100) + Data([4, 2, 0, 1])
        #expect(try MiTVAssistantWire.replyLength(header) == 100)
        #expect(throws: (any Error).self) { try MiTVAssistantWire.replyLength(Data(header.dropLast())) }
        let oversized = Data(header.prefix(8)) + integer(4_194_305) + Data(header.suffix(4))
        #expect(throws: (any Error).self) { try MiTVAssistantWire.replyLength(oversized) }
    }

    @Test func keyPacketsAndAcknowledgements() throws {
        let key = MiTVKeyWire.packet(code: 21, action: 0, id: 42)
        #expect(Array(key.prefix(8)) == [4, 0, 65, 1, 0, 0, 0, 42])
        #expect(key.count == 68)
        let ack = Data([2, 0, 0, 0, 42, 0, 8, 0] + Array("success".utf8))
        #expect(try MiTVKeyWire.acknowledgement(ack) == 42)
        #expect(throws: (any Error).self) { try MiTVKeyWire.acknowledgement(Data(ack.dropLast())) }
        var rejected = ack
        rejected[7] = 1
        #expect(throws: (any Error).self) { try MiTVKeyWire.acknowledgement(rejected) }
    }

    @Test func genericCallsPreserveDoubleParameterTypes() throws {
        let packet = try MiTVAssistantWire.request("installApp", argumentsJSON: #"["",false,1.0,0]"#, requestID: "test")
        #expect(String(decoding: packet, as: UTF8.self).contains("false,1.0,0"))
        #expect(throws: (any Error).self) {
            try MiTVAssistantWire.request("getVersion", argumentsJSON: "{}", requestID: "test")
        }
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["LAODA_TV_VOLUME_HOST"] != nil))
    func liveNativeKeysAndAssistantQueries() async throws {
        let host = try #require(ProcessInfo.processInfo.environment["LAODA_TV_VOLUME_HOST"])
        let client = try MiTVClient(address: host)
        #expect(!(try await client.probe().name).isEmpty)
        try await client.send(.right)
        try await client.send(.left)
        let assistant = try MiTVAssistantClient(address: host)
        for method in ["getVersion", "getDeviceStatus", "getAndroidSDKVersion"] {
            let result = try await assistant.call(method)
            #expect(!result.data.isEmpty)
        }
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["LAODA_TV_VOLUME_HOST"] != nil))
    func liveAbsoluteVolumeAndConnectionReuse() async throws {
        let host = try #require(ProcessInfo.processInfo.environment["LAODA_TV_VOLUME_HOST"])
        let client = try MiTVClient(address: host)
        let legacy = try MiTVClient(address: host, transport: .legacyHTTP)
        let initial = try await legacy.volume()
        let target = initial.level + 2 <= initial.maximum ? initial.level + 2 : initial.level - 2
        do {
            let changed = try await client.setVolume(target, maximum: initial.maximum)
            #expect(changed.level == target)
            #expect(try await legacy.volume().level == target)
            // 同一客户端的第二次设置复用 9093 TCP；独立 HTTP 查询核实恢复。
            let restored = try await client.setVolume(initial.level, maximum: initial.maximum)
            #expect(restored.level == initial.level)
            #expect(try await legacy.volume().level == initial.level)
        } catch {
            _ = try? await client.setVolume(initial.level, maximum: initial.maximum)
            throw error
        }
    }
}
