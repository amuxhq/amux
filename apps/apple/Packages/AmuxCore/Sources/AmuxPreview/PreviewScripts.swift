import AmuxValues
import Foundation
import WebKit

/// What a preview puts into its pages.
@MainActor enum PreviewScripts {
    /// The message handler the observer reports to.
    static let handler = "amuxLoopback"

    /// Runs in every frame before the page's own scripts, and reports each
    /// request the page makes to a literal loopback address: those reach
    /// this device, not the workspace's, so the preview says so. It only
    /// watches; what the page asks for still goes where it was going.
    static let observer = WKUserScript(
        source: """
            (() => {
              const literal = (raw) => {
                try {
                  const host = new URL(raw, location.href).hostname;
                  return host === 'localhost' || host === '[::1]' || host === '::1'
                    || host === '0.0.0.0' || /^127\\.\\d+\\.\\d+\\.\\d+$/.test(host);
                } catch { return false; }
              };
              const tell = (raw) => {
                if (!raw || !literal(raw)) return;
                try { window.webkit.messageHandlers.\(handler).postMessage(new URL(raw, location.href).host); } catch {}
              };
              const fetched = window.fetch;
              if (fetched) {
                window.fetch = function (input, init) {
                  tell(typeof input === 'string' ? input : (input && input.url) || String(input));
                  return fetched.apply(this, arguments);
                };
              }
              const open = XMLHttpRequest.prototype.open;
              XMLHttpRequest.prototype.open = function (method, url) {
                tell(String(url));
                return open.apply(this, arguments);
              };
              const wrap = (name) => {
                if (!window[name]) return;
                // A proxy, so everything but the call it reports (constants,
                // subclasses, the wrong number of arguments) is the page's
                // own business with the original.
                window[name] = new Proxy(window[name], {
                  construct(target, args, made) {
                    tell(String(args[0]));
                    return Reflect.construct(target, args, made);
                  },
                });
              };
              wrap('WebSocket');
              wrap('EventSource');
              window.addEventListener('error', (event) => {
                const target = event.target;
                if (target && target !== window) tell(target.src || target.href || '');
              }, true);
            })();
            """,
        injectionTime: .atDocumentStart,
        forMainFrameOnly: false)

    /// Blocks requests to literal loopback addresses, so a hard-coded
    /// `localhost:3000` fails cleanly instead of reaching a server on this
    /// Mac when the workspace is on another device. Content rules match
    /// without alternation, so each name is its own rule.
    static let blockThisDevice = """
        [
          {"trigger": {"url-filter": "^[a-z]+://localhost[:/]"}, "action": {"type": "block"}},
          {"trigger": {"url-filter": "^[a-z]+://127\\\\.[0-9]+\\\\.[0-9]+\\\\.[0-9]+[:/]"}, "action": {"type": "block"}},
          {"trigger": {"url-filter": "^[a-z]+://\\\\[::1\\\\][:/]"}, "action": {"type": "block"}},
          {"trigger": {"url-filter": "^[a-z]+://0\\\\.0\\\\.0\\\\.0[:/]"}, "action": {"type": "block"}}
        ]
        """

    private static var compiled: WKContentRuleList?

    static func blockingRules() async -> WKContentRuleList? {
        if let compiled { return compiled }
        let rules = try? await WKContentRuleListStore.default().compileContentRuleList(
            forIdentifier: "amux-preview-this-device", encodedContentRuleList: blockThisDevice)
        compiled = rules
        return rules
    }
}

/// Serves an `.html` file from the chat and everything it asks for by
/// reading the files on the agent's device: the page's address carries the
/// file's absolute path, so a relative URL resolves beside it.
@MainActor final class PageFiles: NSObject, WKURLSchemeHandler {
    static let scheme = "amux-page"
    static let base = "amux-page://file"

    private let read: @Sendable (String) async -> Result<PageFile, PreviewFailure>
    private let pagePath: @Sendable (String) -> String?
    /// Tasks the web view stopped: answering one after would crash.
    private var stopped: Set<ObjectIdentifier> = []

    init(
        read: @escaping @Sendable (String) async -> Result<PageFile, PreviewFailure>,
        pagePath: @escaping @Sendable (String) -> String?
    ) {
        self.read = read
        self.pagePath = pagePath
    }

    func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) {
        let url = task.request.url
        let encoded = url.flatMap { URLComponents(url: $0, resolvingAgainstBaseURL: false)?.percentEncodedPath }
        let path = encoded.flatMap(pagePath)
        let id = ObjectIdentifier(task)
        Task { @MainActor in
            let read: Result<PageFile, PreviewFailure> = if let path {
                await self.read(path)
            } else {
                .failure(PreviewFailure(kind: .failed, title: "Not found", detail: ""))
            }
            guard self.stopped.remove(id) == nil, let url else { return }
            switch read {
            case .success(let file):
                let response = HTTPURLResponse(
                    url: url, statusCode: 200, httpVersion: "HTTP/1.1",
                    headerFields: ["Content-Type": file.mime, "Content-Length": String(file.bytes.count)])
                task.didReceive(response!)
                task.didReceive(Data(file.bytes))
            case .failure(let failure) where task.request.mainDocumentURL == url:
                // The page itself: the pane says why in place of it.
                task.didFailWithError(
                    NSError(
                        domain: NSURLErrorDomain, code: NSURLErrorResourceUnavailable,
                        userInfo: [NSLocalizedDescriptionKey: failure.detail, NSURLErrorFailingURLErrorKey: url]))
                return
            case .failure:
                let response = HTTPURLResponse(
                    url: url, statusCode: 404, httpVersion: "HTTP/1.1",
                    headerFields: ["Content-Type": "text/plain; charset=utf-8"])
                task.didReceive(response!)
                task.didReceive(Data("Not found".utf8))
            }
            task.didFinish()
        }
    }

    func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) {
        stopped.insert(ObjectIdentifier(task))
    }
}
