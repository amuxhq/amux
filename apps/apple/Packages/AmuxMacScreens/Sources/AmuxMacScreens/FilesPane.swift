import AmuxAppCore
import AmuxMirror
import AmuxReview
import AmuxValues
import AmuxWords
import AppKit

/// Files on a device as the core has them: an agent's folders, with the
/// file the core opened beside them, a file in a tab of its own, or a
/// device's own folders. With no file the folders fill the pane; with one
/// they stand beside it where there is room, and float over it where there
/// is not.
public final class FilesPaneView: MacView {
    private static let room: CGFloat = 760
    private static let columnWidth: CGFloat = 262
    private static let columnDefaultsKey = "filesColumn"

    private var of: FilesOf
    private var files: FilesMirror
    private var alone: UInt64?
    private var device: String
    private var back: DeskOffer?
    private var find: DeskOffer?
    private var keysWanted: KeysWanted?
    private let desk: DeskDoing

    private var column: Bool {
        get { UserDefaults.standard.object(forKey: Self.columnDefaultsKey) as? Bool ?? true }
        set { UserDefaults.standard.set(newValue, forKey: Self.columnDefaultsKey) }
    }
    private var floating = false
    private var roomy = false
    private var scope: [String] = []
    private var lastKeysAsked: UInt64?

    private let rootStack = MacVStackView(spacing: 0, alignment: .width)
    private let barView: MacWindowBar
    private let backButton: MacBarButton
    private let crumbPathView = CrumbPathView()
    private let changedCountsView = CountsView()
    private let showChangeButton: MacButton
    private let folderTitleLabel = MacLabel("", size: .body, weight: .medium, lines: 1)
    private let barSpacer = NSView()
    private let readingSpinner = NSProgressIndicator()
    private let newAgentButton = MacPillButton(FilesWords.newAgentHere, style: .quiet, small: true)
    private let turnButton: MacBarButton
    private let findButton: MacBarButton
    private let refreshButton: MacBarButton
    private let editButton: MacBarButton
    private let revealButton: MacBarButton
    private let saveButton: MacBarButton
    private let shareButton: MacBarButton
    private let foldersToggleButton: MacBarButton

    private let stripsStack = MacVStackView(spacing: 0, alignment: .width)
    private let contentStack = MacHStackView(spacing: 0, alignment: .height)
    private let fileArea = MacView()
    private var fileBodyView: FileBodyView?
    private var fileBodyId: UInt64?
    private var floatingOverlay: FloatingListView?
    private var floatingFoldersView: FoldersListView?

    private let columnSeparator = MacHairlineView(axis: .vertical)
    private let columnFoldersContainer = MacView()
    private var columnFoldersView: FoldersListView?
    private var fullFoldersView: FoldersListView?

    public init(
        of: FilesOf,
        files: FilesMirror,
        alone: UInt64? = nil,
        device: String,
        back: DeskOffer? = nil,
        find: DeskOffer? = nil,
        keysWanted: KeysWanted? = nil,
        desk: DeskDoing
    ) {
        self.of = of
        self.files = files
        self.alone = alone
        self.device = device
        self.back = back
        self.find = find
        self.keysWanted = keysWanted
        self.desk = desk

        self.barView = MacWindowBar(leading: back == nil ? 12 : 8)
        self.backButton = MacBarButton(symbol: .arrowLeft, help: "Back to \(device)", size: 15)

        let countsHolder = NSView()
        countsHolder.translatesAutoresizingMaskIntoConstraints = false
        countsHolder.constrainSize(height: 24)
        countsHolder.addPinnedSubview(changedCountsView, insets: NSEdgeInsets(top: 0, left: 6, bottom: 0, right: 6))
        self.showChangeButton = MacButton(
            label: FilesWords.showInReview,
            help: FilesWords.showInReview,
            cornerRadius: Radius.tag,
            content: countsHolder
        )

        self.turnButton = MacBarButton(symbol: .code, help: FilesWords.showSource, size: 15)
        self.findButton = MacBarButton(symbol: .search, help: String(localized: "Find in file"), size: 15)
        self.refreshButton = MacBarButton(symbol: .refreshCw, help: FilesWords.refresh, size: 14)
        self.editButton = MacBarButton(symbol: .externalLink, help: "Open in editor", size: 15)
        self.revealButton = MacBarButton(symbol: .folder, help: "Show in Finder", size: 15)
        self.saveButton = MacBarButton(symbol: .arrowDownToLine, help: "Save a copy…", size: 15)
        self.shareButton = MacBarButton(symbol: .share, help: "Share…", size: 15)
        self.foldersToggleButton = MacBarButton(symbol: .list, help: "Show the folders", size: 15)

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setupViews()
        applyAppearance()
        handleKeysWanted()
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    public func update(
        of: FilesOf,
        files: FilesMirror,
        alone: UInt64? = nil,
        device: String,
        back: DeskOffer? = nil,
        find: DeskOffer? = nil,
        keysWanted: KeysWanted? = nil
    ) {
        self.of = of
        self.files = files
        self.alone = alone
        self.device = device
        self.back = back
        self.find = find
        self.keysWanted = keysWanted
        handleKeysWanted()
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    private var currentFile: FileView? {
        let open = files.parts.open
        guard let alone else { return open.first }
        return open.first { $0.id == alone }
    }

    private func setupViews() {
        crumbPathView.onOpen = { [weak self] path in
            guard let self else { return }
            self.desk.act(.files(self.of, .folder(path)))
            self.showFolders()
        }

        folderTitleLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        barSpacer.translatesAutoresizingMaskIntoConstraints = false
        barSpacer.setContentHuggingPriority(.init(1), for: .horizontal)
        barSpacer.setContentCompressionResistancePriority(.init(1), for: .horizontal)

        readingSpinner.translatesAutoresizingMaskIntoConstraints = false
        readingSpinner.style = .spinning
        readingSpinner.controlSize = .mini

        foldersToggleButton.onClick = { [weak self] in
            guard let self else { return }
            if self.roomy {
                self.column.toggle()
            } else {
                self.floating.toggle()
            }
            self.syncAll()
        }

        for item in [
            backButton, crumbPathView, showChangeButton, folderTitleLabel, barSpacer,
            readingSpinner, newAgentButton, turnButton, findButton, refreshButton,
            editButton, revealButton, saveButton, shareButton, foldersToggleButton,
        ] as [NSView] {
            barView.contentStack.addArrangedSubview(item)
        }

        fileArea.translatesAutoresizingMaskIntoConstraints = false
        fileArea.setContentHuggingPriority(.defaultLow, for: .horizontal)
        fileArea.setContentHuggingPriority(.defaultLow, for: .vertical)

        columnFoldersContainer.translatesAutoresizingMaskIntoConstraints = false
        columnFoldersContainer.constrainSize(width: Self.columnWidth - 1)

        contentStack.setContentHuggingPriority(.defaultLow, for: .vertical)
        contentStack.addArrangedSubview(fileArea)
        contentStack.addArrangedSubview(columnSeparator)
        contentStack.addArrangedSubview(columnFoldersContainer)

        rootStack.addArrangedSubview(barView)
        rootStack.addArrangedSubview(stripsStack)
        rootStack.addArrangedSubview(contentStack)
        addPinnedSubview(rootStack)
    }

    override public func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsContent)
    }

    override public func layout() {
        super.layout()
        let nowRoomy = bounds.width >= Self.room
        if nowRoomy != roomy {
            roomy = nowRoomy
            if nowRoomy { floating = false }
            setNeedsUpdateProperties()
        }
    }

    override public func updateProperties() {
        super.updateProperties()
        syncAll()
    }

    private func handleKeysWanted() {
        guard let keysWanted, keysWanted.asked != lastKeysAsked else { return }
        lastKeysAsked = keysWanted.asked
        guard keysWanted.target == .field(.findFiles(of, .in(.tree))) else { return }
        showFolders()
    }

    private func showFolders() {
        if roomy { column = true } else { floating = true }
        syncAll()
    }

    private func syncAll() {
        let file = currentFile
        let codeSize = CGFloat(CodeSize.clamped(MacEnvironment.current.codeSize))

        syncBar(file: file)
        syncStrips(file: file)

        if let file {
            fullFoldersView?.isHidden = true

            // File body
            if let existing = fileBodyView, fileBodyId == file.id {
                existing.update(of: of, file: file, device: device, size: codeSize)
                existing.isHidden = false
            } else {
                fileBodyView?.removeFromSuperview()
                scope = []
                let made = FileBodyView(of: of, file: file, device: device, size: codeSize, desk: desk) { [weak self] nextScope in
                    guard let self, self.scope != nextScope else { return }
                    self.scope = nextScope
                    self.crumbPathView.update(
                        crumbs: file.crumbs.isEmpty ? [FileCrumb(name: file.name, path: file.path)] : file.crumbs,
                        scope: nextScope
                    )
                }
                if let overlay = floatingOverlay {
                    fileArea.addSubview(made, positioned: .below, relativeTo: overlay)
                    made.pin(to: fileArea)
                } else {
                    fileArea.addPinnedSubview(made)
                }
                fileBodyView = made
                fileBodyId = file.id
            }

            // Floating folders
            let showFloating = floating && !roomy && alone == nil
            if showFloating {
                let foldersView: FoldersListView
                if let existing = floatingFoldersView {
                    existing.update(of: of, files: files, device: device, lit: file.path, find: find, ground: Palette.nsCard)
                    foldersView = existing
                } else {
                    foldersView = FoldersListView(
                        of: of, files: files, device: device, lit: file.path, find: find, ground: Palette.nsCard, desk: desk
                    )
                    floatingFoldersView = foldersView
                }
                if let overlay = floatingOverlay {
                    overlay.isHidden = false
                } else {
                    let overlay = FloatingListView(maxHeight: .infinity, content: foldersView) { [weak self] in
                        self?.floating = false
                        self?.syncAll()
                    }
                    fileArea.addPinnedSubview(overlay)
                    floatingOverlay = overlay
                }
            } else {
                floatingOverlay?.isHidden = true
            }

            // Side column folders
            let showColumn = column && roomy && alone == nil
            columnSeparator.isHidden = !showColumn
            columnFoldersContainer.isHidden = !showColumn
            if showColumn {
                if let existing = columnFoldersView {
                    existing.update(of: of, files: files, device: device, lit: file.path, find: find, ground: Palette.nsContent)
                } else {
                    let made = FoldersListView(
                        of: of, files: files, device: device, lit: file.path, find: find, ground: Palette.nsContent, desk: desk
                    )
                    columnFoldersContainer.addPinnedSubview(made)
                    columnFoldersView = made
                }
            }
        } else {
            fileBodyView?.isHidden = true
            floatingOverlay?.isHidden = true
            columnSeparator.isHidden = true
            columnFoldersContainer.isHidden = true

            if let existing = fullFoldersView {
                existing.update(of: of, files: files, device: device, lit: nil, find: find, ground: Palette.nsContent)
                existing.isHidden = false
            } else {
                let made = FoldersListView(
                    of: of, files: files, device: device, lit: nil, find: find, ground: Palette.nsContent, desk: desk
                )
                fileArea.addPinnedSubview(made)
                fullFoldersView = made
            }
        }
    }

    private func syncBar(file: FileView?) {
        if let back, back.shown {
            backButton.isHidden = false
            backButton.isEnabled = back.ready != nil
            backButton.helpText = back.why.map(ChatWords.why) ?? "Back to \(device)"
            backButton.onClick = { [desk] in desk.press(back) }
        } else {
            backButton.isHidden = true
        }

        let refresh = files.parts.refresh
        refreshButton.isHidden = false
        refreshButton.isEnabled = !refresh.going
        refreshButton.helpText = FilesWords.refresh
        refreshButton.onClick = { [desk] in desk.press(refresh.press) }

        if let file {
            folderTitleLabel.isHidden = true
            newAgentButton.isHidden = true

            let crumbs = file.crumbs.isEmpty ? [FileCrumb(name: file.name, path: file.path)] : file.crumbs
            crumbPathView.update(crumbs: crumbs, scope: scope)
            crumbPathView.isHidden = false

            if let changed = file.changed, changed.isCounted, file.showChange.shown {
                changedCountsView.update(changed: changed)
                showChangeButton.apply(file.showChange, desk: desk, defaultHelp: FilesWords.showInReview)
                showChangeButton.isHidden = false
            } else {
                showChangeButton.isHidden = true
            }

            if file.reading {
                readingSpinner.isHidden = false
                readingSpinner.startAnimation(nil)
            } else {
                readingSpinner.stopAnimation(nil)
                readingSpinner.isHidden = true
            }

            if file.turn.shown {
                let source: Bool = if case .lines = file.shows { true } else { false }
                turnButton.isHidden = false
                turnButton.active = source
                turnButton.isEnabled = file.turn.ready != nil
                turnButton.helpText = source ? FilesWords.showReading : FilesWords.showSource
                turnButton.onClick = { [desk] in desk.press(file.turn) }
            } else {
                turnButton.isHidden = true
            }

            if file.find.shown {
                findButton.isHidden = false
                findButton.isEnabled = file.find.ready != nil
                findButton.helpText = file.find.why.map(ChatWords.why) ?? String(localized: "Find in file")
                findButton.onClick = { [desk] in desk.press(file.find) }
            } else {
                findButton.isHidden = true
            }

            if let edit = file.edit.ready {
                editButton.isHidden = false
                editButton.isEnabled = true
                editButton.onClick = { [desk] in desk.act(edit) }
                revealButton.isHidden = true
            } else if let reveal = file.reveal.ready {
                editButton.isHidden = true
                revealButton.isHidden = false
                revealButton.isEnabled = true
                revealButton.onClick = { [desk] in desk.act(reveal) }
            } else {
                editButton.isHidden = true
                revealButton.isHidden = true
            }

            if file.save.shown {
                saveButton.isHidden = false
                saveButton.isEnabled = file.save.ready != nil
                saveButton.helpText = file.save.why.map(ChatWords.why) ?? "Save a copy…"
                saveButton.onClick = { [desk] in desk.press(file.save) }
            } else {
                saveButton.isHidden = true
            }

            if file.share.shown {
                shareButton.isHidden = false
                shareButton.isEnabled = file.share.ready != nil
                shareButton.helpText = file.share.why.map(ChatWords.why) ?? "Share…"
                shareButton.onClick = { [desk] in desk.press(file.share) }
            } else {
                shareButton.isHidden = true
            }

            if alone == nil {
                let shown = roomy ? column : floating
                foldersToggleButton.isHidden = false
                foldersToggleButton.active = shown
                foldersToggleButton.helpText = shown ? "Hide the folders" : "Show the folders"
            } else {
                foldersToggleButton.isHidden = true
            }
        } else {
            crumbPathView.isHidden = true
            showChangeButton.isHidden = true
            readingSpinner.stopAnimation(nil)
            readingSpinner.isHidden = true
            turnButton.isHidden = true
            findButton.isHidden = true
            editButton.isHidden = true
            revealButton.isHidden = true
            saveButton.isHidden = true
            shareButton.isHidden = true
            foldersToggleButton.isHidden = true

            let folder = files.parts.folders.first
            folderTitleLabel.stringValue = folder?.name ?? ""
            folderTitleLabel.toolTip = folder?.shown ?? ""
            folderTitleLabel.isHidden = false

            if let folder, folder.newAgent.shown {
                newAgentButton.isHidden = false
                newAgentButton.isEnabled = folder.newAgent.ready != nil
                newAgentButton.toolTip = folder.newAgent.why.map(ChatWords.why)
                newAgentButton.onClick = { [desk] in desk.press(folder.newAgent) }
            } else {
                newAgentButton.isHidden = true
            }
        }
    }

    private func syncStrips(file: FileView?) {
        for sub in stripsStack.arrangedSubviews {
            stripsStack.removeArrangedSubview(sub)
            sub.removeFromSuperview()
        }
        if let file {
            if file.cut, case .lines = file.shows {
                stripsStack.addArrangedSubview(makeStrip(Self.cut(file.size), ink: Palette.nsTextSecondary))
            }
            if let problem = file.notAgain {
                stripsStack.addArrangedSubview(
                    makeStrip(FilesWords.notReadAgain(problem, on: device), ink: Palette.nsFailure)
                )
            }
        }
        for failed in files.parts.failed {
            stripsStack.addArrangedSubview(
                makeStrip(
                    FilesWords.problem(failed.why, on: device, folder: false),
                    ink: Palette.nsFailure,
                    putAway: failed.putAway
                )
            )
        }
        stripsStack.isHidden = stripsStack.arrangedSubviews.isEmpty
    }

    private func makeStrip(_ words: String, ink: NSColor, putAway: Offer? = nil) -> NSView {
        let strip = MacView()
        strip.translatesAutoresizingMaskIntoConstraints = false
        let label = MacLabel(words, size: .meta, color: ink, lines: 0, lineBreakMode: .byWordWrapping)
        label.setContentHuggingPriority(.defaultLow, for: .horizontal)
        var items: [NSView] = [label]
        if let putAway, putAway.shown {
            let icon = MacIconView(.x, size: 12, tint: Palette.nsTextSecondary, optical: false)
            let holder = NSView()
            holder.translatesAutoresizingMaskIntoConstraints = false
            holder.constrainSize(width: 18, height: 18)
            holder.addSubview(icon)
            icon.center(in: holder)
            let btn = MacButton(label: "Dismiss", help: "Dismiss", cornerRadius: Radius.tag, content: holder)
            btn.apply(putAway, desk: desk, defaultHelp: "Dismiss")
            items.append(btn)
        }
        let row = MacHStackView(
            spacing: 6, alignment: .centerY,
            insets: NSEdgeInsets(top: 8, left: 12, bottom: 8, right: 12),
            arrangedSubviews: items
        )
        strip.addPinnedSubview(row)
        let hairline = MacHairlineView(axis: .horizontal)
        strip.addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.leadingAnchor.constraint(equalTo: strip.leadingAnchor),
            hairline.trailingAnchor.constraint(equalTo: strip.trailingAnchor),
            hairline.bottomAnchor.constraint(equalTo: strip.bottomAnchor),
        ])
        return strip
    }

    /// Said over a file too long to read whole.
    static func cut(_ size: UInt64) -> String {
        String(localized: "Only the start of this \(bytes(size)) file is shown.")
    }

    static func bytes(_ size: UInt64) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(clamping: size), countStyle: .file)
    }
}

// MARK: - Breadcrumb Path

/// Where a file is, each folder a way to what else is there. The folders
/// furthest from the file give way first, then the place in it.
final class CrumbPathView: MacView {
    private static let gap: CGFloat = 5

    var onOpen: @MainActor (String) -> Void = { _ in }

    private var crumbs: [FileCrumb] = []
    private var scope: [String] = []

    private let ellipsisLabel = MacLabel("…", size: .body, color: Palette.nsTextTertiary, lines: 1)
    private var folderHolders: [NSView] = []
    private let nameLabel = MacLabel("", size: .body, weight: .medium, color: Palette.nsText, lines: 1, lineBreakMode: .byTruncatingMiddle)
    private let scopeLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 1)

    init() {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setContentHuggingPriority(.defaultHigh, for: .horizontal)
        setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        constrainSize(height: 28)

        ellipsisLabel.translatesAutoresizingMaskIntoConstraints = true
        ellipsisLabel.setAccessibilityElement(false)
        nameLabel.translatesAutoresizingMaskIntoConstraints = true
        scopeLabel.translatesAutoresizingMaskIntoConstraints = true

        addSubview(ellipsisLabel)
        addSubview(nameLabel)
        addSubview(scopeLabel)
    }

    private var folderWidths: [CGFloat] = []

    func update(crumbs: [FileCrumb], scope: [String]) {
        let crumbsChanged = self.crumbs != crumbs
        let scopeChanged = self.scope != scope
        guard crumbsChanged || scopeChanged else { return }
        self.crumbs = crumbs
        self.scope = scope
        toolTip = crumbs.last?.path ?? ""

        if crumbsChanged {
            for holder in folderHolders { holder.removeFromSuperview() }
            folderHolders = []
            folderWidths = []
            for crumb in crumbs.dropLast() {
                let (holder, width) = makeFolderSegment(crumb: crumb)
                addSubview(holder)
                folderHolders.append(holder)
                folderWidths.append(width)
            }
            nameLabel.stringValue = crumbs.last?.name ?? ""
        }
        scopeLabel.stringValue = scope.isEmpty ? "" : "› " + scope.joined(separator: " › ")
        invalidateIntrinsicContentSize()
        needsLayout = true
    }

    private func makeFolderSegment(crumb: FileCrumb) -> (NSView, CGFloat) {
        let holder = NSView()
        holder.translatesAutoresizingMaskIntoConstraints = true

        let label = MacLabel(crumb.name, size: .body, color: Palette.nsTextSecondary, lines: 1)
        let btn = MacButton(label: crumb.name, cornerRadius: 0, content: label)
        btn.hoverFill = nil
        btn.pressedFill = nil
        btn.onHoverChanged = { hovering in
            label.textColor = hovering ? Palette.nsText : Palette.nsTextSecondary
        }
        let path = crumb.path
        btn.onClick = { [weak self] in self?.onOpen(path) }

        let slash = MacLabel("/", size: .body, color: Palette.nsTextQuaternary, lines: 1)
        let row = MacHStackView(spacing: Self.gap, alignment: .centerY, arrangedSubviews: [btn, slash])
        holder.addPinnedSubview(row)
        return (holder, Self.width(label) + Self.gap + Self.width(slash))
    }

    /// The words alone, without the margins a label draws them in.
    private static func width(_ label: MacLabel) -> CGFloat { ceil(label.intrinsicContentSize.width) }

    private func partWidths() -> [CGFloat] {
        [Self.width(ellipsisLabel)] + folderWidths
            + [Self.width(nameLabel), scopeLabel.stringValue.isEmpty ? 0 : Self.width(scopeLabel)]
    }

    private func fit(_ widths: [CGFloat], in room: CGFloat) -> (dropped: Int, name: CGFloat, place: CGFloat) {
        let folders = folderHolders.count
        let name = widths[folders + 1]
        let place = widths[folders + 2] > 0 ? widths[folders + 2] + Self.gap : 0
        var path = widths[1..<(folders + 1)].reduce(name) { $0 + $1 + Self.gap }
        var dropped = 0
        while dropped < folders, path + (dropped > 0 ? widths[0] + Self.gap : 0) + place > room {
            dropped += 1
            path -= widths[dropped] + Self.gap
        }
        let left = room - path - (dropped > 0 ? widths[0] + Self.gap : 0)
        guard left < place else { return (dropped, name, max(0, place - Self.gap)) }
        return (dropped, min(name, name + left), left - Self.gap > 48 ? left - Self.gap : 0)
    }

    private var measured: CGFloat = 0

    private func whole(_ widths: [CGFloat]) -> CGFloat {
        let folders = folderHolders.count
        var parts = Array(widths[1..<(folders + 2)])
        if widths[folders + 2] > 0 { parts.append(widths[folders + 2]) }
        return parts.reduce(0, +) + Self.gap * CGFloat(max(0, parts.count - 1))
    }

    override var intrinsicContentSize: NSSize {
        measured = whole(partWidths())
        return NSSize(width: measured, height: 28)
    }

    override func layout() {
        super.layout()
        let widths = partWidths()
        if whole(widths) != measured { invalidateIntrinsicContentSize() }
        let fit = fit(widths, in: bounds.width + 0.5)
        let h = bounds.height

        var x: CGFloat = 0
        func place(_ view: NSView, width: CGFloat, shown: Bool) {
            let vh = min(h, max(ceil(view.intrinsicContentSize.height), 18))
            view.isHidden = !shown
            if shown {
                let target = view.frame(
                    forAlignmentRect: CGRect(x: x, y: ((h - vh) / 2).rounded(), width: max(0, width), height: vh))
                if view.frame != target { view.frame = target }
                x += width + Self.gap
            }
        }

        place(ellipsisLabel, width: widths[0], shown: fit.dropped > 0)
        for (idx, holder) in folderHolders.enumerated() {
            let at = idx + 1
            let shown = at > fit.dropped
            holder.isHidden = !shown
            if shown {
                let w = widths[at]
                let target = CGRect(x: x, y: 0, width: w, height: h)
                if holder.frame != target { holder.frame = target }
                x += w + Self.gap
            }
        }
        place(nameLabel, width: max(0, fit.name), shown: true)
        place(scopeLabel, width: fit.place, shown: fit.place > 0)
    }
}

// MARK: - The folders

/// The folders with a search over them, which finds files by name and the
/// lines in them.
final class FoldersListView: MacView {
    private var of: FilesOf
    private var files: FilesMirror
    private var device: String
    private var lit: String?
    private var find: DeskOffer?
    private var ground: NSColor
    private let desk: DeskDoing

    private var cursor: String?
    private var lastSearchText: String?

    private let stack = MacVStackView(spacing: 0, alignment: .width)
    private let fieldHolder = MacView()
    private var findField: CoreFindFieldView?
    private var findTriggerButton: MacButton?
    private var findTriggerLabel: MacLabel?

    private let listView = DrawnListView()
    private var problemNoteView: FilesProblemNoteView?
    private let bodyContainer = MacView()

    init(
        of: FilesOf,
        files: FilesMirror,
        device: String,
        lit: String?,
        find: DeskOffer?,
        ground: NSColor = Palette.nsContent,
        desk: DeskDoing
    ) {
        self.of = of
        self.files = files
        self.device = device
        self.lit = lit
        self.find = find
        self.ground = ground
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        fieldHolder.translatesAutoresizingMaskIntoConstraints = false
        bodyContainer.translatesAutoresizingMaskIntoConstraints = false
        bodyContainer.setContentHuggingPriority(.defaultLow, for: .vertical)
        bodyContainer.addPinnedSubview(listView)

        stack.addArrangedSubview(fieldHolder)
        stack.addArrangedSubview(bodyContainer)
        addPinnedSubview(stack)

        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    func update(
        of: FilesOf,
        files: FilesMirror,
        device: String,
        lit: String?,
        find: DeskOffer?,
        ground: NSColor
    ) {
        self.of = of
        self.files = files
        self.device = device
        self.lit = lit
        self.find = find
        self.ground = ground
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    override func updateProperties() {
        super.updateProperties()
        syncAll()
    }

    private var search: FindView? { files.parts.finds.first { $0.at == .in(.tree) } }
    private var repository: Bool { files.parts.folders.first?.repository ?? false }

    private var tree: [DrawnRow] {
        guard let rows = files.rows[.tree] else { return [.note(FilesWords.loading, busy: true)] }
        return FilesRows.tree(rows, on: device)
    }

    private func syncAll() {
        let currentSearch = search
        let searchText = currentSearch?.words.words.text
        if searchText != lastSearchText {
            lastSearchText = searchText
            cursor = nil
        }

        let found = currentSearch.flatMap { $0.words.words.text.isEmpty ? nil : $0.found }
        let rows = found.map { FilesRows.found($0, on: device) } ?? tree

        // Field area
        if let currentSearch {
            findTriggerButton?.isHidden = true
            let prompt = FilesWords.search(repository: repository)
            if let existing = findField {
                existing.update(given: currentSearch.words, prompt: prompt)
                existing.isHidden = false
            } else {
                let field = CoreFindFieldView(
                    field: .findFiles(of, .in(.tree)),
                    given: currentSearch.words,
                    prompt: prompt,
                    hint: "⌘F",
                    desk: desk
                )
                fieldHolder.addPinnedSubview(field, inset: 8)
                findField = field
            }
            findField?.onMove = { [weak self] step in
                guard let self else { return }
                let curSearch = self.search
                let curFound = curSearch.flatMap { $0.words.words.text.isEmpty ? nil : $0.found }
                let curRows = curFound.map { FilesRows.found($0, on: self.device) } ?? self.tree
                self.cursor = curRows.step(from: self.cursor, by: step)
                self.syncAll()
            }
            findField?.onEnter = { [weak self] held in
                guard let self else { return }
                let curSearch = self.search
                let curFound = curSearch.flatMap { $0.words.words.text.isEmpty ? nil : $0.found }
                let curRows = curFound.map { FilesRows.found($0, on: self.device) } ?? self.tree
                let row = curRows.first { $0.id == self.cursor } ?? (curFound != nil ? curRows.first(where: \.stops) : nil)
                if let row { self.press(row, aside: held.contains(.command)) }
            }
            findField?.onEscape = { [weak self] in
                guard let self, let s = self.search else { return }
                self.desk.press(s.close)
            }
            fieldHolder.isHidden = false
        } else if let find, find.shown {
            findField?.isHidden = true
            let prompt = FilesWords.search(repository: repository)
            if let btn = findTriggerButton {
                findTriggerLabel?.stringValue = prompt
                btn.apply(find, desk: desk)
                btn.isHidden = false
            } else {
                let icon = MacIconView(.search, size: 14, tint: Palette.nsTextTertiary)
                let label = MacLabel(prompt, size: .body, color: Palette.nsTextTertiary, lines: 1)
                let spacer = NSView()
                spacer.translatesAutoresizingMaskIntoConstraints = false
                spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
                let hint = MacLabel("⌘F", size: .caption, color: Palette.nsTextTertiary, lines: 1)
                let row = MacHStackView(
                    spacing: 8, alignment: .centerY,
                    insets: NSEdgeInsets(top: 0, left: 10, bottom: 0, right: 10),
                    arrangedSubviews: [icon, label, spacer, hint]
                )
                let btn = MacButton(label: prompt, cornerRadius: Radius.control, content: row)
                btn.normalFill = Palette.nsHover
                btn.constrainSize(height: 30)
                btn.apply(find, desk: desk)
                fieldHolder.addPinnedSubview(btn, inset: 8)
                findTriggerButton = btn
                findTriggerLabel = label
            }
            fieldHolder.isHidden = false
        } else {
            fieldHolder.isHidden = true
        }

        // Body
        if found == nil, let problem = FilesRows.whole(files.rows[.tree] ?? []) {
            listView.isHidden = true
            if let problemNoteView, problemNoteView.problem == problem, problemNoteView.device == device { return }
            problemNoteView?.removeFromSuperview()
            let note = FilesProblemNoteView(problem: problem, device: device, folder: true) { [weak self] in
                guard let self else { return }
                self.desk.press(self.files.parts.refresh.press)
            }
            bodyContainer.addPinnedSubview(note)
            problemNoteView = note
        } else {
            problemNoteView?.removeFromSuperview()
            problemNoteView = nil
            listView.isHidden = false
            listView.show(
                rows,
                lit: lit.map { "e/\($0)" },
                cursor: cursor,
                ground: ground,
                actions: DrawnListActions(
                    press: { [weak self] row, aside in self?.press(row, aside: aside) },
                    menu: { [weak self] row in self?.menu(row) }
                )
            )
        }
    }

    private func press(_ row: DrawnRow, aside: Bool) {
        guard let path = row.target else { return }
        if row.id.hasPrefix("m/"), let search {
            desk.act(.files(of, .find(search.at, .whole(path))))
        } else if row.open != nil {
            desk.act(.files(of, .toggle(path)))
        } else if row.icon == .folder {
            desk.act(.files(of, .folder(path)))
        } else {
            let line = row.shape == .text ? row.number.flatMap { UInt32($0) } : nil
            desk.act(.files(of, .open(link: FileLink(path: path, line: line, lastLine: nil), aside: aside)))
        }
    }

    private func menu(_ row: DrawnRow) -> NSMenu? {
        guard let path = row.target, !row.id.hasPrefix("m/") else { return nil }
        let menu = NSMenu()
        let folder = row.open != nil || row.icon == .folder
        if folder, files.parts.folders.first?.agentsInFolders == true {
            menu.addItem(ActionItem(FilesWords.newAgentHere) { [desk, of] in desk.act(.files(of, .newAgent(path))) })
        }
        if !folder, files.parts.folders.first?.filesAside == true {
            menu.addItem(ActionItem("Open in New Tab") { [desk, of] in
                desk.act(.files(of, .open(link: FileLink(path: path, line: nil, lastLine: nil), aside: true)))
            })
        }
        menu.addItem(ActionItem("Copy Path") {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(path, forType: .string)
        })
        return menu
    }
}

/// The rows a look's folders and its search are drawn in.
enum FilesRows {
    /// Why there is nothing in the tree but the reason.
    static func whole(_ rows: [FolderRow]) -> FilesProblem? {
        guard rows.count == 1, case .problem(let problem) = rows[0].of else { return nil }
        return problem
    }

    static func tree(_ rows: [FolderRow], on device: String, act: String? = nil) -> [DrawnRow] {
        rows.map { row in
            let depth = Int(row.depth)
            var drawn = DrawnRow(
                id: "e/\(row.path)", depth: depth, name: [FoundRun(text: row.name, lit: false)], changed: row.changed,
                dot: row.changedInside, quiet: row.ignored, said: row.path)
            drawn.target = row.path
            switch row.of {
            case .folder(let open):
                drawn.open = open
                drawn.act = act
                if open { drawn.dot = false }
            case .file, .other: break
            case .loading: return .note(FilesWords.loading, id: "n/\(row.path)", depth: depth, busy: true)
            case .empty, .cut, .problem:
                return .note(FilesWords.about(row.of, on: device) ?? "", id: "n/\(row.path)", depth: depth)
            }
            if let changed = row.changed, changed.isCounted {
                drawn.said += ", \(String(localized: "\(changed.added) added")), \(String(localized: "\(changed.removed) removed"))"
            }
            return drawn
        }
    }

    static func found(_ found: FilesFound, on device: String) -> [DrawnRow] {
        var rows: [DrawnRow] = []
        func files(_ title: String, _ files: [FoundFile], key: String, count: String? = nil) {
            guard !files.isEmpty else { return }
            var heading = DrawnRow.heading(title)
            heading.number = count
            rows.append(heading)
            rows += files.map { file in
                var row = DrawnRow(
                    id: "\(key)/\(file.path)", shape: .found, icon: file.folder ? .folder : nil, name: file.name,
                    place: file.place, changed: file.changed, said: file.path)
                row.target = file.path
                return row
            }
        }
        let empty = found.words.isEmpty
        files(
            empty ? FilesWords.changed : FilesWords.files, found.files, key: "f",
            count: empty || found.filesTotal <= UInt32(found.files.count)
                ? nil : FilesWords.count(found.filesTotal, more: found.filesMore))
        files(FilesWords.lately, found.lately, key: "l")
        if !found.text.isEmpty {
            var heading = DrawnRow.heading(FilesWords.inFiles)
            heading.number = FilesWords.count(found.linesTotal, more: found.linesMore)
            rows.append(heading)
            for file in found.text {
                var group = DrawnRow(
                    id: "g/\(file.path)", shape: .group, name: [FoundRun(text: file.name, lit: false)],
                    place: [FoundRun(text: file.place, lit: false)],
                    number: (UInt32(file.lines.count) + file.more).formatted(), said: file.path)
                group.target = file.path
                rows.append(group)
                rows += file.lines.map { line in
                    var row = DrawnRow(
                        id: "t/\(file.path)/\(line.line)", shape: .text, name: line.runs, number: String(line.line),
                        said: line.runs.map(\.text).joined())
                    row.target = file.path
                    return row
                }
                if file.more > 0 {
                    var more = DrawnRow.note(FilesWords.moreFound(file.more), id: "m/\(file.path)", depth: 2)
                    more.target = file.path
                    rows.append(more)
                }
            }
        }
        if let problem = found.problem {
            rows.append(.note(FilesWords.problem(problem, on: device, folder: true)))
        } else if found.searching {
            rows.append(.note(FilesWords.loading, id: "n/searching", busy: true))
        } else if rows.isEmpty, !empty {
            rows.append(.note(FilesWords.nothing))
        }
        return rows
    }
}

/// Why there is nothing to show, where it would have been.
final class FilesProblemNoteView: MacView {
    let problem: FilesProblem
    let device: String

    init(problem: FilesProblem, device: String, folder: Bool, again: @escaping @MainActor () -> Void) {
        self.problem = problem
        self.device = device
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let icon = MacIconView(Self.symbol(problem, folder: folder), size: 22, tint: Palette.nsTextTertiary)
        let title = MacLabel(
            FilesWords.problem(problem, on: device, folder: folder),
            size: .body, color: Palette.nsTextSecondary, lines: 0, lineBreakMode: .byWordWrapping, alignment: .center
        )
        var items: [NSView] = [icon, title]
        if let detail = FilesWords.detail(problem) {
            items.append(
                MacLabel(detail, size: .meta, color: Palette.nsTextTertiary, lines: 0, lineBreakMode: .byWordWrapping, alignment: .center)
            )
        }
        if problem != .offline {
            let btn = MacPillButton("Try Again", style: .quiet, small: true, action: again)
            let holder = NSView()
            holder.translatesAutoresizingMaskIntoConstraints = false
            holder.addPinnedSubview(btn, insets: NSEdgeInsets(top: 4, left: 0, bottom: 0, right: 0))
            items.append(holder)
        }
        let stack = MacVStackView(spacing: 8, alignment: .centerX, arrangedSubviews: items)
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: centerYAnchor),
            stack.leadingAnchor.constraint(greaterThanOrEqualTo: leadingAnchor, constant: 24),
            stack.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -24),
            stack.widthAnchor.constraint(lessThanOrEqualToConstant: 320),
        ])
    }

    private static func symbol(_ problem: FilesProblem, folder: Bool) -> AmuxIcon {
        switch problem {
        case .offline: .offline
        case .notAllowed: .lock
        case .ask: .shieldAlert
        case .gone, .notAFile, .notAFolder: folder ? .folder : .fileQuestion
        case .failed: .circleAlert
        }
    }
}

// MARK: - The file

/// A file as the core read it: code in colour with its lines numbered,
/// prose as the chat draws it, a picture as itself, or why there is none.
private final class FileBodyView: MacView {
    private struct Searched: Equatable {
        let words: String
        let content: ByteKey?
    }

    private var of: FilesOf
    private var file: FileView
    private var device: String
    private var size: CGFloat
    private let desk: DeskDoing
    private let onScope: @MainActor ([String]) -> Void

    private let kept = FileKept()
    private var found: FoundInFile?
    private var at = 0
    private var lastSearched: Searched?
    private var lastShows: FileShows?
    private var searchTask: Task<Void, Never>?

    private let rootStack = MacVStackView(spacing: 0, alignment: .width)
    private var searchBarView: FileSearchBarView?
    private let drawnContainer = MacView()
    private let spinner = NSProgressIndicator()
    private let noteLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 0, lineBreakMode: .byWordWrapping, alignment: .center)
    private var pictureScrollView: NSScrollView?
    private var drawnPicture: ByteKey?
    private var problemNoteView: FilesProblemNoteView?
    private let pickedBar = BottomBarView()
    private let copyButton = MacPillButton(FilesWords.copy, style: .quiet, small: true)
    private let referButton = MacPillButton(FilesWords.addToMessage, style: .prominent, small: true)

    init(
        of: FilesOf,
        file: FileView,
        device: String,
        size: CGFloat,
        desk: DeskDoing,
        onScope: @escaping @MainActor ([String]) -> Void
    ) {
        self.of = of
        self.file = file
        self.device = device
        self.size = size
        self.desk = desk
        self.onScope = onScope
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        drawnContainer.translatesAutoresizingMaskIntoConstraints = false
        drawnContainer.setContentHuggingPriority(.defaultLow, for: .vertical)

        spinner.translatesAutoresizingMaskIntoConstraints = false
        spinner.style = .spinning
        spinner.controlSize = .small
        drawnContainer.addSubview(spinner)
        spinner.center(in: drawnContainer)

        drawnContainer.addSubview(noteLabel)
        NSLayoutConstraint.activate([
            noteLabel.centerXAnchor.constraint(equalTo: drawnContainer.centerXAnchor),
            noteLabel.centerYAnchor.constraint(equalTo: drawnContainer.centerYAnchor),
            noteLabel.leadingAnchor.constraint(greaterThanOrEqualTo: drawnContainer.leadingAnchor, constant: 24),
            noteLabel.trailingAnchor.constraint(lessThanOrEqualTo: drawnContainer.trailingAnchor, constant: -24),
        ])

        pickedBar.setButtons([copyButton, referButton])
        drawnContainer.addSubview(pickedBar)
        NSLayoutConstraint.activate([
            pickedBar.centerXAnchor.constraint(equalTo: drawnContainer.centerXAnchor),
            pickedBar.bottomAnchor.constraint(equalTo: drawnContainer.bottomAnchor, constant: -16),
        ])

        rootStack.addArrangedSubview(drawnContainer)
        addPinnedSubview(rootStack)

        syncAll()
    }

    isolated deinit {
        searchTask?.cancel()
    }

    func update(of: FilesOf, file: FileView, device: String, size: CGFloat) {
        self.of = of
        self.file = file
        self.device = device
        self.size = size
        syncAll()
    }

    private func readKey(_ shows: FileShows) -> ByteKey? {
        switch shows {
        case .lines(let key), .prose(let key): key
        default: nil
        }
    }

    private func syncAll() {
        if lastShows != file.shows {
            lastShows = file.shows
            onScope([])
        }

        // Search bar
        if let search = file.search {
            if let existing = searchBarView {
                existing.update(search: search, found: found, at: at)
                existing.isHidden = false
            } else {
                let bar = FileSearchBarView(of: of, file: file.id, search: search, found: found, at: at, desk: desk) { [weak self] step in
                    self?.stepMatch(by: step)
                }
                rootStack.insertArrangedSubview(bar, at: 0)
                searchBarView = bar
            }
        } else {
            searchBarView?.isHidden = true
        }

        // Trigger async find when search query or file content key changes
        let nextSearched = Searched(words: file.search?.words.words.text ?? "", content: readKey(file.shows))
        if nextSearched != lastSearched {
            lastSearched = nextSearched
            scheduleFind(words: nextSearched.words, key: nextSearched.content)
        }

        syncDrawn()
        syncPicked()
    }

    private func stepMatch(by step: Int) {
        let places = found?.places.count ?? 0
        guard places > 0 else { return }
        at = ((at + step) % places + places) % places
        searchBarView?.update(search: file.search, found: found, at: at)
        if case .lines = file.shows {
            kept.lines.light(file.search == nil ? [] : found?.places ?? [], at: at)
        }
    }

    private func scheduleFind(words: String, key: ByteKey?) {
        searchTask?.cancel()
        guard !words.isEmpty, let key, let text = desk.file(key) else {
            found = nil
            at = 0
            searchBarView?.update(search: file.search, found: nil, at: 0)
            if case .lines = file.shows { kept.lines.light([], at: 0) }
            return
        }
        let finding = text.find
        searchTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(80))
            guard !Task.isCancelled else { return }
            let places = await Task.detached(priority: .userInitiated) { finding(words) }.value
            guard let self, !Task.isCancelled else { return }
            self.found = places
            self.at = 0
            self.searchBarView?.update(search: self.file.search, found: places, at: 0)
            if case .lines = self.file.shows {
                self.kept.lines.light(self.file.search == nil ? [] : places.places, at: 0)
            }
        }
    }

    private func hideAllDrawn() {
        spinner.stopAnimation(nil)
        spinner.isHidden = true
        noteLabel.isHidden = true
        kept.lines.isHidden = true
        kept.prose.isHidden = true
        pictureScrollView?.isHidden = true
        problemNoteView?.isHidden = true
    }

    private func showSpinner() {
        spinner.isHidden = false
        spinner.startAnimation(nil)
    }

    private func syncDrawn() {
        hideAllDrawn()
        switch file.shows {
        case .lines(let key):
            if let content = desk.file(key) {
                let view = kept.lines
                if view.superview !== drawnContainer {
                    view.translatesAutoresizingMaskIntoConstraints = false
                    drawnContainer.addSubview(view, positioned: .below, relativeTo: pickedBar)
                    view.pin(to: drawnContainer)
                }
                view.isHidden = false
                let currentDesk = desk
                let currentOf = of
                let currentFile = file
                view.pick = { line, stretch in
                    currentDesk.act(.files(currentOf, .file(currentFile.id, .pick(line: UInt32(line), stretch: stretch))))
                }
                view.reached = { [weak self] line, into in
                    guard let self else { return }
                    self.kept.paced.run {
                        let now = content.scopes().labels(at: line)
                        self.onScope(now)
                    }
                    self.kept.rest {
                        currentDesk.act(
                            .files(currentOf, .file(currentFile.id, .at(FileAt(row: UInt32(line), below: Int32(into.rounded())))))
                        )
                    }
                }
                view.show(
                    FileLines(
                        text: content.text(),
                        path: file.path,
                        top: file.leftAt.map { (Int($0.row), CGFloat($0.below)) },
                        opensAt: file.opensAt.map { Int($0.first) },
                        picked: file.picked.map { Int($0.first)...Int($0.last) },
                        marks: FileMarks(path: file.path, changed: file.changed, lines: file.marks),
                        size: size,
                        code: content.code
                    )
                )
                view.light(file.search == nil ? [] : found?.places ?? [], at: at)
            } else {
                showSpinner()
            }
        case .prose(let key):
            if let content = desk.file(key) {
                let view = kept.prose
                if view.superview !== drawnContainer {
                    view.translatesAutoresizingMaskIntoConstraints = false
                    drawnContainer.addSubview(view, positioned: .below, relativeTo: pickedBar)
                    view.pin(to: drawnContainer)
                }
                view.isHidden = false
                view.show(content.prose(), size: size, highlighting: .shared) { [desk, of] link in
                    desk.act(.files(of, .open(link: link, aside: false)))
                }
            } else {
                showSpinner()
            }
        case .picture(let content, _):
            if content == drawnPicture {
                pictureScrollView?.isHidden = false
            } else if let bytes = desk.file(content)?.bytes(), let image = NSImage(data: bytes) {
                let scroll: NSScrollView
                if let existing = pictureScrollView {
                    scroll = existing
                } else {
                    scroll = NSScrollView()
                    scroll.translatesAutoresizingMaskIntoConstraints = false
                    scroll.drawsBackground = false
                    scroll.hasVerticalScroller = true
                    scroll.autohidesScrollers = true
                    scroll.scrollerStyle = .overlay
                    scroll.contentView.drawsBackground = false
                    drawnContainer.addSubview(scroll, positioned: .below, relativeTo: pickedBar)
                    scroll.pin(to: drawnContainer)
                    pictureScrollView = scroll
                }
                scroll.documentView = PictureDocumentView(image: image, label: file.name)
                drawnPicture = content
                scroll.isHidden = false
            } else {
                showSpinner()
            }
        case .empty:
            noteLabel.stringValue = String(localized: "This file is empty.")
            noteLabel.isHidden = false
        case .nothing:
            noteLabel.stringValue = String(localized: "There is no preview of this file (\(FilesPaneView.bytes(file.size))).")
            noteLabel.isHidden = false
        case .not(let problem):
            if let problemNoteView, problemNoteView.problem == problem, problemNoteView.device == device {
                problemNoteView.isHidden = false
                return
            }
            problemNoteView?.removeFromSuperview()
            let note = FilesProblemNoteView(problem: problem, device: device, folder: false) { [weak self] in
                guard let self else { return }
                desk.press(file.again)
            }
            drawnContainer.addSubview(note, positioned: .below, relativeTo: pickedBar)
            note.pin(to: drawnContainer)
            problemNoteView = note
        case .reading:
            showSpinner()
        }
    }

    private func syncPicked() {
        if let lines = file.picked, case .lines = file.shows {
            pickedBar.words = FilesWords.lines(Int(lines.first)...Int(lines.last))
            pickedBar.clear = { [desk, offer = file.letGo] in desk.press(offer) }
            copyButton.isHidden = !file.copy.shown
            copyButton.isEnabled = file.copy.ready != nil
            copyButton.toolTip = file.copy.why.map(ChatWords.why)
            copyButton.onClick = { [desk, offer = file.copy] in desk.press(offer) }

            referButton.isHidden = !file.refer.shown
            referButton.isEnabled = file.refer.ready != nil
            referButton.toolTip = file.refer.why.map(ChatWords.why)
            referButton.onClick = { [desk, offer = file.refer] in desk.press(offer) }
            pickedBar.isHidden = false
        } else {
            pickedBar.isHidden = true
        }
    }
}

private final class PictureDocumentView: NSView {
    private let imageView = NSImageView()
    private let imageSize: NSSize

    nonisolated override var isFlipped: Bool { true }

    init(image: NSImage, label: String) {
        self.imageSize = image.size
        super.init(frame: .zero)
        imageView.image = image
        imageView.imageScaling = .scaleProportionallyDown
        imageView.setAccessibilityLabel(label)
        addSubview(imageView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidMoveToSuperview() {
        super.viewDidMoveToSuperview()
        needsLayout = true
    }

    override func layout() {
        super.layout()
        guard let clip = superview else { return }
        let width = clip.bounds.width
        guard width > 0 else { return }
        let pad: CGFloat = 16
        let maxW = max(1, min(imageSize.width, width - pad * 2))
        let scale = imageSize.width > 0 ? maxW / imageSize.width : 1
        let drawH = imageSize.height * scale
        imageView.frame = CGRect(x: ((width - maxW) / 2).rounded(), y: pad, width: maxW, height: drawH)
        let targetH = max(clip.bounds.height, drawH + pad * 2)
        if frame.width != width || frame.height != targetH {
            frame = CGRect(x: 0, y: 0, width: width, height: targetH)
        }
    }
}

/// The search of an open file's text, while the core has it open: its
/// words, which the core keeps, how many places hold them, and the way from
/// one place to the next. Return goes to the next and Shift-Return to the
/// one before; Escape closes it.
private final class FileSearchBarView: MacView {
    private var search: FileSearchView
    private var found: FoundInFile?
    private var at: Int
    private let desk: DeskDoing
    private let onStep: @MainActor (Int) -> Void

    private let findField: CoreFindFieldView
    private let prevButton: MacBarButton
    private let nextButton: MacBarButton
    private let doneButton = MacPillButton("Done", style: .quiet, small: true)
    private let hairline = MacHairlineView(axis: .horizontal)

    init(
        of: FilesOf,
        file: UInt64,
        search: FileSearchView,
        found: FoundInFile?,
        at: Int,
        desk: DeskDoing,
        onStep: @escaping @MainActor (Int) -> Void
    ) {
        self.search = search
        self.found = found
        self.at = at
        self.desk = desk
        self.onStep = onStep

        self.findField = CoreFindFieldView(
            field: .fileSearch(of, file),
            given: search.words,
            prompt: String(localized: "Find in file"),
            hint: Self.count(found, at: at),
            desk: desk
        )
        self.prevButton = MacBarButton(symbol: .chevronUp, help: String(localized: "Previous match"), size: 14)
        self.nextButton = MacBarButton(symbol: .chevronDown, help: String(localized: "Next match"), size: 14)

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        findField.setContentHuggingPriority(.defaultLow, for: .horizontal)
        findField.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        findField.onMove = { [weak self] step in self?.onStep(step) }
        findField.onEnter = { [weak self] held in self?.onStep(held.contains(.shift) ? -1 : 1) }
        findField.onEscape = { [weak self] in
            guard let self else { return }
            self.desk.press(self.search.close)
        }
        prevButton.onClick = { [weak self] in self?.onStep(-1) }
        nextButton.onClick = { [weak self] in self?.onStep(1) }

        let row = MacHStackView(
            spacing: 4, alignment: .centerY,
            insets: NSEdgeInsets(top: 6, left: 8, bottom: 6, right: 8),
            arrangedSubviews: [findField, prevButton, nextButton, doneButton]
        )
        addPinnedSubview(row)
        addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.leadingAnchor.constraint(equalTo: leadingAnchor),
            hairline.trailingAnchor.constraint(equalTo: trailingAnchor),
            hairline.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        sync()
    }

    func update(search: FileSearchView?, found: FoundInFile?, at: Int) {
        if let search { self.search = search }
        self.found = found
        self.at = at
        sync()
    }

    private func sync() {
        let places = found?.places.count ?? 0
        findField.update(given: search.words, hint: Self.count(found, at: at))
        prevButton.isEnabled = places > 0
        nextButton.isEnabled = places > 0
        doneButton.isHidden = !search.close.shown
        doneButton.isEnabled = search.close.ready != nil
        doneButton.onClick = { [desk, offer = search.close] in desk.press(offer) }
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if flags.contains(.command), event.charactersIgnoringModifiers?.lowercased() == "g" {
            let places = found?.places.count ?? 0
            if places > 0 {
                onStep(flags.contains(.shift) ? -1 : 1)
                return true
            }
        }
        return super.performKeyEquivalent(with: event)
    }

    /// "3 of 12", or that nothing holds the words.
    static func count(_ found: FoundInFile?, at: Int) -> String {
        guard let found else { return "" }
        guard found.count > 0 else { return String(localized: "No matches") }
        return String(localized: "\(at + 1) of \(found.count)")
    }
}

/// A file as its reader has it, kept while its tab shows.
@MainActor
final class FileKept {
    private(set) lazy var lines = FileTextView()
    private(set) lazy var prose = FileProseView()
    let paced = Paced()
    private var resting: Task<Void, Never>?

    /// Runs `body` once the reader has stood still a moment.
    func rest(_ body: @escaping @MainActor () -> Void) {
        resting?.cancel()
        resting = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(150))
            guard !Task.isCancelled else { return }
            body()
        }
    }

    isolated deinit { resting?.cancel() }
}

/// A file's lines, numbered, wrapped and coloured.
struct FileLines {
    let text: String
    let path: String
    /// Where the reader left it: the line at the top, and how far below the
    /// top that line begins.
    let top: (line: Int, below: CGFloat)?
    /// The line it was opened for, to have in sight first.
    let opensAt: Int?
    let picked: ClosedRange<Int>?
    let marks: FileMarks?
    let size: CGFloat
    /// Its colours, worked out when first asked for.
    let code: () -> HighlightedCode
}

/// The scrolling text view a file is read in. Its words can be selected
/// across lines, and its numbers pick whole lines.
@MainActor
final class FileTextView: NSScrollView {
    let numbered = NumberedLines()
    let words: NSTextView
    var pick: (_ line: Int, _ extending: Bool) -> Void = { _, _ in }
    /// The line at the top moved, and how far below the top it begins.
    var reached: (_ line: Int, _ below: CGFloat) -> Void = { _, _ in }

    private let held = NSTextStorage()
    private var shown: FileLines?
    private var colours: HighlightedCode?
    private var colouring: Task<Void, Never>?
    /// The line to show once the view has a size, and how far down the page:
    /// the top, unless a link named it, when what leads up to it shows; or
    /// where the reader left it.
    private var going: (line: Int, under: CGFloat, below: CGFloat)?
    private var place: (line: Int, into: CGFloat) = (1, 0)
    /// Where a search of the file found its words, and the place gone to.
    private var lit: [FoundPlace] = []
    private var litAt = 0
    private var width: CGFloat = 0
    private var moving = false

    private static let margin: CGFloat = 8

    init() {
        let container = NSTextContainer(size: NSSize(width: 100, height: CGFloat.greatestFiniteMagnitude))
        container.widthTracksTextView = true
        container.lineFragmentPadding = 0
        numbered.addTextContainer(container)
        held.addLayoutManager(numbered)
        let words = FileWords(frame: .zero, textContainer: container)
        self.words = words
        super.init(frame: .zero)
        words.isEditable = false
        words.isRichText = true
        words.drawsBackground = false
        words.isVerticallyResizable = true
        words.isHorizontallyResizable = false
        words.autoresizingMask = [.width]
        words.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        words.textContainerInset = NSSize(width: 0, height: Self.margin)
        words.setAccessibilityIdentifier("file.lines")
        words.pick = { [weak self] line, extending in self?.pick(line, extending) }
        drawsBackground = false
        hasVerticalScroller = true
        autohidesScrollers = scrollerStyle == .overlay
        documentView = words
        contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(
            self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification, object: contentView)
    }

    /// A scroll bar that takes room stays. The words are only as tall as what
    /// is laid out of them, and a bar that came and went with their height
    /// would change their width, lay them out anew and never settle.
    override var scrollerStyle: NSScroller.Style {
        didSet { autohidesScrollers = scrollerStyle == .overlay }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    isolated deinit {
        colouring?.cancel()
        NotificationCenter.default.removeObserver(self)
    }

    func show(_ lines: FileLines) {
        let before = shown
        shown = lines
        if numbered.picked != lines.picked || numbered.marks != lines.marks {
            numbered.picked = lines.picked
            numbered.marks = lines.marks
            words.needsDisplay = true
        }
        let same = before?.path == lines.path && before?.text == lines.text
        guard !same || before?.size != lines.size else { return }
        if before == nil {
            // A file come back to opens as it was left; a link's lines open
            // a third of the way down.
            going = lines.top.map { ($0.line, 0, $0.below) } ?? lines.opensAt.map { ($0, 1 / 3, 0) } ?? (1, 0, 0)
        } else {
            going = going ?? (place.line, 0, 0)
        }
        if !same { colours = nil }
        draw()
        needsLayout = true
        guard !same else { return }
        colouring?.cancel()
        // After the plain text is drawn: colouring a long file takes a while.
        colouring = Task { @MainActor [weak self] in
            await Task.yield()
            guard let self, !Task.isCancelled else { return }
            colours = lines.code()
            colour()
        }
    }

    private func draw() {
        guard let shown else { return }
        let font = Faces.code(shown.size)
        let dark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        numbered.count(
            shown.text,
            look: NumberedLines.Look(
                font: font, number: Faces.code(shown.size * CodeMetrics.numberScale), ink: Palette.nsTextTertiary,
                picked: Palette.nsAccent, wash: dark ? 0.2 : 0.12, added: Palette.nsAdded, removed: Palette.nsRemoved),
            size: shown.size, compact: false)
        let text = NSMutableAttributedString(
            string: shown.text, attributes: [.font: font, .foregroundColor: Palette.nsText])
        numbered.indent(text)
        held.setAttributedString(text)
        colour()
        paintLit()
    }

    /// Lights the places a search found, the one gone to the most, and
    /// brings that one into sight.
    func light(_ places: [FoundPlace], at: Int) {
        guard places != lit || at != litAt else { return }
        (lit, litAt) = (places, at)
        paintLit()
        guard lit.indices.contains(at), let went = range(of: lit[at]) else { return }
        words.scrollRangeToVisible(went)
        words.showFindIndicator(for: went)
    }

    /// A place found, in the file's text.
    private func range(of place: FoundPlace) -> NSRange? {
        let line = Int(place.line)
        guard numbered.starts.indices.contains(line - 1) else { return nil }
        let start = numbered.starts[line - 1] + Int(place.start)
        let end = numbered.starts[line - 1] + Int(place.end)
        guard end <= held.length, start <= end else { return nil }
        return NSRange(location: start, length: end - start)
    }

    private func paintLit() {
        numbered.removeTemporaryAttribute(.backgroundColor, forCharacterRange: NSRange(location: 0, length: held.length))
        for (index, place) in lit.enumerated() {
            guard let range = range(of: place) else { continue }
            let ink = index == litAt ? NSColor.findHighlightColor : NSColor.findHighlightColor.withAlphaComponent(0.35)
            numbered.addTemporaryAttribute(.backgroundColor, value: ink, forCharacterRange: range)
        }
    }

    private func colour() {
        numbered.colour(colours) { Palette.nsSyntax($0) }
        reach()
    }

    /// Colours the lines on screen, and those a page away.
    private func reach() {
        guard going == nil, let container = words.textContainer, contentView.bounds.height > 0 else { return }
        let top = contentView.bounds.minY - Self.margin
        numbered.colour(from: top, to: top + contentView.bounds.height, in: container)
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        guard shown != nil else { return }
        going = going ?? (place.line, 0, 0)
        draw()
        needsLayout = true
    }

    override func layout() {
        // Rows above the one read wrap anew at another width: it keeps its
        // place, not the page its height.
        if width != contentView.bounds.width || width != bounds.width {
            if width > 0, going == nil { going = (place.line, 0, 0) }
            width = bounds.width
        }
        moving = true
        super.layout()
        moving = false
        guard let going, contentView.bounds.width > 0, contentView.bounds.height > 0 else { return reach() }
        self.going = nil
        let line = min(max(1, going.line), numbered.starts.count)
        // Every line above is laid out to know where this one is.
        numbered.ensureLayout(
            forCharacterRange: NSRange(location: 0, length: min(numbered.starts[line - 1] + 1, held.length)))
        guard let rect = numbered.rect(ofLine: line) else { return }
        let top = line == 1 && going.below == 0
            ? 0 : rect.minY + Self.margin - contentView.bounds.height * going.under - going.below
        // And the page it opens on: the text is only as tall as what is laid
        // out, which would stop the scroll short.
        if let container = words.textContainer {
            numbered.ensureLayout(
                forBoundingRect: NSRect(
                    x: 0, y: max(0, top), width: contentView.bounds.width, height: contentView.bounds.height),
                in: container)
        }
        words.sizeToFit()
        contentView.scroll(
            to: NSPoint(x: 0, y: max(0, min(top, max(0, words.frame.height - contentView.bounds.height)))))
        reflectScrolledClipView(contentView)
        scrolled()
    }

    @objc private func scrolled() {
        // A new width moves the page before it is laid out at it: that is
        // not the reader going anywhere.
        guard !moving, bounds.width == width, going == nil, shown != nil, let container = words.textContainer, contentView.bounds.height > 0,
            let at = numbered.line(atY: max(0, contentView.bounds.minY - Self.margin + 1), in: container)
        else { return }
        place = (at.line, contentView.bounds.minY - at.top)
        reach()
        reached(at.line, at.top + Self.margin - contentView.bounds.minY)
    }
}

/// A file's words: pressing the numbers picks lines, and dragging down them
/// picks more.
private final class FileWords: PreviewlessTextView {
    var pick: (_ line: Int, _ extending: Bool) -> Void = { _, _ in }

    private var numbered: NumberedLines? { layoutManager as? NumberedLines }

    private func line(_ event: NSEvent, anywhere: Bool = false) -> Int? {
        let point = convert(event.locationInWindow, from: nil)
        guard let numbered, let textContainer, anywhere || point.x < numbered.gutter else { return nil }
        return numbered.line(atY: max(0, point.y - textContainerInset.height), in: textContainer)?.line
    }

    override func mouseDown(with event: NSEvent) {
        guard let first = line(event) else { return super.mouseDown(with: event) }
        window?.makeFirstResponder(self)
        setSelectedRange(NSRange(location: selectedRange().location, length: 0))
        pick(first, event.modifierFlags.contains(.shift))
        var reached = first
        while let next = window?.nextEvent(matching: [.leftMouseDragged, .leftMouseUp]), next.type != .leftMouseUp {
            autoscroll(with: next)
            guard let line = line(next, anywhere: true), line != reached else { continue }
            reached = line
            pick(line, true)
        }
    }

    override func mouseMoved(with event: NSEvent) {
        if line(event) == nil { super.mouseMoved(with: event) } else { NSCursor.arrow.set() }
    }

}

// MARK: - Prose

/// Native AppKit host for `MacProseBlockListView` outside the chat feed
/// (a prose file, a plan), handling file/web link opens via `MacFileOpening`.
final class MacProseHostView: NSView, MacFileOpening {
    let prose = MacProseBlockListView()
    var openFile: @MainActor (FileLink) -> Void = { _ in }
    func open(file: FileLink) { openFile(file) }
    func open(web url: URL) { Outside.current.open(url) }
    var previewDevice: String? { nil }
    func openAsPreview(_ url: URL) {}
    nonisolated override var isFlipped: Bool { true }

    override init(frame: NSRect = .zero) {
        super.init(frame: frame)
        addSubview(prose)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func configure(
        markdown: Markdown,
        highlighting: CodeHighlighting = .shared,
        open: @escaping @MainActor (FileLink) -> Void = { _ in }
    ) {
        openFile = open
        prose.configure(blocks: markdown.blocks, streaming: false, quiet: false, highlighting: highlighting)
        needsLayout = true
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        prose.preferredHeight(forWidth: width)
    }

    override func layout() {
        super.layout()
        prose.frame = bounds
        prose.needsLayout = true
    }
}

/// A prose file, set as the chat sets an agent's, larger and smaller with
/// the person's code.
@MainActor
final class FileProseView: NSScrollView {
    private let host = MacProseHostView()
    private let page = FlippedView()
    private var shown: Markdown?

    init() {
        super.init(frame: .zero)
        drawsBackground = false
        hasVerticalScroller = true
        autohidesScrollers = true
        minMagnification = 0.4
        maxMagnification = 3
        page.addSubview(host)
        documentView = page
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    private final class FlippedView: NSView {
        nonisolated override var isFlipped: Bool { true }
    }

    func show(
        _ markdown: Markdown, size: CGFloat, highlighting: CodeHighlighting,
        open: @escaping @MainActor (FileLink) -> Void
    ) {
        host.openFile = open
        let scale = size / CodeSize.usual
        if magnification != scale {
            let held = contentView.bounds.minY / max(1, page.frame.height)
            magnification = scale
            needsLayout = true
            layoutSubtreeIfNeeded()
            contentView.scroll(to: NSPoint(x: 0, y: held * page.frame.height))
        }
        guard shown != markdown else { return }
        shown = markdown
        host.prose.configure(blocks: markdown.blocks, streaming: false, quiet: false, highlighting: highlighting)
        needsLayout = true
    }

    /// The widest line that still reads comfortably, as the chat's is.
    private static let widest = Metrics.reading

    override func layout() {
        super.layout()
        let width = contentView.bounds.width
        guard width > 0 else { return }
        let column = max(80, min(Self.widest, width - 40))
        let height = host.prose.preferredHeight(forWidth: column)
        host.frame = CGRect(x: max(20, (width - column) / 2), y: 18, width: column, height: height)
        page.setFrameSize(NSSize(width: width, height: height + 48))
        host.needsLayout = true
    }
}
