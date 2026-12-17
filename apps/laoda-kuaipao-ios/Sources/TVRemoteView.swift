import SwiftUI
import UIKit
import CoreHaptics
import OSLog
import LaodaCore

extension MiTVKey {
    var title: String {
        switch self {
        case .up: "向上"
        case .down: "向下"
        case .left: "向左"
        case .right: "向右"
        case .confirm: "确定"
        case .back: "返回"
        case .home: "主页"
        case .menu: "菜单"
        case .volumeUp: "音量加"
        case .volumeDown: "音量减"
        case .power: "电源"
        }
    }
}

struct TVRemoteView: View {
    @Environment(TVRemoteStore.self) private var remote
    @Environment(\.scenePhase) private var scenePhase
    @State private var showsAddress = false
    @State private var showsVolume = false
    private let haptics = RemoteHaptics.shared

    private let controlScale: CGFloat = 2.0 / 3.0

    var body: some View {
        NavigationStack {
            GeometryReader { geometry in
                let panelWidth = min(440, geometry.size.width - 32)
                ZStack {
                    controls(width: panelWidth)
                        .fixedSize(horizontal: false, vertical: true)
                        .scaleEffect(controlScale, anchor: .bottomTrailing)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                        .padding(.trailing, 16)
                        .padding(.bottom, 16)
                }
                .frame(width: geometry.size.width, height: geometry.size.height)
            }
            .overlayPreferenceValue(VolumeButtonAnchor.self) { volumeOverlay($0) }
            .background(Color(.systemGroupedBackground))
            .navigationTitle("小米电视")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("电视地址", systemImage: "network") { haptics.play(); showsAddress = true }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button("电源", systemImage: "power") { haptics.play(); remote.press(.power) }
                        .tint(.red).buttonRepeatBehavior(.disabled)
                }
            }
            .sheet(isPresented: $showsAddress) { TVAddressSheet() }
            .overlay(alignment: .top) {
                if let error = remote.errorMessage {
                    Text(error).font(.footnote).foregroundStyle(.red)
                        .padding(12).background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16))
                        .padding(.horizontal, 16)
                }
            }
            .onAppear { haptics.prepare(); remote.start() }
            .onDisappear { showsVolume = false; remote.stop(); haptics.stop() }
            .onChange(of: scenePhase) { _, phase in
                if phase == .active { haptics.prepare(); remote.start() }
                else { showsVolume = false; remote.stop(); haptics.stop() }
            }
        }
    }

    private func controls(width: CGFloat) -> some View {
        let directionScale = width / 280
        let directionKeySize = 72 * directionScale
        return VStack(spacing: 22) {
            VStack(spacing: 12 * directionScale) {
                key(.up, symbol: "chevron.up", repeats: true, diameter: directionKeySize)
                HStack(spacing: 12 * directionScale) {
                    HorizontalRemoteKey(key: .left, symbol: "chevron.left", diameter: directionKeySize)
                    key(.confirm, symbol: nil, prominent: true, diameter: directionKeySize)
                    HorizontalRemoteKey(key: .right, symbol: "chevron.right", diameter: directionKeySize)
                }
                key(.down, symbol: "chevron.down", repeats: true, diameter: directionKeySize)
            }
            .padding(20 * directionScale)
            .frame(width: width)
            .background(.background, in: RoundedRectangle(cornerRadius: 36 * directionScale))

            HStack(spacing: 0) {
                Button { haptics.play(); setVolumePresented(!showsVolume) } label: {
                    Image(systemName: remote.volume?.level == 0 ? "speaker.slash.fill" : "speaker.wave.2.fill")
                        .font(.system(size: 24, weight: .semibold))
                        .frame(width: 72, height: 72).contentShape(Circle())
                }
                .buttonStyle(RemoteKeyStyle(prominent: false, haptics: haptics))
                .accessibilityLabel("电视音量")
                .accessibilityHint("打开竖向音量滑条")
                .anchorPreference(key: VolumeButtonAnchor.self, value: .bounds) { $0 }
                Spacer(minLength: 0)
                key(.home, symbol: "house")
                Spacer(minLength: 0)
                key(.back, symbol: "arrow.uturn.backward")
                Spacer(minLength: 0)
                key(.menu, symbol: "line.3.horizontal")
            }
            .frame(width: width)
        }
        .frame(width: width)
    }

    @ViewBuilder private func volumeOverlay(_ anchor: Anchor<CGRect>?) -> some View {
        if showsVolume, let anchor {
            GeometryReader { geometry in
                let button = geometry[anchor]
                ZStack(alignment: .topLeading) {
                    Color.clear.contentShape(Rectangle())
                        .onTapGesture { setVolumePresented(false) }
                        .accessibilityHidden(true)
                    VolumePanelLayout(button: button) {
                        TVVolumePanel()
                            .fixedSize(horizontal: true, vertical: true)
                            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 40))
                            .shadow(color: .black.opacity(0.16), radius: 14, y: 5)
                            .accessibilityElement(children: .contain)
                            .accessibilityAddTraits(.isModal)
                            .accessibilityAction(.escape) { setVolumePresented(false) }
                    }
                }
                .frame(width: geometry.size.width, height: geometry.size.height)
            }
            .transition(.identity)
            .transaction { $0.disablesAnimations = true }
        }
    }

    private func setVolumePresented(_ presented: Bool) {
        var transaction = Transaction(animation: nil)
        transaction.disablesAnimations = true
        withTransaction(transaction) { showsVolume = presented }
    }

    private func key(_ key: MiTVKey, symbol: String?, repeats: Bool = false, prominent: Bool = false, diameter: CGFloat = 72) -> some View {
        Button {
            haptics.play()
            remote.press(key)
        } label: {
            Group {
                if let symbol {
                    Image(systemName: symbol).font(.system(size: diameter / 3, weight: .semibold))
                } else {
                    Text(key.title).font(.system(size: diameter * 17 / 72, weight: .semibold))
                }
            }
            .frame(width: diameter, height: diameter)
            .contentShape(Circle())
        }
        .buttonStyle(RemoteKeyStyle(prominent: prominent, haptics: haptics))
        .buttonRepeatBehavior(repeats ? .enabled : .disabled)
        .accessibilityLabel(key.title)
    }
}

private struct VolumeButtonAnchor: PreferenceKey {
    static var defaultValue: Anchor<CGRect>? { nil }
    static func reduce(value: inout Anchor<CGRect>?, nextValue: () -> Anchor<CGRect>?) {
        value = nextValue() ?? value
    }
}

/// Measure and place in the same layout pass so the first interactive frame is correctly positioned.
private struct VolumePanelLayout: Layout {
    let button: CGRect

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard let panel = subviews.first else { return }
        let size = panel.sizeThatFits(.unspecified)
        let inset = min(12.0, bounds.width / 2)
        let minimumX = bounds.minX + size.width / 2 + inset
        let maximumX = max(minimumX, bounds.maxX - size.width / 2 - inset)
        let x = min(max(minimumX, bounds.minX + button.midX), maximumX)
        let bottom = max(bounds.minY + size.height + 12, bounds.minY + button.minY - 10)
        panel.place(at: CGPoint(x: x, y: bottom), anchor: .bottom, proposal: ProposedViewSize(size))
    }
}

private struct TVVolumePanel: View {
    @Environment(TVRemoteStore.self) private var remote
    @State private var draft = 0.0
    @State private var dragStart = 0.0
    @State private var editing = false
    private let haptics = RemoteHaptics.shared

    private let trackHeight: CGFloat = 260
    private var maximum: Double { Double(max(1, remote.volume?.maximum ?? 100)) }
    private var fraction: Double { min(1, max(0, draft / maximum)) }

    var body: some View {
        VStack(spacing: 12) {
            ZStack(alignment: .bottom) {
                RoundedRectangle(cornerRadius: 28, style: .continuous)
                    .fill(.ultraThinMaterial)
                    .overlay(Color.black.opacity(0.45))
                Rectangle()
                    .fill(.white)
                    .frame(height: trackHeight * fraction)
                Image(systemName: draft < 1 ? "speaker.slash.fill" : "speaker.wave.2.fill")
                    .font(.system(size: 25, weight: .medium))
                    .foregroundStyle(fraction > 0.2 ? .black.opacity(0.75) : .white.opacity(0.85))
                    .padding(.bottom, 25)
                if remote.volume == nil && remote.volumeError == nil {
                    ProgressView().tint(.white).frame(maxHeight: .infinity)
                }
            }
            .frame(width: 82, height: trackHeight)
            .clipShape(RoundedRectangle(cornerRadius: 28, style: .continuous))
            .contentShape(RoundedRectangle(cornerRadius: 28, style: .continuous))
            .gesture(DragGesture(minimumDistance: 0)
                .onChanged { value in
                    guard remote.volume != nil else { return }
                    if !editing {
                        syncDraft(); dragStart = draft; editing = true
                        remote.beginVolumeEditing()
                    }
                    draft = min(maximum, max(0, dragStart - Double(value.translation.height / trackHeight) * maximum)).rounded()
                    remote.setTargetVolume(Int(draft))
                }
                .onEnded { _ in finishEditing() })
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("电视音量")
            .accessibilityValue(remote.volume == nil ? "暂时无法读取" : "\(Int(draft))，最大 \(Int(maximum))")
            .accessibilityHint("上下滑动调节音量")
            .accessibilityAdjustableAction { direction in
                switch direction {
                case .increment: adjust(by: 1)
                case .decrement: adjust(by: -1)
                @unknown default: break
                }
            }

            if remote.volumeError != nil {
                Text(remote.volume == nil ? "暂时无法读取音量" : "音量设置未完成")
                    .font(.caption).foregroundStyle(.secondary).multilineTextAlignment(.center)
                if remote.volume == nil {
                    HStack(spacing: 20) {
                        Button("音量减", systemImage: "speaker.minus") { haptics.play(); remote.press(.volumeDown) }
                        Button("音量加", systemImage: "speaker.plus") { haptics.play(); remote.press(.volumeUp) }
                    }
                    .labelStyle(.iconOnly).buttonRepeatBehavior(.enabled)
                }
            }
        }
        .padding(12)
        .onAppear { haptics.prepare(); syncDraft() }
        .onChange(of: remote.volume) { _, _ in
            if !editing && remote.targetVolume == nil { syncDraft() }
        }
        .onChange(of: remote.targetVolume) { _, _ in
            if !editing { syncDraft() }
        }
        .onDisappear { finishEditing() }
    }

    private func syncDraft() { draft = Double(remote.targetVolume ?? remote.volume?.level ?? 0) }
    private func finishEditing() {
        guard editing else { return }
        editing = false
        remote.endVolumeEditing(Int(draft))
    }
    private func adjust(by direction: Int) {
        guard remote.volume != nil else {
            remote.press(direction > 0 ? .volumeUp : .volumeDown)
            return
        }
        syncDraft()
        draft = min(maximum, max(0, draft + Double(direction) * max(1, (maximum / 20).rounded())))
        remote.setTargetVolume(Int(draft))
    }
}

private struct RemoteKeyStyle: ButtonStyle {
    let prominent: Bool
    let haptics: RemoteHaptics
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .remoteKeyFace(prominent: prominent, pressed: configuration.isPressed, enabled: enabled)
            .onChange(of: configuration.isPressed) { _, pressed in
                if enabled && pressed { haptics.prepare() }
            }
    }
}

/// The TV sees separate key pairs over MiLink, so send lateral repeats at a steady cadence.
private struct HorizontalRemoteKey: View {
    let key: MiTVKey
    let symbol: String
    let diameter: CGFloat
    @Environment(TVRemoteStore.self) private var remote
    @Environment(\.isEnabled) private var enabled
    @GestureState private var touching = false
    @State private var tracking = false
    @State private var pressed = false
    private let haptics = RemoteHaptics.shared

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: diameter / 3, weight: .semibold))
            .frame(width: diameter, height: diameter)
            .remoteKeyFace(prominent: false, pressed: pressed, enabled: enabled)
            .contentShape(Circle())
            .gesture(DragGesture(minimumDistance: 0)
                .updating($touching) { _, state, _ in state = true }
                .onChanged { value in
                    let center = diameter / 2
                    let inside = hypot(value.location.x - center, value.location.y - center) <= center + 10
                    if !tracking {
                        tracking = true
                        guard enabled, inside else { return }
                        pressed = true
                        haptics.play()
                        remote.beginHorizontalRepeat(key)
                    } else if pressed && !inside {
                        pressed = false
                        remote.endHorizontalRepeat(key)
                    }
                }
                .onEnded { _ in finishTouch() })
            .onChange(of: touching) { _, touching in if !touching { finishTouch() } }
            .onDisappear { finishTouch() }
            .accessibilityLabel(key.title)
            .accessibilityAddTraits(.isButton)
            .accessibilityAction {
                guard enabled else { return }
                haptics.play()
                remote.press(key)
            }
    }

    private func finishTouch() {
        if pressed { remote.endHorizontalRepeat(key) }
        pressed = false
        tracking = false
    }
}

private extension View {
    func remoteKeyFace(prominent: Bool, pressed: Bool, enabled: Bool) -> some View {
        foregroundStyle(prominent ? Color.white : Color.primary)
            .background(prominent ? Color.accentColor : Color(.secondarySystemGroupedBackground), in: Circle())
            .overlay(Circle().strokeBorder(Color.primary.opacity(0.06)))
            .opacity(enabled ? (pressed ? 0.6 : 1) : 0.35)
            .scaleEffect(pressed ? 0.94 : 1)
    }
}

struct TVAddressSheet: View {
    @Environment(TVRemoteStore.self) private var remote
    @Environment(\.dismiss) private var dismiss
    @State private var address = ""
    @State private var error: String?
    private let haptics = RemoteHaptics.shared

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("192.168.100.12", text: $address)
                        .keyboardType(.URL).textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    if let error { Text(error).foregroundStyle(.red) }
                } header: {
                    Text("电视地址")
                } footer: {
                    Text("iPhone 和电视需要连接同一 Wi-Fi，并允许牢大快跑访问本地网络。")
                }
            }
            .navigationTitle("连接小米电视")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("取消") { haptics.play(); dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("保存") {
                        haptics.play()
                        do {
                            try remote.configure(address)
                            dismiss()
                        } catch { self.error = error.localizedDescription }
                    }
                }
            }
            .onAppear { haptics.prepare(); address = remote.address }
        }
        .presentationDetents([.medium, .large])
    }
}

/// One audio-free engine shared by remote controls, prewarmed before the button action.
@MainActor private final class RemoteHaptics {
    static let shared = RemoteHaptics()
    private let supported = CHHapticEngine.capabilitiesForHardware().supportsHaptics
    private let logger = Logger(subsystem: "com.laoda.kuaipao.ios", category: "RemoteHaptics")
    private var engine: CHHapticEngine?
    private var player: (any CHHapticPatternPlayer)?

    private init() {}

    func prepare() {
        guard supported else { return }
        do {
            if engine == nil {
                let engine = try CHHapticEngine()
                engine.playsHapticsOnly = true
                engine.isAutoShutdownEnabled = true
                engine.resetHandler = { [weak self] in
                    Task { @MainActor [weak self] in self?.player = nil }
                }
                engine.stoppedHandler = { [weak self] reason in
                    Task { @MainActor [weak self] in
                        self?.player = nil
                        self?.logger.debug("Haptic engine stopped: \(reason.rawValue)")
                    }
                }
                self.engine = engine
            }
            guard let engine else { return }
            // start is safe on an already-running engine and also recovers after idle shutdown.
            try engine.start()
            if player == nil {
                let event = CHHapticEvent(eventType: .hapticTransient, parameters: [
                    CHHapticEventParameter(parameterID: .hapticIntensity, value: 0.8),
                    CHHapticEventParameter(parameterID: .hapticSharpness, value: 0.6)
                ], relativeTime: 0)
                let pattern = try CHHapticPattern(events: [event], parameters: [])
                player = try engine.makePlayer(with: pattern)
            }
        } catch {
            player = nil
            logger.error("Haptic preparation failed: \((error as NSError).code)")
        }
    }

    func play() {
        prepare()
        do { try player?.start(atTime: CHHapticTimeImmediate) }
        catch {
            player = nil
            logger.error("Haptic playback failed: \((error as NSError).code)")
        }
    }

    func stop() {
        player = nil
        engine?.stop(completionHandler: nil)
    }
}

