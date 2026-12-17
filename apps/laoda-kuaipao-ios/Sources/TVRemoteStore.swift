import Foundation
import Observation
import LaodaCore

@MainActor @Observable
final class TVRemoteStore {
    private(set) var address: String
    private(set) var pendingCount = 0
    private(set) var lastKey: MiTVKey?
    private(set) var errorMessage: String?
    private(set) var volume: MiTVVolume?
    private(set) var targetVolume: Int?
    private(set) var volumeError: String?
    private(set) var isAdjustingVolume = false

    @ObservationIgnored private var client: MiTVClient?
    @ObservationIgnored private var commands: [UUID: Task<Void, Never>] = [:]
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private var active = false
    @ObservationIgnored private var horizontalKey: MiTVKey?
    @ObservationIgnored private var horizontalRepeat: Task<Void, Never>?
    @ObservationIgnored private var volumeMonitoring: Task<Void, Never>?
    @ObservationIgnored private var volumeAdjustment: Task<Void, Never>?
    @ObservationIgnored private var volumeEditing = false
    @ObservationIgnored private let pollInterval: Duration
    @ObservationIgnored private let makeClient: @Sendable (String) throws -> MiTVClient

    init(address: String? = nil, pollInterval: Duration = .seconds(3), makeClient: @escaping @Sendable (String) throws -> MiTVClient = { try MiTVClient(address: $0) }) {
        self.address = address ?? UserDefaults.standard.string(forKey: "tv.address") ?? "192.168.100.12"
        self.makeClient = makeClient
        self.pollInterval = pollInterval
    }

    func configure(_ address: String) throws {
        _ = try MiTVEndpoint(address: address)
        stop()
        self.address = address.trimmingCharacters(in: .whitespacesAndNewlines)
        UserDefaults.standard.set(self.address, forKey: "tv.address")
        start()
    }

    func start() {
        stop()
        active = true
        errorMessage = nil
        lastKey = nil
        volumeError = nil
        do {
            let client = try makeClient(address)
            self.client = client
            startVolumeMonitoring(client, current: generation)
        } catch {
            errorMessage = Self.message(for: error)
        }
    }

    func stop() {
        stopHorizontalRepeat()
        active = false
        generation += 1
        for task in commands.values { task.cancel() }
        commands.removeAll()
        pendingCount = 0
        client = nil
        volumeMonitoring?.cancel()
        volumeMonitoring = nil
        volumeAdjustment?.cancel()
        volumeAdjustment = nil
        volume = nil
        targetVolume = nil
        isAdjustingVolume = false
        volumeEditing = false
    }

    func press(_ key: MiTVKey) {
        guard active, let client, pendingCount < 4 else { return }
        if (key == .volumeUp || key == .volumeDown), let volume {
            let next = (targetVolume ?? volume.level) + (key == .volumeUp ? 1 : -1)
            setTargetVolume(min(volume.maximum, max(0, next)))
            return
        }
        if key == .power {
            targetVolume = nil
            volumeAdjustment?.cancel()
        }
        let id = UUID()
        let current = generation
        pendingCount += 1
        commands[id] = Task {
            defer {
                if current == generation {
                    commands[id] = nil
                    pendingCount = commands.count
                }
            }
            do {
                try await client.send(key)
                try Task.checkCancellation()
                guard active, current == generation else { return }
                lastKey = key
                errorMessage = nil
                if key == .volumeUp || key == .volumeDown {
                    await refreshVolume(client, current: current)
                }
            } catch is CancellationError {
                return
            } catch let error as MiTVError {
                guard active, current == generation else { return }
                if case .busy = error { return }
                errorMessage = Self.message(for: error)
            } catch {
                guard active, current == generation else { return }
                errorMessage = Self.message(for: error)
            }
        }
    }

    func beginHorizontalRepeat(_ key: MiTVKey) {
        guard active, key == .left || key == .right, horizontalKey != key else { return }
        stopHorizontalRepeat()
        horizontalKey = key
        press(key)
        horizontalRepeat = Task { [weak self] in
            var delay: Duration = .milliseconds(170)
            while !Task.isCancelled {
                do { try await Task.sleep(for: delay) } catch { return }
                guard let self, self.active, self.horizontalKey == key else { return }
                // Leave any slow request alone. Avoid delivering a backlog after release.
                if self.pendingCount == 0 { self.press(key) }
                delay = .milliseconds(85)
            }
        }
    }

    func endHorizontalRepeat(_ key: MiTVKey) {
        if horizontalKey == key { stopHorizontalRepeat() }
    }

    private func stopHorizontalRepeat() {
        horizontalRepeat?.cancel()
        horizontalRepeat = nil
        horizontalKey = nil
    }

    func beginVolumeEditing() {
        volumeEditing = true
    }

    func endVolumeEditing(_ target: Int) {
        volumeEditing = false
        setTargetVolume(target)
    }

    func setTargetVolume(_ target: Int) {
        guard active, let client, let volume,
              (0...volume.maximum).contains(target) else { return }
        targetVolume = target
        volumeError = nil
        guard volumeAdjustment == nil else { return }
        let current = generation
        isAdjustingVolume = true
        lastKey = nil
        volumeAdjustment = Task {
            defer {
                if current == generation {
                    volumeAdjustment = nil
                    targetVolume = nil
                    isAdjustingVolume = false
                }
            }
            let deadline = ContinuousClock.now.advanced(by: .seconds(30))
            do {
                while active, current == generation {
                    // 合并手指的高频变化，只发当前最新目标；最多一个设置请求在途。
                    try await Task.sleep(for: .milliseconds(40))
                    try Task.checkCancellation()
                    guard active, current == generation, let target = targetVolume,
                          let volume = self.volume else { break }
                    if volume.level == target { break }
                    guard ContinuousClock.now < deadline else { throw MiTVError.volumeTimeout }
                    let observed = try await client.setVolume(target, maximum: volume.maximum)
                    guard active, current == generation else { return }
                    self.volume = observed
                }
            } catch is CancellationError {
                return
            } catch {
                guard active, current == generation else { return }
                volumeError = Self.message(for: error)
                // 请求可能已到达电视，读回实际值；不重放失败按键。
                await refreshVolume(client, current: current, preserveError: true)
            }
        }
    }

    private func startVolumeMonitoring(_ client: MiTVClient, current: Int) {
        volumeMonitoring = Task {
            await refreshVolume(client, current: current)
            do {
                while !Task.isCancelled, active, current == generation {
                    try await Task.sleep(for: pollInterval)
                    if !volumeEditing, !isAdjustingVolume, pendingCount == 0 {
                        await refreshVolume(client, current: current)
                    }
                }
            } catch { /* 页面关闭时停止音量同步。 */ }
        }
    }

    private func refreshVolume(_ client: MiTVClient, current: Int, preserveError: Bool = false) async {
        do {
            let observed = try await client.volume()
            try Task.checkCancellation()
            guard active, current == generation else { return }
            volume = observed
            if !preserveError { volumeError = nil }
        } catch {
            guard !Task.isCancelled, active, current == generation else { return }
            volume = nil
            if !preserveError { volumeError = "无法读取电视音量，可重试读取或使用音量加减按钮。" }
        }
    }

    private static func message(for error: any Error) -> String {
        if let error = error as? URLError {
            switch error.code {
            case .timedOut: return "电视响应超时，请确认电视已开机后再次操作。"
            case .notConnectedToInternet, .cannotConnectToHost, .cannotFindHost, .networkConnectionLost:
                return "无法连接电视。请确认同一 Wi-Fi，并在 iPhone 设置中允许牢大快跑访问本地网络。"
            default: break
            }
        }
        return error.localizedDescription
    }
}

