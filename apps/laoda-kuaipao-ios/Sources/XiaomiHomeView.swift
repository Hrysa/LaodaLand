import SwiftUI
import LaodaCore

struct XiaomiHomeView: View {
    @Environment(HubStore.self) private var hub
    @Environment(HubDiscovery.self) private var discovery
    let openRemote: () -> Void

    var body: some View {
        @Bindable var hub = hub
        NavigationStack {
            List {
                if let error = hub.errorMessage {
                    Section { Label(error, systemImage: "exclamationmark.circle").foregroundStyle(.red) }
                }
                if hub.xiaomiStatus?.authenticated == true {
                    Section {
                        Picker("家庭", selection: $hub.selectedHomeID) {
                            Text("全部家庭").tag("")
                            ForEach(hub.homes) { home in Text(home.name).tag(home.id) }
                        }
                        LabeledContent("设备", value: "\(hub.visibleDevices.count) 台")
                    }
                    let rooms = Dictionary(grouping: hub.visibleDevices) { device in
                        let room = device.roomName.flatMap { $0.isEmpty ? nil : $0 } ?? "未分配房间"
                        return hub.selectedHomeID.isEmpty ? "\(device.homeName ?? "家庭") · \(room)" : room
                    }
                    ForEach(rooms.keys.sorted(), id: \.self) { room in
                        Section(room) {
                            ForEach(rooms[room] ?? []) { device in
                                NavigationLink {
                                    XiaomiDeviceView(device: device)
                                        .id("\(hub.address)/\(device.id)")
                                } label: {
                                    HStack(spacing: 14) {
                                        Image(systemName: device.icon).font(.title2).foregroundStyle(.tint).frame(width: 30)
                                        VStack(alignment: .leading, spacing: 4) {
                                            Text(device.name)
                                            Text(device.online ? "在线" : "离线").font(.caption).foregroundStyle(.secondary)
                                        }
                                    }.padding(.vertical, 4)
                                }
                            }
                        }
                    }
                    if hub.visibleDevices.isEmpty {
                        Section { ContentUnavailableView("暂无设备", systemImage: "house", description: Text("选择其他家庭，或下拉同步米家设备。")) }
                    }
                } else {
                    Section {
                        VStack(alignment: .leading, spacing: 12) {
                            Image(systemName: "house.fill").font(.largeTitle).foregroundStyle(.tint)
                            Text("连接你的米家").font(.title2.bold())
                            Text("登录小米账号，选择家庭并控制设备。").foregroundStyle(.secondary)
                            Button {
                                Task { await hub.beginXiaomiLogin() }
                            } label: {
                                HStack {
                                    if hub.isLoggingIn { ProgressView() }
                                    Text(hub.isLoggingIn ? "正在连接…" : "登录米家")
                                }.frame(maxWidth: .infinity)
                            }
                            .buttonStyle(.borderedProminent)
                            .disabled(hub.health == nil || hub.isLoggingIn || hub.isLoading)
                            if hub.usesNativeLogin {
                                Text("请在米家中完成授权，之后会返回这里。").font(.footnote).foregroundStyle(.secondary)
                                Button("取消登录") { hub.cancelXiaomiLogin() }
                            }
                        }.padding(.vertical, 10)
                    }
                    if hub.health == nil {
                        Section("家庭中枢") {
                            Label(hub.isLoading ? "正在连接中枢…" : "请先连接牢大中枢", systemImage: "network")
                            ForEach(discovery.hubs) { found in
                                Button("连接\(found.name)") {
                                    hub.address = found.address
                                    Task { await hub.refresh() }
                                }
                            }
                            Text("可在「设置」中选择中枢或填写地址。").font(.footnote).foregroundStyle(.secondary)
                        }
                    }
                }
                Section {
                    Button(action: openRemote) { Label("小米电视遥控器", systemImage: "appletvremote.gen4") }
                }
            }
            .navigationTitle("牢大快跑")
            .refreshable { await hub.refresh(syncDevices: true) }
            .toolbar {
                if hub.xiaomiStatus?.authenticated == true {
                    Menu {
                        Button("同步家庭和设备", systemImage: "arrow.clockwise") { Task { await hub.refresh(syncDevices: true) } }
                        Button("退出米家", systemImage: "rectangle.portrait.and.arrow.right", role: .destructive) { Task { await hub.logoutXiaomi() } }
                    } label: { Image(systemName: "ellipsis.circle") }
                    .disabled(hub.isLoading || hub.isLoggingIn)
                }
            }
            .safeAreaInset(edge: .bottom) {
                if hub.isCompletingLogin {
                    HStack(spacing: 10) { ProgressView(); Text("正在登录并同步家庭…") }
                        .padding().frame(maxWidth: .infinity).background(.regularMaterial)
                }
            }
        }
        .sheet(item: Binding(get: { hub.usesNativeLogin ? nil : hub.loginRequest }, set: { if $0 == nil && !hub.usesNativeLogin { hub.cancelXiaomiLogin() } })) { request in
            XiaomiLoginView(authorization: request, onCallback: { url in
                Task { await hub.completeXiaomiLogin(url) }
            }, onCancel: { hub.cancelXiaomiLogin() })
        }
    }
}

private struct XiaomiDeviceView: View {
    @Environment(HubStore.self) private var hub
    let device: MiotDevice
    @State private var store: MiotDeviceStore?

    var body: some View {
        Group {
            if let store { DeviceControls(store: store) }
            else { ProgressView("正在读取设备能力…") }
        }
        .navigationTitle(device.name)
        .navigationBarTitleDisplayMode(.inline)
        .task {
            do {
                let state = MiotDeviceStore(device: device, client: try hub.client())
                store = state
                await state.load()
            } catch { hub.errorMessage = error.localizedDescription }
        }
    }
}

private struct DeviceControls: View {
    @Bindable var store: MiotDeviceStore
    var showAll = false
    @State private var actionSheet: ActionSelection?
    private struct ActionSelection: Identifiable {
        let service: MiotService
        let action: MiotAction
        var id: String { "\(service.id).\(action.id)" }
    }

    var body: some View {
        List {
            if let error = store.errorMessage {
                Section { Text(error).foregroundStyle(.red) }
            }
            if let message = store.actionMessage { Section { Text(message).foregroundStyle(.secondary) } }
            if let specification = store.specification {
                let presentation = MiotDevicePresentation(specification: specification)
                if presentation.hasDashboard && !showAll {
                    MiotDashboardSections(store: store, presentation: presentation, onAction: selectAction)
                    Section {
                        NavigationLink {
                            DeviceControls(store: store, showAll: true)
                                .navigationTitle("更多设置").navigationBarTitleDisplayMode(.inline)
                        } label: {
                            Label("更多设置", systemImage: "slider.horizontal.3")
                        }
                    }
                }
                if showAll || !presentation.hasDashboard {
                ForEach(specification.services.filter { !$0.isDeviceInformation }) { service in
                    let properties = (service.properties ?? []).filter {
                        !showAll || !presentation.propertyKeys.contains(.init(siid: service.id, piid: $0.id))
                    }
                    let actions = (service.actions ?? []).filter {
                        !showAll || !presentation.actionKeys.contains("\(service.id).\($0.id)")
                    }
                    if !properties.isEmpty || !actions.isEmpty {
                        Section(service.displayName) {
                            ForEach(properties) { property in
                                PropertyControl(store: store, service: service, property: property)
                            }
                            ForEach(actions) { action in
                                Button { selectAction(service, action) } label: {
                                    Label(action.displayName, systemImage: "play.circle")
                                }.disabled(store.isWriting || store.isLoading)
                            }
                        }
                    }
                }
                }
            } else if store.isLoading {
                Section { ProgressView("正在读取设备能力…") }
            } else {
                Section { Button("重新读取") { Task { await store.load() } } }
            }
            if let model = store.device.model {
                Section("设备信息") { LabeledContent("型号", value: model) }
            }
        }
        .refreshable { await store.refresh() }
        .toolbar {
            if store.isWriting { ProgressView() }
            else { Button("刷新", systemImage: "arrow.clockwise") { Task { await store.refresh() } }.disabled(store.isLoading) }
        }
        .sheet(item: $actionSheet) { selection in
            ActionInputView(service: selection.service, action: selection.action) { input in
                actionSheet = nil
                Task { await store.invoke(service: selection.service, action: selection.action, input: input) }
            }
        }
    }

    private func selectAction(_ service: MiotService, _ action: MiotAction) {
        if action.input.isEmpty { Task { await store.invoke(service: service, action: action, input: []) } }
        else { actionSheet = .init(service: service, action: action) }
    }
}

struct PropertyControl: View {
    @Bindable var store: MiotDeviceStore
    let service: MiotService
    let property: MiotProperty
    @State private var sliderValue = 0.0
    @State private var isEditingSlider = false
    @State private var text = ""
    @State private var showsColorPicker = false
    private var key: MiotPropertyKey { .init(siid: service.id, piid: property.id) }
    private var value: JSONValue? { store.values[key] }
    private var disabled: Bool { store.isWriting || store.isLoading }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if !property.writable {
                LabeledContent(property.displayName, value: property.formatted(value))
            } else if property.format == "bool" {
                Toggle(property.displayName, isOn: Binding(get: { value?.boolValue ?? false }, set: { write(.bool($0)) }))
                    .disabled(disabled || (property.readable && value == nil))
            } else if miotStandardName(property.type, kind: "property") == "color", property.format == "uint32" {
                Button { showsColorPicker = true } label: {
                    HStack {
                        Text(property.displayName)
                        Spacer()
                        if let value, let rgb = MiotRGB(value: value) {
                            Circle().fill(Color(.sRGB, red: rgb.red, green: rgb.green, blue: rgb.blue, opacity: 1))
                                .frame(width: 24, height: 24).overlay(Circle().stroke(.secondary.opacity(0.3)))
                        } else { Text("选择颜色").foregroundStyle(.secondary) }
                    }
                }.disabled(disabled)
                .sheet(isPresented: $showsColorPicker) {
                    MiotColorPicker(property: property, initialValue: value, onApply: write)
                }
            } else if let options = property.valueList, !options.isEmpty {
                Picker(property.displayName, selection: Binding<JSONValue?>(get: { value }, set: { if let value = $0 { write(value) } })) {
                    if value == nil { Text("请选择").tag(Optional<JSONValue>.none) }
                    ForEach(options) { option in Text(option.displayName).tag(Optional(option.value)) }
                }.disabled(disabled)
            } else if let range = property.sliderRange {
                HStack {
                    Text(property.displayName)
                    Spacer()
                    Text(isEditingSlider ? property.formatted(sliderJSON) : property.formatted(value)).foregroundStyle(.secondary).monospacedDigit()
                }
                Slider(value: $sliderValue, in: range, step: property.valueRange![2], onEditingChanged: { editing in
                    isEditingSlider = editing
                    if !editing { write(sliderJSON) }
                })
                .disabled(disabled || (property.readable && value == nil))
                .accessibilityLabel(property.displayName)
                .onAppear { sliderValue = min(range.upperBound, max(range.lowerBound, value?.numericValue ?? range.lowerBound)) }
                .onChange(of: value) { _, latest in
                    if !isEditingSlider { sliderValue = min(range.upperBound, max(range.lowerBound, latest?.numericValue ?? range.lowerBound)) }
                }
            } else {
                Text(property.displayName)
                HStack {
                    TextField(property.displayName, text: $text)
                        .keyboardType(property.format == "string" ? .default : .numbersAndPunctuation)
                        .textInputAutocapitalization(.never)
                    Button("设置") {
                        do { write(try JSONValue.parse(text, format: property.format)) }
                        catch { store.errorMessage = error.localizedDescription }
                    }.disabled(disabled)
                }
                .onAppear { text = value?.text ?? "" }
                .onChange(of: value) { _, latest in if !disabled { text = latest?.text ?? "" } }
            }
            if let code = store.propertyErrors[key] {
                Text("暂时无法读取（\(code)）").font(.caption).foregroundStyle(.secondary)
            }
        }.padding(.vertical, 2)
    }

    private var sliderJSON: JSONValue {
        property.format == "float" ? .number(sliderValue) : .integer(Int64(sliderValue.rounded()))
    }
    private func write(_ value: JSONValue) {
        Task {
            await store.write(service: service, property: property, value: value)
            if let range = property.sliderRange, !isEditingSlider {
                sliderValue = min(range.upperBound, max(range.lowerBound, store.values[key]?.numericValue ?? range.lowerBound))
            }
        }
    }
}

private struct ActionInputView: View {
    @Environment(\.dismiss) private var dismiss
    let service: MiotService
    let action: MiotAction
    let perform: ([JSONValue]) -> Void
    @State private var arguments: [Int: JSONValue] = [:]
    @State private var textValues: [Int: String] = [:]
    @State private var error: String?
    private var properties: [MiotProperty] { action.input.compactMap { id in service.properties?.first { $0.id == id } } }

    var body: some View {
        NavigationStack {
            Form {
                if properties.count != action.input.count {
                    Text("该设备没有提供完整参数定义，暂时无法执行此操作。")
                }
                ForEach(properties) { property in
                    if property.format == "bool" {
                        Toggle(property.displayName, isOn: Binding(get: { arguments[property.id]?.boolValue ?? false }, set: { arguments[property.id] = .bool($0) }))
                    } else if let options = property.valueList, !options.isEmpty {
                        Picker(property.displayName, selection: Binding(get: { arguments[property.id] ?? options[0].value }, set: { arguments[property.id] = $0 })) {
                            ForEach(options) { option in Text(option.displayName).tag(option.value) }
                        }
                    } else if let range = property.sliderRange {
                        let current = arguments[property.id]?.numericValue ?? range.lowerBound
                        LabeledContent(property.displayName, value: property.formatted(arguments[property.id] ?? numericValue(range.lowerBound, property)))
                        Slider(value: Binding(get: { current }, set: { arguments[property.id] = numericValue($0, property) }),
                               in: range, step: property.valueRange![2])
                            .accessibilityLabel(property.displayName)
                    } else {
                        TextField(property.displayName, text: Binding(get: { textValues[property.id] ?? "" }, set: { textValues[property.id] = $0 }))
                            .keyboardType(property.format == "string" ? .default : .numbersAndPunctuation)
                    }
                }
                if let error { Text(error).foregroundStyle(.red) }
                Button("执行\(action.displayName)") {
                    do {
                        let input = try properties.map { property -> JSONValue in
                            if let value = arguments[property.id] { return value }
                            if property.format == "bool" { return .bool(false) }
                            if let option = property.valueList?.first { return option.value }
                            if let range = property.sliderRange { return numericValue(range.lowerBound, property) }
                            return try JSONValue.parse(textValues[property.id] ?? "", format: property.format)
                        }
                        guard zip(properties, input).allSatisfy({ $0.0.accepts($0.1) }) else { throw MiotInputError.invalidValue }
                        perform(input)
                    } catch { self.error = error.localizedDescription }
                }.disabled(properties.count != action.input.count)
            }
            .navigationTitle(action.displayName)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } } }
        }
    }

    private func numericValue(_ value: Double, _ property: MiotProperty) -> JSONValue {
        property.format == "float" ? .number(value) : .integer(Int64(value.rounded()))
    }
}
