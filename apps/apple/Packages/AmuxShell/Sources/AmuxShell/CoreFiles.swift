import AmuxAppCore
import AmuxDesign
import AmuxFeatures
import AmuxMirror
import AmuxValues
import AmuxWords
import Foundation
import Observation
import SwiftUI

/// Bridges `FilesMirror` + `PhoneDoing` into `FolderScreen` (an agent's or a
/// device's folder, plus its repository/folder search).
struct CoreFolderPage: View {
    @Environment(\.phone) private var phone
    let files: FilesMirror?
    let of: FilesOf
    let asked: String
    let subject: FilesSubject

    @State private var bridge: CoreFilesModel?

    var body: some View {
        let model = bridge ?? makeBridge()
        FolderScreen(
            files: model.filesModel,
            path: asked,
            subject: subject
        ) { action in
            switch action {
            case .folder(let path), .above(let path):
                phone.act(.files(of, .folder(path)))
            case .file(let link):
                phone.act(.files(of, .open(link: link, aside: false)))
            case .newAgent(let path, _):
                phone.act(.files(of, .newAgent(path)))
            }
        }
        .onAppear {
            if bridge == nil { bridge = model }
            model.sync(from: files, of: of, asked: asked, phone: phone)
        }
        .onChange(of: files?.parts.folders) { _, _ in
            model.sync(from: files, of: of, asked: asked, phone: phone)
        }
        .onChange(of: files?.parts.finds) { _, _ in
            model.sync(from: files, of: of, asked: asked, phone: phone)
        }
        .onChange(of: files?.rows) { _, _ in
            model.sync(from: files, of: of, asked: asked, phone: phone)
        }
    }

    private func makeBridge() -> CoreFilesModel {
        let m = CoreFilesModel(of: of, asked: asked, phone: phone)
        m.sync(from: files, of: of, asked: asked, phone: phone)
        return m
    }
}

/// Bridges `FilesMirror` + `PhoneDoing` into `FileScreen` (an open file of an
/// agent's or a device's).
struct CoreFilePage: View {
    @Environment(\.phone) private var phone
    let files: FilesMirror?
    let of: FilesOf
    let fileId: UInt64
    let subject: FilesSubject

    @State private var openFile: OpenFile?

    private var view: FileView? {
        files?.parts.open.first { $0.id == fileId }
    }

    var body: some View {
        if let openFile {
            let marks = view.map { FileMarks(path: $0.path, changed: $0.changed, lines: $0.marks) }
            FileScreen(
                file: openFile,
                marks: marks,
                subject: subject,
                actions: FileActions(
                    open: { link in phone.act(.files(of, .open(link: link, aside: false))) },
                    folder: { path in phone.act(.files(of, .folder(path))) },
                    addToMessage: view?.refer.shown == true ? { _, range in
                        phone.act(.files(of, .file(fileId, .letGo)))
                        phone.act(.files(of, .file(fileId, .pick(line: UInt32(range.lowerBound), stretch: false))))
                        if range.upperBound != range.lowerBound {
                            phone.act(.files(of, .file(fileId, .pick(line: UInt32(range.upperBound), stretch: true))))
                        }
                        phone.act(.files(of, .file(fileId, .refer(at: nil))))
                    } : nil,
                    review: view?.showChange.shown == true ? { _ in
                        phone.act(.files(of, .file(fileId, .showChange)))
                    } : nil
                )
            )
            .onChange(of: view?.shows) { _, _ in Task { await refresh() } }
            .onChange(of: view?.path) { _, _ in Task { await refresh() } }
        } else {
            PagePlaceholder(.waiting(String(localized: "Reading file")), identifier: "file")
                .onAppear { ensureOpenFile() }
                .onChange(of: view?.shows) { _, _ in ensureOpenFile() }
        }
    }

    private func ensureOpenFile() {
        let link = FileLink(path: view?.path ?? "", line: nil, lastLine: nil)
        if openFile == nil {
            let file = OpenFile(link) { _ in
                await resolve()
            }
            openFile = file
            Task { await file.read() }
        } else {
            Task { await refresh() }
        }
    }

    private func refresh() async {
        guard let openFile else { return }
        await openFile.read()
    }

    private func resolve() async -> FileAnswer {
        guard let view else { return .problem(.offline) }
        switch view.shows {
        case .not(let problem):
            return .problem(problem)
        case .reading:
            if let page = openFile?.page { return .page(page) }
            return .problem(.offline)
        case .empty:
            return .page(filePage(view, body: .text(text: ""), scopes: []))
        case .nothing:
            return .page(filePage(view, body: .other, scopes: []))
        case .lines(let key):
            guard let text = phone.file(key) else { return .problem(.offline) }
            return .page(filePage(view, body: .text(text: text.text()), scopes: text.scopes()))
        case .prose(let key):
            guard let text = phone.file(key) else { return .problem(.offline) }
            return .page(filePage(view, body: .prose(markdown: text.prose()), scopes: text.scopes()))
        case .picture(let content, let mime):
            guard let text = phone.file(content) else { return .problem(.offline) }
            return .page(filePage(view, body: .image(mime: mime, bytes: text.bytes()), scopes: []))
        }
    }

    private func filePage(_ view: FileView, body: FileBody, scopes: [CodeScope]) -> FilePage {
        FilePage(
            path: view.path,
            name: view.name,
            place: view.path,
            crumbs: view.crumbs,
            size: view.size,
            cut: view.cut,
            line: view.opensAt?.first,
            lastLine: view.opensAt?.last,
            scopes: scopes,
            body: body
        )
    }
}

@MainActor
private final class CoreFilesModel: FilesSource {
    let filesModel: FilesModel
    private var of: FilesOf
    private var asked: String
    private var phone: PhoneDoing
    private var findRev: UInt64 = 0
    private var findOpen = false
    private var refreshOffer: AmuxAppCore.Offer = .hidden

    init(of: FilesOf, asked: String, phone: PhoneDoing) {
        self.of = of
        self.asked = asked
        self.phone = phone
        let proxy = Trampoline()
        self.filesModel = FilesModel(source: proxy)
        proxy.target = self
    }

    func sync(from mirror: FilesMirror?, of: FilesOf, asked: String, phone: PhoneDoing) {
        self.of = of
        self.asked = asked
        self.phone = phone
        guard let mirror else { return }
        refreshOffer = mirror.parts.refresh.press
        let listing = Listing.folder(asked)
        var folders: [FolderPage] = []
        for folder in mirror.parts.folders {
            let key: String
            switch folder.at {
            case .folder(let path): key = path
            case .tree: continue
            }
            if let rows = mirror.rows[folder.at] {
                folders.append(
                    FolderPage(
                        asked: key,
                        path: folder.path,
                        name: folder.name,
                        shown: folder.shown,
                        crumbs: folder.crumbs,
                        repository: folder.repository,
                        rows: rows
                    )
                )
            }
        }
        let find = mirror.parts.finds.first { $0.at == .in(listing) }
        findOpen = find != nil
        if let find { findRev = find.words.rev }
        filesModel.apply(
            FilesDelta(
                tree: nil,
                folders: folders,
                found: find?.found,
                marks: [],
                choices: nil
            )
        )
    }

    func begin() {}
    func toggle(_ path: String) {}
    func look(_ path: String) {}
    func browse(_ path: String) { phone.act(.files(of, .folder(path))) }
    func refresh() async { phone.press(refreshOffer) }

    func search(_ words: String?, from path: String?) {
        let listing = Listing.folder(path ?? asked)
        let finder = Finder.in(listing)
        if let words {
            if !findOpen {
                findOpen = true
                phone.act(.files(of, .find(finder, .open)))
            }
            phone.act(.files(of, .find(finder, .typed(words: Words(text: words, files: []), rev: findRev))))
        } else if findOpen {
            findOpen = false
            phone.act(.files(of, .find(finder, .close)))
        }
    }

    func showAllFound(_ path: String) {
        let finder = Finder.in(.folder(asked))
        phone.act(.files(of, .find(finder, .whole(path))))
    }

    func read(_ link: FileLink, fromTop: Bool) async -> FileAnswer { .problem(.offline) }
    func save(_ path: String, to destination: URL) async -> FilesProblem? { nil }
    func choose(_ words: String, inside: String?) {}
    func stopChoosing() {}

    @MainActor
    private final class Trampoline: FilesSource {
        weak var target: CoreFilesModel?
        func begin() { target?.begin() }
        func toggle(_ path: String) { target?.toggle(path) }
        func look(_ path: String) { target?.look(path) }
        func browse(_ path: String) { target?.browse(path) }
        func refresh() async { await target?.refresh() }
        func search(_ words: String?, from path: String?) { target?.search(words, from: path) }
        func showAllFound(_ path: String) { target?.showAllFound(path) }
        func read(_ link: FileLink, fromTop: Bool) async -> FileAnswer { await target?.read(link, fromTop: fromTop) ?? .problem(.offline) }
        func save(_ path: String, to destination: URL) async -> FilesProblem? { await target?.save(path, to: destination) }
        func choose(_ words: String, inside: String?) { target?.choose(words, inside: inside) }
        func stopChoosing() { target?.stopChoosing() }
    }
}
