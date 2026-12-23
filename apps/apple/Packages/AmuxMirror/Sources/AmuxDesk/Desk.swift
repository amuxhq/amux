import AmuxAppCore
import AmuxBridge
import AmuxMirror
import AmuxValues
import Foundation
import os

/// What only the platform can do for the core: open a link, read a file.
@MainActor
public protocol DeskPlatform: AnyObject {
    func run(_ effect: Effect)
}

/// Runs the desktop app's core and keeps its screen level.
///
/// The main thread steps the core for what the person does, and shows what
/// that changed in the same turn. A thread of its own steps it for what the
/// daemon says, then has the main thread take what changed, once however
/// much of it there is.
@MainActor
public final class Desk {
    public let mirror: DeskMirror
    private let app: DeskApp
    private let platform: any DeskPlatform
    private lazy var arrivals = Arrivals<DeskChanges> { [weak self] changes in self?.show(changes) }

    public init(_ app: DeskApp, platform: any DeskPlatform) {
        self.app = app
        self.platform = platform
        let first = app.take()
        mirror = DeskMirror(first)
        first.effects.forEach(platform.run)
        follow()
    }

    /// The person did something.
    public func send(_ intent: DeskIntent) { arrivals.answered(app.send(intent: intent)) }

    /// The platform said something only it knows.
    public func host(_ news: HostNews) { arrivals.answered(app.host(news: news)) }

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

    /// The app is ending: what was written is handed over first, for as long
    /// as a person would wait.
    public func quit() {
        arrivals.answered(app.quit())
        app.stop()
    }

    /// Lets every call go and ends the thread.
    public func stop() { app.stop() }

    /// The screen first, so what the platform does finds it as the core has
    /// it.
    private func show(_ changes: DeskChanges) {
        mirror.apply(changes)
        changes.effects.forEach(platform.run)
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
                    self.arrivals.take(self.app.take())
                }
            }
        }
        thread.name = "amux-core"
        thread.qualityOfService = .userInteractive
        thread.start()
    }
}
