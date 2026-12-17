import Foundation
import Observation
import LaodaCore

@MainActor @Observable
final class HubStore {
    var address: String {
        didSet {
            defaults.set(address, forKey: "hub.address")
            generation = UUID()
            cachedClient = nil
            currentRun = nil
            agentHomeID = ""
            modelOverride = defaults.string(forKey: "agent.model.\(address)") ?? ""
            codexAccount = nil
            deviceLogin = nil
            agentModels = nil
            modelError = nil
            loadingModels = false
            choices = []
            pendingID = defaults.string(forKey: "agent.pending.\(address)")
            selectedHomeID = defaults.string(forKey: "hub.selectedHome.\(address)") ?? ""
            isUpdatingRun = false
            health = nil
            devices = []
            homes = []
            xiaomiDevices = []
            xiaomiStatus = nil
            loginRequest = nil
            usesNativeLogin = false
            isLoading = false
            isLoggingIn = false
            isCompletingLogin = false
            errorMessage = nil
            agentMessage = nil
        }
    }
    private(set) var health: Health?
    private(set) var devices: [Device] = []
    private(set) var homes: [MiotHome] = []
    private(set) var xiaomiDevices: [MiotDevice] = []
    private(set) var xiaomiStatus: XiaomiStatus?
    private(set) var loginRequest: XiaomiAuthorization?
    private(set) var usesNativeLogin = false
    @ObservationIgnored var startNativeAuthorization: ((XiaomiAuthorization) -> Bool)?
    private(set) var isLoggingIn = false
    private(set) var isCompletingLogin = false
    var selectedHomeID: String = "" {
        didSet { defaults.set(selectedHomeID, forKey: "hub.selectedHome.\(address)") }
    }
    var visibleDevices: [MiotDevice] {
        selectedHomeID.isEmpty ? xiaomiDevices : xiaomiDevices.filter { $0.homeID == selectedHomeID }
    }
    @ObservationIgnored private let session: URLSession
    @ObservationIgnored private let defaults: UserDefaults
    private var generation = UUID()
    private(set) var isLoading = false
    private(set) var isSubmitting = false
    var errorMessage: String?
    var agentMessage: String?
    @ObservationIgnored private var cachedClient: HubClient?
    private(set) var codexAccount: CodexAccount?
    private(set) var deviceLogin: CodexDeviceLogin?
    private(set) var agentModels: AgentModels?
    private(set) var loadingModels = false
    private(set) var modelError: String?
    var agentHomeID = "" {
        didSet { if oldValue != agentHomeID { choices = [] } }
    }
    var modelOverride = "" {
        didSet { defaults.set(modelOverride, forKey: "agent.model.\(address)") }
    }
    var usesModel: Bool {
        let mode = health?.capabilities.agentMode
        return mode == "codex" || mode == "responses"
    }
    private(set) var pendingID: String?
    private(set) var currentRun: AgentRun?
    private(set) var choices: [String] = []
    private(set) var isUpdatingRun = false
    var agentBusy: Bool { isSubmitting || pendingID != nil || isUpdatingRun }

    init(address: String? = nil, session: URLSession = .shared, defaults: UserDefaults = .standard) {
        self.session = session
        self.defaults = defaults
        let fallback = Bundle.main.object(forInfoDictionaryKey: "LaodaDefaultHubAddress") as? String ?? "http://localhost:8787"
        var saved = address ?? defaults.string(forKey: "hub.address") ?? fallback
        #if os(iOS) && !targetEnvironment(simulator)
        if URL(string: saved)?.host == "localhost" || URL(string: saved)?.host == "127.0.0.1" { saved = fallback }
        #endif
        self.address = saved
        modelOverride = defaults.string(forKey: "agent.model.\(saved)") ?? ""
        pendingID = defaults.string(forKey: "agent.pending.\(saved)")
        selectedHomeID = defaults.string(forKey: "hub.selectedHome.\(saved)") ?? ""
    }

    func client() throws -> HubClient {
        if let cachedClient { return cachedClient }
        let result = try HubClient(address: address, session: session)
        cachedClient = result
        return result
    }

    func pair(code: String, address draft: String) async {
        let original = generation
        do {
            let paired = try await HubClient.pair(address: draft, qr: code)
            guard original == generation else { return }
            address = paired
            await refresh()
        } catch {
            if original == generation { errorMessage = error.localizedDescription }
        }
    }

    private func track(_ id: String?) {
        defaults.set(id, forKey: "agent.pending.\(address)")
        pendingID = id
    }

    func monitorRun() async {
        let original = generation
        guard let id = pendingID else { return }
        while !Task.isCancelled && original == generation && id == pendingID {
            do {
                let run = try await client().run(id)
                guard original == generation, pendingID == id, !Task.isCancelled else { return }
                if currentRun?.id != id || run.revision >= (currentRun?.revision ?? 0) {
                    currentRun = run
                    agentMessage = nil
                }
                if !run.active { track(nil); return }
            } catch {
                guard original == generation, pendingID == id, !Task.isCancelled else { return }
                if let api = error as? APIError, api.code == "run_not_found" {
                    track(nil)
                    currentRun = nil
                    agentMessage = api.message
                    return
                }
                agentMessage = "任务状态暂时不可用，正在重连。"
            }
            do { try await Task.sleep(for: .milliseconds(currentRun?.status == "running" ? 600 : 1800)) }
            catch { return }
        }
    }

    func updateRun(_ run: AgentRun, accept: Bool?) async {
        guard pendingID == run.id, !isUpdatingRun, currentRun?.revision == run.revision else { return }
        let original = generation
        isUpdatingRun = true
        defer { if original == generation { isUpdatingRun = false } }
        do {
            try await client().updateRun(run, accept: accept)
            guard original == generation, pendingID == run.id else { return }
            agentMessage = "已提交，正在更新状态…"
            let latest = try await client().run(run.id)
            guard original == generation, pendingID == run.id,
                  latest.revision >= (currentRun?.revision ?? 0) else { return }
            currentRun = latest
            agentMessage = nil
            if !latest.active { track(nil) }
        } catch {
            if original == generation { agentMessage = error.localizedDescription }
        }
    }

    enum ModelAction { case refresh, login, cancel }

    func refreshModels(_ action: ModelAction = .refresh) async {
        guard usesModel, !loadingModels else { return }
        let original = generation
        loadingModels = true
        modelError = nil
        defer { if original == generation { loadingModels = false } }
        do {
            let client = try client()
            guard await client.paired else { throw InstructionSubmissionError.pairing }
            guard generation == original else { return }
            if health?.capabilities.agentMode == "codex" {
                if action == .login {
                    let login = try await client.loginToCodex()
                    guard generation == original else { return }
                    deviceLogin = login
                } else if action == .cancel {
                    try await client.cancelCodexLogin()
                    guard generation == original else { return }
                    deviceLogin = nil
                }
                let account = try await client.codexAccount()
                guard generation == original else { return }
                codexAccount = account
                if !account.mine { deviceLogin = nil }
                guard account.mode != nil else { agentModels = nil; return }
            }
            let models = try await client.agentModels()
            guard generation == original else { return }
            agentModels = models
            if !models.models.contains(modelOverride) { modelOverride = "" }
        } catch {
            guard generation == original, !Task.isCancelled else { return }
            modelError = error.localizedDescription
        }
    }

    func refresh(syncDevices: Bool = false) async {
        guard !isLoading else { return }
        isLoading = true
        errorMessage = nil
        let requestedGeneration = generation
        defer { if generation == requestedGeneration { isLoading = false } }
        do {
            let client = try client()
            let connected = try await client.health()
            guard generation == requestedGeneration else { return }
            health = connected
            let status = try await client.xiaomiStatus()
            guard generation == requestedGeneration else { return }
            xiaomiStatus = status
            if status.authenticated {
                let inventory = try await (syncDevices ? client.syncXiaomi() : client.xiaomiInventory())
                guard generation == requestedGeneration else { return }
                homes = inventory.homes
                if !homes.contains(where: { $0.id == agentHomeID }) { agentHomeID = "" }
                xiaomiDevices = inventory.devices
                if !selectedHomeID.isEmpty && !homes.contains(where: { $0.id == selectedHomeID }) { selectedHomeID = "" }
            } else {
                homes = []
                agentHomeID = ""
                xiaomiDevices = []
            }
        } catch is CancellationError {
            return
        } catch {
            guard generation == requestedGeneration else { return }
            errorMessage = error.localizedDescription
        }
    }

    func beginXiaomiLogin() async {
        guard !isLoggingIn else { return }
        isLoggingIn = true
        errorMessage = nil
        let requestedGeneration = generation
        do {
            let request = try await client().authorizeXiaomi()
            guard generation == requestedGeneration else { return }
            loginRequest = request
            usesNativeLogin = startNativeAuthorization?(request) ?? false
        } catch {
            guard generation == requestedGeneration else { return }
            isLoggingIn = false
            errorMessage = error.localizedDescription
        }
    }

    func completeXiaomiLogin(_ callbackURL: URL) async {
        guard let request = loginRequest, !isCompletingLogin else { return }
        let requestedGeneration = generation
        isCompletingLogin = true
        defer { if generation == requestedGeneration { isCompletingLogin = false; isLoggingIn = false } }
        do {
            let credentials = try request.credentials(from: callbackURL)
            let client = try client()
            loginRequest = nil
            try await client.completeXiaomiLogin(credentials)
            guard generation == requestedGeneration else { return }
            await refresh(syncDevices: true)
        } catch {
            guard generation == requestedGeneration else { return }
            loginRequest = nil
            errorMessage = error.localizedDescription
        }
    }

    func cancelXiaomiLogin(error: String? = nil) {
        loginRequest = nil
        usesNativeLogin = false
        if !isCompletingLogin { isLoggingIn = false }
        if let error { errorMessage = error }
    }

    func fallbackToWebLogin() { usesNativeLogin = false }

    func logoutXiaomi() async {
        guard !isLoading && !isLoggingIn else { return }
        let requestedGeneration = generation
        isLoading = true
        defer { if generation == requestedGeneration { isLoading = false } }
        do {
            try await client().logoutXiaomi()
            guard generation == requestedGeneration else { return }
            agentHomeID = ""
            homes = []; xiaomiDevices = []; selectedHomeID = ""
            let status = try await client().xiaomiStatus()
            guard generation == requestedGeneration else { return }
            xiaomiStatus = status
        } catch {
            guard generation == requestedGeneration else { return }
            errorMessage = error.localizedDescription
        }
    }

    func autoConnect(_ discovered: [DiscoveredHub]) async {
        guard URL(string: address)?.scheme != "https", health == nil, !isLoggingIn, let first = discovered.first, first.address != address else { return }
        let host = URL(string: address)?.host ?? ""
        let fallback = Bundle.main.object(forInfoDictionaryKey: "LaodaDefaultHubAddress") as? String
        guard host == "localhost" || host == "127.0.0.1" || host.hasPrefix("laoda-zhongshu-") || address == fallback else { return }
        address = first.address
        await refresh()
    }

    var canReceiveInstructions: Bool { health?.capabilities.agentInput == true || health?.capabilities.agentExecution == true }

    func sendInstruction(_ instruction: String, source: InstructionSource = .text, expectedAddress: String? = nil) async throws -> InstructionReceipt {
        guard !agentBusy else { throw InstructionSubmissionError.busy }
        guard expectedAddress == nil || expectedAddress == address else { throw InstructionSubmissionError.addressChanged }
        guard canReceiveInstructions else { throw InstructionSubmissionError.unavailable }
        let text = instruction.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { throw InstructionSubmissionError.empty }
        isSubmitting = true
        agentMessage = nil
        let original = generation
        currentRun = nil
        choices = []
        defer { isSubmitting = false }
        do {
            let client = try client()
            let receipt: InstructionReceipt
            let execute = health?.capabilities.agentExecution == true
            let id = UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
            if execute {
                guard await client.paired else { throw InstructionSubmissionError.pairing }
                guard original == generation else { throw InstructionSubmissionError.addressChanged }
                let localHome = selectedHomeID.isEmpty && homes.count == 1 ? homes[0].id : selectedHomeID
                let homeID = usesModel ? agentHomeID : localHome
                guard usesModel || !homeID.isEmpty || health?.capabilities.agentMode == "demo" else { throw InstructionSubmissionError.home }
                // Remember the id before POST, but poll only once submission returns.
                // A lost response should lead to a lookup, never a second command.
                let key = "agent.pending.\(address)"
                defaults.set(id, forKey: key)
                do {
                    receipt = try await client.startRun(id: id, instruction: text, source: source, homeID: homeID,
                                                        model: usesModel && !modelOverride.isEmpty ? modelOverride : nil)
                } catch {
                    if error is APIError {
                        if defaults.string(forKey: key) == id { defaults.removeObject(forKey: key) }
                    } else if original == generation {
                        track(id)
                    }
                    throw error
                }
                guard original == generation else { throw InstructionSubmissionError.addressChanged }
                track(id)
                guard receipt.id == id, receipt.executionStatus == "running" else { throw HubClientError.invalidResponse }
            } else {
                receipt = try await client.submit(instruction: text, source: source)
            }
            guard original == generation else { throw InstructionSubmissionError.addressChanged }
            guard receipt.status == "received", receipt.instruction == text, receipt.source == source else {
                throw HubClientError.invalidResponse
            }
            if execute {
                choices = receipt.choices ?? []
            }
            agentMessage = receipt.message
            return receipt
        } catch {
            if original == generation { agentMessage = error.localizedDescription }
            throw error
        }
    }

    func submit(_ instruction: String) async {
        do { _ = try await sendInstruction(instruction) }
        catch { if !(error is CancellationError) { agentMessage = error.localizedDescription } }
    }
}

private enum InstructionSubmissionError: LocalizedError {
    case busy, addressChanged, unavailable, empty, pairing, home
    var errorDescription: String? {
        switch self {
        case .pairing: "请先到设置扫码配对牢大中枢。"
        case .home: "请先登录米家并选择一个家庭。"
        case .busy: "上一条指令正在提交，请稍候。"
        case .addressChanged: "中枢地址已更改，本次指令未向新中枢发送。"
        case .unavailable: "请连接支持接收指令的中枢。"
        case .empty: "指令不能为空。"
        }
    }
}

