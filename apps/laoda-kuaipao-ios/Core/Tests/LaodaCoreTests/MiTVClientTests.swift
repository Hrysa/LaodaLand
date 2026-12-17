import Foundation
import Synchronization
import Testing
@testable import LaodaCore

struct TVStubReply: Sendable {
    var status = 200
    var json = #"{"status":0,"msg":"success"}"#
    var delay: TimeInterval = 0
}

private struct TVStubState: Sendable {
    var replies: [TVStubReply] = []
    var requests: [URLRequest] = []
}

private final class TVStubProtocol: URLProtocol, @unchecked Sendable {
    static let state = Mutex(TVStubState())
    private let stopped = Mutex(false)

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        let reply = Self.state.withLock {
            $0.requests.append(request)
            return $0.replies.isEmpty ? TVStubReply() : $0.replies.removeFirst()
        }
        DispatchQueue.global().asyncAfter(deadline: .now() + reply.delay) { [self] in
            guard !stopped.withLock({ $0 }) else { return }
            let response = HTTPURLResponse(url: request.url!, statusCode: reply.status,
                                           httpVersion: "HTTP/1.1", headerFields: ["Content-Type": "text/json"])!
            client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: Data(reply.json.utf8))
            client?.urlProtocolDidFinishLoading(self)
        }
    }

    override func stopLoading() { stopped.withLock { $0 = true } }
}

@Suite(.serialized)
struct MiTVClientTests {
    private func stub(_ replies: [TVStubReply] = []) throws -> (MiTVClient, URLSession) {
        TVStubProtocol.state.withLock { $0 = TVStubState(replies: replies) }
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [TVStubProtocol.self]
        let session = URLSession(configuration: config)
        return (try MiTVClient(address: "television.local", session: session, transport: .legacyHTTP), session)
    }

    private func waitForFirstRequest() async throws {
        for _ in 0..<1000 {
            if TVStubProtocol.state.withLock({ !$0.requests.isEmpty }) { return }
            try await Task.sleep(for: .milliseconds(1))
        }
        throw MiTVError.invalidResponse
    }

    private var sentKeys: [String] {
        TVStubProtocol.state.withLock {
            $0.requests.compactMap { request in
                URLComponents(url: request.url!, resolvingAgainstBaseURL: false)?
                    .queryItems?.first(where: { $0.name == "keycode" })?.value
            }
        }
    }

    @Test(arguments: ["", "https://television.local", "http://tv.local/controller", "http://user:pass@tv.local", "tv.local?keycode=power", "tv.local#fragment", "tv.local:0", "tv.local:65536"])
    func invalidAddresses(_ address: String) {
        #expect(throws: MiTVError.self) { try MiTVEndpoint(address: address) }
    }

    @Test func endpointAndKeyMappings() throws {
        #expect(try MiTVEndpoint(address: "192.168.100.12").origin.absoluteString == "http://192.168.100.12:6095")
        #expect(try MiTVEndpoint(address: " http://tv.local:6095/ ").origin.host == "tv.local")
        #expect(MiTVKey.allCases.map(\.rawValue) == ["up", "down", "left", "right", "enter", "back", "home", "menu", "volumeup", "volumedown", "power"])
    }

    @Test func probeOnlyReadsDeviceIdentity() async throws {
        let (client, session) = try stub([.init(json: #"{"status":0,"data":{"devicename":"小米电视 A65","feature":["power"]}}"#)])
        defer { session.invalidateAndCancel() }
        #expect(try await client.probe().name == "小米电视 A65")
        let request = try #require(TVStubProtocol.state.withLock { $0.requests.first })
        #expect(request.url?.path == "/request")
        #expect(request.url?.query == "action=isalive")
        #expect(sentKeys.isEmpty)
    }

    @Test func probeAcceptsStringEncodedData() async throws {
        let body = #"{"status":0,"data":"{\"devicename\":\"小米电视\"}"}"#
        let (client, session) = try stub([.init(json: body)])
        defer { session.invalidateAndCancel() }
        #expect(try await client.probe().name == "小米电视")
    }

    @Test func repeatedKeysAreNotCachedOrRewritten() async throws {
        let (client, session) = try stub()
        defer { session.invalidateAndCancel() }
        try await client.send(.menu)
        try await client.send(.menu)
        #expect(sentKeys == ["menu", "menu"])
        let requests = TVStubProtocol.state.withLock { $0.requests }
        #expect(requests.allSatisfy { $0.url?.path == "/controller" && $0.url?.query == "action=keyevent&keycode=menu" })
        #expect(requests.allSatisfy { $0.cachePolicy == .reloadIgnoringLocalCacheData })
    }

    @Test func keysRemainInOrder() async throws {
        let (client, session) = try stub([.init(delay: 0.15)])
        defer { session.invalidateAndCancel() }
        let first = Task { try await client.send(.left) }
        try await waitForFirstRequest()
        async let second: Void = client.send(.confirm)
        try await first.value
        try await second
        #expect(sentKeys == ["left", "enter"])
    }

    @Test func cancelledQueuedKeyIsNotSent() async throws {
        let (client, session) = try stub([.init(delay: 0.15)])
        defer { session.invalidateAndCancel() }
        let first = Task { try await client.send(.left) }
        try await waitForFirstRequest()
        let second = Task { try await client.send(.power) }
        second.cancel()
        try await first.value
        await #expect(throws: CancellationError.self) { try await second.value }
        #expect(sentKeys == ["left"])
    }

    @Test func failuresDiscardPendingKeysWithoutRetry() async throws {
        let (client, session) = try stub([.init(json: #"{"status":1,"msg":"denied"}"#, delay: 0.2)])
        defer { session.invalidateAndCancel() }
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

    @Test(arguments: [TVStubReply(status: 404, json: ""), TVStubReply(status: 302, json: ""), TVStubReply(json: "<html>OK</html>"), TVStubReply(json: #"{"status":-1,"msg":"unsupported"}"#)])
    func doesNotTreatHTTP200OrHTMLAsSuccess(_ reply: TVStubReply) async throws {
        let (client, session) = try stub([reply])
        defer { session.invalidateAndCancel() }
        await #expect(throws: MiTVError.self) { try await client.send(.home) }
        #expect(sentKeys == ["home"])
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["LAODA_TV_TEST_ADDRESS"] != nil))
    func liveProbeDoesNotSendKeys() async throws {
        let address = try #require(ProcessInfo.processInfo.environment["LAODA_TV_TEST_ADDRESS"])
        let client = try MiTVClient(address: address)
        #expect(try await !client.probe().name.isEmpty)
    }

    private func volumeReply(_ level: Int, max: Int = 100) -> TVStubReply {
        .init(json: "{\"status\":0,\"data\":{\"stream\":\"music\",\"volume\":\(level),\"maxVolume\":\(max)}}")
    }

    @Test func readsActualVolumeFromModernController() async throws {
        let (client, session) = try stub([volumeReply(25)])
        defer { session.invalidateAndCancel() }
        let volume = try await client.volume()
        #expect(volume.level == 25 && volume.maximum == 100)
        #expect(TVStubProtocol.state.withLock { $0.requests.first?.url?.query } == "action=getvolume")
        #expect(sentKeys.isEmpty)
    }

    @Test(arguments: ["{\"volume\":-1,\"maxVolume\":100}", "{\"volume\":101,\"maxVolume\":100}", "{\"volume\":0,\"maxVolume\":0}", "{\"volume\":25}", "{\"volume\":25,\"maxVolume\":100000}"])
    func rejectsInvalidVolumeReadings(_ json: String) async throws {
        let (client, session) = try stub([.init(json: "{\"status\":0,\"data\":\(json)}")])
        defer { session.invalidateAndCancel() }
        await #expect(throws: MiTVError.self) { try await client.volume() }
        #expect(sentKeys.isEmpty)
    }

    @Test func sameVolumeDoesNotSendKeys() async throws {
        let (client, session) = try stub([volumeReply(25)])
        defer { session.invalidateAndCancel() }
        #expect(try await client.stepVolume(towards: 25).level == 25)
        #expect(sentKeys.isEmpty)
    }

    @Test(arguments: [24, 26])
    func volumeStepReadsBackActualResult(_ target: Int) async throws {
        let (client, session) = try stub([volumeReply(25), .init(), volumeReply(target)])
        defer { session.invalidateAndCancel() }
        let actual = try await client.stepVolume(towards: target)
        #expect(actual.level == target)
        #expect(sentKeys == [target > 25 ? "volumeup" : "volumedown"])
        #expect(TVStubProtocol.state.withLock { $0.requests.count } == 3)
    }

    @Test(arguments: [-1, 101])
    func outOfRangeTargetDoesNotSendKeys(_ target: Int) async throws {
        let (client, session) = try stub([volumeReply(25)])
        defer { session.invalidateAndCancel() }
        await #expect(throws: MiTVError.self) { try await client.stepVolume(towards: target) }
        #expect(sentKeys.isEmpty)
    }

    @Test func unchangedVolumeStopsAfterOneKey() async throws {
        let (client, session) = try stub([volumeReply(25), .init(), volumeReply(25), volumeReply(25)])
        defer { session.invalidateAndCancel() }
        do {
            _ = try await client.stepVolume(towards: 30)
            Issue.record("未变化的音量不能当作已到达目标")
        } catch MiTVError.volumeUnchanged {}
        #expect(sentKeys == ["volumeup"])
    }

    @Test func delayedVolumeReadDoesNotRepeatKey() async throws {
        let (client, session) = try stub([volumeReply(25), .init(), volumeReply(25), volumeReply(26)])
        defer { session.invalidateAndCancel() }
        #expect(try await client.stepVolume(towards: 30).level == 26)
        #expect(sentKeys == ["volumeup"])
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["LAODA_TV_TEST_ADDRESS"] != nil))
    func liveVolumeIsReadOnly() async throws {
        let address = try #require(ProcessInfo.processInfo.environment["LAODA_TV_TEST_ADDRESS"])
        let client = try MiTVClient(address: address)
        let volume = try await client.volume()
        #expect((0...volume.maximum).contains(volume.level))
    }
}

