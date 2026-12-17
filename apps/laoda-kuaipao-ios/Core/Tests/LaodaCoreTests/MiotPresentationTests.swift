import Foundation
import Testing
@testable import LaodaCore

private func property(_ id: Int, _ name: String, format: String = "uint8", access: [String] = ["read"], extra: [String: Any] = [:]) -> [String: Any] {
    ["iid": id, "type": "urn:miot-spec-v2:property:\(name):0:test:1", "format": format, "access": access].merging(extra) { _, new in new }
}
private func service(_ id: Int, _ name: String, properties: [[String: Any]], actions: [[String: Any]] = []) -> [String: Any] {
    ["iid": id, "type": "urn:miot-spec-v2:service:\(name):0:test:1", "properties": properties, "actions": actions]
}
private func specification(_ name: String, _ services: [[String: Any]]) throws -> MiotSpecification {
    try JSONDecoder().decode(MiotSpecification.self, from: JSONSerialization.data(withJSONObject: ["type": "urn:miot-spec-v2:device:\(name):0:test:1", "services": services]))
}

@Test func purifierPowerNeverTargetsItsScreenOrIndicatorLight() throws {
    let spec = try specification("air-purifier", [
        service(91, "screen", properties: [property(1, "on", format: "bool", access: ["read", "write"])]),
        service(72, "indicator-light", properties: [property(1, "on", format: "bool", access: ["read", "write"])]),
        service(43, "air-purifier", properties: [property(9, "on", format: "bool", access: ["read", "write"]), property(8, "mode", access: ["read", "write"])]),
        service(66, "environment", properties: [property(22, "pm2.5-density", extra: ["unit": "μg/m3"]), property(33, "relative-humidity")])
    ])
    let view = MiotDevicePresentation(specification: spec)
    #expect(view.power?.id == .init(siid: 43, piid: 9))
    #expect(view.metrics.first?.id == .init(siid: 66, piid: 22))
    #expect(view.metrics.first?.property.formatted(.integer(12)) == "12 μg/m³")
    #expect(!view.propertyKeys.contains(.init(siid: 91, piid: 1)))
    #expect(!view.propertyKeys.contains(.init(siid: 72, piid: 1)))
}

@Test func multipleLightChannelsStayIndependentAndWriteOnlyPowerStaysOperable() throws {
    let spec = try specification("light", [
        service(2, "light", properties: [property(1, "on", format: "bool", access: ["read", "write"])]),
        service(5, "light", properties: [property(1, "on", format: "bool", access: ["read", "write"])]),
        service(9, "light", properties: [property(1, "on", format: "bool", access: ["write"])])
    ])
    let view = MiotDevicePresentation(specification: spec)
    #expect(view.power == nil)
    #expect(view.controls.count == 3)
    #expect(view.propertyKeys.count == 3)
}

@Test func fountainUsesVendorsChineseSemanticsRatherThanTranslatingAutoLiterally() throws {
    let spec = try specification("pet-drinking-fountain", [service(2, "pet-drinking-fountain", properties: [
        property(3, "status", extra: ["description": "Status", "comment": "水泵工作状态", "value-list": [["value": 1, "description": "Waterless", "comment": "未出水"]]]),
        property(4, "mode", access: ["read", "write"], extra: ["value-list": [["value": 0, "description": "Auto", "comment": "感应出水"]]]),
        property(7, "out-water-interval", access: ["read", "write"], extra: ["value-range": [15, 120, 15], "unit": "minutes"])
    ])])
    let view = MiotDevicePresentation(specification: spec)
    #expect(view.metrics.first?.property.displayName == "水泵工作状态")
    #expect(view.metrics.first?.property.formatted(.integer(1)) == "未出水")
    let mode = try #require(view.controls.first?.properties.first)
    #expect(mode.property.formatted(.integer(0)) == "感应出水")
    let interval = try #require(view.controls.first?.properties.last?.property)
    #expect(interval.accepts(.integer(45)))
    #expect(!interval.accepts(.integer(16)))
    #expect(!interval.accepts(.integer(135)))
}

@Test func feederKeepsActionParameterIdentityAndAmbiguousStatusesInAdvancedSettings() throws {
    let spec = try specification("pet-feeder", [service(37, "pet-feeder", properties: [
        property(6, "pet-food-left-level"),
        property(8, "feeding-measure", access: [], extra: ["value-range": [1, 30, 1]]),
        property(10, "status", extra: ["comment": "卡粮状态"]),
        property(11, "status", extra: ["comment": "出粮状态"])
    ], actions: [["iid": 12, "type": "urn:miot-spec-v2:action:pet-food-out:0:test:1", "in": [8]]])])
    let view = MiotDevicePresentation(specification: spec)
    let action = try #require(view.actions.first)
    #expect(action.service.id == 37 && action.action.id == 12)
    #expect(action.action.input == [8])
    #expect(!view.propertyKeys.contains(.init(siid: 37, piid: 8)))
    #expect(!view.propertyKeys.contains(.init(siid: 37, piid: 10)))
    #expect(!view.propertyKeys.contains(.init(siid: 37, piid: 11)))
}

@Test func unknownAndVendorLookalikesKeepTheirGenericControls() throws {
    let raw = service(2, "light", properties: [property(1, "on", format: "bool", access: ["read", "write"])])
    #expect(!MiotDevicePresentation(specification: try specification("unknown-device", [raw])).hasDashboard)
    var vendor = raw
    vendor["type"] = "urn:vendor:service:light:0:test:1"
    let view = MiotDevicePresentation(specification: try specification("light", [vendor]))
    #expect(!view.hasDashboard)
    #expect(view.propertyKeys.isEmpty)
    #expect(miotStandardName("urn:vendor:property:on:0", kind: "property") == nil)
    #expect(miotStandardName("urn:miot-spec-v2:action:on:0", kind: "property") == nil)
}

@Test func numericAndColorControlsRejectInvalidWireValues() throws {
    let spec = try specification("light", [service(2, "light", properties: [
        property(1, "color", format: "uint32", access: ["read", "write"], extra: ["value-range": [0, 16777215, 1]]),
        property(2, "brightness", extra: ["value-range": [1, 100, 1]]),
        property(3, "name", format: "string"),
        property(4, "bad-range", format: "uint64", extra: ["value-range": [0, 18446744073709551615.0, 1]])
    ])])
    let properties = try #require(spec.services.first?.properties)
    #expect(MiotRGB.value(red: 1, green: 0.5, blue: 0) == .integer(0xFF8000))
    let color = try #require(MiotRGB(value: .integer(0xFF8000)))
    #expect(MiotRGB.value(red: color.red, green: color.green, blue: color.blue) == .integer(0xFF8000))
    #expect(MiotRGB(value: .integer(-1)) == nil)
    #expect(MiotRGB(value: .number(2.5)) == nil)
    #expect(MiotRGB.value(red: .nan, green: 0, blue: 0) == nil)
    #expect(!properties[0].accepts(.integer(0x1000000)))
    #expect(!properties[1].accepts(.number(50.5)))
    #expect(!properties[1].accepts(.integer(0)))
    #expect(!properties[2].accepts(.integer(1)))
    #expect(properties[3].sliderRange == nil)
}
