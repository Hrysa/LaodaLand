import Foundation
import Synchronization
import Testing
@_spi(Testing) import LaodaCore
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

private let tv = Mutex(FakeTV())

@MainActor @Suite(.serialized)
struct TVRemoteVolumeTests {
    private func connectedStore(appliesKeys: Bool = true, keysAvailable: Bool = true,
                                assistantAvailable: Bool = true, pollInterval: Duration = .seconds(3),
                                waitForVolume: Bool = true) async throws -> TVRemoteStore {
        tv.withLock { $0 = FakeTV(appliesKeys: appliesKeys, keysAvailable: keysAvailable, assistantAvailable: assistantAvailable) }
        let store = TVRemoteStore(address: "testing.local", pollInterval: pollInterval, makeClient: { _ in
            MiTVClient(sendKey: { key in
                tv.withLock { $0.keys.append(key.rawValue) }
                try await Task.sleep(for: .milliseconds(80))
                try tv.withLock {
                    guard $0.keysAvailable else { throw URLError(.cannotConnectToHost) }
                    if $0.appliesKeys {
                        if key == .volumeUp { $0.volume = min(100, $0.volume + 1) }
                        if key == .volumeDown { $0.volume = max(0, $0.volume - 1) }
                    }
                }
            }, readVolume: {
                let delay = tv.withLock { $0.actions.append("getVolume"); return $0.volumeDelay }
                try await Task.sleep(for: .seconds(delay))
                let level = try tv.withLock {
                    guard $0.assistantAvailable else { throw URLError(.cannotConnectToHost) }
                    return $0.volume
                }
                return try JSONDecoder().decode(MiTVVolume.self, from: Data("{\"volum\":\(level),\"maxVolum\":100}".utf8))
            }, setVolume: { target in
                tv.withLock { $0.targets.append(target) }
                try await Task.sleep(for: .milliseconds(80))
                tv.withLock { if $0.appliesKeys { $0.volume = target } }
            })
        })
        store.start()
        if waitForVolume {
            try await waitUntil { store.volume != nil || store.volumeError != nil }
        }
        return store
    }

    private func waitUntil(_ predicate: @MainActor () -> Bool) async throws {
        let deadline = ContinuousClock.now.advanced(by: .seconds(3))
        while !predicate() {
            guard ContinuousClock.now < deadline else { throw MiTVError.volumeTimeout }
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    @Test func horizontalRepeatWaitsAfterTheFirstKeyAndStopsOnRelease() async throws {
        let store = try await connectedStore()
        defer { store.stop() }
        store.beginHorizontalRepeat(.right)
        try await waitUntil { tv.withLock { !$0.keys.isEmpty } }
        try await Task.sleep(for: .milliseconds(105))
        #expect(tv.withLock { $0.keys } == ["right"])
        try await waitUntil { tv.withLock { $0.keys.count >= 3 } }
        store.endHorizontalRepeat(.right)
        let count = tv.withLock { $0.keys.count }
        try await Task.sleep(for: .milliseconds(240))
        #expect(tv.withLock { $0.keys } == Array(repeating: "right", count: count))
    }

    @Test func horizontalTapSendsOnceAndLeavingThePageCancelsFurtherRepeats() async throws {
        let store = try await connectedStore()
        defer { store.stop() }
        store.beginHorizontalRepeat(.left)
        store.endHorizontalRepeat(.left)
        try await waitUntil { store.pendingCount == 0 }
        try await Task.sleep(for: .milliseconds(110))
        #expect(tv.withLock { $0.keys } == ["left"])

        store.beginHorizontalRepeat(.right)
        try await waitUntil { tv.withLock { $0.keys.count >= 2 } }
        store.stop()
        let count = tv.withLock { $0.keys.count }
        try await Task.sleep(for: .milliseconds(240))
        #expect(tv.withLock { $0.keys.count } == count)
    }

    @Test func sliderUsesLatestTargetInsteadOfQueuedOldGoal() async throws {
        let store = try await connectedStore()
        defer { store.stop() }
        store.setTargetVolume(30)
        try await waitUntil { tv.withLock { !$0.targets.isEmpty } }
        store.beginVolumeEditing()
        store.setTargetVolume(24)
        try await waitUntil { !store.isAdjustingVolume }
        #expect(store.volume?.level == 24)
        #expect(store.targetVolume == nil)
        #expect(store.volumeError == nil)
        #expect(tv.withLock { $0.targets } == [30, 24])
        #expect(tv.withLock { $0.keys.isEmpty })
    }

    @Test func draggingAppliesVolumeBeforeFingerIsReleased() async throws {
        let store = try await connectedStore()
        defer { store.stop() }
        store.beginVolumeEditing()
        store.setTargetVolume(26)
        try await waitUntil { !store.isAdjustingVolume }
        // 尚未调用 endVolumeEditing，真实状态逻辑已经完成音量调节。
        #expect(store.volume?.level == 26)
        #expect(tv.withLock { $0.volume } == 26)
        #expect(tv.withLock { $0.targets } == [26])
        store.endVolumeEditing(26)
        try await waitUntil { !store.isAdjustingVolume }
        #expect(tv.withLock { $0.targets } == [26])
    }

    @Test func rapidDragUpdatesDoNotQueueIntermediateTargets() async throws {
        let store = try await connectedStore()
        defer { store.stop() }
        store.beginVolumeEditing()
        store.setTargetVolume(40)
        try await waitUntil { tv.withLock { !$0.targets.isEmpty } }
        for target in [60, 70, 30, 29, 28, 27, 24] { store.setTargetVolume(target) }
        try await waitUntil { !store.isAdjustingVolume }
        #expect(store.volume?.level == 24)
        #expect(tv.withLock { $0.targets } == [40, 24])
        #expect(tv.withLock { $0.keys.isEmpty })
        store.endVolumeEditing(24)
        try await waitUntil { !store.isAdjustingVolume }
    }

    @Test func stoppingBeforeAdjustmentStartsDoesNotCreateNetworkTask() async throws {
        let store = try await connectedStore()
        store.beginVolumeEditing()
        store.setTargetVolume(35)
        store.stop()
        try await Task.sleep(for: .milliseconds(50))
        #expect(tv.withLock { $0.keys.isEmpty })
        #expect(tv.withLock { $0.targets.isEmpty })
        #expect(!store.isAdjustingVolume)
    }

    @Test func leavingPageCancelsFurtherVolumeSteps() async throws {
        let store = try await connectedStore()
        defer { store.stop() }
        store.setTargetVolume(40)
        try await waitUntil { tv.withLock { !$0.targets.isEmpty } }
        store.stop()
        try await Task.sleep(for: .milliseconds(250))
        #expect(tv.withLock { $0.targets.count } == 1)
        #expect(!store.isAdjustingVolume)
        #expect(store.volume == nil)
    }

    @Test func unchangedTelevisionDoesNotReceiveEndlessVolumeRequests() async throws {
        let store = try await connectedStore(appliesKeys: false)
        defer { store.stop() }
        store.setTargetVolume(30)
        try await waitUntil { !store.isAdjustingVolume }
        #expect(store.volume?.level == 25)
        #expect(store.volumeError != nil)
        #expect(store.targetVolume == nil)
        #expect(tv.withLock { $0.targets } == [30])
        #expect(tv.withLock { $0.keys.isEmpty })
    }

    @Test func invalidSliderTargetDoesNotChangeTelevision() async throws {
        let store = try await connectedStore()
        defer { store.stop() }
        store.setTargetVolume(101)
        #expect(!store.isAdjustingVolume)
        #expect(tv.withLock { $0.keys.isEmpty })
        #expect(store.volume?.level == 25)
    }
    @Test func startupAndVolumeSyncDoNotProbeConnections() async throws {
        let store = try await connectedStore(pollInterval: .milliseconds(30))
        defer { store.stop() }
        try await waitUntil { tv.withLock { $0.actions.count >= 2 } }
        #expect(tv.withLock { $0.actions.allSatisfy { $0 == "getVolume" } })
        #expect(tv.withLock { $0.keys.isEmpty })
    }

    @Test func keysSendImmediatelyBeforeAnyVolumeReply() async throws {
        let store = try await connectedStore(waitForVolume: false)
        defer { store.stop() }
        tv.withLock { $0.volumeDelay = 0.3 }
        store.press(.right)
        try await waitUntil { store.pendingCount == 0 }
        #expect(store.volume == nil)
        #expect(store.lastKey == .right)
        #expect(tv.withLock { $0.keys } == ["right"])
    }

    @Test func failedReadDoesNotBlockPowerOrVolumeButtons() async throws {
        let store = try await connectedStore(assistantAvailable: false)
        defer { store.stop() }
        #expect(store.volume == nil && store.volumeError != nil)
        store.press(.power)
        try await waitUntil { store.pendingCount == 0 }
        store.press(.power)
        try await waitUntil { store.pendingCount == 0 }
        store.press(.volumeUp)
        try await waitUntil { store.pendingCount == 0 }
        #expect(tv.withLock { $0.keys } == ["power", "power", "volumeup"])
        #expect(store.lastKey == .volumeUp)
    }

    @Test func failedKeyCanBeRetriedWithoutReinitializing() async throws {
        let store = try await connectedStore(keysAvailable: false)
        defer { store.stop() }
        store.press(.right)
        try await waitUntil { store.pendingCount == 0 }
        #expect(store.errorMessage != nil)
        tv.withLock { $0.keysAvailable = true }
        store.press(.right)
        try await waitUntil { store.pendingCount == 0 }
        #expect(tv.withLock { $0.keys } == ["right", "right"])
        #expect(store.lastKey == .right && store.errorMessage == nil)
    }
}
