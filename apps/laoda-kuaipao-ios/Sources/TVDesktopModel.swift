import Foundation
import LaodaCore
import Observation

@Observable @MainActor
final class TVDesktopModel {
    struct SectionKey: Equatable { let connection: Int; let section: TVDesktopSection }
    struct CatalogKey: Equatable {
        let section: SectionKey
        let folder: String?
        let query: String
        let filters: [String: String]
    }

    private(set) var client: TVDesktopClient?
    private(set) var section: TVDesktopSection = .movies
    private(set) var items: [TVDesktopItem] = []
    private(set) var filters: [TVDesktopFilter] = []
    private(set) var hot: [TVDesktopItem] = []
    private(set) var loading = false
    private(set) var hasMore = false
    private(set) var catalogError: String?
    private(set) var actionBusy = false
    private(set) var playback: TVDesktopPlayback?
    var selectedFilters: [String: String] = [:]
    var folders: [TVDesktopItem] = []
    var query = ""
    var actionError: String?
    var showsControls = false
    var episodes: TVDesktopResponse?
    private var connection = 0
    private var address = ""
    private var page = 0
    private var requestVersion = 0
    private var actionVersion = 0
    private var awaiting: (session: String, deadline: ContinuousClock.Instant)?
    var pendingSession: String? { awaiting?.session }

    var sectionKey: SectionKey { SectionKey(connection: connection, section: section) }
    var catalogKey: CatalogKey {
        CatalogKey(section: sectionKey, folder: folders.last?.id, query: section.providerSearch ? query : "", filters: selectedFilters)
    }
    var visibleItems: [TVDesktopItem] {
        if section.providerSearch || query.isEmpty { return items }
        return items.filter { $0.title.localizedStandardContains(query) }
    }

    func useAddress(_ value: String) {
        guard address != value else { return }
        address = value
        actionBusy = false
        actionError = nil
        select(.movies)
        install(nil)
        do { install(try TVDesktopClient.paired(address: value)) }
        catch { actionError = error.localizedDescription }
    }

    private func install(_ value: TVDesktopClient?) {
        client = value
        connection += 1
        actionVersion += 1
        playback = nil
        awaiting = nil
        showsControls = false
        episodes = nil
    }

    func pair(address: String, qr: String) async {
        guard !actionBusy else { return }
        actionBusy = true
        defer { if self.address == address { actionBusy = false } }
        do {
            let paired = try await TVDesktopClient.pair(address: address, qr: qr)
            if self.address == address { install(paired) }
        } catch { if self.address == address { actionError = error.localizedDescription } }
    }

    func select(_ value: TVDesktopSection) {
        section = value
        query = ""
        selectedFilters = [:]
        folders = []
    }

    func loadCatalog(more: Bool = false) async {
        guard let client, !more || (!loading && hasMore) else { return }
        let key = catalogKey
        requestVersion += 1
        let stamp = requestVersion
        let number = more ? page + 1 : 1
        if !more { items = []; hasMore = false; page = 0 }
        loading = true
        catalogError = nil
        defer { if stamp == requestVersion { loading = false } }
        do {
            let response = try await client.catalog(section: key.section.section, page: number, query: key.query,
                                                    filters: key.filters, folder: key.folder)
            guard key == catalogKey, stamp == requestVersion, !Task.isCancelled else { return }
            items.append(contentsOf: response.items ?? [])
            hasMore = response.hasMore == true
            page = number
        } catch {
            guard key == catalogKey, stamp == requestVersion, !Task.isCancelled else { return }
            if !handlePairingError(error) {
                if more { actionError = error.localizedDescription }
                else { catalogError = error.localizedDescription }
            }
        }
    }

    func loadExtras() async {
        let key = sectionKey
        filters = []; hot = []
        guard let client, key.section.providerSearch else { return }
        async let filterResult = try? client.filters(section: key.section)
        async let hotResult = key.section == .sakura ? nil : try? client.hot(section: key.section)
        let results = await (filterResult, hotResult)
        guard key == sectionKey, !Task.isCancelled else { return }
        filters = results.0?.filters ?? []
        hot = results.1?.items ?? []
    }

    func open(_ item: TVDesktopItem) async {
        if item.kind == .folder { folders.append(item); query = ""; return }
        guard let client, !actionBusy else { return }
        let key = catalogKey
        let version = actionVersion
        actionBusy = true
        defer { if key.section.connection == connection { actionBusy = false } }
        do {
            if item.kind == .details {
                let detail = try await client.details(item.id)
                guard key == catalogKey, version == actionVersion else { return }
                guard let entries = detail.items, let first = entries.first else { throw TVDesktopError.rejected("这部片暂时没有可播放的剧集。") }
                if entries.count == 1 { try await start(first, client: client) }
                else { episodes = detail; showsControls = true }
            } else {
                try await start(item, client: client)
            }
        } catch {
            guard version == actionVersion else { return }
            if !handlePairingError(error) { actionError = error.localizedDescription }
        }
    }

    private func start(_ item: TVDesktopItem, client: TVDesktopClient) async throws {
        actionVersion += 1
        let version = actionVersion
        let response: TVDesktopResponse
        do { response = try await client.play(item.id) }
        catch {
            if version == actionVersion && !handlePairingError(error) { actionError = error.localizedDescription }
            return
        }
        guard version == actionVersion, let session = response.session else { return }
        awaiting = (session, .now.advanced(by: .seconds(12)))
        playback = nil
        episodes = nil
        showsControls = true
    }

    func watchPlayback() async {
        while !Task.isCancelled, let client {
            if !actionBusy {
                let version = actionVersion
                do {
                    let response = try await client.status()
                    if version == actionVersion && !actionBusy && !Task.isCancelled {
                        if let pending = awaiting {
                            if response.playback?.session == pending.session { awaiting = nil; playback = response.playback }
                            else if ContinuousClock.now >= pending.deadline {
                                awaiting = nil
                                playback = response.playback
                                actionError = "电视还没有打开播放器，请检查电视画面后重试。"
                            }
                        } else { playback = response.playback }
                    }
                } catch {
                    if version == actionVersion && !Task.isCancelled {
                        if handlePairingError(error) { return }
                        if let pending = awaiting, ContinuousClock.now >= pending.deadline {
                            awaiting = nil; actionError = error.localizedDescription
                        }
                    }
                }
            }
            do { try await Task.sleep(for: .milliseconds(900)) } catch { return }
        }
    }

    func control(_ command: String, position: Int64? = nil, option: String? = nil) async {
        guard let client, let playback, !actionBusy else { return }
        actionVersion += 1
        let version = actionVersion
        let activeConnection = connection
        actionBusy = true
        defer { if activeConnection == connection { actionBusy = false } }
        do {
            let response = try await client.control(command, playback: playback, positionMs: position, option: option)
            guard version == actionVersion else { return }
            self.playback = response.playback
            if command == "stop" { showsControls = false }
        } catch {
            guard version == actionVersion else { return }
            if !handlePairingError(error) { actionError = error.localizedDescription }
        }
    }

    private func handlePairingError(_ error: Error) -> Bool {
        if let issue = error as? TVDesktopError, case .unauthorized = issue {
            install(nil)
            actionBusy = false
            actionError = issue.localizedDescription
            return true
        }
        return false
    }
}
