import AmuxValues
import AmuxWords
import Foundation

/// One look through a device's files over the library, for as long as
/// somebody holds it.
///
/// Opening one asks the profile, which may wait on the library, so it and
/// every act go to the queue the library steps on, in the order they were
/// made. Nothing waits here, and no step can move a look before its
/// listener is known.
@MainActor
public final class Files: FilesSource {
    /// The library's look, touched only on the queue.
    private final class Look: @unchecked Sendable {
        var handle: AmuxFiles?
    }

    private let loop: CoreLoop
    private let look = Look()

    init(
        loop: CoreLoop, moved: @escaping @MainActor @Sendable (FilesDelta) -> Void,
        open: @escaping @Sendable () -> AmuxFiles?
    ) {
        self.loop = loop
        loop.next { [look] in
            guard let handle = open() else { return }
            look.handle = handle
            loop.follow(handle, moved: moved)
        }
    }

    deinit {
        loop.next { [look, loop] in
            if let handle = look.handle { loop.shut(handle) }
            look.handle = nil
        }
    }

    private func act(_ body: @escaping @Sendable (AmuxFiles) -> Void) {
        loop.next { [look] in look.handle.map(body) }
    }

    private func answer(_ start: @escaping @Sendable (AmuxFiles) -> UInt64) async -> ActResult {
        await loop.answer { [look] _ in look.handle.map(start) }
    }

    public func begin() { act { _ = $0.begin() } }
    public func toggle(_ path: String) { act { $0.toggle(path: path) } }
    public func look(_ path: String) { act { $0.look(path: path) } }
    public func browse(_ path: String) { act { $0.browse(path: path) } }
    public func refresh() async { _ = await answer { $0.refresh() } }

    public func search(_ words: String?, from path: String?) {
        act { files in
            if let words, let path {
                files.searchFrom(path: path, words: words)
            } else {
                files.search(words: words)
            }
        }
    }

    public func showAllFound(_ path: String) { act { $0.showAllFound(path: path) } }

    public func read(_ link: FileLink, fromTop: Bool) async -> FileAnswer {
        Bridge.expectFile(await answer { fromTop ? $0.readFromTop(link: link) : $0.readFile(link: link) })
    }

    public func save(_ path: String, to destination: URL) async -> FilesProblem? {
        switch await answer({ $0.saveFile(path: path, to: destination.path) }) {
        case .unit: nil
        case .fileProblem(let problem): problem
        case .err(let reason): .failed(reason: reason)
        default: .failed(reason: Bridge.unexpectedReason)
        }
    }

    public func choose(_ words: String, inside: String?) {
        act { $0.chooseFolder(words: words, inside: inside) }
    }

    public func stopChoosing() { act { $0.stopChoosing() } }
}
