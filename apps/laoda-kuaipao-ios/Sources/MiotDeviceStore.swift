import Foundation
import Observation
import LaodaCore

@MainActor @Observable
final class MiotDeviceStore {
    let device: MiotDevice
    @ObservationIgnored private let client: HubClient
    private(set) var specification: MiotSpecification?
    private(set) var values: [MiotPropertyKey: JSONValue] = [:]
    private(set) var propertyErrors: [MiotPropertyKey: Int] = [:]
    private(set) var isLoading = false
    private(set) var isWriting = false
    var errorMessage: String?
    var actionMessage: String?

    init(device: MiotDevice, client: HubClient) { self.device = device; self.client = client }

    func load() async {
        guard !isLoading else { return }
        isLoading = true
        errorMessage = nil
        defer { isLoading = false }
        do {
            specification = try await client.specification(deviceID: device.id)
            try Task.checkCancellation()
            try await readValues()
        } catch is CancellationError { }
        catch { errorMessage = error.localizedDescription }
    }

    func refresh() async {
        guard !isLoading && !isWriting else { return }
        isLoading = true
        errorMessage = nil
        defer { isLoading = false }
        do { try await readValues() }
        catch is CancellationError { }
        catch { errorMessage = error.localizedDescription }
    }

    private func readValues() async throws {
        let properties = specification?.services.filter { !$0.isDeviceInformation }.flatMap { service in
            (service.properties ?? []).filter(\.readable).map { MiotPropertyReference(siid: service.iid, piid: $0.iid) }
        } ?? []
        for start in stride(from: 0, to: properties.count, by: 150) {
            try Task.checkCancellation()
            let batch = Array(properties[start..<min(start + 150, properties.count)])
            let response = try await client.readProperties(deviceID: device.id, properties: batch)
            apply(response)
        }
    }

    private func apply(_ response: MiotPropertiesResponse) {
        for result in response.results {
            if result.code == 0, let value = result.value {
                values[result.key] = value
                propertyErrors[result.key] = nil
            } else if result.code != 0 {
                propertyErrors[result.key] = result.code
                values[result.key] = nil
            }
        }
    }

    func write(service: MiotService, property: MiotProperty, value: JSONValue) async {
        guard !isWriting && !isLoading else { return }
        guard property.writable, property.accepts(value) else {
            errorMessage = MiotInputError.invalidValue.localizedDescription
            return
        }
        isWriting = true
        errorMessage = nil
        let key = MiotPropertyKey(siid: service.iid, piid: property.iid)
        defer { isWriting = false }
        do {
            let response = try await client.writeProperties(deviceID: device.id, properties: [.init(siid: service.iid, piid: property.iid, value: value)])
            guard response.success, let result = response.results.first, result.code == 0 else {
                errorMessage = "设备未接受这次设置（\(response.results.first?.code ?? -1)）。"
                return
            }
            if property.readable {
                let readback = try await client.readProperties(deviceID: device.id, properties: [.init(siid: service.iid, piid: property.iid)])
                apply(readback)
                if !readback.success { errorMessage = "设置已提交，但暂时无法读取最新状态。" }
            } else {
                values[key] = value
                propertyErrors[key] = nil
            }
        } catch { errorMessage = error.localizedDescription }
    }

    func invoke(service: MiotService, action: MiotAction, input: [JSONValue]) async {
        guard !isWriting && !isLoading else { return }
        guard action.input.count == input.count, zip(action.input, input).allSatisfy({ id, value in
            service.properties?.first(where: { $0.id == id })?.accepts(value) == true
        }) else {
            errorMessage = MiotInputError.invalidValue.localizedDescription
            return
        }
        isWriting = true
        errorMessage = nil
        actionMessage = nil
        defer { isWriting = false }
        do {
            let response = try await client.invokeAction(deviceID: device.id, siid: service.iid, aiid: action.iid, input: input)
            guard response.success && response.result.code == 0 else {
                errorMessage = "设备未接受这次操作（\(response.result.code)）。"
                return
            }
            actionMessage = response.result.out.isEmpty ? "设备已接收操作。" : response.result.out.map(\.text).joined(separator: "、")
            do { try await readValues() }
            catch { errorMessage = "操作已提交，读取最新状态失败：\(error.localizedDescription)" }
        } catch { errorMessage = error.localizedDescription }
    }
}
