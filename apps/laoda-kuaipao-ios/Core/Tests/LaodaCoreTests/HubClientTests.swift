import Foundation
import Testing
@testable import LaodaCore

@Test(arguments: ["localhost:8787", "ftp://localhost", "http://localhost/api", "http://user:secret@localhost", "http://localhost?token=x", "http://localhost#fragment", "http://localhost:0", "http://localhost:70000"])
func rejectsInvalidHubAddress(_ address: String) {
    #expect(throws: HubClientError.self) { try HubClient(address: address) }
}

@Test(arguments: ["http://127.0.0.1:8787", "https://hub.example.com/", "  http://localhost:8787  ", "http://[::1]:8787"])
func acceptsHubOrigin(_ address: String) throws {
    _ = try HubClient(address: address)
}

@Test func decodesServiceContract() throws {
    let data = Data(#"{"status":"ok","service":"牢大中枢","version":"0.1.0","capabilities":{"device_control":false,"agent_execution":false}}"#.utf8)
    let health = try JSONDecoder().decode(Health.self, from: data)
    #expect(health.service == "牢大中枢")
    #expect(!health.capabilities.deviceControl)
    #expect(!health.capabilities.agentExecution)
    let error = try JSONDecoder().decode(APIError.self, from: Data(#"{"code":"agent_executor_not_configured","message":"尚未接入 Agent 执行器"}"#.utf8))
    #expect(error.localizedDescription == "尚未接入 Agent 执行器")
}

/// 显式设置 LAODA_TEST_URL 时，使用真实 Rust 服务验证两端协议。
@Test func liveHubContract() async throws {
    guard let address = ProcessInfo.processInfo.environment["LAODA_TEST_URL"] else { return }
    let client = try HubClient(address: address)
    let health = try await client.health()
    #expect(health.status == "ok")
    #expect(try await client.devices().isEmpty)
    let receipt = try await client.submit(instruction: "测试指令")
    #expect(receipt.status == "received")
    #expect(receipt.executionStatus == "not_configured")
}

@Test func responsesModelContract() throws {
    let decoder = JSONDecoder()
    let models = try decoder.decode(AgentModels.self, from: Data(#"{"models":["a","b"],"selected":"b"}"#.utf8))
    #expect(models.selected == "b")
    #expect(models.models == ["a", "b"])
}

@Test func unpairedClientCannotQueryModels() async throws {
    let client = try HubClient(address: "http://127.0.0.1:8787")
    await #expect(throws: HubClientError.self) { try await client.agentModels() }
}
