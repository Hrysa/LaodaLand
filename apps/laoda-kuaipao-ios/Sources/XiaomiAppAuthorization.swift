import Foundation
import LaodaCore
#if os(iOS)
import UIKit
#endif

/// Native app-to-app URL transport; no third-party account SDK or binary.
@MainActor
final class XiaomiAppAuthorization {
    static let shared = XiaomiAppAuthorization()
    private struct Pending {
        let authorization: XiaomiAuthorization
        let callback: @MainActor (URL) -> Void
        let error: @MainActor (String) -> Void
    }
    private var pending: Pending?

    func start(_ authorization: XiaomiAuthorization, onCallback: @escaping @MainActor (URL) -> Void,
               onError: @escaping @MainActor (String) -> Void,
               onFallback: @escaping @MainActor () -> Void) -> Bool {
        #if os(iOS)
        guard let url = try? authorization.nativeAuthorizationURL,
              UIApplication.shared.canOpenURL(url) else { return false }
        pending = Pending(authorization: authorization, callback: onCallback, error: onError)
        UIApplication.shared.open(url, options: [:]) { [weak self] opened in
            Task { @MainActor [weak self] in
                guard !opened, self?.pending?.authorization.id == authorization.id else { return }
                self?.pending = nil
                onFallback()
            }
        }
        return true
        #else
        return false
        #endif
    }

    @discardableResult func handle(_ url: URL) -> Bool {
        guard let pending, url.scheme == "mipassport2882303761520251711" else { return false }
        self.pending = nil
        do { pending.callback(try pending.authorization.normalizedNativeCallback(url)) }
        catch { pending.error(error.localizedDescription) }
        return true
    }
}
