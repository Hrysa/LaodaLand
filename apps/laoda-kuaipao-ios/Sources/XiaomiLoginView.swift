import SwiftUI
import WebKit
import LaodaCore

struct XiaomiLoginView: View {
    let authorization: XiaomiAuthorization
    let onCallback: (URL) -> Void
    let onCancel: () -> Void
    @State private var pageError: String?

    var body: some View {
        NavigationStack {
            Group {
                if let pageError {
                    ContentUnavailableView {
                        Label("无法打开小米登录", systemImage: "wifi.exclamationmark")
                    } description: { Text(pageError) }
                } else {
                    XiaomiLoginBrowser(authorization: authorization, onCallback: onCallback,
                                       onError: { pageError = $0 })
                }
            }
            .navigationTitle("小米账号")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("取消", action: onCancel) } }
        }
        .interactiveDismissDisabled()
    }
}

private struct XiaomiLoginBrowser: UIViewRepresentable {
    let authorization: XiaomiAuthorization
    let onCallback: (URL) -> Void
    let onError: (String) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }
    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        let view = WKWebView(frame: .zero, configuration: config)
        view.navigationDelegate = context.coordinator
        view.uiDelegate = context.coordinator
        view.load(URLRequest(url: authorization.url))
        return view
    }
    func updateUIView(_ uiView: WKWebView, context: Context) {}
    static func dismantleUIView(_ uiView: WKWebView, coordinator: Coordinator) {
        uiView.stopLoading()
        uiView.navigationDelegate = nil
        uiView.uiDelegate = nil
    }

    @MainActor final class Coordinator: NSObject, WKNavigationDelegate, WKUIDelegate {
        let parent: XiaomiLoginBrowser
        private var completed = false
        init(_ parent: XiaomiLoginBrowser) { self.parent = parent }

        func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction) async -> WKNavigationActionPolicy {
            guard let url = navigationAction.request.url else { return .cancel }
            if parent.authorization.matchesCallback(url) {
                // Capture before DNS or the HTTP callback is attempted. The
                // code is exchanged by the hub, never by the phone itself.
                guard !completed, navigationAction.targetFrame?.isMainFrame != false else { return .cancel }
                completed = true
                parent.onCallback(url)
                return .cancel
            }
            guard ["https", "about"].contains(url.scheme ?? "") else {
                return .cancel
            }
            return .allow
        }

        func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                     for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
            if navigationAction.targetFrame == nil { webView.load(navigationAction.request) }
            return nil
        }
        func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { failed(error) }
        func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { failed(error) }
        private func failed(_ error: Error) {
            guard !completed, (error as NSError).code != NSURLErrorCancelled else { return }
            parent.onError(error.localizedDescription)
        }
    }
}
