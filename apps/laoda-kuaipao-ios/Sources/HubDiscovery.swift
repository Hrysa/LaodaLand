import Foundation
import Network
import Observation

struct DiscoveredHub: Identifiable, Equatable, Sendable {
    let name: String
    let address: String
    var id: String { address }
}

@MainActor @Observable
final class HubDiscovery {
    private(set) var hubs: [DiscoveredHub] = []
    @ObservationIgnored private var browser: NWBrowser?

    func start() {
        guard browser == nil else { return }
        let browser = NWBrowser(for: .bonjourWithTXTRecord(type: "_laoda-hub._tcp", domain: "local."), using: .tcp)
        browser.browseResultsChangedHandler = { [weak self] results, _ in
            let hubs: [DiscoveredHub] = results.compactMap { result in
                guard case .bonjour(let record) = result.metadata,
                      case .string(let address) = record.getEntry(for: "url"),
                      let parts = URLComponents(string: address), ["http", "https"].contains(parts.scheme),
                      let host = parts.host, host.hasSuffix(".local"), parts.user == nil,
                      parts.password == nil, parts.query == nil, parts.fragment == nil,
                      parts.path.isEmpty || parts.path == "/" else { return nil }
                guard case .service(let name, _, _, _) = result.endpoint else { return nil }
                return DiscoveredHub(name: name, address: address)
            }.sorted { $0.address < $1.address }
            Task { @MainActor [weak self] in self?.hubs = hubs }
        }
        browser.start(queue: .main)
        self.browser = browser
    }

    func stop() { browser?.cancel(); browser = nil }
}
