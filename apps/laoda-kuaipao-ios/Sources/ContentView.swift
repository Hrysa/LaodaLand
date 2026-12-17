import SwiftUI
import AVFoundation
import LaodaCore

struct ContentView: View {
    @Environment(HubStore.self) private var hub
    @Environment(HubDiscovery.self) private var discovery
    @State private var selectedTab = AppTab.home

    private enum AppTab { case home, television, remote, agent, settings }

    var body: some View {
        TabView(selection: $selectedTab) {
            XiaomiHomeView { selectedTab = .remote }
                .id(hub.address)
                .tabItem { Label("家庭", systemImage: "house") }
                .tag(AppTab.home)
            TVDesktopView()
                .tabItem { Label("电视", systemImage: "tv") }
                .tag(AppTab.television)
            TVRemoteView()
                .tabItem { Label("遥控器", systemImage: "appletvremote.gen4") }
                .tag(AppTab.remote)
            AgentView()
                .tabItem { Label("Agent", systemImage: "sparkles") }
                .tag(AppTab.agent)
            SettingsView()
                .tabItem { Label("设置", systemImage: "gearshape") }
                .tag(AppTab.settings)
        }
        .task {
            discovery.start()
            await hub.refresh()
            await hub.autoConnect(discovery.hubs)
        }
        .onChange(of: discovery.hubs) { _, hubs in Task { await hub.autoConnect(hubs) } }
    }
}

private struct SettingsView: View {
    @Environment(HubStore.self) private var hub
    @Environment(HubDiscovery.self) private var discovery
    @State private var draftAddress = ""
    @State private var scanning = false

    var body: some View {
        NavigationStack {
            Form {
                if !discovery.hubs.isEmpty {
                    Section("发现的中枢") {
                        ForEach(discovery.hubs) { found in
                            Button {
                                draftAddress = found.address
                                hub.address = found.address
                                Task { await hub.refresh() }
                            } label: {
                                HStack {
                                    Label(found.name, systemImage: "network")
                                    Spacer()
                                    if hub.address == found.address { Image(systemName: "checkmark") }
                                }
                            }
                        }
                    }
                }
                Section {
                    Button("扫码配对中枢", systemImage: "qrcode.viewfinder") {
                        Task {
                            if await AVCaptureDevice.requestAccess(for: .video) { scanning = true }
                            else { hub.errorMessage = "请在系统设置中允许相机权限。" }
                        }
                    }
                    TextField("http://家庭中枢地址:8787", text: $draftAddress)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    Button("保存并连接") {
                        hub.address = draftAddress.trimmingCharacters(in: .whitespacesAndNewlines)
                        Task { await hub.refresh() }
                    }.disabled(hub.isLoading)
                    if let message = hub.errorMessage { Text(message).foregroundStyle(.red) }
                    if hub.health != nil { Label("已连接牢大中枢", systemImage: "checkmark.circle") }
                } header: {
                    Text("牢大中枢")
                } footer: {
                    Text("真机请填写家庭中枢在同一 Wi-Fi 下的 IP 地址或 .local 主机名。localhost 仅用于模拟器连接本机。")
                }
                if hub.usesModel {
                    Section {
                        NavigationLink {
                            AgentPreferencesView()
                        } label: {
                            Label("Agent 账号与模型", systemImage: "person.crop.circle")
                        }
                    }
                }
                Section("关于") {
                    LabeledContent("应用", value: "牢大快跑")
                    LabeledContent("版本", value: "\(Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "—")")
                }
            }
            .navigationTitle("设置")
            .sheet(isPresented: $scanning) {
                NavigationStack {
                    DesktopQRScanner(guideText: "将中枢的配对二维码对准取景框") { code in
                        guard scanning else { return }
                        scanning = false
                        Task { await hub.pair(code: code, address: draftAddress) }
                    }
                    .navigationTitle("配对牢大中枢")
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar { ToolbarItem(placement: .cancellationAction) { Button("取消") { scanning = false } } }
                }
            }
            .onAppear { draftAddress = hub.address }
            .onChange(of: hub.address) { _, address in draftAddress = address }
        }
    }
}


private enum Paper {
    static let canvas = Color("paperCanvas")
    static let text = Color("paperText")
    static let secondary = Color("paperTextSecondary")
    static let action = Color("paperAction")
    static let onAction = Color("paperOnAction")
    static let link = Color("paperLink")
    static let danger = Color("paperDanger")
    static let inset = Color("paperInset")
}

private struct PaperButton: ButtonStyle {
    @Environment(\.isEnabled) private var enabled
    var primary = true

    func makeBody(configuration: Configuration) -> some View {
        configuration.label.font(.body.weight(.medium))
            .multilineTextAlignment(.center)
            .foregroundStyle(primary ? Paper.onAction : Paper.text)
            .padding(.horizontal, 16).padding(.vertical, 10)
            .frame(maxWidth: .infinity, minHeight: 48)
            .background(primary ? Paper.action : Paper.inset, in: RoundedRectangle(cornerRadius: 10))
            .opacity(!enabled ? 0.55 : configuration.isPressed ? 0.76 : 1)
    }
}

struct AgentPreferencesView: View {
    @Environment(HubStore.self) private var hub
    @Environment(\.scenePhase) private var scenePhase
    @ScaledMetric(relativeTo: .title2) private var heading: CGFloat = 26

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 32) {
                Text("账号与模型").font(.system(size: heading, weight: .semibold)).accessibilityAddTraits(.isHeader)
                if hub.health?.capabilities.agentMode == "codex" { account }
                if let catalog = hub.agentModels {
                    VStack(alignment: .leading, spacing: 12) {
                        Text("推理模型").font(.title3.weight(.medium))
                        Picker("本机使用的模型", selection: Bindable(hub).modelOverride) {
                            Text("跟随中枢 · \(catalog.selected)").tag("")
                            ForEach(catalog.models, id: \.self) { model in Text(model).tag(model) }
                        }
                        .pickerStyle(.menu).frame(minHeight: 44)
                        Text("选择只对这台手机生效，下次提交时使用。").foregroundStyle(Paper.secondary)
                    }
                }
                VStack(alignment: .leading, spacing: 12) {
                    if let error = hub.modelError {
                        Label(error, systemImage: "exclamationmark.circle").foregroundStyle(Paper.danger)
                    }
                    if hub.loadingModels {
                        ProgressView("正在更新…").frame(minHeight: 48)
                    } else {
                        Button("刷新状态") { Task { await hub.refreshModels() } }
                            .buttonStyle(PaperButton(primary: false))
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(20).foregroundStyle(Paper.text).disabled(hub.loadingModels)
        }
        .background(Paper.canvas.ignoresSafeArea())
        .navigationBarTitleDisplayMode(.inline)
        .tint(Paper.link)
        .task(id: hub.address) { await hub.refreshModels() }
        .task(id: hub.codexAccount?.pending) {
            while hub.codexAccount?.pending == true && !Task.isCancelled {
                do { try await Task.sleep(for: .seconds(2)) } catch { return }
                if scenePhase == .active { await hub.refreshModels() }
            }
        }
    }

    @ViewBuilder private var account: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Codex 账号").font(.title3.weight(.medium))
            if let mode = hub.codexAccount?.mode {
                Label("已登录 · \(mode)", systemImage: "checkmark.circle")
                Text("已配对的手机共用中枢的账号。").foregroundStyle(Paper.secondary)
            } else if hub.codexAccount?.pending == true {
                Label("等待授权", systemImage: "clock")
                if let login = hub.deviceLogin, hub.codexAccount?.mine == true {
                    Text("只在官方页面输入下方代码，授权这台中枢使用你的账号。")
                    Text(login.userCode).font(.title2.monospaced()).textSelection(.enabled).privacySensitive()
                    Link("打开 ChatGPT 授权页", destination: login.verificationURL)
                        .buttonStyle(PaperButton())
                }
                if hub.codexAccount?.mine == true {
                    Button("取消登录") { Task { await hub.refreshModels(.cancel) } }
                        .buttonStyle(PaperButton(primary: false))
                } else {
                    Text("请在发起登录的设备上完成授权。")
                }
            } else if let status = hub.codexAccount {
                Text(status.failed ? "登录未完成，请重试。" : "中枢尚未登录。")
                if status.deviceLogin {
                    Text("登录后，已配对手机的任务会使用这个账号。").foregroundStyle(Paper.secondary)
                    Button("使用 ChatGPT 登录") { Task { await hub.refreshModels(.login) } }
                        .buttonStyle(PaperButton())
                } else {
                    Text("请在运行中枢的电脑上打开本机管理页，登录后刷新状态。").foregroundStyle(Paper.secondary)
                }
            }
        }
    }
}
