import Foundation

public enum JSONValue: Codable, Equatable, Sendable, Hashable {
    case bool(Bool), integer(Int64), number(Double), string(String), array([JSONValue]), object([String: JSONValue]), null

    public init(from decoder: Decoder) throws {
        let value = try decoder.singleValueContainer()
        if value.decodeNil() { self = .null }
        else if let v = try? value.decode(Bool.self) { self = .bool(v) }
        else if let v = try? value.decode(Int64.self) { self = .integer(v) }
        else if let v = try? value.decode(Double.self) { self = .number(v) }
        else if let v = try? value.decode(String.self) { self = .string(v) }
        else if let v = try? value.decode([JSONValue].self) { self = .array(v) }
        else { self = .object(try value.decode([String: JSONValue].self)) }
    }

    public func encode(to encoder: Encoder) throws {
        var value = encoder.singleValueContainer()
        switch self {
        case .bool(let v): try value.encode(v)
        case .integer(let v): try value.encode(v)
        case .number(let v): try value.encode(v)
        case .string(let v): try value.encode(v)
        case .array(let v): try value.encode(v)
        case .object(let v): try value.encode(v)
        case .null: try value.encodeNil()
        }
    }

    public var numericValue: Double? {
        switch self { case .integer(let v): Double(v); case .number(let v): v; default: nil }
    }
    public var boolValue: Bool? { if case .bool(let v) = self { v } else { nil } }
    public var text: String {
        switch self {
        case .bool(let v): v ? "开启" : "关闭"
        case .integer(let v): String(v)
        case .number(let v): v.formatted(.number.precision(.fractionLength(0...3)))
        case .string(let v): v
        case .null: "—"
        case .array(let v): v.map(\.text).joined(separator: "、")
        case .object: "复合数据"
        }
    }

    public static func parse(_ input: String, format: String) throws -> JSONValue {
        if format == "string" { return .string(input) }
        let text = input.trimmingCharacters(in: .whitespacesAndNewlines)
        if format == "bool" {
            if text == "true" { return .bool(true) }
            if text == "false" { return .bool(false) }
        } else if format == "float", let value = Double(text), value.isFinite {
            return .number(value)
        } else if let value = Int64(text) {
            let bounds: ClosedRange<Int64>?
            switch format {
            case "uint8": bounds = 0...255
            case "uint16": bounds = 0...65535
            case "uint32": bounds = 0...4294967295
            case "uint64": bounds = 0...Int64.max
            case "int8": bounds = -128...127
            case "int16": bounds = -32768...32767
            case "int32": bounds = -2147483648...2147483647
            case "int64": bounds = Int64.min...Int64.max
            default: bounds = nil
            }
            if bounds?.contains(value) == true { return .integer(value) }
        }
        throw MiotInputError.invalidValue
    }
}

public enum MiotInputError: LocalizedError, Sendable {
    case invalidValue, invalidAuthorization, invalidCallback, authorizationDenied
    public var errorDescription: String? {
        switch self {
        case .invalidValue: "请输入设备支持的有效数值。"
        case .invalidAuthorization: "中枢返回的登录链接无效，请重新登录。"
        case .invalidCallback: "登录结果不匹配或已过期，请重新登录。"
        case .authorizationDenied: "小米账号未完成授权。"
        }
    }
}

public struct XiaomiStatus: Decodable, Sendable {
    public let configured: Bool
    public let authenticated: Bool
    public let deviceCount: Int?
    enum CodingKeys: String, CodingKey { case configured, authenticated; case deviceCount = "device_count" }
}

public struct XiaomiAuthorization: Decodable, Identifiable, Sendable {
    public let url: URL
    public let expiresIn: Int
    public var id: String { url.absoluteString }
    enum CodingKeys: String, CodingKey { case url; case expiresIn = "expires_in" }

    private func singleParameter(_ name: String) throws -> String {
        let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.filter { $0.name == name } ?? []
        guard items.count == 1, let value = items.first?.value, !value.isEmpty else { throw MiotInputError.invalidAuthorization }
        return value
    }

    public var applicationID: String { get throws { try singleParameter("client_id") } }
    public var deviceID: String { get throws { try singleParameter("device_id") } }
    public var state: String { get throws { try singleParameter("state") } }

    public var nativeAuthorizationURL: URL {
        get throws {
            _ = try redirectURL
            let appID = try applicationID
            _ = try deviceID
            guard appID == "2882303761520251711" else { throw MiotInputError.invalidAuthorization }
            var parts = URLComponents()
            parts.scheme = "mihomeoauth"
            parts.host = "authorize"
            var query = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
            query.removeAll { ["callback_scheme", "_locale", "_loginType"].contains($0.name) }
            query.append(.init(name: "callback_scheme", value: "mipassport\(appID)"))
            query.append(.init(name: "_locale", value: "zh_CN"))
            query.append(.init(name: "_loginType", value: "ticket"))
            parts.queryItems = query
            guard let native = parts.url else { throw MiotInputError.invalidAuthorization }
            return native
        }
    }

    public func normalizedNativeCallback(_ callback: URL) throws -> URL {
        guard callback.scheme == "mipassport\(try applicationID)", callback.fragment == nil,
              callback.user == nil, callback.password == nil,
              let items = URLComponents(url: callback, resolvingAgainstBaseURL: false)?.queryItems else { throw MiotInputError.invalidCallback }
        if items.contains(where: { $0.name == "state" && $0.value == "cancel" }) { throw MiotInputError.authorizationDenied }
        var normalized = URLComponents(url: try redirectURL, resolvingAgainstBaseURL: false)!
        normalized.queryItems = items
        guard let url = normalized.url else { throw MiotInputError.invalidCallback }
        _ = try credentials(from: url)
        return url
    }

    public var redirectURL: URL {
        get throws {
            guard url.scheme == "https", url.host == "account.xiaomi.com", url.user == nil, url.password == nil,
                  let redirect = URL(string: try singleParameter("redirect_uri")),
                  ["http", "https"].contains(redirect.scheme), redirect.host != nil,
                  redirect.user == nil, redirect.password == nil, redirect.query == nil, redirect.fragment == nil
            else { throw MiotInputError.invalidAuthorization }
            _ = try singleParameter("state")
            return redirect
        }
    }

    public func matchesCallback(_ callback: URL) -> Bool {
        guard let expected = try? redirectURL else { return false }
        func port(_ url: URL) -> Int { url.port ?? (url.scheme == "https" ? 443 : 80) }
        return callback.scheme?.lowercased() == expected.scheme?.lowercased()
            && callback.host?.lowercased() == expected.host?.lowercased()
            && port(callback) == port(expected) && callback.path == expected.path
            && callback.user == nil && callback.password == nil
    }

    public func credentials(from callback: URL) throws -> XiaomiCallback {
        guard matchesCallback(callback), callback.fragment == nil else { throw MiotInputError.invalidCallback }
        let items = URLComponents(url: callback, resolvingAgainstBaseURL: false)?.queryItems ?? []
        func single(_ name: String) -> String? {
            let values = items.filter { $0.name == name }
            return values.count == 1 ? values.first?.value : nil
        }
        guard single("state") == (try singleParameter("state")) else { throw MiotInputError.invalidCallback }
        if items.contains(where: { $0.name == "error" }) { throw MiotInputError.authorizationDenied }
        guard let code = single("code"), !code.isEmpty, code.utf8.count <= 4096,
              let state = single("state") else { throw MiotInputError.invalidCallback }
        return XiaomiCallback(state: state, code: code)
    }
}

public struct XiaomiCallback: Encodable, Sendable {
    public let state: String
    public let code: String
}

public struct MiotRoom: Decodable, Identifiable, Sendable {
    public let id: String
    public let name: String
}

public struct MiotHome: Decodable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let rooms: [MiotRoom]
    public let shared: Bool
}

public struct MiotDevice: Decodable, Identifiable, Sendable {
    public let did: String
    public var id: String { did }
    public let name: String
    public let model: String?
    public let online: Bool
    public let specType: String?
    public let homeID: String?
    public let homeName: String?
    public let roomName: String?
    enum CodingKeys: String, CodingKey {
        case did, name, model, online
        case specType = "spec_type", homeID = "home_id", homeName = "home_name", roomName = "room_name"
    }
    public var icon: String {
        let kind = MiotDeviceKind(type: specType ?? "")
        if kind != .generic { return kind.icon }
        let type = specType?.split(separator: ":").dropFirst(3).first.map(String.init) ?? ""
        switch type {
        case "light": return "lightbulb"
        case "switch", "outlet": return "poweroutlet.type.a"
        case "air-conditioner", "air-purifier": return "airconditioner.horizontal"
        case "fan": return "fan"
        case "vacuum": return "robotic.vacuum"
        case "curtain": return "curtains.closed"
        case "speaker": return "hifispeaker"
        case "television": return "tv"
        case "lock": return "lock"
        case "gateway": return "network"
        default: return "square.grid.2x2"
        }
    }
}

public struct MiotInventory: Decodable, Sendable {
    public let homes: [MiotHome]
    public let devices: [MiotDevice]
    public let syncedAt: UInt64?
    enum CodingKeys: String, CodingKey { case homes, devices; case syncedAt = "synced_at" }
}

public struct MiotPropertyKey: Hashable, Sendable {
    public let siid: Int
    public let piid: Int
    public init(siid: Int, piid: Int) { self.siid = siid; self.piid = piid }
}

public struct MiotPropertyReference: Codable, Sendable {
    public let siid: Int
    public let piid: Int
    public init(siid: Int, piid: Int) { self.siid = siid; self.piid = piid }
}

public struct MiotPropertyWrite: Encodable, Sendable {
    public let siid: Int
    public let piid: Int
    public let value: JSONValue
    public init(siid: Int, piid: Int, value: JSONValue) { self.siid = siid; self.piid = piid; self.value = value }
}

public struct MiotPropertyResult: Decodable, Sendable {
    public let did: String
    public let siid: Int
    public let piid: Int
    public let code: Int
    public let value: JSONValue?
    public var key: MiotPropertyKey { MiotPropertyKey(siid: siid, piid: piid) }
}

public struct MiotPropertiesResponse: Decodable, Sendable {
    public let success: Bool
    public let results: [MiotPropertyResult]
}

public struct MiotActionResponse: Decodable, Sendable {
    public let success: Bool
    public let result: Result
    public struct Result: Decodable, Sendable {
        public let code: Int
        public let out: [JSONValue]
    }
}

public struct MiotSpecification: Decodable, Sendable {
    public let type: String
    public let services: [MiotService]
}

public struct MiotService: Decodable, Identifiable, Sendable {
    public let iid: Int
    public var id: Int { iid }
    public let type: String
    public let description: String?
    public let comment: String?
    public let properties: [MiotProperty]?
    public let actions: [MiotAction]?
    public var displayName: String { miotName(type, description, comment) }
    public var isDeviceInformation: Bool { type.contains(":device-information:") }
}

public struct MiotValueOption: Decodable, Identifiable, Sendable {
    public let value: JSONValue
    public let description: String
    public let comment: String?
    public var id: JSONValue { value }
    public var displayName: String { miotTranslatedText(description, comment) }
}

public struct MiotProperty: Decodable, Identifiable, Sendable {
    public let iid: Int
    public var id: Int { iid }
    public let type: String
    public let description: String?
    public let comment: String?
    public let format: String
    public let access: [String]
    public let unit: String?
    public let valueList: [MiotValueOption]?
    public let valueRange: [Double]?
    enum CodingKeys: String, CodingKey {
        case iid, type, description, comment, format, access, unit
        case valueList = "value-list", valueRange = "value-range"
    }
    public var displayName: String { miotName(type, description, comment) }
    public var readable: Bool { access.contains("read") }
    public var writable: Bool { access.contains("write") }
    public var sliderRange: ClosedRange<Double>? {
        guard let range = valueRange, range.count == 3, range.allSatisfy(\.isFinite),
              range[0] < range[1], range[2] > 0 else { return nil }
        if format != "float" {
            guard Int64(exactly: range[0]) != nil, Int64(exactly: range[1]) != nil,
                  Int64(exactly: range[2]) != nil else { return nil }
        }
        return range[0]...range[1]
    }
    public func accepts(_ value: JSONValue) -> Bool {
        switch (format, value) {
        case ("bool", .bool), ("string", .string): break
        case ("float", .number(let number)): guard number.isFinite else { return false }
        case ("float", .integer): break
        case (_, .integer(let integer)):
            guard (try? JSONValue.parse(String(integer), format: format)) == value else { return false }
        default: return false
        }
        if let list = valueList, !list.isEmpty, !list.contains(where: { $0.value == value }) { return false }
        if let range = valueRange {
            guard range.count == 3, range.allSatisfy(\.isFinite), range[2] > 0, range[0] <= range[1],
                  let number = value.numericValue, (range[0]...range[1]).contains(number) else { return false }
            let steps = (number - range[0]) / range[2]
            guard abs(steps - steps.rounded()) < 0.000001 else { return false }
        }
        return true
    }
    public func formatted(_ value: JSONValue?) -> String {
        guard let value else { return "—" }
        if let option = valueList?.first(where: { $0.value == value }) { return option.displayName }
        let suffix = ["percentage": "%", "celsius": "°C", "fahrenheit": "°F", "kelvin": "K", "lux": " lx", "watt": " W", "volt": " V", "ampere": " A", "seconds": " 秒", "minutes": " 分钟", "hours": " 小时", "days": " 天", "μg/m3": " μg/m³", "micrograms-per-cubic-meter": " μg/m³", "ppm": " ppm", "gram": " g", "grams": " g", "liter": " L", "watt-hour": " Wh", "kilowatt-hour": " kWh", "kWh": " kWh", "milliampere": " mA", "pascal": " Pa", "rpm": " rpm", "bytes": " B", "kilobytes-per-second": " KB/s", "megabytes-per-second": " MB/s"]
        return value.text + (unit.map { suffix[$0] ?? (["none", ""].contains($0) ? "" : " \($0)") } ?? "")
    }
}

public struct MiotAction: Decodable, Identifiable, Sendable {
    public let iid: Int
    public var id: Int { iid }
    public let type: String
    public let description: String?
    public let comment: String?
    public let input: [Int]
    enum CodingKeys: String, CodingKey { case iid, type, description, comment; case input = "in" }
    public var displayName: String { miotName(type, description, comment) }
}

private func miotHasChinese(_ text: String) -> Bool {
    text.unicodeScalars.contains { (0x3400...0x9FFF).contains(Int($0.value)) }
}

private func miotTranslatedText(_ text: String, _ comment: String? = nil) -> String {
    if let comment, miotHasChinese(comment) { return comment }
    let labels = ["auto": "自动", "manual": "手动", "sleep": "睡眠", "favorite": "最爱", "silent": "静音", "low": "低", "medium": "中", "high": "高", "normal": "正常", "empty": "已空", "idle": "待机", "busy": "工作中", "charging": "充电中", "full": "已充满", "no faults": "无故障", "faults": "有故障", "excellent": "优", "good": "良", "moderate": "轻度污染", "poor": "中度污染", "heavy pollution": "重度污染", "hazardous": "严重污染", "cool": "制冷", "heat": "制热", "dry": "除湿", "fan": "送风", "off": "关闭", "on": "开启", "open": "打开", "close": "关闭", "stop": "停止", "pause": "暂停", "waterless": "未出水", "watering": "出水中", "interval": "间歇", "constant": "持续", "abnormal": "异常"]
    return labels[text.lowercased()] ?? text
}

private func miotName(_ urn: String, _ description: String?, _ comment: String? = nil) -> String {
    if let comment, miotHasChinese(comment) { return comment }
    if let description, description.unicodeScalars.contains(where: { (0x3400...0x9FFF).contains(Int($0.value)) }) { return description }
    let name = urn.split(separator: ":").dropFirst(3).first.map(String.init) ?? ""
    let names = ["on": "开关", "light": "灯光", "switch": "开关", "brightness": "亮度", "color-temperature": "色温", "color": "颜色", "mode": "模式", "fan-level": "风速", "temperature": "温度", "target-temperature": "目标温度", "relative-humidity": "湿度", "battery-level": "电量", "volume": "音量", "status": "状态", "fault": "故障", "power-consumption": "用电量", "physical-controls-locked": "童锁", "start-charge": "开始充电", "start-sweep": "开始清扫", "stop-sweeping": "停止清扫", "pause-sweeping": "暂停清扫", "toggle": "切换开关", "air-conditioner": "空调", "air-purifier": "空气净化器", "fan": "风扇", "environment": "环境", "battery": "电池", "play": "播放", "pause": "暂停", "stop": "停止", "open": "打开", "close": "关闭"]
    let extra = ["pet-drinking-fountain": "宠物饮水", "pet-feeder": "宠物喂食", "out-water-interval": "出水间隔", "water-shortage-status": "缺水状态", "water-level": "水位", "target-humidity": "目标湿度", "filter": "滤芯", "filter-life-level": "滤芯寿命", "filter-left-time": "滤芯剩余时间", "filter-used-time": "滤芯使用时间", "desiccant": "干燥剂", "desiccant-left-time": "干燥剂剩余时间", "pet-food-left-level": "剩余粮量", "feeding-measure": "出粮量", "target-feeding-measure": "目标出粮量", "pet-food-out": "出粮", "pm2.5-density": "PM2.5", "air-quality": "空气质量", "charging-state": "充电状态", "current-position": "当前开合", "target-position": "目标开合", "motor-control": "运行方向", "horizontal-swing": "左右摆风", "vertical-swing": "上下摆风", "heat-level": "加热档位", "speed-level": "速度", "mute": "静音", "playing-state": "播放状态", "camera-control": "摄像机", "camera-status": "摄像机状态", "night-shot": "夜视", "human-tracking": "人形追踪", "motion-detection": "移动侦测", "download-speed": "下载速度", "upload-speed": "上传速度", "connected-device-number": "连接设备", "router": "路由器", "indicator-light": "指示灯", "screen": "屏幕", "no-disturb": "免打扰", "do-not-disturb": "免打扰", "physical-controls-locked": "童锁", "water-heater": "热水器", "dehumidifier": "除湿机", "humidifier": "加湿器", "start-charge": "回充", "vacuum": "扫地机器人", "curtain": "窗帘", "outlet": "插座", "speaker": "音箱", "television": "电视"]
    // A specific vendor description distinguishes repeated status/fault fields.
    if ["status", "fault"].contains(name), let description,
       !["Status", "Device Fault", "Fault"].contains(description) { return description }
    return extra[name] ?? names[name] ?? description ?? name.replacingOccurrences(of: "-", with: " ")
}
