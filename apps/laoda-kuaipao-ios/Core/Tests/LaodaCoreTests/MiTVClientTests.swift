import Foundation
import Synchronization
import Testing
@_spi(Testing) import LaodaCore

final class MiTVClientTests: Sendable {
    private let sent = Mutex<[String]>([])
    private var sentKeys: [String] { sent.withLock { $0 } }

    private func stub(failing: Bool = false) -> MiTVClient {
        MiTVClient(sendKey: { key in
            self.sent.withLock { $0.append(key.rawValue) }
            try await Task.sleep(for: .milliseconds(150))
            if failing { throw MiTVError.invalidResponse }
        }, readVolume: { throw MiTVError.invalidResponse }, setVolume: { _ in throw MiTVError.invalidResponse })
    }

    private func waitForFirstRequest() async throws {
        for _ in 0..<100 {
            if !sentKeys.isEmpty { return }
            try await Task.sleep(for: .milliseconds(5))
        }
        throw MiTVError.volumeTimeout
    }

    @Test(arguments: ["", "https://television.local", "http://tv.local/controller", "http://user:pass@tv.local", "tv.local?keycode=power", "tv.local#fragment", "tv.local:0", "tv.local:65536"])
    func invalidAddresses(_ address: String) {
        #expect(throws: MiTVError.self) { try MiTVEndpoint(address: address) }
    }

    @Test func endpointAndKeyMappings() throws {
        #expect(try MiTVEndpoint(address: "192.168.100.12").origin.absoluteString == "http://192.168.100.12")
        #expect(try MiTVEndpoint(address: " http://tv.local/ ").origin.host == "tv.local")
        #expect(MiTVKey.allCases.map(\.rawValue) == ["up", "down", "left", "right", "enter", "back", "home", "menu", "volumeup", "volumedown", "power"])
    }

    @Test func keysRemainInOrder() async throws {
        let client = stub()
        let first = Task { try await client.send(.left) }
        try await waitForFirstRequest()
        async let second: Void = client.send(.confirm)
        try await first.value
        try await second
        #expect(sentKeys == ["left", "enter"])
    }

    @Test func cancelledQueuedKeyIsNotSent() async throws {
        let client = stub()
        let first = Task { try await client.send(.left) }
        try await waitForFirstRequest()
        let second = Task { try await client.send(.power) }
        second.cancel()
        try await first.value
        await #expect(throws: CancellationError.self) { try await second.value }
        #expect(sentKeys == ["left"])
    }

    @Test func failuresDiscardPendingKeysWithoutRetry() async throws {
        let client = stub(failing: true)
        let first = Task { try await client.send(.left) }
        try await waitForFirstRequest()
        async let queued: Void = client.send(.confirm)
        await #expect(throws: MiTVError.self) { try await first.value }
        do {
            try await queued
            Issue.record("失败后不应继续发送排队按键")
        } catch MiTVError.queueCancelled {
            // 失败后的确认键必须丢弃，避免晚到的操作选中错误内容。
        }
        #expect(sentKeys == ["left"])
    }

    @Test(arguments: ["{\"volume\":-1,\"maxVolume\":100}", "{\"volume\":101,\"maxVolume\":100}", "{\"volume\":0,\"maxVolume\":0}", "{\"volume\":25}", "{\"volume\":25,\"maxVolume\":100000}"])
    func rejectsInvalidVolumeReadings(_ json: String) {
        #expect(throws: DecodingError.self) { try JSONDecoder().decode(MiTVVolume.self, from: Data(json.utf8)) }
    }

    @Test func assistantVolume() throws {
        let data = Data(#"{"volum":25,"maxVolum":100}"#.utf8)
        let value = try JSONDecoder().decode(MiTVVolume.self, from: data)
        #expect(value.level == 25 && value.maximum == 100)
    }
}
