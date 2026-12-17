import SwiftUI
import LaodaCore

struct MiotDashboardSections: View {
    @Bindable var store: MiotDeviceStore
    let presentation: MiotDevicePresentation
    let onAction: (MiotService, MiotAction) -> Void

    private var accent: Color {
        switch presentation.kind {
        case .light: .orange
        case .climate, .waterHeater: .orange
        case .fountain, .humidifier, .curtain: .blue
        case .purifier, .fan, .sensor: .teal
        case .feeder: .brown
        default: .indigo
        }
    }

    var body: some View {
        Section {
            VStack(spacing: 22) {
                HStack(spacing: 20) {
                    Image(systemName: presentation.kind.icon)
                        .font(.system(size: 44, weight: .light))
                        .foregroundStyle(accent)
                        .frame(width: 90, height: 90)
                        .background(accent.opacity(0.09), in: RoundedRectangle(cornerRadius: 28))
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 6) {
                        Text(presentation.kind.title).font(.subheadline).foregroundStyle(.secondary)
                        if let metric = presentation.metrics.first {
                            Text(metric.property.formatted(store.values[metric.id]))
                                .font(.system(size: 36, weight: .semibold, design: .rounded))
                                .minimumScaleFactor(0.6).lineLimit(2).monospacedDigit()
                            Text(metric.property.displayName).font(.caption).foregroundStyle(.secondary)
                            if let code = store.propertyErrors[metric.id] {
                                Text("暂时无法读取（\(code)）").font(.caption).foregroundStyle(.secondary)
                            }
                        } else if let power = presentation.power {
                            Text(powerText(power)).font(.largeTitle.weight(.semibold))
                        } else {
                            Text("常用控制").font(.title2.weight(.semibold))
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }
                if let power = presentation.power {
                    let current = store.values[power.id]?.boolValue
                    Button {
                        guard let current else { return }
                        Task { await store.write(service: power.service, property: power.property, value: .bool(!current)) }
                    } label: {
                        Label(current.map { $0 ? "关闭" : "开启" } ?? "状态未知", systemImage: "power")
                            .font(.headline).frame(maxWidth: .infinity).padding(.vertical, 12)
                    }
                    .buttonStyle(.borderedProminent).buttonBorderShape(.capsule).tint(accent)
                    .disabled(store.isLoading || store.isWriting || current == nil)
                    .accessibilityLabel("\(power.service.displayName)\(current == true ? "关闭" : "开启")")
                }
            }.padding(.vertical, 12)
        }
        if presentation.metrics.count > 1 {
            Section {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 135), alignment: .leading)], alignment: .leading, spacing: 20) {
                    ForEach(Array(presentation.metrics.dropFirst())) { binding in
                        VStack(alignment: .leading, spacing: 8) {
                            Label(binding.property.displayName, systemImage: binding.icon)
                                .font(.caption).foregroundStyle(.secondary)
                            Text(binding.property.formatted(store.values[binding.id]))
                                .font(.title3.weight(.semibold)).monospacedDigit()
                            if let code = store.propertyErrors[binding.id] {
                                Text("读取失败（\(code)）").font(.caption2).foregroundStyle(.secondary)
                            }
                        }.frame(maxWidth: .infinity, alignment: .leading)
                    }
                }.padding(.vertical, 6)
            }
        }
        if !presentation.actions.isEmpty {
            Section("快捷操作") {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 110))], spacing: 12) {
                    ForEach(presentation.actions) { binding in
                        Button { onAction(binding.service, binding.action) } label: {
                            VStack(spacing: 10) {
                                Image(systemName: binding.icon).font(.title2)
                                Text(binding.action.displayName).font(.subheadline)
                            }.frame(maxWidth: .infinity, minHeight: 75)
                        }
                        .buttonStyle(.bordered).tint(accent)
                        .disabled(store.isLoading || store.isWriting)
                    }
                }.padding(.vertical, 4)
            }
        }
        ForEach(presentation.controls) { group in
            Section(presentation.controls.count == 1 ? "常用设置" : group.service.displayName) {
                ForEach(group.properties) { binding in
                    PropertyControl(store: store, service: binding.service, property: binding.property)
                        .tint(accent)
                }
            }
        }
        if presentation.kind == .camera {
            Section { Text("当前可控制摄像机设置，视频预览尚未接入。").font(.footnote).foregroundStyle(.secondary) }
        } else if presentation.kind == .vacuum {
            Section { Text("支持清扫与回充控制，地图尚未接入。").font(.footnote).foregroundStyle(.secondary) }
        }
    }

    private func powerText(_ binding: MiotPropertyBinding) -> String {
        guard let power = store.values[binding.id]?.boolValue else { return "状态未知" }
        return power ? "已开启" : "已关闭"
    }
}

struct MiotColorPicker: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.self) private var environment
    let property: MiotProperty
    let initialValue: JSONValue?
    let onApply: (JSONValue) -> Void
    @State private var color: Color = .white
    private var value: JSONValue? {
        let rgb = color.resolve(in: environment)
        return MiotRGB.value(red: Double(rgb.red), green: Double(rgb.green), blue: Double(rgb.blue))
    }

    var body: some View {
        NavigationStack {
            Form {
                ColorPicker(property.displayName, selection: $color, supportsOpacity: false)
                Button("应用颜色") {
                    guard let value, property.accepts(value) else { return }
                    dismiss()
                    onApply(value)
                }.disabled(value.map { !property.accepts($0) } ?? true)
            }
            .navigationTitle("灯光颜色").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } } }
            .onAppear {
                if let initialValue, let rgb = MiotRGB(value: initialValue) {
                    color = Color(.sRGB, red: rgb.red, green: rgb.green, blue: rgb.blue, opacity: 1)
                }
            }
        }
    }
}
