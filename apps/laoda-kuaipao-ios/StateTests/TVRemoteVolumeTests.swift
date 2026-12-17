import Foundation
import Synchronization
import Testing
import LaodaCore
@testable import LaodaRemoteState

private struct FakeTV: Sendable {
    var volume = 25
    var actions: [String] = []
    var volumeDelay: TimeInterval = 0
    var keys: [String] = []
    var targets: [Int] = []
    var appliesKeys = true
    var keysAvailable = true
    var assistantAvailable = true
}

private final class VolumeTVProtocol: URLProtocol, @unchecked Sendable {
    static let tv = Mutex(FakeTV())
    private let stopped = Mutex(false)
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        let query = URLComponents(url: request.url!, resolvingAgainstBaseURL: false)!.queryItems!
        let action = query.first { $0.name == "action" }!.value!
        let key = query.first { $0.name == "keycode" }?.value
        let delay = Self.tv.withLock {
            $0.actions.append(action)
            if let key { $0.keys.append(key) }
            return key == nil ? $0.volumeDelay : 0.08
        }
        DispatchQueue.global().asyncAfter(deadline: .now() + delay) { [self] in
            guard !stopped.withLock({ $0 }) else { return }
            let available = Self.tv.withLock { key == nil ? $0.assistantAvailable : $0.keysAvailable }
            guard available else {
                client?.urlProtocol(self, didFailWithError: URLError(.cannotConnectToHost))
                return
            }
            let json: String = Self.tv.withLock {
                if action == "isalive" {
                    return #"{"status":0,"data":{"devicename":"本机测试电视"}}"#
                }
                if action == "getvolume" {
                    return "{\"status\":0,\"data\":{\"volume\":\($0.volume),\"maxVolume\":100}}"
                }
                if $0.appliesKeys {
                    if key == "volumeup" { $0.volume = min(100, $0.volume + 1) }
                    if key == "volumedown" { $0.volume = max(0, $0.volume - 1) }
                }
                return #"{"status":0,"data":{}}"#
            }
            let response = HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: nil)!
            client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: Data(json.utf8))
            client?.urlProtocolDidFinishLoading(self)
        }
    }

    override func stopLoading() { stopped.withLock { $0 = true } }
}

@MainActor @Suite(.serialized)
struct TVRemoteVolumeTests {
    private func connectedStore(appliesKeys: Bool = true, keysAvailable: Bool = true,
                                assistantAvailable: Bool = true, pollInterval: Duration = .seconds(3),
                                waitForVolume: Bool = true) async throws -> (TVRemoteStore, URLSession) {
        VolumeTVProtocol.tv.withLock { $0 = FakeTV(appliesKeys: appliesKeys, keysAvailable: keysAvailable, assistantAvailable: assistantAvailable) }
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [VolumeTVProtocol.self]
        let session = URLSession(configuration: config)
        let store = TVRemoteStore(address: "testing.local", pollInterval: pollInterval, makeClient: {
            try MiTVClient(address: $0, session: session, volumeSetter: { target in
                VolumeTVProtocol.tv.withLock { $0.targets.append(target) }
                try await Task.sleep(for: .milliseconds(80))
                VolumeTVProtocol.tv.withLock { if $0.appliesKeys { $0.volume = target } }
            }, transport: .legacyHTTP)
        })
        store.start()
        if waitForVolume {
            try await waitUntil { store.volume != nil || store.volumeError != nil }
        }
        return (store, session)
    }

    private func waitUntil(_ predicate: @MainActor () -> Bool) async throws {
        let deadline = ContinuousClock.now.advanced(by: .seconds(3))
        while !predicate() {
            guard ContinuousClock.now < deadline else { throw MiTVError.volumeTimeout }
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    @Test func horizontalRepeatWaitsAfterTheFirstKeyAndStopsOnRelease() async throws {
        let (store, session) = try await connectedStore()
        defer { store.stop(); session.invalidateAndCancel() }
        store.beginHorizontalRepeat(.right)
        try await waitUntil { VolumeTVProtocol.tv.withLock { !$0.keys.isEmpty } }
        try await Task.sleep(for: .milliseconds(105))
        #expect(VolumeTVProtocol.tv.withLock { $0.keys } == ["right"])
        try await waitUntil { VolumeTVProtocol.tv.withLock { $0.keys.count >= 3 } }
        store.endHorizontalRepeat(.right)
        let count = VolumeTVProtocol.tv.withLock { $0.keys.count }
        try await Task.sleep(for: .milliseconds(240))
        #expect(VolumeTVProtocol.tv.withLock { $0.keys } == Array(repeating: "right", count: count))
    }

    @Test func horizontalTapSendsOnceAndLeavingThePageCancelsFurtherRepeats() async throws {
        let (store, session) = try await connectedStore()
        defer { store.stop(); session.invalidateAndCancel() }
        store.beginHorizontalRepeat(.left)
        store.endHorizontalRepeat(.left)
        try await waitUntil { store.pendingCount == 0 }
        try await Task.sleep(for: .milliseconds(110))
        #expect(VolumeTVProtocol.tv.withLock { $0.keys } == ["left"])

        store.beginHorizontalRepeat(.right)
        try await waitUntil { VolumeTVProtocol.tv.withLock { $0.keys.count >= 2 } }
        store.stop()
        let count = VolumeTVProtocol.tv.withLock { $0.keys.count }
        try await Task.sleep(for: .milliseconds(240))
        #expect(VolumeTVProtocol.tv.withLock { $0.keys.count } == count)
    }

    @Test func sliderUsesLatestTargetInsteadOfQueuedOldGoal() async throws {
        let (store, session) = try await connectedStore()
        defer { store.stop(); session.invalidateAndCancel() }
        store.setTargetVolume(30)
        try await waitUntil { VolumeTVProtocol.tv.withLock { !$0.targets.isEmpty } }
        store.beginVolumeEditing()
        store.setTargetVolume(24)
        try await waitUntil { !store.isAdjustingVolume }
        #expect(store.volume?.level == 24)
        #expect(store.targetVolume == nil)
        #expect(store.volumeError == nil)
        #expect(VolumeTVProtocol.tv.withLock { $0.targets } == [30, 24])
        #expect(VolumeTVProtocol.tv.withLock { $0.keys.isEmpty })
    }

    @Test func draggingAppliesVolumeBeforeFingerIsReleased() async throws {
        let (store, session) = try await connectedStore()
        defer { store.stop(); session.invalidateAndCancel() }
        store.beginVolumeEditing()
        store.setTargetVolume(26)
        try await waitUntil { !store.isAdjustingVolume }
        // 尚未调用 endVolumeEditing，真实状态逻辑已经完成音量调节。
        #expect(store.volume?.level == 26)
        #expect(VolumeTVProtocol.tv.withLock { $0.volume } == 26)
        #expect(VolumeTVProtocol.tv.withLock { $0.targets } == [26])
        store.endVolumeEditing(26)
        try await waitUntil { !store.isAdjustingVolume }
        #expect(VolumeTVProtocol.tv.withLock { $0.targets } == [26])
    }

    @Test func rapidDragUpdatesDoNotQueueIntermediateTargets() async throws {
        let (store, session) = try await connectedStore()
        defer { store.stop(); session.invalidateAndCancel() }
        store.beginVolumeEditing()
        store.setTargetVolume(40)
        try await waitUntil { VolumeTVProtocol.tv.withLock { !$0.targets.isEmpty } }
        for target in [60, 70, 30, 29, 28, 27, 24] { store.setTargetVolume(target) }
        try await waitUntil { !store.isAdjustingVolume }
        #expect(store.volume?.level == 24)
        #expect(VolumeTVProtocol.tv.withLock { $0.targets } == [40, 24])
        #expect(VolumeTVProtocol.tv.withLock { $0.keys.isEmpty })
        store.endVolumeEditing(24)
        try await waitUntil { !store.isAdjustingVolume }
    }

    @Test func stoppingBeforeAdjustmentStartsDoesNotCreateNetworkTask() async throws {
        let (store, session) = try await connectedStore()
        store.beginVolumeEditing()
        store.setTargetVolume(35)
        store.stop()
        session.invalidateAndCancel()
        try await Task.sleep(for: .milliseconds(50))
        #expect(VolumeTVProtocol.tv.withLock { $0.keys.isEmpty })
        #expect(VolumeTVProtocol.tv.withLock { $0.targets.isEmpty })
        #expect(!store.isAdjustingVolume)
    }

    @Test func leavingPageCancelsFurtherVolumeSteps() async throws {
        let (store, session) = try await connectedStore()
        defer { store.stop(); session.invalidateAndCancel() }
        store.setTargetVolume(40)
        try await waitUntil { VolumeTVProtocol.tv.withLock { !$0.targets.isEmpty } }
        store.stop()
        try await Task.sleep(for: .milliseconds(250))
        #expect(VolumeTVProtocol.tv.withLock { $0.targets.count } == 1)
        #expect(!store.isAdjustingVolume)
        #expect(store.volume == nil)
    }

    @Test func unchangedTelevisionDoesNotReceiveEndlessVolumeRequests() async throws {
        let (store, session) = try await connectedStore(appliesKeys: false)
        defer { store.stop(); session.invalidateAndCancel() }
        store.setTargetVolume(30)
        try await waitUntil { !store.isAdjustingVolume }
        #expect(store.volume?.level == 25)
        #expect(store.volumeError != nil)
        #expect(store.targetVolume == nil)
        #expect(VolumeTVProtocol.tv.withLock { $0.targets } == [30])
        #expect(VolumeTVProtocol.tv.withLock { $0.keys.isEmpty })
    }

    @Test func invalidSliderTargetDoesNotChangeTelevision() async throws {
        let (store, session) = try await connectedStore()
        defer { store.stop(); session.invalidateAndCancel() }
        store.setTargetVolume(101)
        #expect(!store.isAdjustingVolume)
        #expect(VolumeTVProtocol.tv.withLock { $0.keys.isEmpty })
        #expect(store.volume?.level == 25)
    }
    @Test func startupAndVolumeSyncDoNotProbeConnections() async throws {
        let (store, session) = try await connectedStore(pollInterval: .milliseconds(30))
        defer { store.stop(); session.invalidateAndCancel() }
        try await waitUntil { VolumeTVProtocol.tv.withLock { $0.actions.count >= 2 } }
        #expect(VolumeTVProtocol.tv.withLock { $0.actions.allSatisfy { $0 == "getvolume" } })
        #expect(VolumeTVProtocol.tv.withLock { $0.keys.isEmpty })
    }

    @Test func keysSendImmediatelyBeforeAnyVolumeReply() async throws {
        let (store, session) = try await connectedStore(waitForVolume: false)
        defer { store.stop(); session.invalidateAndCancel() }
        VolumeTVProtocol.tv.withLock { $0.volumeDelay = 0.3 }
        store.press(.right)
        try await waitUntil { store.pendingCount == 0 }
        #expect(store.volume == nil)
        #expect(store.lastKey == .right)
        #expect(VolumeTVProtocol.tv.withLock { $0.keys } == ["right"])
    }

    @Test func failedReadDoesNotBlockPowerOrVolumeButtons() async throws {
        let (store, session) = try await connectedStore(assistantAvailable: false)
        defer { store.stop(); session.invalidateAndCancel() }
        #expect(store.volume == nil && store.volumeError != nil)
        store.press(.power)
        try await waitUntil { store.pendingCount == 0 }
        store.press(.power)
        try await waitUntil { store.pendingCount == 0 }
        store.press(.volumeUp)
        try await waitUntil { store.pendingCount == 0 }
        #expect(VolumeTVProtocol.tv.withLock { $0.keys } == ["power", "power", "volumeup"])
        #expect(store.lastKey == .volumeUp)
        #expect(VolumeTVProtocol.tv.withLock { !$0.actions.contains("isalive") })
    }

    @Test func failedKeyCanBeRetriedWithoutReinitializing() async throws {
        let (store, session) = try await connectedStore(keysAvailable: false)
        defer { store.stop(); session.invalidateAndCancel() }
        store.press(.right)
        try await waitUntil { store.pendingCount == 0 }
        #expect(store.errorMessage != nil)
        VolumeTVProtocol.tv.withLock { $0.keysAvailable = true }
        store.press(.right)
        try await waitUntil { store.pendingCount == 0 }
        #expect(VolumeTVProtocol.tv.withLock { $0.keys } == ["right", "right"])
        #expect(store.lastKey == .right && store.errorMessage == nil)
    }
}
