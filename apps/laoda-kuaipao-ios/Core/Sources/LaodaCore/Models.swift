import Foundation

public struct Capabilities: Decodable, Sendable {
    public let deviceControl: Bool
    public let agentExecution: Bool
    public let agentInput: Bool?
    public let agentMode: String?

    enum CodingKeys: String, CodingKey {
        case deviceControl = "device_control"
        case agentExecution = "agent_execution"
        case agentInput = "agent_input"
        case agentMode = "agent_mode"
    }
}

public enum InstructionSource: String, Codable, Sendable {
    case text, voice
}

public struct InstructionReceipt: Decodable, Sendable {
    public let id: String
    public let instruction: String
    public let source: InstructionSource
    public let status: String
    public let executionStatus: String
    public let receivedAt: UInt64
    public let message: String
    public let choices: [String]?
    enum CodingKeys: String, CodingKey {
        case id, instruction, source, status, message, choices
        case executionStatus = "execution_status", receivedAt = "received_at"
    }
}

public struct Health: Decodable, Sendable {
    public let status: String
    public let service: String
    public let version: String
    public let capabilities: Capabilities
}

public struct Device: Decodable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let room: String
    public let state: String
}

public struct DevicesResponse: Decodable, Sendable {
    public let devices: [Device]
}

public struct APIError: Decodable, LocalizedError, Sendable {
    public let code: String
    public let message: String
    public var errorDescription: String? { message }
}


public struct AgentRun: Decodable, Sendable, Identifiable {
    public struct Approval: Decodable, Sendable {
        public let target: String
        public let on: Bool
        public let expires_at: UInt64
    }
    public let id: String
    public let revision: UInt64
    public let status: String
    public let text: String
    public let approval: Approval?
    public let model: String?
    public var active: Bool { status == "running" || status == "waiting" }
}

public struct AgentModels: Decodable, Sendable {
    public let models: [String]
    public let selected: String
}

public struct CodexAccount: Decodable, Sendable {
    public let mode: String?
    public let pending, mine, failed, deviceLogin: Bool
    enum CodingKeys: String, CodingKey {
        case mode, pending, mine, failed
        case deviceLogin = "device_login"
    }
}

public struct CodexDeviceLogin: Decodable, Sendable {
    public let userCode: String
    public let verificationURL: URL
    enum CodingKeys: String, CodingKey {
        case userCode = "user_code", verificationURL = "verification_url"
    }

    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        userCode = try values.decode(String.self, forKey: .userCode)
        let url = try values.decode(String.self, forKey: .verificationURL)
        guard url == "https://auth.openai.com/codex/device", let target = URL(string: url),
              !userCode.isEmpty, userCode.utf8.count <= 64 else { throw HubClientError.invalidResponse }
        verificationURL = target
    }
}
