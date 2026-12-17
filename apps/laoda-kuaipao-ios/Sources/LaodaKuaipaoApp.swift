import SwiftUI

@main
struct LaodaKuaipaoApp: App {
    @State private var hub = HubStore()
    @State private var remote = TVRemoteStore()
    @State private var discovery = HubDiscovery()

    init() {
        SystemVoiceRecognizer.removeAbandonedRecordings()
    }

    var body: some Scene {
        WindowGroup {
            ContentView()
                .environment(hub)
                .environment(remote)
                .environment(discovery)
                .onAppear {
                    let store = hub
                    store.startNativeAuthorization = { [weak store] authorization in
                        XiaomiAppAuthorization.shared.start(authorization, onCallback: { [weak store] url in
                            Task { await store?.completeXiaomiLogin(url) }
                        }, onError: { [weak store] message in store?.cancelXiaomiLogin(error: message) },
                        onFallback: { [weak store] in store?.fallbackToWebLogin() })
                    }
                }
                .onOpenURL { url in XiaomiAppAuthorization.shared.handle(url) }
        }
    }
}

