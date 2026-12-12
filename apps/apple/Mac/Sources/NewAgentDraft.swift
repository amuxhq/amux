import AmuxCore
import AmuxValues
import Foundation
import Observation
import os

/// What is written on a profile's New Agent page, kept on disk so quitting
/// the app, or its restart into an update, loses none of it: the words, the
/// files among them, and where and with what the agent was to start.
/// Nothing is kept while nothing is written.
@MainActor
final class NewAgentDraft {
    private let folder: URL
    private let page: MacNewAgent
    private var saving: Task<Void, Never>?
    private static let log = Logger(subsystem: "sh.amux.desktop", category: "draft")

    /// How long a change waits to be saved, so a burst of typing is one
    /// write.
    private static let settles: Duration = .milliseconds(500)

    /// The draft on `page`, kept in `folder`: puts back what is there, then
    /// follows the page.
    init(_ page: MacNewAgent, in folder: URL) {
        self.folder = folder
        self.page = page
        if let kept = read() { page.bringBack(kept) }
        follow()
    }

    private func follow() {
        withObservationTracking {
            _ = page.written
        } onChange: { [weak self] in
            Task { @MainActor in self?.saveSoon() }
        }
    }

    private func saveSoon() {
        saving?.cancel()
        saving = Task { [weak self] in
            try? await Task.sleep(for: Self.settles)
            guard !Task.isCancelled, let self else { return }
            self.save()
            self.follow()
        }
    }

    /// Writes the page as it stands now, as the app quits.
    func save() {
        do {
            if let written = page.written { try write(written) } else { try clear() }
        } catch {
            Self.log.error("the new agent's message is not kept: \(error.localizedDescription, privacy: .public)")
        }
    }

    // MARK: - On disk

    private struct Kept: Codable {
        enum Part: Codable {
            case words(String)
            case paste(name: String, text: String)
            case file(hash: String, name: String, mime: String, image: Bool)
        }

        var parts: [Part]
        var host: [UInt8]
        var folder: String
        var provider: String
        var model: String?
        var effort: String?
        var permission: String?
        var mode: String?
        var newWorktree: Bool
    }

    private var message: URL { folder.appending(path: "message.json") }

    private func clear() throws {
        if FileManager.default.fileExists(atPath: folder.path) { try FileManager.default.removeItem(at: folder) }
    }

    private func write(_ asked: NewAgent) throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // The files go down before the message that names them, and those it
        // no longer names after it.
        let names = Set(asked.files.map { Self.hex($0.hash) })
        for file in asked.files {
            let at = folder.appending(path: Self.hex(file.hash))
            if !FileManager.default.fileExists(atPath: at.path) {
                try Data(file.bytes).write(to: at, options: .atomic)
            }
        }
        let parts = (asked.first?.parts ?? []).compactMap { part -> Kept.Part? in
            switch part {
            case .text(let words): .words(words)
            case .attachment(.text(let name, let text)): .paste(name: name, text: text)
            case .attachment(.image(let blob)):
                .file(hash: Self.hex(blob.hash), name: blob.name, mime: blob.mime, image: true)
            case .attachment(.file(let blob)):
                .file(hash: Self.hex(blob.hash), name: blob.name, mime: blob.mime, image: false)
            // A page's comments and a terminal's capture come from an agent
            // already running.
            case .attachment(.page), .attachment(.terminal): nil
            }
        }
        let kept = Kept(
            parts: parts, host: asked.hostId, folder: asked.folder, provider: asked.provider, model: asked.model,
            effort: asked.effort, permission: asked.permission, mode: asked.mode, newWorktree: asked.newWorktree)
        try JSONEncoder().encode(kept).write(to: message, options: .atomic)
        for name in try FileManager.default.contentsOfDirectory(atPath: folder.path)
        where name != message.lastPathComponent && !names.contains(name) {
            try FileManager.default.removeItem(at: folder.appending(path: name))
        }
    }

    private func read() -> NewAgent? {
        guard let data = try? Data(contentsOf: message),
            let kept = try? JSONDecoder().decode(Kept.self, from: data)
        else { return nil }
        var files: [HeldFile] = []
        let parts = kept.parts.compactMap { part -> DraftPart? in
            switch part {
            case .words(let words): return .text(words)
            case .paste(let name, let text): return .attachment(.text(name: name, text: text))
            case .file(let hash, let name, let mime, let image):
                guard let bytes = try? Data(contentsOf: folder.appending(path: hash)) else { return nil }
                let blob = BlobRef(naming: bytes, name: name, mime: mime)
                files.append(HeldFile(hash: blob.hash, bytes: bytes))
                return .attachment(image ? .image(blob) : .file(blob))
            }
        }
        return NewAgent(
            hostId: kept.host, provider: kept.provider, folder: kept.folder, name: "", model: kept.model,
            effort: kept.effort, permission: kept.permission, mode: kept.mode, newWorktree: kept.newWorktree,
            first: Draft(parts: parts), files: files)
    }

    private static func hex(_ bytes: [UInt8]) -> String {
        bytes.map { String(format: "%02x", $0) }.joined()
    }
}
