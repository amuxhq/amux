import AuthenticationServices
import Foundation
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Why an interactive browser sign-in did not return a callback URL.
public enum WebSignInError: Error, Equatable, Sendable {
    case cancelled
    case failed(String)
}

/// The browser a sign-in happens in (`ASWebAuthenticationSession`).
public struct WebSignIn: Sendable {
    public init() {}

    public func present(_ url: URL, callbackScheme: String) async throws(WebSignInError) -> URL {
        let outcome: Result<URL, WebSignInError> = await withCheckedContinuation { continuation in
            Task { @MainActor in
                guard let anchor = Browser.frontWindow() else {
                    continuation.resume(returning: .failure(
                        .failed("the app has no window to open a browser over")))
                    return
                }
                let browser = Browser(anchor: anchor)
                Browser.live = browser
                browser.open(url, callbackScheme: callbackScheme) { result in
                    continuation.resume(returning: result)
                }
            }
        }
        switch outcome {
        case .success(let callback): return callback
        case .failure(let error): throw error
        }
    }
}

@MainActor
private final class Browser: NSObject, ASWebAuthenticationPresentationContextProviding {
    static var live: Browser?

    private let anchor: ASPresentationAnchor
    private var session: ASWebAuthenticationSession?

    init(anchor: ASPresentationAnchor) {
        self.anchor = anchor
    }

    func open(
        _ url: URL, callbackScheme: String,
        answering: @escaping @Sendable (Result<URL, WebSignInError>) -> Void
    ) {
        let session = ASWebAuthenticationSession(
            url: url, callbackURLScheme: callbackScheme
        ) { callback, error in
            Task { @MainActor in Browser.live = nil }
            if let callback {
                answering(.success(callback))
                return
            }
            let cancelled = (error as? ASWebAuthenticationSessionError)?.code == .canceledLogin
            answering(.failure(cancelled
                ? .cancelled
                : .failed(error?.localizedDescription ?? "the browser could not open")))
        }
        session.presentationContextProvider = self
        session.prefersEphemeralWebBrowserSession = false
        self.session = session
        guard session.start() else {
            self.session = nil
            Browser.live = nil
            answering(.failure(.failed("no browser could be opened")))
            return
        }
    }

    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        anchor
    }

    static func frontWindow() -> ASPresentationAnchor? {
        #if os(macOS)
        return NSApplication.shared.keyWindow ?? NSApplication.shared.windows.first
        #else
        let windows = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows)
        return windows.first { $0.isKeyWindow } ?? windows.first
        #endif
    }
}
