import Foundation
import Synchronization
import Testing
import LaodaCore
@testable import LaodaRemoteState

private let inventoryJSON = #"{"homes":[{"id":"home","name":"我的家","rooms":[],"shared":false}],"devices":[{"did":"lamp","name":"客厅灯","model":"test.light","online":true,"spec_type":"urn:miot-spec-v2:device:light:0:test:1","home_id":"home","home_name":"我的家","room_name":"客厅"}],"synced_at":1}"#
private let specJSON = #"{"type":"urn:miot-spec-v2:device:light:0:test:1","services":[{"iid":2,"type":"urn:miot-spec-v2:service:light:0:test:1","properties":[{"iid":1,"type":"urn:miot-spec-v2:property:on:0:test:1","format":"bool","access":["read","write"]},{"iid":2,"type":"urn:miot-spec-v2:property:brightness:0:test:1","format":"uint8","access":["read","write"],"value-range":[1,100,1]}],"actions":[{"iid":1,"type":"urn:miot-spec-v2:action:test:0:test:1","in":[]}]}]}"#

private final class MiotStateProtocol: URLProtocol, @unchecked Sendable {
    struct Fake: Sendable {
        var requests: [String] = []
        var authenticated = true
        var power = true
        var brightness: Int64 = 37
        var rejectWrites = false
        var rejectActions = false
        var loginDelay: Double = 0
    }
    static let fake = Mutex(Fake())
    private let stopped = Mutex(false)
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        let path = request.url!.path
        let output: (String, Double) = Self.fake.withLock { fake in
            fake.requests.append(path)
            switch path {
            case "/health": return (#"{"status":"ok","service":"牢大中枢","version":"test","capabilities":{"device_control":true,"agent_execution":false,"agent_input":true}}"#, 0)
            case "/v1/agent/runs/test-run":
                if fake.requests.contains("/v1/agent/runs/test-run/decision") {
                    return (#"{"id":"test-run","revision":6,"status":"completed","text":"客厅灯已开启","approval":null}"#, 0)
                }
                return (#"{"id":"test-run","revision":3,"status":"waiting","text":"请确认","approval":{"target":"客厅灯","on":true,"expires_at":1999999999}}"#, 0)
            case "/v1/agent/runs/test-run/decision":
                return (#"{"id":"test-run"}"#, 0)
            case "/v1/agent/tasks":
                return (#"{"id":"voice-receipt","instruction":"语音测试","source":"voice","status":"received","execution_status":"not_configured","received_at":1,"message":"已收到，本次未执行"}"#, 0)
            case "/v1/integrations/xiaomi": return ("{\"configured\":true,\"authenticated\":\(fake.authenticated)}", 0)
            case "/v1/integrations/xiaomi/inventory", "/v1/integrations/xiaomi/sync": return (inventoryJSON, 0)
            case "/v1/integrations/xiaomi/authorize":
                return (#"{"url":"https://account.xiaomi.com/oauth2/authorize?redirect_uri=http%3A%2F%2Fhomeassistant.local%3A8123%2Fapi%2Fwebhook%2Flaoda-zhongshu&state=test-state","expires_in":300}"#, fake.loginDelay)
            case "/v1/integrations/xiaomi/callback": fake.authenticated = true; return (#"{"authenticated":true}"#, 0)
            case "/v1/integrations/xiaomi/logout": fake.authenticated = false; return (#"{"authenticated":false}"#, 0)
            case "/v1/devices/lamp/specification": return (specJSON, 0)
            case "/v1/devices/lamp/properties/read":
                return ("{\"success\":true,\"results\":[{\"did\":\"lamp\",\"siid\":2,\"piid\":1,\"code\":0,\"value\":\(fake.power)},{\"did\":\"lamp\",\"siid\":2,\"piid\":2,\"code\":0,\"value\":\(fake.brightness)}]}", 0)
            case "/v1/devices/lamp/properties/write":
                if fake.rejectWrites { return (#"{"success":false,"results":[{"did":"lamp","siid":2,"piid":1,"code":-1}]}"#, 0) }
                fake.power = false
                return (#"{"success":true,"results":[{"did":"lamp","siid":2,"piid":1,"code":0}]}"#, 0)
            case "/v1/devices/lamp/actions":
                return ("{\"success\":\(!fake.rejectActions),\"result\":{\"code\":\(fake.rejectActions ? -1 : 0),\"out\":[]}}", 0)
            default: return ("{}", 0)
            }
        }
        DispatchQueue.global().asyncAfter(deadline: .now() + output.1) { [self] in
            guard !stopped.withLock({ $0 }) else { return }
            client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: nil)!, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: Data(output.0.utf8))
            client?.urlProtocolDidFinishLoading(self)
        }
    }
    override func stopLoading() { stopped.withLock { $0 = true } }
}

@MainActor @Suite(.serialized) struct MiotStateTests {
    private func setup() throws -> (HubStore, URLSession) {
        MiotStateProtocol.fake.withLock { $0 = .init() }
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [MiotStateProtocol.self]
        let session = URLSession(configuration: config)
        let defaults = UserDefaults(suiteName: "miottest-\(UUID().uuidString)")!
        return (HubStore(address: "http://127.0.0.1:8787", session: session, defaults: defaults), session)
    }

    @Test func pendingRunResumesOnlyOnOriginalHubAndClearsOnCompletion() async throws {
        let (_, session) = try setup()
        defer { session.invalidateAndCancel() }
        let address = "http://127.0.0.1:8787"
        let defaults = UserDefaults(suiteName: "pending-\(UUID().uuidString)")!
        let key = "agent.pending.\(address)"
        defaults.set("test-run", forKey: key)
        let hub = HubStore(address: address, session: session, defaults: defaults)
        #expect(hub.agentBusy)
        hub.address = "http://other.local"
        #expect(!hub.agentBusy)
        hub.address = address
        let monitor = Task { await hub.monitorRun() }
        defer { monitor.cancel() }
        for _ in 0..<100 where hub.currentRun == nil {
            try await Task.sleep(for: .milliseconds(10))
        }
        let run = try #require(hub.currentRun)
        #expect(run.approval?.target == "客厅灯" && run.approval?.on == true)
        await hub.updateRun(run, accept: true)
        #expect(hub.currentRun?.text == "客厅灯已开启")
        #expect(!hub.agentBusy && defaults.string(forKey: key) == nil)
        await hub.updateRun(run, accept: true)
        #expect(MiotStateProtocol.fake.withLock { $0.requests.filter { $0.hasSuffix("/decision") }.count } == 1)
    }

    @Test func voiceCanBeDeliveredWithoutClaimingAgentExecution() async throws {
        let (hub, session) = try setup()
        defer { session.invalidateAndCancel() }
        await hub.refresh()
        #expect(hub.canReceiveInstructions && hub.health?.capabilities.agentExecution == false)
        let receipt = try await hub.sendInstruction("语音测试", source: .voice, expectedAddress: hub.address)
        #expect(receipt.executionStatus == "not_configured")
        #expect(hub.agentMessage == "已收到，本次未执行")
        #expect(!hub.isSubmitting)
    }

    @Test func changedHubCannotReceiveAStaleVoiceInstruction() async throws {
        let (hub, session) = try setup()
        defer { session.invalidateAndCancel() }
        let previous = hub.address
        hub.address = "http://other-hub.local"
        do {
            _ = try await hub.sendInstruction("语音测试", source: .voice, expectedAddress: previous)
            Issue.record("Stale destination must be rejected")
        } catch { }
        #expect(!MiotStateProtocol.fake.withLock { $0.requests.contains("/v1/agent/tasks") })
    }

    @Test func unauthenticatedHubStillShowsConnectedAndAllowsLogin() async throws {
        let (hub, session) = try setup()
        defer { session.invalidateAndCancel() }
        MiotStateProtocol.fake.withLock { $0.authenticated = false }
        await hub.refresh()
        #expect(hub.health != nil)
        #expect(hub.xiaomiStatus?.authenticated == false)
        #expect(hub.homes.isEmpty)
        #expect(!MiotStateProtocol.fake.withLock { $0.requests.contains("/v1/integrations/xiaomi/inventory") })
    }

    @Test func loginCapturesCallbackAndImportsHomesWithoutHTTPRedirectResolution() async throws {
        let (hub, session) = try setup()
        defer { session.invalidateAndCancel() }
        MiotStateProtocol.fake.withLock { $0.authenticated = false }
        await hub.beginXiaomiLogin()
        #expect(hub.loginRequest != nil)
        await hub.completeXiaomiLogin(URL(string: "http://homeassistant.local:8123/api/webhook/laoda-zhongshu?state=test-state&code=fake-code")!)
        #expect(hub.loginRequest == nil)
        #expect(!hub.isLoggingIn)
        #expect(hub.homes.first?.name == "我的家")
        #expect(hub.visibleDevices.first?.name == "客厅灯")
        #expect(hub.errorMessage == nil)
        #expect(MiotStateProtocol.fake.withLock { $0.requests.filter { $0 == "/v1/integrations/xiaomi/callback" }.count } == 1)
    }

    @Test func invalidStateNeverReachesTheTokenExchange() async throws {
        let (hub, session) = try setup()
        defer { session.invalidateAndCancel() }
        await hub.beginXiaomiLogin()
        await hub.completeXiaomiLogin(URL(string: "http://homeassistant.local:8123/api/webhook/laoda-zhongshu?state=wrong&code=fake-code")!)
        #expect(hub.errorMessage != nil)
        #expect(!MiotStateProtocol.fake.withLock { $0.requests.contains("/v1/integrations/xiaomi/callback") })
    }

    @Test func changingHubWhileLoginIsLoadingDiscardsThePreviousResult() async throws {
        let (hub, session) = try setup()
        defer { session.invalidateAndCancel() }
        MiotStateProtocol.fake.withLock { $0.loginDelay = 0.05 }
        let task = Task { await hub.beginXiaomiLogin() }
        try await Task.sleep(for: .milliseconds(10))
        hub.address = "http://another.local:8787"
        await task.value
        #expect(hub.loginRequest == nil)
        #expect(!hub.isLoggingIn)
        #expect(!hub.isCompletingLogin)
    }

    @Test func logoutClearsHomesAndDevices() async throws {
        let (hub, session) = try setup()
        defer { session.invalidateAndCancel() }
        await hub.refresh()
        #expect(!hub.homes.isEmpty)
        await hub.logoutXiaomi()
        #expect(hub.homes.isEmpty)
        #expect(hub.visibleDevices.isEmpty)
        #expect(hub.xiaomiStatus?.authenticated == false)
    }

    private func deviceStore(session: URLSession) throws -> MiotDeviceStore {
        let device = try JSONDecoder().decode(MiotInventory.self, from: Data(inventoryJSON.utf8)).devices[0]
        return MiotDeviceStore(device: device, client: try HubClient(address: "http://127.0.0.1:8787", session: session))
    }

    @Test func failedWriteKeepsConfirmedValueAndDoesNotReadOrRetry() async throws {
        let (_, session) = try setup()
        defer { session.invalidateAndCancel() }
        let store = try deviceStore(session: session)
        await store.load()
        let service = store.specification!.services[0]
        MiotStateProtocol.fake.withLock { $0.rejectWrites = true; $0.requests = [] }
        await store.write(service: service, property: service.properties![0], value: .bool(false))
        #expect(store.values[.init(siid: 2, piid: 1)] == .bool(true))
        #expect(store.errorMessage != nil)
        #expect(MiotStateProtocol.fake.withLock { $0.requests } == ["/v1/devices/lamp/properties/write"])
    }

    @Test func successfulWriteReadsBackActualState() async throws {
        let (_, session) = try setup()
        defer { session.invalidateAndCancel() }
        let store = try deviceStore(session: session)
        await store.load()
        let service = store.specification!.services[0]
        await store.write(service: service, property: service.properties![0], value: .bool(false))
        #expect(store.values[.init(siid: 2, piid: 1)] == .bool(false))
        #expect(store.errorMessage == nil)
    }

    @Test func invalidDashboardValuesNeverReachTheDevice() async throws {
        let (_, session) = try setup()
        defer { session.invalidateAndCancel() }
        let store = try deviceStore(session: session)
        await store.load()
        let service = store.specification!.services[0]
        MiotStateProtocol.fake.withLock { $0.requests = [] }
        await store.write(service: service, property: service.properties![1], value: .integer(256))
        #expect(store.errorMessage != nil)
        await store.invoke(service: service, action: service.actions![0], input: [.bool(true)])
        #expect(store.actionMessage == nil)
        #expect(MiotStateProtocol.fake.withLock { $0.requests }.isEmpty)
        #expect(store.values[.init(siid: 2, piid: 2)] == .integer(37))
    }

    @Test func failedActionDoesNotShowSuccess() async throws {
        let (_, session) = try setup()
        defer { session.invalidateAndCancel() }
        let store = try deviceStore(session: session)
        await store.load()
        let service = store.specification!.services[0]
        MiotStateProtocol.fake.withLock { $0.rejectActions = true }
        await store.invoke(service: service, action: service.actions![0], input: [])
        #expect(store.actionMessage == nil)
        #expect(store.errorMessage != nil)
    }
}
