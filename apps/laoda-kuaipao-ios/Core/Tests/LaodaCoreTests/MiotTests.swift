import Foundation
import Synchronization
import Testing
@testable import LaodaCore

private func authorization() throws -> XiaomiAuthorization {
    var url = URLComponents(string: "https://account.xiaomi.com/oauth2/authorize")!
    url.queryItems = [.init(name: "redirect_uri", value: "http://homeassistant.local:8123/api/webhook/laoda-zhongshu"),
                      .init(name: "state", value: "test-state")]
    let data = try JSONSerialization.data(withJSONObject: ["url": url.url!.absoluteString, "expires_in": 300])
    return try JSONDecoder().decode(XiaomiAuthorization.self, from: data)
}

@Test func capturesOAuthCallbackWithoutResolvingHomeAssistantHostname() throws {
    let login = try authorization()
    let callback = URL(string: "http://homeassistant.local:8123/api/webhook/laoda-zhongshu?state=test-state&code=example-code")!
    #expect(login.matchesCallback(callback))
    let credentials = try login.credentials(from: callback)
    #expect(credentials.code == "example-code")
    #expect(credentials.state == "test-state")
    #expect(try JSONSerialization.jsonObject(with: JSONEncoder().encode(credentials)) as? [String: String]
            == ["state": "test-state", "code": "example-code"])
}

@Test(arguments: [
    "http://evil.local:8123/api/webhook/laoda-zhongshu?state=test-state&code=x",
    "http://homeassistant.local:8124/api/webhook/laoda-zhongshu?state=test-state&code=x",
    "http://homeassistant.local:8123/wrong?state=test-state&code=x",
    "http://homeassistant.local:8123/api/webhook/laoda-zhongshu?state=wrong&code=x",
    "http://homeassistant.local:8123/api/webhook/laoda-zhongshu?state=test-state&code=x&code=y",
    "http://homeassistant.local:8123/api/webhook/laoda-zhongshu?state=test-state&state=test-state&code=x",
    "http://homeassistant.local:8123/api/webhook/laoda-zhongshu?state=test-state&code=x#fragment",
    "http://homeassistant.local:8123/api/webhook/laoda-zhongshu?state=test-state&error=access_denied",
])
func rejectsMismatchedOrAmbiguousOAuthCallbacks(_ callback: String) throws {
    let login = try authorization()
    #expect(throws: MiotInputError.self) { try login.credentials(from: URL(string: callback)!) }
}

@Test func preservesMiotJSONTypesAndValidatesUserInput() throws {
    let values: [JSONValue] = [.bool(false), .integer(37), .number(3.5), .string("hello"), .null, .array([.bool(true)])]
    #expect(try JSONDecoder().decode([JSONValue].self, from: JSONEncoder().encode(values)) == values)
    #expect(try JSONValue.parse("false", format: "bool") == .bool(false))
    #expect(try JSONValue.parse(" 42 ", format: "uint8") == .integer(42))
    #expect(throws: MiotInputError.self) { try JSONValue.parse("-1", format: "uint8") }
    #expect(throws: MiotInputError.self) { try JSONValue.parse("256", format: "uint8") }
    #expect(throws: MiotInputError.self) { try JSONValue.parse("nan", format: "float") }
}

@Test func nativeAppAuthorizationPreservesTheHubsOAuthBinding() throws {
    let original = try authorization()
    var parts = URLComponents(url: original.url, resolvingAgainstBaseURL: false)!
    parts.queryItems! += [.init(name: "client_id", value: "2882303761520251711"),
                         .init(name: "device_id", value: "ha.0123456789abcdef0123456789abcdef")]
    let data = try JSONSerialization.data(withJSONObject: ["url": parts.url!.absoluteString, "expires_in": 300])
    let login = try JSONDecoder().decode(XiaomiAuthorization.self, from: data)
    let native = try login.nativeAuthorizationURL
    #expect(native.scheme == "mihomeoauth")
    let query = URLComponents(url: native, resolvingAgainstBaseURL: false)!.queryItems!
    #expect(query.first { $0.name == "device_id" }?.value == "ha.0123456789abcdef0123456789abcdef")
    #expect(query.first { $0.name == "state" }?.value == "test-state")
    #expect(query.first { $0.name == "callback_scheme" }?.value == "mipassport2882303761520251711")
    let callback = URL(string: "mipassport2882303761520251711://authorize?state=test-state&code=native-code")!
    let normalized = try login.normalizedNativeCallback(callback)
    #expect(try login.credentials(from: normalized).code == "native-code")
    #expect(throws: MiotInputError.self) {
        try login.normalizedNativeCallback(URL(string: "mipassport2882303761520251711://authorize?state=wrong&code=native-code")!)
    }
}

@Test func decodesCapabilitiesForNativeControlsAndOrderedActionInputs() throws {
    let spec = try JSONDecoder().decode(MiotSpecification.self, from: Data(#"{"type":"urn:miot-spec-v2:device:light:0000A001:test:1","services":[{"iid":2,"type":"urn:miot-spec-v2:service:light:00007802:test:1","properties":[{"iid":1,"type":"urn:miot-spec-v2:property:on:00000006:test:1","format":"bool","access":["read","write"]},{"iid":2,"type":"urn:miot-spec-v2:property:brightness:0000000D:test:1","format":"uint8","access":["read","write"],"value-range":[1,100,1],"unit":"percentage"}],"actions":[{"iid":1,"type":"urn:miot-spec-v2:action:test:0:test:1","in":[2,1]}]}]}"#.utf8))
    let service = try #require(spec.services.first)
    #expect(service.displayName == "灯光")
    #expect(service.properties?[0].displayName == "开关")
    #expect(service.properties?[1].sliderRange == 1...100)
    #expect(service.properties?[1].formatted(.integer(37)) == "37%")
    #expect(service.actions?.first?.input == [2, 1])
}

private final class MiotHubProtocol: URLProtocol, @unchecked Sendable {
    struct State: Sendable {
        var requests: [URLRequest] = []
        var status = 200
        var response = "{}"
    }
    static let state = Mutex(State())
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        let response = Self.state.withLock { state -> (Int, String) in
            state.requests.append(request)
            return (state.status, state.response)
        }
        client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: response.0, httpVersion: "HTTP/1.1", headerFields: nil)!, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: Data(response.1.utf8))
        client?.urlProtocolDidFinishLoading(self)
    }
    override func stopLoading() {}
}

@Suite(.serialized) struct MiotHubClientTests {
    private func client(response: String, status: Int = 200) throws -> (HubClient, URLSession) {
        MiotHubProtocol.state.withLock { $0 = .init(status: status, response: response) }
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [MiotHubProtocol.self]
        let session = URLSession(configuration: config)
        return (try HubClient(address: "http://127.0.0.1:8787", session: session), session)
    }

    @Test func decodesVoiceDeliveryReceiptWithoutClaimingExecution() async throws {
        let (client, session) = try client(response: #"{"id":"receipt","instruction":"语音测试","source":"voice","status":"received","execution_status":"not_configured","received_at":1,"message":"已收到，本次未执行"}"#, status: 202)
        defer { session.invalidateAndCancel() }
        let result = try await client.submit(instruction: "语音测试", source: .voice)
        #expect(result.source == .voice && result.executionStatus == "not_configured")
        #expect(result.instruction == "语音测试")
        let request = try #require(MiotHubProtocol.state.withLock { $0.requests.first })
        #expect(request.httpMethod == "POST" && request.url?.path == "/v1/agent/tasks")
    }

    @Test func writePreservesFalseAndKeepsDeviceIDInOnePathSegment() async throws {
        let (client, session) = try client(response: #"{"success":false,"results":[{"did":"device/1","siid":2,"piid":1,"code":-1}]}"#)
        defer { session.invalidateAndCancel() }
        let response = try await client.writeProperties(deviceID: "device/1", properties: [.init(siid: 2, piid: 1, value: .bool(false))])
        #expect(!response.success)
        let request = try #require(MiotHubProtocol.state.withLock { $0.requests.first })
        #expect(request.url?.absoluteString == "http://127.0.0.1:8787/v1/devices/device%2F1/properties/write")
        #expect(request.httpMethod == "POST")
        // URLSession can move httpBody to a stream; encoding is also tested by the model round trip.
    }

    @Test func actionRejectionIsReturnedForTheUIToDisplay() async throws {
        let (client, session) = try client(response: #"{"success":false,"result":{"code":-704030013,"out":[]}}"#)
        defer { session.invalidateAndCancel() }
        let result = try await client.invokeAction(deviceID: "123", siid: 2, aiid: 1, input: [.string("hello"), .bool(true)])
        #expect(!result.success)
        #expect(result.result.code == -704030013)
    }

    @Test func reportsHubAPIErrorWithoutPretendingLoginSucceeded() async throws {
        let (client, session) = try client(response: #"{"code":"xiaomi_login_required","message":"请先登录米家"}"#, status: 401)
        defer { session.invalidateAndCancel() }
        do {
            _ = try await client.xiaomiInventory()
            Issue.record("401 must be rejected")
        } catch let error as APIError { #expect(error.code == "xiaomi_login_required") }
    }
}
