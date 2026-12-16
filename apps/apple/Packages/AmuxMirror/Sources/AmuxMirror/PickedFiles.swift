import AmuxAppCore
import Foundation
import UniformTypeIdentifiers
import os

/// Files the person picked, pasted or dropped, under the numbers the core
/// knows them by until it asks for their bytes.
public final class PickedFiles: Sendable {
    private enum Held {
        case file(URL)
        case bytes(Data)
    }

    private struct State {
        var last: UInt64 = 0
        var held: [UInt64: Held] = [:]
    }

    private let state = OSAllocatedUnfairLock(initialState: State())

    public init() {}

    /// A file on disk, not read yet.
    public func file(_ url: URL) -> Picked {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let size = (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0
        let mime = UTType(filenameExtension: url.pathExtension)?.preferredMIMEType ?? "application/octet-stream"
        return Picked(source: hold(.file(url)), name: url.lastPathComponent, mime: mime, size: UInt64(size))
    }

    /// Bytes that are nowhere on disk, such as a pasted picture.
    public func bytes(_ data: Data, name: String, mime: String) -> Picked {
        Picked(source: hold(.bytes(data)), name: name, mime: mime, size: UInt64(data.count))
    }

    /// Allocates a source number without storing bytes here.
    public func reserve() -> UInt64 {
        state.withLock {
            $0.last += 1
            return $0.last
        }
    }

    /// Reads one the core asked for, once. Off the main thread.
    public func read(_ source: UInt64) -> Result<Data, any Error> {
        switch state.withLock({ $0.held.removeValue(forKey: source) }) {
        case .file(let url):
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            return Result { try Data(contentsOf: url) }
        case .bytes(let data):
            return .success(data)
        case nil:
            return .failure(CocoaError(.fileNoSuchFile))
        }
    }

    private func hold(_ what: Held) -> UInt64 {
        state.withLock {
            $0.last += 1
            $0.held[$0.last] = what
            return $0.last
        }
    }
}
