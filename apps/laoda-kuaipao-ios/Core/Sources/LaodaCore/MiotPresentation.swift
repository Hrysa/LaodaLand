import Foundation

/// Match standard semantics, never instance IDs or a vendor's similarly named field.
public func miotStandardName(_ urn: String, kind: String) -> String? {
    let parts = urn.split(separator: ":", omittingEmptySubsequences: false)
    guard parts.count >= 5, parts[0] == "urn", parts[1] == "miot-spec-v2", parts[2] == kind,
          !parts[3].isEmpty else { return nil }
    return String(parts[3])
}

public enum MiotDeviceKind: String, Sendable, CaseIterable {
    case light, climate, fan, purifier, humidifier, curtain, vacuum, outlet, sensor
    case fountain, feeder, camera, speaker, television, router, waterHeater, generic

    public init(type: String) {
        switch miotStandardName(type, kind: "device") {
        case "light", "ceiling-light": self = .light
        case "air-conditioner", "heater", "thermostat", "bath-heater", "electric-blanket": self = .climate
        case "fan", "air-fresh": self = .fan
        case "air-purifier": self = .purifier
        case "humidifier", "dehumidifier": self = .humidifier
        case "curtain", "window-opener", "airer": self = .curtain
        case "vacuum": self = .vacuum
        case "outlet", "switch": self = .outlet
        case "sensor", "temperature-humidity-sensor", "motion-sensor", "magnet-sensor", "smoke-sensor", "water-leak-sensor": self = .sensor
        case "pet-drinking-fountain": self = .fountain
        case "pet-feeder": self = .feeder
        case "camera": self = .camera
        case "speaker": self = .speaker
        case "television": self = .television
        case "router": self = .router
        case "water-heater", "kettle": self = .waterHeater
        default: self = .generic
        }
    }

    public var title: String {
        switch self {
        case .light: "灯光"
        case .climate: "温度控制"
        case .fan: "风扇与新风"
        case .purifier: "空气净化"
        case .humidifier: "湿度控制"
        case .curtain: "窗帘与升降"
        case .vacuum: "扫地机器人"
        case .outlet: "开关与插座"
        case .sensor: "环境感应"
        case .fountain: "宠物饮水"
        case .feeder: "宠物喂食"
        case .camera: "摄像机"
        case .speaker: "音箱"
        case .television: "电视"
        case .router: "路由器"
        case .waterHeater: "热水设备"
        case .generic: "设备"
        }
    }

    public var icon: String {
        switch self {
        case .light: "lightbulb.fill"
        case .climate: "thermometer.medium"
        case .fan: "fan.fill"
        case .purifier: "aqi.medium"
        case .humidifier: "humidity.fill"
        case .curtain: "curtains.closed"
        case .vacuum: "robotic.vacuum.fill"
        case .outlet: "poweroutlet.type.a.fill"
        case .sensor: "sensor.fill"
        case .fountain: "drop.fill"
        case .feeder: "pawprint.fill"
        case .camera: "web.camera.fill"
        case .speaker: "hifispeaker.fill"
        case .television: "tv.fill"
        case .router: "wifi.router.fill"
        case .waterHeater: "thermometer.water.waves"
        case .generic: "square.grid.2x2.fill"
        }
    }

    fileprivate var serviceNames: Set<String> {
        switch self {
        case .light: ["light"]
        case .climate: ["air-conditioner", "heater", "thermostat", "bath-heater", "electric-blanket"]
        case .fan: ["fan", "air-fresh"]
        case .purifier: ["air-purifier"]
        case .humidifier: ["humidifier", "dehumidifier"]
        case .curtain: ["curtain", "window-opener", "airer"]
        case .vacuum: ["vacuum"]
        case .outlet: ["outlet", "switch"]
        case .sensor: ["environment", "motion-detection", "magnet-sensor", "smoke-sensor", "water-leak-sensor", "illumination"]
        case .fountain: ["pet-drinking-fountain"]
        case .feeder: ["pet-feeder"]
        case .camera: ["camera-control", "motion-detection"]
        case .speaker: ["speaker", "play-control"]
        case .television: ["television", "speaker", "play-control", "remote-control"]
        case .router: ["router"]
        case .waterHeater: ["water-heater", "kettle"]
        case .generic: []
        }
    }

    fileprivate var controlNames: [String] {
        switch self {
        case .light: ["on", "brightness", "color-temperature", "color", "mode"]
        case .climate: ["on", "target-temperature", "mode", "fan-level", "heat-level", "horizontal-swing", "vertical-swing"]
        case .fan: ["on", "fan-level", "speed-level", "mode", "horizontal-swing", "vertical-swing"]
        case .purifier: ["on", "mode", "fan-level"]
        case .humidifier: ["on", "target-humidity", "mode", "fan-level"]
        case .curtain: ["target-position", "motor-control", "mode"]
        case .vacuum: ["mode", "fan-level"]
        case .outlet: ["on"]
        case .fountain: ["on", "mode", "out-water-interval"]
        case .feeder: ["target-feeding-measure"]
        case .camera: ["on", "night-shot", "human-tracking", "motion-detection"]
        case .speaker, .television: ["on", "volume", "mute", "input-control"]
        case .waterHeater: ["on", "target-temperature", "mode", "heat-level"]
        case .sensor, .router, .generic: []
        }
    }

    fileprivate var metricNames: [String] {
        switch self {
        case .purifier: ["pm2.5-density", "air-quality", "temperature", "relative-humidity", "status"]
        case .humidifier: ["relative-humidity", "water-level", "status", "temperature"]
        case .climate, .waterHeater: ["temperature", "relative-humidity", "status"]
        case .curtain: ["current-position", "status"]
        case .vacuum: ["status", "battery-level", "charging-state"]
        case .fountain: ["status", "water-shortage-status", "water-level"]
        case .feeder: ["pet-food-left-level", "status"]
        case .router: ["download-speed", "upload-speed", "connected-device-number", "status"]
        case .camera: ["camera-status", "status"]
        case .speaker, .television: ["playing-state", "status"]
        case .outlet: ["electric-power", "power-consumption", "voltage", "electric-current"]
        case .light: ["status"]
        case .fan: ["temperature", "relative-humidity", "status"]
        case .sensor: ["temperature", "relative-humidity", "illumination", "motion-detection-status", "contact-state", "smoke-concentration", "water-leak", "status"]
        case .generic: []
        }
    }
}

public struct MiotPropertyBinding: Identifiable, Sendable {
    public let service: MiotService
    public let property: MiotProperty
    public var id: MiotPropertyKey { .init(siid: service.id, piid: property.id) }
    public var name: String { miotStandardName(property.type, kind: "property") ?? "" }
    public var icon: String {
        switch name {
        case "temperature", "target-temperature": "thermometer.medium"
        case "relative-humidity", "target-humidity": "humidity.fill"
        case "battery-level", "charging-state": "battery.100percent"
        case "pm2.5-density", "air-quality": "aqi.medium"
        case "filter-life-level", "filter-left-time": "line.3.horizontal.decrease.circle"
        case "water-shortage-status", "water-level": "drop.fill"
        case "pet-food-left-level": "pawprint.fill"
        case "fault": "exclamationmark.circle"
        case "current-position": "curtains.closed"
        case "download-speed": "arrow.down"
        case "upload-speed": "arrow.up"
        case "connected-device-number": "network"
        default: "waveform.path"
        }
    }
}

public struct MiotActionBinding: Identifiable, Sendable {
    public let service: MiotService
    public let action: MiotAction
    public var id: String { "\(service.id).\(action.id)" }
    public var icon: String {
        switch miotStandardName(action.type, kind: "action") {
        case "start-charge": "house.fill"
        case "stop-sweeping", "stop", "close", "turn-off": "stop.fill"
        case "pause-sweeping", "pause": "pause.fill"
        case "pet-food-out": "pawprint.fill"
        case "open": "arrow.up"
        default: "play.fill"
        }
    }
}

public struct MiotControlGroup: Identifiable, Sendable {
    public let service: MiotService
    public let properties: [MiotPropertyBinding]
    public var id: Int { service.id }
}

/// Independent semantic presentation. Remaining fields stay reachable in advanced settings.
public struct MiotDevicePresentation: Sendable {
    public let kind: MiotDeviceKind
    public let power: MiotPropertyBinding?
    public let metrics: [MiotPropertyBinding]
    public let controls: [MiotControlGroup]
    public let actions: [MiotActionBinding]
    public var propertyKeys: Set<MiotPropertyKey> {
        Set(metrics.filter { !$0.property.writable }.map(\.id) + controls.flatMap { $0.properties.map(\.id) } + (power.map { [$0.id] } ?? []))
    }
    public var actionKeys: Set<String> { Set(actions.map(\.id)) }
    public var hasDashboard: Bool { power != nil || !metrics.isEmpty || !controls.isEmpty || !actions.isEmpty }

    public init(specification: MiotSpecification) {
        let kind = MiotDeviceKind(type: specification.type)
        self.kind = kind
        let services = specification.services.filter { !$0.isDeviceInformation }
        let main = services.filter { kind.serviceNames.contains(miotStandardName($0.type, kind: "service") ?? "") }
        var groups: [MiotControlGroup] = []
        for service in main {
            let properties = (service.properties ?? []).filter { property in
                property.writable && kind.controlNames.contains(miotStandardName(property.type, kind: "property") ?? "")
            }.sorted { lhs, rhs in
                let l = kind.controlNames.firstIndex(of: miotStandardName(lhs.type, kind: "property") ?? "") ?? .max
                let r = kind.controlNames.firstIndex(of: miotStandardName(rhs.type, kind: "property") ?? "") ?? .max
                return l == r ? lhs.id < rhs.id : l < r
            }.map { MiotPropertyBinding(service: service, property: $0) }
            if !properties.isEmpty { groups.append(.init(service: service, properties: properties)) }
        }
        let powers = groups.flatMap(\.properties).filter { $0.name == "on" && $0.property.format == "bool" && $0.property.readable }
        let power = powers.count == 1 ? powers.first : nil
        self.power = power
        let powerKey = power?.id
        controls = groups.compactMap { group in
            let fields = group.properties.filter { $0.id != powerKey }
            return fields.isEmpty ? nil : .init(service: group.service, properties: fields)
        }

        var candidates: [MiotPropertyBinding] = []
        let auxiliaries: Set<String> = ["environment", "battery", "filter", "power-consumption", "electricity"]
        let metricServices = services.filter {
            kind != .generic && (kind.serviceNames.union(auxiliaries).contains(miotStandardName($0.type, kind: "service") ?? ""))
        }
        let names = kind.metricNames + (kind == .generic ? [] : ["battery-level", "filter-life-level", "fault"])
        for name in names {
            for service in metricServices {
                let matches = (service.properties ?? []).filter { $0.readable && miotStandardName($0.type, kind: "property") == name }
                // Multiple status fields can have unrelated meanings; keep them individually named in advanced settings.
                if name == "status", matches.count > 1 { continue }
                for property in matches {
                    let binding = MiotPropertyBinding(service: service, property: property)
                    if !candidates.contains(where: { $0.id == binding.id }) { candidates.append(binding) }
                }
            }
        }
        metrics = Array(candidates.prefix(8))

        let quickNames: Set<String>
        switch kind {
        case .vacuum: quickNames = ["start-sweep", "stop-sweeping", "pause-sweeping", "start-charge"]
        case .curtain: quickNames = ["open", "close", "stop"]
        case .feeder: quickNames = ["pet-food-out"]
        case .speaker, .television: quickNames = ["play", "pause", "stop"]
        default: quickNames = []
        }
        actions = services.filter { service in
            kind.serviceNames.contains(miotStandardName(service.type, kind: "service") ?? "")
                || (kind == .vacuum && miotStandardName(service.type, kind: "service") == "battery")
        }.flatMap { service in
            (service.actions ?? []).filter { quickNames.contains(miotStandardName($0.type, kind: "action") ?? "") }
                .map { MiotActionBinding(service: service, action: $0) }
        }
    }
}

/// MIoT packed RGB uses 0xRRGGBB, with no alpha channel.
public struct MiotRGB: Equatable, Sendable {
    public let red: Double
    public let green: Double
    public let blue: Double
    public init?(value: JSONValue) {
        guard let number = value.numericValue, number.isFinite, number.rounded() == number,
              (0...0xFFFFFF).contains(number) else { return nil }
        let rgb = Int64(number)
        red = Double((rgb >> 16) & 255) / 255
        green = Double((rgb >> 8) & 255) / 255
        blue = Double(rgb & 255) / 255
    }
    public static func value(red: Double, green: Double, blue: Double) -> JSONValue? {
        guard [red, green, blue].allSatisfy({ $0.isFinite && (0...1).contains($0) }) else { return nil }
        let rgb = (Int64((red * 255).rounded()) << 16) | (Int64((green * 255).rounded()) << 8) | Int64((blue * 255).rounded())
        return .integer(rgb)
    }
}
