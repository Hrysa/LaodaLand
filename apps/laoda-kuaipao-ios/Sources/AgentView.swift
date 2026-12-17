import SwiftUI
import LaodaCore
import AVFAudio
import UIKit

struct AgentView: View {
    @Environment(HubStore.self) private var hub
    @Environment(\.scenePhase) private var scenePhase
    @State private var instruction = ""
    @State private var voice = VoiceInputStore { SystemVoiceRecognizer() }
    @State private var isVisible = false

    private var isHolding: Bool { voice.phase == .preparing || voice.phase == .recording }

    var body: some View {
        NavigationStack {
            Form {
                if hub.usesModel {
                    Section {
                        NavigationLink {
                            AgentPreferencesView()
                        } label: {
                            Label(hub.modelOverride.isEmpty ? "账号与模型" : hub.modelOverride,
                                  systemImage: "person.crop.circle")
                        }
                        if !hub.homes.isEmpty {
                            Picker("执行范围", selection: Bindable(hub).agentHomeID) {
                                Text("独立对话").tag("")
                                ForEach(hub.homes) { home in Text(home.name).tag(home.id) }
                            }
                        }
                    } footer: {
                        Text(hub.agentHomeID.isEmpty
                             ? "仅发送本次文字。控制设备请先选择家庭。"
                             : "指令和所选家庭的设备名称会发送给模型。开关灯前需确认。")
                    }
                    .disabled(hub.agentBusy || voice.phase != .idle)
                } else if hub.health?.capabilities.agentMode == "demo" {
                    Section { Label("模拟家庭 · 客厅灯", systemImage: "lightbulb") }
                } else if hub.health?.capabilities.agentExecution == true && hub.homes.count > 1 {
                    Section {
                        Picker("执行家庭", selection: Bindable(hub).selectedHomeID) {
                            Text("请选择").tag("")
                            ForEach(hub.homes) { home in Text(home.name).tag(home.id) }
                        }.disabled(hub.agentBusy || voice.phase != .idle)
                    }
                }
                if let run = hub.currentRun {
                    Section("任务") {
                        if let approval = run.approval {
                            Label(approval.target, systemImage: "lightbulb")
                            Button(approval.on ? "确认开灯" : "确认关灯") {
                                Task { await hub.updateRun(run, accept: true) }
                            }
                            Button("拒绝", role: .destructive) { Task { await hub.updateRun(run, accept: false) } }
                        } else {
                            Text(run.text).textSelection(.enabled)
                            if hub.usesModel, let model = run.model { Text(model).font(.footnote).foregroundStyle(.secondary) }
                            if run.status == "completed" {
                                ForEach(hub.choices, id: \.self) { choice in
                                    Button(choice) {
                                        instruction = choice
                                        Task { await hub.submit(choice) }
                                    }.disabled(voice.phase != .idle || hub.agentBusy)
                                }
                            }
                            if run.active {
                                Button("取消任务", role: .cancel) { Task { await hub.updateRun(run, accept: nil) } }
                            }
                        }
                    }.disabled(hub.isUpdatingRun)
                }
                Section("语音指令") {
                    HoldToTalkButton(title: buttonTitle, recording: isHolding,
                                     busy: voice.phase == .recognizing || voice.phase == .sending,
                                     enabled: (voice.phase == .idle || voice.phase == .preparing || voice.phase == .recording)
                                        && !hub.agentBusy && hub.canReceiveInstructions,
                                     onPress: {
                            hub.agentMessage = nil
                            voice.start(destination: hub.address) { text, destination in
                                try await hub.sendInstruction(text, source: .voice, expectedAddress: destination)
                            }
                                     }, onRelease: { voice.release() }, onCancel: {
                                         if voice.phase == .preparing || voice.phase == .recording { voice.cancel() }
                                     })
                        .frame(height: 76)
                    Text(isHolding ? "松开发送，移出按钮取消。最多 60 秒。" : "按住说话，松开后自动识别并发送文字。移出按钮取消。")
                        .font(.footnote).foregroundStyle(.secondary)
                    if voice.phase == .recognizing {
                        Text("正在本机识别。首次使用可能需要下载中文识别资源。")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                    if voice.phase != .idle && voice.phase != .sending {
                        Button("取消", role: .cancel) { voice.cancel() }
                    }
                    if let error = voice.errorMessage { Text(error).foregroundStyle(.red) }
                    if let message = voice.message, voice.receipt == nil { Text(message).foregroundStyle(.secondary) }
                }
                Section("指令") {
                    TextEditor(text: $instruction).frame(minHeight: 100).accessibilityLabel("Agent 指令")
                        .disabled(voice.phase != .idle || hub.agentBusy)
                    Button(hub.isSubmitting ? "提交中…" : "发送文字") { Task { await hub.submit(instruction) } }
                        .disabled(voice.phase != .idle || hub.agentBusy || !hub.canReceiveInstructions || instruction.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    if let message = hub.agentMessage { Text(message).foregroundStyle(.secondary) }
                }
                Section("中枢") {
                    if hub.canReceiveInstructions {
                        Label("已连接，可接收指令", systemImage: "checkmark.circle")
                        if hub.health?.capabilities.agentExecution != true {
                            Text("当前中枢只确认指令送达。要操作设备，请启用执行模式并扫码配对。")
                                .font(.footnote).foregroundStyle(.secondary)
                        }
                    } else {
                        Label(hub.isLoading ? "正在连接中枢…" : "请连接支持语音指令的中枢", systemImage: "network")
                        Button("重新连接") { Task { await hub.refresh() } }.disabled(hub.isLoading)
                    }
                }
            }
            .navigationTitle("Agent")
            .task(id: hub.pendingID) { await hub.monitorRun() }
            .onAppear {
                isVisible = true
                SystemVoiceRecognizer.prepareForPress()
            }
            .onChange(of: voice.transcript) { _, text in if !text.isEmpty { instruction = text } }
            .onChange(of: hub.address) { _, _ in voice.cancel() }
            .onChange(of: scenePhase) { _, phase in
                if phase == .active && isVisible { SystemVoiceRecognizer.prepareForPress() }
                else if phase == .background || voice.phase != .preparing {
                    voice.cancel()
                    SystemVoiceRecognizer.stopWarmup()
                }
            }
            .onReceive(NotificationCenter.default.publisher(for: AVAudioSession.interruptionNotification)) { notification in
                voice.cancel()
                SystemVoiceRecognizer.stopWarmup()
                if notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt == AVAudioSession.InterruptionType.ended.rawValue,
                   scenePhase == .active, isVisible { SystemVoiceRecognizer.prepareForPress() }
            }
            .onDisappear {
                isVisible = false
                voice.cancel()
                SystemVoiceRecognizer.stopWarmup()
            }
        }
    }

    private var buttonTitle: String {
        switch voice.phase {
        case .idle: "按住说话"
        case .preparing, .recording: "松开发送"
        case .recognizing: "正在识别…"
        case .sending: "正在发送…"
        }
    }
}

/// Native control events keep release/cancellation active while the label changes.
private struct HoldToTalkButton: UIViewRepresentable {
    let title: String
    let recording: Bool
    let busy: Bool
    let enabled: Bool
    let onPress: () -> Void
    let onRelease: () -> Void
    let onCancel: () -> Void

    func makeUIView(context: Context) -> VoiceHoldControl {
        let button = VoiceHoldControl(type: .custom)
        button.addTarget(button, action: #selector(VoiceHoldControl.press), for: .touchDown)
        button.addTarget(button, action: #selector(VoiceHoldControl.releaseInside), for: .touchUpInside)
        button.addTarget(button, action: #selector(VoiceHoldControl.cancelPress), for: [.touchUpOutside, .touchCancel, .touchDragExit])
        return button
    }

    func updateUIView(_ button: VoiceHoldControl, context: Context) {
        button.onPress = onPress
        button.onRelease = onRelease
        button.onCancel = onCancel
        var configuration = UIButton.Configuration.filled()
        configuration.title = title
        configuration.image = UIImage(systemName: "mic.fill")
        configuration.imagePadding = 12
        configuration.cornerStyle = .capsule
        configuration.baseBackgroundColor = recording ? .systemRed : .tintColor
        configuration.showsActivityIndicator = busy
        button.configuration = configuration
        button.isEnabled = enabled
        button.recording = recording
        button.accessibilityLabel = title
        button.accessibilityHint = "按住说话，松开发送，移出按钮取消。旁白模式双击开始，再次双击发送。"
    }
}

private final class VoiceHoldControl: UIButton {
    var onPress: (() -> Void)?
    var onRelease: (() -> Void)?
    var onCancel: (() -> Void)?
    var recording = false
    private var holding = false

    @objc func press() {
        guard !holding else { return }
        holding = true
        onPress?()
    }
    @objc func releaseInside() {
        guard holding else { return }
        holding = false
        onRelease?()
    }
    @objc func cancelPress() {
        guard holding else { return }
        holding = false
        onCancel?()
    }
    override func accessibilityActivate() -> Bool {
        guard isEnabled else { return false }
        if recording || holding {
            holding = false
            onRelease?()
        } else {
            holding = true
            onPress?()
        }
        return true
    }
}
