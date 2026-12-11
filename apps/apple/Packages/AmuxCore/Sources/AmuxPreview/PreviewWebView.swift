import SwiftUI
import WebKit

/// A tab's web view, once it has one.
public struct PreviewWebView: View {
    let page: PreviewPage

    public init(page: PreviewPage) {
        self.page = page
    }

    public var body: some View {
        if let view = page.webView {
            Hosted(view: view)
        } else {
            Color.clear
        }
    }

    #if os(macOS)
        private struct Hosted: NSViewRepresentable {
            let view: WKWebView
            func makeNSView(context: Context) -> WKWebView { view }
            func updateNSView(_ nsView: WKWebView, context: Context) {}
        }
    #else
        private struct Hosted: UIViewRepresentable {
            let view: WKWebView
            func makeUIView(context: Context) -> WKWebView { view }
            func updateUIView(_ uiView: WKWebView, context: Context) {}
        }
    #endif
}
