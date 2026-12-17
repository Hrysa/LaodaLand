import Foundation
import CryptoKit
import Security

public enum TVDesktopSection: String, CaseIterable, Identifiable, Sendable {
    case movies, series, documentaries, variety, sakura, videos, cloud
    public var id: Self { self }
    public var title: String {
        switch self {
        case .movies: "电影"
        case .series: "电视剧"
        case .documentaries: "纪录片"
        case .variety: "综艺"
        case .sakura: "樱花动漫"
        case .videos: "视频"
        case .cloud: "网盘"
        }
    }
    public var providerSearch: Bool { self != .videos && self != .cloud }
}

public struct TVDesktopItem: Identifiable, Decodable, Sendable {
    public enum Kind: String, Decodable, Sendable { case folder, details, play }
    public let id: String
    public let kind: Kind
    public let title: String
    public let subtitle: String
    public let image: String
}

public struct TVDesktopFilter: Identifiable, Decodable, Sendable {
    public struct Option: Identifiable, Decodable, Sendable {
        public let id: String
        public let title: String
    }
    public let id: String
    public let title: String
    public let options: [Option]
}

public struct TVDesktopPlayback: Decodable, Sendable {
    public struct Choice: Identifiable, Decodable, Sendable {
        public let id: String
        public let label: String
        public let available: Bool
        public let selected: Bool
    }

    public struct Settings: Decodable, Sendable {
        public let audio: [Choice]
        public let subtitles: [Choice]
        public let quality: [Choice]
        public let qualityTitle: String
        public let speed: [Choice]
        public let speedLabel: String
    }

    public let session: String
    public let media: String
    public let title: String
    public let shortVideo: Bool
    public let playing: Bool
    public let playIntent: Bool
    public let loading: Bool
    public let positionMs: Int64
    public let durationMs: Int64
    public let seekable: Bool
    public let error: String?
    public let settings: Settings?
}

public struct TVDesktopResponse: Decodable, Sendable {
    public let items: [TVDesktopItem]?
    public let hasMore: Bool?
    public let filters: [TVDesktopFilter]?
    public let title: String?
    public let description: String?
    public let playback: TVDesktopPlayback?
    public let session: String?
    fileprivate let error: String?
}

public enum TVDesktopError: LocalizedError {
    case invalidPairing, unauthorized, certificateChanged, keychain, unavailable, rejected(String)

    public var errorDescription: String? {
        switch self {
        case .invalidPairing: "请扫描牢大桌面显示的配对二维码。"
        case .unauthorized: "配对已被解除，请在电视上重新扫码。"
        case .certificateChanged: "电视证书与配对记录不符，请确认电视地址后重新扫码。"
        case .keychain: "无法保存电视配对，请解锁手机后重试。"
        case .unavailable: "连不上牢大桌面，请确认电视已打开且与手机在同一局域网。"
        case .rejected(let message): message
        }
    }
}

struct PairingCredential: Codable, Sendable {
    let v: Int
    let fingerprint: String
    let token: String

    var valid: Bool {
        v == 1 && Data(base64Encoded: fingerprint)?.count == 32 && Data(base64Encoded: token)?.count == 32
    }

    static func query(_ host: String, service: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
         kSecAttrAccount as String: host]
    }

    static func read(_ host: String, service: String = "com.laoda.desktop.pairing") throws -> Self? {
        var query = query(host, service: service)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        let result = SecItemCopyMatching(query as CFDictionary, &item)
        if result == errSecItemNotFound { return nil }
        guard result == errSecSuccess, let data = item as? Data else { throw TVDesktopError.keychain }
        let credential = try JSONDecoder().decode(Self.self, from: data)
        return credential.valid ? credential : nil
    }

    func save(_ host: String, service: String = "com.laoda.desktop.pairing") throws {
        let data = try JSONEncoder().encode(self)
        let query = Self.query(host, service: service)
        let result = SecItemUpdate(query as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        if result == errSecSuccess { return }
        guard result == errSecItemNotFound else { throw TVDesktopError.keychain }
        var item = query
        item[kSecValueData as String] = data
        item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        guard SecItemAdd(item as CFDictionary, nil) == errSecSuccess else { throw TVDesktopError.keychain }
    }
}

final class PinnedTLS: NSObject, URLSessionTaskDelegate {
    let host: String
    let fingerprint: Data

    init(host: String, fingerprint: Data) {
        self.host = host
        self.fingerprint = fingerprint
    }

    func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping @Sendable (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        let space = challenge.protectionSpace
        guard space.authenticationMethod == NSURLAuthenticationMethodServerTrust, space.host == host,
              let trust = space.serverTrust, let leaf = (SecTrustCopyCertificateChain(trust) as? [SecCertificate])?.first,
              Data(SHA256.hash(data: SecCertificateCopyData(leaf) as Data)) == fingerprint else {
            completionHandler(.cancelAuthenticationChallenge, nil)
            return
        }
        // The approved device fingerprint is the identity, including when connecting by LAN IP.
        completionHandler(.useCredential, URLCredential(trust: trust))
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void) {
        completionHandler(nil)
    }
}

public final class TVDesktopClient: Sendable {
    private let credential: PairingCredential
    private let url: URL
    private let session: URLSession

    private static func endpoint(_ address: String) throws -> URL {
        let origin = try MiTVEndpoint(address: address).origin
        guard var parts = URLComponents(url: origin, resolvingAgainstBaseURL: false) else { throw TVDesktopError.unavailable }
        parts.scheme = "https"
        parts.port = 8766
        parts.path = "/v1/desktop"
        guard let url = parts.url, url.host() != nil else { throw TVDesktopError.unavailable }
        return url
    }

    public static func paired(address: String) throws -> TVDesktopClient? {
        let url = try endpoint(address)
        guard let host = url.host(), let credential = try PairingCredential.read(host) else { return nil }
        return try TVDesktopClient(url: url, host: host, credential: credential)
    }

    public static func pair(address: String, qr: String) async throws -> TVDesktopClient {
        guard qr.utf8.count <= 512, let credential = try? JSONDecoder().decode(PairingCredential.self, from: Data(qr.utf8)),
              credential.valid else { throw TVDesktopError.invalidPairing }
        let url = try endpoint(address)
        guard let host = url.host() else { throw TVDesktopError.unavailable }
        let client = try TVDesktopClient(url: url, host: host, credential: credential)
        _ = try await client.status()
        try credential.save(host)
        return client
    }

    private init(url: URL, host: String, credential: PairingCredential) throws {
        guard let hash = Data(base64Encoded: credential.fingerprint) else { throw TVDesktopError.invalidPairing }
        self.credential = credential
        self.url = url
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 14
        config.timeoutIntervalForResource = 20
        config.tlsMinimumSupportedProtocolVersion = .TLSv12
        config.httpShouldSetCookies = false
        session = URLSession(configuration: config, delegate: PinnedTLS(host: host, fingerprint: hash), delegateQueue: nil)
    }

    deinit { session.invalidateAndCancel() }

    public func catalog(section: TVDesktopSection, page: Int, query: String, filters: [String: String], folder: String?) async throws -> TVDesktopResponse {
        try await send(.init(op: "catalog", tab: section.rawValue, page: page, query: query, filters: filters, folder: folder))
    }
    public func filters(section: TVDesktopSection) async throws -> TVDesktopResponse { try await send(.init(op: "filters", tab: section.rawValue)) }
    public func hot(section: TVDesktopSection) async throws -> TVDesktopResponse { try await send(.init(op: "hot", tab: section.rawValue)) }
    public func details(_ id: String) async throws -> TVDesktopResponse { try await send(.init(op: "details", id: id)) }
    public func play(_ id: String) async throws -> TVDesktopResponse { try await send(.init(op: "play", id: id)) }
    public func status() async throws -> TVDesktopResponse { try await send(.init(op: "status")) }
    public func control(_ command: String, playback: TVDesktopPlayback, positionMs: Int64? = nil, option: String? = nil) async throws -> TVDesktopResponse {
        try await send(.init(op: "control", session: playback.session, media: playback.media, command: command,
                             positionMs: positionMs, option: option))
    }

    private struct Request: Encodable {
        let op: String
        var tab: String? = nil
        var page: Int? = nil
        var query: String? = nil
        var filters: [String: String]? = nil
        var folder: String? = nil
        var id: String? = nil
        var session: String? = nil
        var media: String? = nil
        var command: String? = nil
        var positionMs: Int64? = nil
        var option: String? = nil
    }

    private func send(_ command: Request) async throws -> TVDesktopResponse {
        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.setValue("Bearer \(credential.token)", forHTTPHeaderField: "Authorization")
        request.httpBody = try JSONEncoder().encode(command)
        do {
            let (data, response) = try await session.data(for: request)
            guard let http = response as? HTTPURLResponse else { throw TVDesktopError.unavailable }
            if http.statusCode == 401 { throw TVDesktopError.unauthorized }
            guard data.count <= 2_000_000, let reply = try? JSONDecoder().decode(TVDesktopResponse.self, from: data) else {
                throw TVDesktopError.unavailable
            }
            if let error = reply.error { throw TVDesktopError.rejected(error) }
            guard http.statusCode == 200 else { throw TVDesktopError.unavailable }
            return reply
        } catch let failure as URLError {
            try Task.checkCancellation()
            switch failure.code {
            case .cancelled, .serverCertificateUntrusted, .serverCertificateHasUnknownRoot, .secureConnectionFailed:
                throw TVDesktopError.certificateChanged
            default: throw TVDesktopError.unavailable
            }
        }
    }
}
