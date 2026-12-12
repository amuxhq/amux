import AmuxValues
import AmuxWords
import AppKit
import QuartzCore
import SwiftUI

/// The files a review lists, under their folders, in the page's own order.
struct ReviewFiles: Equatable {
    struct File: Equatable, Identifiable {
        /// Its row in the list. Not its head's key: the page's scrolling
        /// goes by that, and would move the list to it too.
        struct ID: Hashable { let key: String }

        /// Its head's row in the page, which the list goes to.
        let key: String
        var id: ID { ID(key: key) }
        let head: ReviewFileHead
        var name: String { (head.path as NSString).lastPathComponent }
    }

    struct Folder: Equatable, Identifiable {
        /// Empty for the repository's top.
        let path: String
        var files: [File]
        var id: String { files.first?.key ?? path }
    }

    let folders: [Folder]
    var count: Int { folders.reduce(0) { $0 + $1.files.count } }

    /// Exact total height of the list, matching `ReviewFileList`'s metrics.
    var contentHeight: CGFloat {
        var h: CGFloat = ReviewFileListMetrics.padding * 2
        for folder in folders {
            if !folder.path.isEmpty { h += ReviewFileListMetrics.folderHeight }
            h += CGFloat(folder.files.count) * ReviewFileListMetrics.rowHeight
        }
        return h
    }

    init(_ rows: [ReviewRow]) {
        var folders: [Folder] = []
        for row in rows {
            guard case .file(let head) = row.of else { continue }
            let path = (head.path as NSString).deletingLastPathComponent
            let file = File(key: row.key, head: head)
            if folders.last?.path == path {
                folders[folders.count - 1].files.append(file)
            } else {
                folders.append(Folder(path: path, files: [file]))
            }
        }
        self.folders = folders
    }

    /// O(F) initializer from pre-segmented file sections (avoids scanning all
    /// code rows on every update).
    init(_ sections: [ReviewSectionSnapshot]) {
        var folders: [Folder] = []
        folders.reserveCapacity(sections.count)
        for section in sections {
            guard let first = section.rows.first, case .file(let head) = first.of else { continue }
            let path = (head.path as NSString).deletingLastPathComponent
            let file = File(key: first.key, head: head)
            if folders.last?.path == path {
                folders[folders.count - 1].files.append(file)
            } else {
                folders.append(Folder(path: path, files: [file]))
            }
        }
        self.folders = folders
    }

    /// The narrowest pane that has room for the list beside the code.
    static let room: CGFloat = 800
    static let column: CGFloat = 248
    static let floating: CGFloat = 280
}

/// Which file the page is at. Observed by the list of files alone, so the
/// page scrolling past a head redraws nothing but the list.
@MainActor
@Observable
final class FollowedFile {
    /// The file whose head stands at the top of the page, by its row's key.
    @ObservationIgnored var top: String? { didSet { light() } }
    /// The file the person went to from the list. It stays lit until they
    /// scroll: near the page's end its head can't reach the top.
    @ObservationIgnored private(set) var held: String? { didSet { light() } }
    @ObservationIgnored private var heldSince = ContinuousClock.now
    private(set) var current: String?
    /// The file gone to was folded, and its rows are on their way.
    @ObservationIgnored var unfolding = false

    func hold(_ file: String) {
        held = file
        heldSince = .now
    }

    /// The page moved. Right after a file is gone to, that is the page on
    /// its way there; later, it is the reader, by whatever they scroll with.
    func moved() {
        if held != nil, heldSince.duration(to: .now) > .milliseconds(300) {
            held = nil
            unfolding = false
        }
    }

    private func light() {
        let file = held ?? top
        if current != file { current = file }
    }
}

private enum ReviewFileListMetrics {
    static let padding: CGFloat = 6
    static let rowHeight: CGFloat = 26
    static let folderHeight: CGFloat = 25
    static let rowInsetX: CGFloat = 8
}

/// The review's files, each a row that goes to it: its lines, its comments,
/// whether it is new, struck through where it was deleted, and quiet where
/// the page starts it folded. The one at the top of the page is lit.
///
/// Backed by an AppKit `NSTableView` with an opaque 8-bit backing layer so
/// row recycling, hover, selection, and macOS VoiceOver accessibility work
/// natively without SwiftUI `ScrollViewReader` layout storms or `ARGB16F`
/// software compositing.
struct ReviewFileList: NSViewRepresentable {
    let files: ReviewFiles
    let following: FollowedFile
    var onCard = false
    let open: @MainActor (ReviewFiles.File) -> Void

    func makeNSView(context: Context) -> ReviewFileListScrollView {
        let view = ReviewFileListScrollView(onCard: onCard)
        view.update(files: files, following: following, onCard: onCard, open: open)
        return view
    }

    func updateNSView(_ view: ReviewFileListScrollView, context: Context) {
        view.update(files: files, following: following, onCard: onCard, open: open)
    }
}

// MARK: - AppKit NSTableView File List

@MainActor
private final class ReviewFileTableView: NSTableView {
    var onHoverRow: ((Int?) -> Void)?
    var onClickRow: ((Int) -> Void)?
    private var tracking: NSTrackingArea?

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func hitTest(_ point: NSPoint) -> NSView? {
        // Route clicks and hover directly to the table so rows remain clickable
        // without first activating the window and subview labels don't swallow events.
        super.hitTest(point) != nil ? self : nil
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(
            rect: .zero,
            options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
            owner: self,
            userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }

    override func mouseMoved(with event: NSEvent) {
        let pt = convert(event.locationInWindow, from: nil)
        let r = row(at: pt)
        onHoverRow?(r >= 0 ? r : nil)
    }

    override func mouseExited(with event: NSEvent) {
        onHoverRow?(nil)
    }

    override func mouseDown(with event: NSEvent) {
        // Track click directly so re-clicking an already-lit row or clicking in
        // an off-screen window still fires `open(file)` without requiring focus.
        let pt = convert(event.locationInWindow, from: nil)
        let r = row(at: pt)
        guard r >= 0 else { return }
        if event.type == .leftMouseDown {
            onClickRow?(r)
        }
    }
}

@MainActor
private final class ReviewFolderCellView: NSTableCellView {
    static let reuseId = NSUserInterfaceItemIdentifier("ReviewFolderCell")
    private let label = NSTextField(labelWithString: "")

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        label.font = Faces.ui(.caption)
        label.textColor = Palette.nsTextTertiary
        label.lineBreakMode = .byTruncatingHead
        label.maximumNumberOfLines = 1
        label.translatesAutoresizingMaskIntoConstraints = false
        addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 14),
            label.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -14),
            label.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -2),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func configure(path: String) {
        label.stringValue = path
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
        setAccessibilityLabel(path)
    }
}

@MainActor
private final class ReviewFileRowCellView: NSTableCellView {
    static let reuseId = NSUserInterfaceItemIdentifier("ReviewFileRowCell")

    private let pill = NSView()
    private let nameLabel = NSTextField(labelWithString: "")
    private let metaLabel = NSTextField(labelWithString: "")
    private let addedLabel = NSTextField(labelWithString: "")
    private let removedLabel = NSTextField(labelWithString: "")
    private let stack = NSStackView()

    private var file: ReviewFiles.File?
    private var isLit = false
    private var isHovered = false
    var onPress: (() -> Void)?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        pill.wantsLayer = true
        pill.layer?.cornerRadius = 5
        pill.translatesAutoresizingMaskIntoConstraints = false
        addSubview(pill)

        nameLabel.lineBreakMode = .byTruncatingMiddle
        nameLabel.maximumNumberOfLines = 1
        nameLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        nameLabel.setContentHuggingPriority(.defaultLow, for: .horizontal)

        for field in [metaLabel, addedLabel, removedLabel] {
            field.font = Faces.ui(.caption, digits: true)
            field.maximumNumberOfLines = 1
            field.setContentCompressionResistancePriority(.required, for: .horizontal)
            field.setContentHuggingPriority(.required, for: .horizontal)
        }
        metaLabel.textColor = Palette.nsTextTertiary
        addedLabel.textColor = Palette.nsAdded
        removedLabel.textColor = Palette.nsRemoved

        stack.orientation = .horizontal
        stack.alignment = .centerY
        stack.spacing = 4
        stack.translatesAutoresizingMaskIntoConstraints = false
        stack.addArrangedSubview(nameLabel)
        stack.addArrangedSubview(metaLabel)
        stack.addArrangedSubview(addedLabel)
        stack.addArrangedSubview(removedLabel)
        pill.addSubview(stack)

        NSLayoutConstraint.activate([
            pill.leadingAnchor.constraint(equalTo: leadingAnchor, constant: ReviewFileListMetrics.rowInsetX),
            pill.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -ReviewFileListMetrics.rowInsetX),
            pill.topAnchor.constraint(equalTo: topAnchor, constant: 1),
            pill.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -1),

            stack.leadingAnchor.constraint(equalTo: pill.leadingAnchor, constant: 6),
            stack.trailingAnchor.constraint(equalTo: pill.trailingAnchor, constant: -6),
            stack.centerYAnchor.constraint(equalTo: pill.centerYAnchor),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyColors()
    }

    func configure(file: ReviewFiles.File, lit: Bool, hovered: Bool, onPress: @escaping () -> Void) {
        self.file = file
        self.isLit = lit
        self.isHovered = hovered
        self.onPress = onPress

        let head = file.head
        let font = Faces.ui(.meta, weight: lit ? .medium : .regular)
        let nameColor: NSColor = if head.status == .deleted || (!head.flags.isEmpty && !lit) {
            Palette.nsTextTertiary
        } else if lit {
            Palette.nsText
        } else {
            Palette.nsTextSecondary
        }

        if head.status == .deleted {
            nameLabel.attributedStringValue = NSAttributedString(
                string: file.name,
                attributes: [
                    .font: font,
                    .foregroundColor: nameColor,
                    .strikethroughStyle: NSUnderlineStyle.single.rawValue,
                ])
        } else {
            nameLabel.font = font
            nameLabel.textColor = nameColor
            nameLabel.stringValue = file.name
        }

        var metaParts: [String] = []
        if head.comments > 0 { metaParts.append("\(head.comments)") }
        if head.added == 0 && head.removed == 0 {
            if head.binary {
                metaParts.append("bin")
            } else if head.status == .added {
                metaParts.append("new")
            }
        }
        metaLabel.stringValue = metaParts.joined(separator: " ")
        metaLabel.isHidden = metaLabel.stringValue.isEmpty

        if head.added > 0 {
            addedLabel.stringValue = "+\(head.added)"
            addedLabel.isHidden = false
        } else {
            addedLabel.stringValue = ""
            addedLabel.isHidden = true
        }
        if head.removed > 0 {
            removedLabel.stringValue = "\u{2212}\(head.removed)"
            removedLabel.isHidden = false
        } else {
            removedLabel.stringValue = ""
            removedLabel.isHidden = true
        }

        applyColors()

        // Native macOS VoiceOver accessibility for each file row.
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(head.path)
        var valueParts: [String] = []
        if lit { valueParts.append("selected") }
        if head.folded { valueParts.append("folded") }
        if head.added > 0 { valueParts.append("+\(head.added)") }
        if head.removed > 0 { valueParts.append("\u{2212}\(head.removed)") }
        if head.comments > 0 { valueParts.append(ChatWords.comments(Int(head.comments))) }
        setAccessibilityValue(valueParts.joined(separator: ", "))
    }

    override func accessibilityPerformPress() -> Bool {
        onPress?()
        return true
    }

    private func applyColors() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            if isLit || isHovered {
                pill.layer?.backgroundColor = Palette.nsHover.cgColor
            } else {
                pill.layer?.backgroundColor = NSColor.clear.cgColor
            }
        }
    }
}

@MainActor
final class ReviewFileListScrollView: NSScrollView, NSTableViewDataSource, NSTableViewDelegate {
    private enum Row: Equatable {
        case folder(String)
        case file(ReviewFiles.File)

        var structuralKey: String {
            switch self {
            case .folder(let path): "d:\(path)"
            case .file(let file): "f:\(file.key)"
            }
        }
    }

    private let table = ReviewFileTableView(frame: .zero)
    private var rows: [Row] = []
    private var rowIndexByKey: [String: Int] = [:]
    private var lastFiles: ReviewFiles?
    private weak var following: FollowedFile?
    private var currentKey: String?
    private var hoveredRow: Int?
    private var onCard: Bool
    private var onOpen: (@MainActor (ReviewFiles.File) -> Void)?
    private var observationGen: UInt64 = 0

    init(onCard: Bool) {
        self.onCard = onCard
        super.init(frame: .zero)

        let bg = onCard ? Palette.nsCard : Palette.nsContent
        drawsBackground = true
        backgroundColor = bg
        hasVerticalScroller = true
        hasHorizontalScroller = false
        autohidesScrollers = true
        scrollerStyle = .overlay
        automaticallyAdjustsContentInsets = false
        contentInsets = NSEdgeInsets(
            top: ReviewFileListMetrics.padding, left: 0,
            bottom: ReviewFileListMetrics.padding, right: 0)
        contentView.drawsBackground = true
        contentView.backgroundColor = bg

        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("file"))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.headerView = nil
        table.style = .plain
        table.intercellSpacing = .zero
        table.selectionHighlightStyle = .none
        table.backgroundColor = bg
        table.usesAlternatingRowBackgroundColors = false
        table.wantsLayer = true
        table.layer?.isOpaque = true
        table.layer?.contentsFormat = .RGBA8Uint
        table.dataSource = self
        table.delegate = self
        table.setAccessibilityLabel("Changed files")

        table.onHoverRow = { [weak self] next in self?.setHovered(next) }
        table.onClickRow = { [weak self] row in self?.activateRow(row) }

        documentView = table
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func update(
        files: ReviewFiles,
        following: FollowedFile,
        onCard: Bool,
        open: @escaping @MainActor (ReviewFiles.File) -> Void
    ) {
        self.onOpen = open
        if self.onCard != onCard {
            self.onCard = onCard
            let bg = onCard ? Palette.nsCard : Palette.nsContent
            backgroundColor = bg
            contentView.backgroundColor = bg
            table.backgroundColor = bg
        }

        let switchedFollowing = self.following !== following
        if switchedFollowing {
            self.following = following
            observationGen &+= 1
            observeFollowing(generation: observationGen)
        }

        if lastFiles != files {
            lastFiles = files
            let oldRows = rows
            rebuildRows(from: files)
            if oldRows.count == rows.count
                && zip(oldRows, rows).allSatisfy({ $0.structuralKey == $1.structuralKey })
            {
                for i in rows.indices where rows[i] != oldRows[i] {
                    refreshRow(i)
                }
            } else {
                table.reloadData()
            }
        }

        syncCurrent(following.current, scrollIntoView: switchedFollowing)
    }

    private func rebuildRows(from files: ReviewFiles) {
        var nextRows: [Row] = []
        nextRows.reserveCapacity(files.count + files.folders.count)
        var byKey: [String: Int] = [:]
        byKey.reserveCapacity(files.count)
        for folder in files.folders {
            if !folder.path.isEmpty {
                nextRows.append(.folder(folder.path))
            }
            for file in folder.files {
                byKey[file.key] = nextRows.count
                nextRows.append(.file(file))
            }
        }
        rows = nextRows
        rowIndexByKey = byKey
        hoveredRow = nil
    }

    private func observeFollowing(generation: UInt64) {
        guard let following else { return }
        withObservationTracking {
            _ = following.current
        } onChange: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, self.observationGen == generation else { return }
                self.observeFollowing(generation: generation)
                self.syncCurrent(self.following?.current, scrollIntoView: true)
            }
        }
    }

    private func syncCurrent(_ next: String?, scrollIntoView: Bool) {
        let old = currentKey
        guard old != next else { return }
        currentKey = next
        if let old, let idx = rowIndexByKey[old] {
            refreshRow(idx)
        }
        if let next, let idx = rowIndexByKey[next] {
            refreshRow(idx)
            if scrollIntoView {
                let rowRect = table.rect(ofRow: idx)
                let vis = documentVisibleRect
                if rowRect.minY < vis.minY || rowRect.maxY > vis.maxY {
                    table.scrollRowToVisible(idx)
                }
            }
        }
    }

    private func setHovered(_ next: Int?) {
        let resolved: Int? = if let next, rows.indices.contains(next), case .file = rows[next] {
            next
        } else {
            nil
        }
        guard hoveredRow != resolved else { return }
        let old = hoveredRow
        hoveredRow = resolved
        if let old { refreshRow(old) }
        if let resolved { refreshRow(resolved) }
    }

    private func activateRow(_ index: Int) {
        guard rows.indices.contains(index), case .file(let file) = rows[index] else { return }
        onOpen?(file)
    }

    private func refreshRow(_ index: Int) {
        guard rows.indices.contains(index),
              case .file(let file) = rows[index],
              let cell = table.view(atColumn: 0, row: index, makeIfNecessary: false) as? ReviewFileRowCellView
        else { return }
        cell.configure(
            file: file,
            lit: file.key == currentKey,
            hovered: hoveredRow == index,
            onPress: { [weak self] in self?.activateRow(index) })
    }

    // MARK: - NSTableViewDataSource & NSTableViewDelegate

    func numberOfRows(in tableView: NSTableView) -> Int {
        rows.count
    }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        switch rows[row] {
        case .folder: ReviewFileListMetrics.folderHeight
        case .file: ReviewFileListMetrics.rowHeight
        }
    }

    func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool {
        false
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        switch rows[row] {
        case .folder(let path):
            let cell = (tableView.makeView(withIdentifier: ReviewFolderCellView.reuseId, owner: self)
                as? ReviewFolderCellView) ?? {
                    let v = ReviewFolderCellView()
                    v.identifier = ReviewFolderCellView.reuseId
                    return v
                }()
            cell.configure(path: path)
            return cell

        case .file(let file):
            let cell = (tableView.makeView(withIdentifier: ReviewFileRowCellView.reuseId, owner: self)
                as? ReviewFileRowCellView) ?? {
                    let v = ReviewFileRowCellView()
                    v.identifier = ReviewFileRowCellView.reuseId
                    return v
                }()
            cell.configure(
                file: file,
                lit: file.key == currentKey,
                hovered: hoveredRow == row,
                onPress: { [weak self] in self?.activateRow(row) })
            return cell
        }
    }
}
