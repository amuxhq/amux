import AmuxApp
import AmuxValues
import AmuxWords
import Foundation

extension Bridge {
    /// The version of the Rust library this build linked. A library built
    /// with the driving tools says so after a `+`; a release binary is
    /// checked for not carrying that suffix, so it is spelled nowhere here.
    public static var version: String {
        guard let version = amux_version() else { return "" }
        return String(cString: version)
    }

    /// Every byte this process has received from the hosts it reaches: what
    /// a desktop read from its daemon's socket and what the phone's links
    /// took off the network. Read before and after something to say what it
    /// cost on the wire.
    public static var bytesReceived: UInt64 { amux_bytes_received() }

    /// Asks the library something that needs no handle, a shared rule applied
    /// to values the app holds or a desktop app's installer, and answers the
    /// case's answer (`StatelessRequest` says each), or why there is none.
    /// Callable from any thread; an install or an update check blocks until it
    /// is done, so those are asked off the main thread.
    public static func request<T: Decodable & Sendable>(
        _ request: StatelessRequest, as type: T.Type
    ) -> Result<T, RuntimeFailure> {
        reply(T.self, json(request).withCString { amux_request($0) })
    }
}

extension Result where Failure == RuntimeFailure {
    /// The answer, or nil when there was none.
    public var answer: Success? { try? get() }
}

extension CodeHighlighting {
    /// Code coloured by the shared view, through the bridge: what the app
    /// puts in every screen's environment.
    public static let bridge = CodeHighlighting { request in
        switch request {
        case .block(let code, let info, let streaming):
            Bridge.request(
                .highlightBlock(code: code, info: info, streaming: streaming), as: HighlightedCode.self
            ).answer
        case .patch(let path, let hunks):
            Bridge.request(.highlightPatch(path: path, hunks: hunks), as: HighlightedCode.self).answer
        }
    }
}
