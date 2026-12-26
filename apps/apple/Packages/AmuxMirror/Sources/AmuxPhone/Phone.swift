import AmuxAppCore
import AmuxBridge
import AmuxMirror
import AmuxValues
import Foundation
import os

/// What only the phone can do for the core: keep things between runs, open a
/// link, read a file, browse the local network, talk to the App Store.
@MainActor
public protocol PhonePlatform: AnyObject {
    func run(_ effect: Effect)
}

/// Runs the phone app's core and keeps its screen level.
///
/// The main thread steps the core for what the person does, and shows what
/// that changed in the same turn. A thread of its own steps it for what the
/// installation says, then has the main thread take what changed, once however
/// much of it there is.
@MainActor
public final class Phone {
    public let mirror: PhoneMirror
    public let app: PhoneApp
    private let platform: any PhonePlatform
    private let onChanges: (@MainActor (PhoneChanges) -> Void)?

    public init(
        _ app: PhoneApp,
        mirror: PhoneMirror? = nil,
        platform: any PhonePlatform,
        onChanges: (@MainActor (PhoneChanges) -> Void)? = nil
    ) {
        self.app = app
        self.platform = platform
        self.onChanges = onChanges
        let first = app.take()
        if let mirror {
            self.mirror = mirror
            mirror.adopt(first)
        } else {
            self.mirror = PhoneMirror(first)
        }
        onChanges?(first)
        first.effects.forEach(platform.run)
        follow()
    }

    /// The person did something.
    public func send(_ intent: PhoneIntent) { show(app.send(intent: intent)) }

    /// The platform said something only it knows.
    public func host(_ news: HostNews) { show(app.host(news: news)) }

    /// A picture's or a file's bytes, once they are here.
    public func blob(_ hash: ByteKey) -> Data? { app.blob(hash: hash) }

    /// A file's content read through the core, once it is here.
    public func file(_ content: ByteKey) -> ReadFile? { app.file(content: content) }

    /// What became of a file the core had the platform read. Off the main
    /// thread, since the bytes are hashed here.
    public nonisolated func fileRead(_ source: UInt64, _ read: Result<Data, any Error>) {
        switch read {
        case .success(let bytes): app.fileRead(source: source, read: .read(bytes))
        case .failure(let error): app.fileRead(source: source, read: .failed(error.localizedDescription))
        }
    }

    /// What is kept under a name the core asked after, if anything is. From
    /// any thread.
    public nonisolated func kept(_ name: String, _ bytes: Data?) { app.kept(name: name, bytes: bytes) }

    /// Everything the phone's own browser found on the local network. From
    /// any thread.
    public nonisolated func discovered(_ found: [AmuxValues.Found]) { app.discovered(found: found) }

    /// Tells the installation the app's lifecycle moved. Blocks until it is
    /// carried out, so call off the main thread.
    public nonisolated func lifecycle(_ input: Lifecycle) throws { try app.lifecycle(input: input) }
    public nonisolated func startsASandbox() -> Bool { app.startsASandbox() }

    /// Brings one agent's replica current for a background push notification
    /// without pulling any other agent. Blocks until caught up or timed out,
    /// so call off the main thread.
    public nonisolated func warm(
        host: ByteKey, agent: ByteKey, inBackground: Bool, timeoutMs: UInt32
    ) -> Bool {
        app.warm(host: host, agent: agent, inBackground: inBackground, timeoutMs: timeoutMs)
    }

    /// Lets every call go, ends the core thread and stops the installation.
    public func stop() { app.stop() }

    /// The screen first, so what the platform does finds it as the core has
    /// it.
    private func show(_ changes: PhoneChanges) {
        mirror.apply(changes)
        onChanges?(changes)
        changes.effects.forEach(platform.run)
        app.levelPages()
    }

    private func follow() {
        // A turn of the main thread is already on its way to take it.
        let taking = OSAllocatedUnfairLock(initialState: false)
        let thread = Thread { [app, weak self] in
            while app.waitWake(timeoutMs: -1) != .stopped {
                guard app.pump(), !taking.withLock({ was in defer { was = true }; return was }) else { continue }
                DispatchQueue.main.async {
                    taking.withLock { $0 = false }
                    guard let self else { return }
                    self.show(self.app.take())
                }
            }
        }
        thread.name = "amux-core"
        thread.qualityOfService = .userInteractive
        thread.start()
    }
}
