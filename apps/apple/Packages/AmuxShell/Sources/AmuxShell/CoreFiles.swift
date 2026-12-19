import AmuxAppCore
import AmuxDesign
import AmuxFeatures
import AmuxMirror
import AmuxValues
import AmuxWords
import Foundation
import Observation
import UIKit

/// Bridges `FilesMirror` + `PhoneDoing` into `FolderScreenController` (an
/// agent's or a device's folder, plus its repository/folder search).
@MainActor
final class CoreFolderPageController: AmuxViewController {
    private let mirror: PhoneMirror
    private let of: FilesOf
    private let asked: String
    private let subject: FilesSubject
    private let phone: PhoneDoing
    private let bridge: CoreFilesModel
    private let folderController: FolderScreenController

    init(
        mirror: PhoneMirror,
        of: FilesOf,
        asked: String,
        subject: FilesSubject,
        phone: PhoneDoing
    ) {
        self.mirror = mirror
        self.of = of
        self.asked = asked
        self.subject = subject
        self.phone = phone
        let bridge = CoreFilesModel(of: of, asked: asked, phone: phone)
        self.bridge = bridge
        self.folderController = FolderScreenController(
            files: bridge.filesModel,
            path: asked,
            subject: subject,
            action: { action in
                switch action {
                case .folder(let path), .above(let path):
                    phone.act(.files(of, .folder(path)))
                case .file(let link):
                    phone.act(.files(of, .open(link: link, aside: false)))
                case .newAgent(let path, _):
                    phone.act(.files(of, .newAgent(path)))
                }
            }
        )
        super.init(design: .app)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = design.ground.uiColor
        addChild(folderController)
        folderController.view.translatesAutoresizingMaskIntoConstraints = false
        view.addPinnedSubview(folderController.view)
        folderController.didMove(toParent: self)
        setNeedsUpdateProperties()
    }

    override func updateProperties() {
        super.updateProperties()
        let files = mirror.shared.files[of]
        _ = files?.parts.folders
        _ = files?.parts.finds
        _ = files?.rows
        bridge.sync(from: files, of: of, asked: asked, phone: phone)
        syncNavigationItem(from: folderController)
    }

    private func syncNavigationItem(from child: UIViewController) {
        navigationItem.title = child.navigationItem.title
        navigationItem.titleView = child.navigationItem.titleView
        navigationItem.rightBarButtonItems = child.navigationItem.rightBarButtonItems
        navigationItem.largeTitleDisplayMode = child.navigationItem.largeTitleDisplayMode
    }
}

/// Bridges `FilesMirror` + `PhoneDoing` into `FileScreenController` (an open
/// file of an agent's or a device's).
@MainActor
final class CoreFilePageController: AmuxViewController {
    private let mirror: PhoneMirror
    private let of: FilesOf
    private let fileId: UInt64
    private let subject: FilesSubject
    private let phone: PhoneDoing

    private var openFile: OpenFile?
    private var fileController: FileScreenController?
    private let placeholder = PagePlaceholderView(
        .waiting(String(localized: "Reading file")), identifier: "file")
    private var lastShows: FileShows?
    private var lastPath: String?

    init(
        mirror: PhoneMirror,
        of: FilesOf,
        fileId: UInt64,
        subject: FilesSubject,
        phone: PhoneDoing
    ) {
        self.mirror = mirror
        self.of = of
        self.fileId = fileId
        self.subject = subject
        self.phone = phone
        super.init(design: .app)
    }

    private var currentView: FileView? {
        mirror.shared.files[of]?.parts.open.first { $0.id == fileId }
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = design.ground.uiColor
        view.addPinnedSubview(placeholder)
        setNeedsUpdateProperties()
    }

    override func updateProperties() {
        super.updateProperties()
        let viewModel = currentView

        if openFile == nil {
            let link = FileLink(path: viewModel?.path ?? "", line: nil, lastLine: nil)
            let file = OpenFile(link) { [weak self] _ in
                guard let self else { return .problem(.offline) }
                return await self.resolve()
            }
            openFile = file
            lastShows = viewModel?.shows
            lastPath = viewModel?.path
            Task { await file.read() }
        } else if viewModel?.shows != lastShows || viewModel?.path != lastPath {
            lastShows = viewModel?.shows
            lastPath = viewModel?.path
            if let file = openFile {
                Task { await file.read() }
            }
        }

        guard let openFile else {
            placeholder.isHidden = false
            fileController?.view.isHidden = true
            return
        }

        placeholder.isHidden = true
        let marks = viewModel.map { FileMarks(path: $0.path, changed: $0.changed, lines: $0.marks) }
        let actions = FileActions(
            open: { [phone, of] link in phone.act(.files(of, .open(link: link, aside: false))) },
            folder: { [phone, of] path in phone.act(.files(of, .folder(path))) },
            addToMessage: viewModel?.refer.shown == true ? { [phone, of, fileId] _, range in
                phone.act(.files(of, .file(fileId, .letGo)))
                phone.act(.files(of, .file(fileId, .pick(line: UInt32(range.lowerBound), stretch: false))))
                if range.upperBound != range.lowerBound {
                    phone.act(.files(of, .file(fileId, .pick(line: UInt32(range.upperBound), stretch: true))))
                }
                phone.act(.files(of, .file(fileId, .refer(at: nil))))
            } : nil,
            review: viewModel?.showChange.shown == true ? { [phone, of, fileId] _ in
                phone.act(.files(of, .file(fileId, .showChange)))
            } : nil
        )

        if let existing = fileController {
            existing.view.isHidden = false
            existing.update(marks: marks, actions: actions)
        } else {
            let child = FileScreenController(
                file: openFile,
                marks: marks,
                subject: subject,
                actions: actions,
                design: design
            )
            addChild(child)
            child.view.translatesAutoresizingMaskIntoConstraints = false
            view.insertSubview(child.view, belowSubview: placeholder)
            child.view.pin(to: view)
            child.didMove(toParent: self)
            fileController = child
        }

        if let child = fileController {
            navigationItem.title = child.navigationItem.title
            navigationItem.titleView = child.navigationItem.titleView
            navigationItem.rightBarButtonItems = child.navigationItem.rightBarButtonItems
            navigationItem.largeTitleDisplayMode = child.navigationItem.largeTitleDisplayMode
        }
    }

    private func resolve() async -> FileAnswer {
        guard let viewModel = currentView else { return .problem(.offline) }
        switch viewModel.shows {
        case .not(let problem):
            return .problem(problem)
        case .reading:
            if let page = openFile?.page { return .page(page) }
            return .problem(.offline)
        case .empty:
            return .page(filePage(viewModel, body: .text(text: ""), scopes: []))
        case .nothing:
            return .page(filePage(viewModel, body: .other, scopes: []))
        case .lines(let key):
            guard let text = phone.file(key) else { return .problem(.offline) }
            return .page(filePage(viewModel, body: .text(text: text.text()), scopes: text.scopes()))
        case .prose(let key):
            guard let text = phone.file(key) else { return .problem(.offline) }
            return .page(filePage(viewModel, body: .prose(markdown: text.prose()), scopes: text.scopes()))
        case .picture(let content, let mime):
            guard let text = phone.file(content) else { return .problem(.offline) }
            return .page(filePage(viewModel, body: .image(mime: mime, bytes: text.bytes()), scopes: []))
        }
    }

    private func filePage(_ viewModel: FileView, body: FileBody, scopes: [CodeScope]) -> FilePage {
        FilePage(
            path: viewModel.path,
            name: viewModel.name,
            place: viewModel.path,
            crumbs: viewModel.crumbs,
            size: viewModel.size,
            cut: viewModel.cut,
            line: viewModel.opensAt?.first,
            lastLine: viewModel.opensAt?.last,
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
