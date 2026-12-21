import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// Where a new agent runs, its device and its folder picked together, as
/// the core's chooser has them: the places down the left (every device,
/// then each) and the folders beside them. One field finds a folder by its
/// name, or completes a path as it is typed; Browse walks from home.
///
/// The panel keeps one size whatever it lists, as the model picker does.
/// The keys do what the pointer does: the arrows move what Return takes,
/// Return takes it, Tab looks in it, and with nothing typed so does the
/// right arrow, the left one going back up.
@MainActor
final class PlacePickerView: MacView, FieldFocusDelegate {
    static let height: CGFloat = 400
    static let deviceWidth: CGFloat = 158
    static let folderWidth: CGFloat = 402
    private static let browseId = "browse"

    private let desk: DeskDoing
    private var folders: FoldersView
    private var profile: ByteKey
    private var rev: UInt64?
    private var lastGivenText = ""
    private var lastLitId: String?
    private var focusedOnce = false
    private weak var registeredKeys: FocusFollower<KeysTarget>?

    private let searchField = MacTextField()
    private let deviceScroll = PlaceScrollView()
    private let deviceStack = MacVStackView(
        spacing: 1,
        alignment: .width,
        insets: NSEdgeInsets(top: 6, left: 6, bottom: 6, right: 6)
    )
    private let deviceDivider = MacHairlineView(axis: .vertical)

    private let folderColumn = MacView()
    private let folderScroll = PlaceScrollView()
    private let folderStack = MacVStackView(
        spacing: 1,
        alignment: .width,
        insets: NSEdgeInsets(top: 6, left: 6, bottom: 6, right: 6)
    )
    private var rowViewsById: [String: NSView] = [:]

    private let takeBar = MacView()
    private let takeButton = MacPillButton("", style: .prominent, small: true)

    private var totalWidthConstraint: NSLayoutConstraint!

    init(folders: FoldersView, profile: ByteKey, desk: DeskDoing) {
        self.folders = folders
        self.profile = profile
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        buildLayout()
        update(folders: folders, profile: profile)
    }

    isolated deinit {
        registeredKeys?.unmount(.field(.newAgentFolder(profile)))
    }

    private var hasDeviceColumn: Bool { folders.places.count > 1 }
    private var totalWidth: CGFloat {
        (hasDeviceColumn ? Self.deviceWidth + 1 : 0) + Self.folderWidth
    }

    override var intrinsicContentSize: NSSize {
        NSSize(width: totalWidth, height: Self.height)
    }

    private func buildLayout() {
        heightAnchor.constraint(equalToConstant: Self.height).isActive = true
        totalWidthConstraint = widthAnchor.constraint(equalToConstant: totalWidth)
        totalWidthConstraint.isActive = true

        // Top search bar
        let searchIcon = MacIconView(.search, size: 15, tint: Palette.nsTextSecondary)
        searchField.translatesAutoresizingMaskIntoConstraints = false
        searchField.isBordered = false
        searchField.drawsBackground = false
        searchField.focusRingType = .none
        searchField.font = Faces.ui(.body)
        searchField.textColor = Palette.nsText
        searchField.cell?.usesSingleLineMode = true
        searchField.cell?.isScrollable = true
        searchField.delegate = self
        searchField.setContentHuggingPriority(.defaultLow, for: .horizontal)
        searchField.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let fieldRow = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 14, bottom: 0, right: 14),
            arrangedSubviews: [searchIcon, searchField]
        )
        fieldRow.constrainSize(height: 42)

        let topRule = MacHairlineView(axis: .horizontal)

        // Device column
        deviceScroll.setContent(deviceStack)
        deviceScroll.constrainSize(width: Self.deviceWidth)

        // Folder column + optional take bar
        folderColumn.translatesAutoresizingMaskIntoConstraints = false
        folderColumn.constrainSize(width: Self.folderWidth)
        folderScroll.setContent(folderStack)

        takeBar.translatesAutoresizingMaskIntoConstraints = false
        takeBar.constrainSize(height: 45)
        let takeRule = MacHairlineView(axis: .horizontal)
        takeButton.onClick = { [weak self] in
            guard let self, let take = self.folders.take else { return }
            self.desk.press(take.take)
        }
        takeBar.addSubview(takeRule)
        takeBar.addSubview(takeButton)
        NSLayoutConstraint.activate([
            takeRule.topAnchor.constraint(equalTo: takeBar.topAnchor),
            takeRule.leadingAnchor.constraint(equalTo: takeBar.leadingAnchor),
            takeRule.trailingAnchor.constraint(equalTo: takeBar.trailingAnchor),
            takeButton.trailingAnchor.constraint(equalTo: takeBar.trailingAnchor, constant: -10),
            takeButton.centerYAnchor.constraint(equalTo: takeBar.centerYAnchor, constant: 0.5),
        ])

        let folderColStack = MacVStackView(spacing: 0, alignment: .width, arrangedSubviews: [folderScroll, takeBar])
        folderColumn.addPinnedSubview(folderColStack)

        let columnsRow = MacHStackView(
            spacing: 0,
            alignment: .top,
            arrangedSubviews: [deviceScroll, deviceDivider, folderColumn]
        )
        deviceScroll.heightAnchor.constraint(equalTo: columnsRow.heightAnchor).isActive = true
        deviceDivider.heightAnchor.constraint(equalTo: columnsRow.heightAnchor).isActive = true
        folderColumn.heightAnchor.constraint(equalTo: columnsRow.heightAnchor).isActive = true

        let root = MacVStackView(spacing: 0, alignment: .width, arrangedSubviews: [fieldRow, topRule, columnsRow])
        addPinnedSubview(root)
    }

    func update(folders: FoldersView, profile: ByteKey) {
        if profile != self.profile {
            registeredKeys?.unmount(.field(.newAgentFolder(self.profile)))
            self.profile = profile
            if window != nil { mountKeys() }
        }
        self.folders = folders

        let nextWidth = totalWidth
        if abs(totalWidthConstraint.constant - nextWidth) > 0.5 {
            totalWidthConstraint.constant = nextWidth
            invalidateIntrinsicContentSize()
        }

        searchField.placeholderString = folders.places.count > 1
            ? "Search every device, or type a path"
            : "Search folders, or type a path"
        syncWordsField(folders.words)

        deviceScroll.isHidden = !hasDeviceColumn
        deviceDivider.isHidden = !hasDeviceColumn
        if hasDeviceColumn, folders.places != lastPlaces {
            lastPlaces = folders.places
            rebuildDevices()
        }

        if let last = lastRenderedFolders, sameFolderStructure(last, folders) {
            updateFolderLitStates()
        } else {
            lastRenderedFolders = folders
            rebuildFolders()
        }
        updateTakeBar()
        scrollToLitIfNeeded()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            mountKeys()
            if !focusedOnce {
                focusedOnce = true
                DispatchQueue.main.async { [weak self] in
                    guard let self, let window = self.window else { return }
                    window.makeFirstResponder(self.searchField)
                }
            }
        } else {
            registeredKeys?.unmount(.field(.newAgentFolder(profile)))
            registeredKeys = nil
            focusedOnce = false
        }
    }

    private func mountKeys() {
        let keys = MacEnvironment.current.keys
        registeredKeys = keys
        let target: KeysTarget = .field(.newAgentFolder(profile))
        keys?.mount(target) { [weak self] in
            guard let self, let window = self.window else { return false }
            return window.makeFirstResponder(self.searchField)
        }
    }

    private func act(_ act: FoldersAct) {
        desk.act(.newAgent(profile, .folders(act)))
    }

    private var shown: FolderPlace? { folders.places.first(where: \.shown) }
    private var typed: Bool { !folders.words.words.text.isEmpty }

    private var litId: String? {
        if folders.browseLit { return Self.browseId }
        return folders.groups.lazy.flatMap(\.rows).first(where: \.lit).map { FolderRowView.id($0) }
    }

    private func syncWordsField(_ given: Given) {
        lastGivenText = given.words.text
        guard given.rev != rev else { return }
        rev = given.rev
        if searchField.stringValue != given.words.text {
            searchField.stringValue = given.words.text
        }
    }

    private var lastPlaces: [FolderPlace]?
    private var lastRenderedFolders: FoldersView?

    private func sameFolderStructure(_ a: FoldersView, _ b: FoldersView) -> Bool {
        guard a.inside == b.inside,
              a.up == b.up,
              a.browse == b.browse,
              a.problem == b.problem,
              a.askAgain == b.askAgain,
              a.missing == b.missing,
              a.loading == b.loading,
              a.words.words.text.isEmpty == b.words.words.text.isEmpty,
              a.places.first(where: \.shown)?.name == b.places.first(where: \.shown)?.name,
              a.groups.count == b.groups.count
        else { return false }
        for (ga, gb) in zip(a.groups, b.groups) {
            guard ga.of == gb.of, ga.rows.count == gb.rows.count else { return false }
            for (ra, rb) in zip(ga.rows, gb.rows) {
                guard ra.device == rb.device,
                      ra.folder == rb.folder,
                      ra.chosen == rb.chosen,
                      ra.press == rb.press,
                      ra.lookIn == rb.lookIn,
                      ra.keep == rb.keep,
                      ra.letGo == rb.letGo,
                      ra.remove == rb.remove
                else { return false }
            }
        }
        return true
    }

    private func updateFolderLitStates() {
        let lit = litId
        for (id, view) in rowViewsById {
            let isLit = (id == lit)
            if let folderRow = view as? FolderRowView {
                folderRow.setLit(isLit)
            } else if let browseRow = view as? BrowseRowView {
                browseRow.setLit(isLit)
            }
        }
    }

    private func rebuildDevices() {
        for subview in deviceStack.arrangedSubviews {
            deviceStack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
        for (index, place) in folders.places.enumerated() {
            let row = DeviceRowView(
                symbol: symbol(place),
                name: place.name,
                shown: place.shown,
                online: place.reachable,
                count: place.found.map(Int.init)
            ) { [weak self] in
                self?.desk.press(place.show)
            }
            row.isEnabled = place.show.ready != nil || place.shown
            deviceStack.addArrangedSubview(row)

            if place.device == nil, index == 0 {
                let sepHolder = NSView()
                sepHolder.translatesAutoresizingMaskIntoConstraints = false
                let hairline = MacHairlineView(axis: .horizontal)
                sepHolder.addSubview(hairline)
                NSLayoutConstraint.activate([
                    hairline.topAnchor.constraint(equalTo: sepHolder.topAnchor, constant: 6),
                    hairline.bottomAnchor.constraint(equalTo: sepHolder.bottomAnchor, constant: -6),
                    hairline.leadingAnchor.constraint(equalTo: sepHolder.leadingAnchor, constant: 8),
                    hairline.trailingAnchor.constraint(equalTo: sepHolder.trailingAnchor, constant: -8),
                ])
                deviceStack.addArrangedSubview(sepHolder)
            }
        }
    }

    private func rebuildFolders() {
        for subview in folderStack.arrangedSubviews {
            folderStack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
        rowViewsById.removeAll()

        if let inside = folders.inside, folders.up.shown {
            let upRow = UpRowView(path: inside.name) { [weak self] in
                guard let self else { return }
                self.desk.press(self.folders.up)
            }
            folderStack.addArrangedSubview(upRow)
        }

        let groups = folders.groups
        let walking = groups.contains { $0.of == .inside }
        for (index, group) in groups.enumerated() {
            if let title = title(group) {
                let heading = MacSectionTitle(title, first: index == 0)
                let holder = NSView()
                holder.translatesAutoresizingMaskIntoConstraints = false
                holder.addPinnedSubview(heading, insets: NSEdgeInsets(top: 0, left: 2, bottom: 0, right: 0))
                folderStack.addArrangedSubview(holder)
            }
            for row in group.rows {
                let rowView = FolderRowView(
                    row: row,
                    device: group.of == .latelyEverywhere ? place(row.device)?.name : nil,
                    deviceMark: Self.symbol(place(row.device)?.platform),
                    placed: group.of != .inside && !walking,
                    desk: desk
                )
                rowViewsById[FolderRowView.id(row)] = rowView
                folderStack.addArrangedSubview(rowView)
            }
        }

        if folders.browse.shown {
            let browse = BrowseRowView(name: shown?.name ?? "this device", lit: folders.browseLit) { [weak self] in
                guard let self else { return }
                self.desk.press(self.folders.browse)
            }
            rowViewsById[Self.browseId] = browse
            folderStack.addArrangedSubview(browse)
        }

        addStatusMessages()
    }

    private func addStatusMessages() {
        let device = shown?.name ?? "the device"
        if let problem = folders.problem {
            folderStack.addArrangedSubview(makeMessage(FilesWords.problem(problem, on: device, folder: true)))
            if folders.askAgain.shown {
                let retry = MacPillButton("Try Again", style: .quiet, small: true) { [weak self] in
                    guard let self else { return }
                    self.desk.press(self.folders.askAgain)
                }
                retry.isEnabled = folders.askAgain.ready != nil
                retry.toolTip = folders.askAgain.why.map(ChatWords.why)
                let holder = NSView()
                holder.translatesAutoresizingMaskIntoConstraints = false
                holder.addSubview(retry)
                NSLayoutConstraint.activate([
                    retry.topAnchor.constraint(equalTo: holder.topAnchor),
                    retry.leadingAnchor.constraint(equalTo: holder.leadingAnchor, constant: 8),
                    retry.bottomAnchor.constraint(equalTo: holder.bottomAnchor),
                ])
                folderStack.addArrangedSubview(holder)
            }
        } else if let missing = folders.missing {
            folderStack.addArrangedSubview(makeMessage(FolderWords.missing(missing, on: device)))
        } else if folders.groups.allSatisfy(\.rows.isEmpty) {
            if folders.loading {
                folderStack.addArrangedSubview(makeMessage(FilesWords.loading))
            } else if folders.inside != nil {
                folderStack.addArrangedSubview(makeMessage(FolderWords.noFolders))
            } else if typed {
                folderStack.addArrangedSubview(makeMessage(FolderWords.unmatched))
            }
        }
    }

    private func makeMessage(_ text: String) -> NSView {
        let label = MacLabel(text, size: .meta, color: Palette.nsTextSecondary, lines: 0)
        let holder = NSView()
        holder.translatesAutoresizingMaskIntoConstraints = false
        holder.addPinnedSubview(label, inset: 8)
        return holder
    }

    private func updateTakeBar() {
        if let take = folders.take {
            takeBar.isHidden = false
            let name = take.folder.plainName == "~" ? FolderWords.home : take.folder.plainName
            takeButton.title = FilesWords.use(name)
            takeButton.isHidden = !take.take.shown
            takeButton.isEnabled = take.take.ready != nil
            takeButton.toolTip = take.take.why.map(ChatWords.why)
        } else {
            takeBar.isHidden = true
        }
    }

    private func scrollToLitIfNeeded() {
        let now = litId
        guard now != lastLitId else { return }
        lastLitId = now
        guard let now, let target = rowViewsById[now] else { return }
        folderStack.layoutSubtreeIfNeeded()
        folderScroll.documentView?.scrollToVisible(target.frame.insetBy(dx: 0, dy: -4))
    }

    private func symbol(_ place: FolderPlace) -> AmuxIcon {
        guard place.device != nil else { return typed ? .devices : .clock }
        return Self.symbol(place.platform)
    }

    static func symbol(_ platform: Platform?) -> AmuxIcon {
        switch platform {
        case .ios?, .android?: .phone
        case .linux?, .windows?: .server
        default: .laptop
        }
    }

    private func title(_ group: FolderGroup) -> String? {
        switch group.of {
        case .latelyEverywhere: "Recent on all devices"
        case .kept: FolderWords.repositories
        case .lately: FolderWords.recent
        case .found(let device): folders.places.first(where: { $0.device == device })?.name
        case .inside: nil
        }
    }

    private func place(_ key: ByteKey) -> FolderPlace? {
        folders.places.first(where: { $0.device == key })
    }

    // MARK: - NSTextFieldDelegate

    func fieldTookFocus() {
        (registeredKeys ?? MacEnvironment.current.keys)?.took(.field(.newAgentFolder(profile)))
    }

    func controlTextDidEndEditing(_ obj: Notification) {
        (registeredKeys ?? MacEnvironment.current.keys)?.lost(.field(.newAgentFolder(profile)))
    }

    func controlTextDidChange(_ obj: Notification) {
        guard let rev else { return }
        let now = searchField.stringValue
        guard now != lastGivenText else { return }
        lastGivenText = now
        desk.act(fieldTyped(field: .newAgentFolder(profile), words: AmuxAppCore.Words(text: now, files: []), rev: rev))
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        switch commandSelector {
        case #selector(NSResponder.moveDown(_:)):
            act(.move(1))
            return true
        case #selector(NSResponder.moveUp(_:)):
            act(.move(-1))
            return true
        case #selector(NSResponder.insertNewline(_:)):
            desk.press(folders.enter)
            return true
        case #selector(NSResponder.cancelOperation(_:)):
            desk.press(folders.close)
            return true
        case #selector(NSResponder.insertTab(_:)):
            guard folders.lookIn.ready != nil else { return false }
            desk.press(folders.lookIn)
            return true
        case #selector(NSResponder.moveRight(_:)):
            guard !typed, folders.lookIn.ready != nil else { return false }
            desk.press(folders.lookIn)
            return true
        case #selector(NSResponder.moveLeft(_:)):
            guard !typed, folders.up.ready != nil else { return false }
            desk.press(folders.up)
            return true
        default:
            return false
        }
    }

    /// Formats a matched name with lit runs in semibold accent colour.
    static func litAttributedString(
        _ runs: [FoundRun],
        font: NSFont = Faces.ui(.body),
        litFont: NSFont = Faces.ui(.body, weight: .semibold),
        baseColor: NSColor = Palette.nsText
    ) -> NSAttributedString {
        let out = NSMutableAttributedString()
        for run in runs {
            let attrs: [NSAttributedString.Key: Any] = run.lit
                ? [.font: litFont, .foregroundColor: Palette.nsAccent]
                : [.font: font, .foregroundColor: baseColor]
            out.append(NSAttributedString(string: run.text, attributes: attrs))
        }
        return out
    }
}

private final class PlaceScrollView: NSScrollView {
    private let doc = MacView()

    override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        translatesAutoresizingMaskIntoConstraints = false
        drawsBackground = false
        borderType = .noBorder
        hasVerticalScroller = true
        autohidesScrollers = true
        scrollerStyle = .overlay
        doc.translatesAutoresizingMaskIntoConstraints = false
        documentView = doc
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    func setContent(_ view: NSView) {
        for existing in doc.subviews { existing.removeFromSuperview() }
        doc.addPinnedSubview(view)
        NSLayoutConstraint.activate([
            doc.widthAnchor.constraint(equalTo: contentView.widthAnchor),
        ])
    }
}

private final class DeviceRowView: MacView {
    private let button: MacButton

    var isEnabled: Bool {
        get { button.isEnabled }
        set { button.isEnabled = newValue }
    }

    init(
        symbol: AmuxIcon,
        name: String,
        shown: Bool,
        online: Bool,
        count: Int?,
        open: @escaping @MainActor () -> Void
    ) {
        let icon = MacIconView(symbol, size: 15, tint: Palette.nsTextSecondary)
        let nameLabel = MacLabel(name, size: .body, color: Palette.nsText, lines: 1)
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        var items: [NSView] = [icon, nameLabel, spacer]
        if let count {
            items.append(MacLabel("\(count)", size: .meta, digits: true, color: Palette.nsTextTertiary, lines: 1))
        } else if !online {
            items.append(MacIconView(.offline, size: 13, tint: Palette.nsTextTertiary))
        }

        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8),
            arrangedSubviews: items
        )
        row.alphaValue = (online && count != 0) ? 1 : 0.5

        self.button = MacButton(label: name, cornerRadius: Radius.control, content: row)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(height: FolderRowView.height)

        button.normalFill = shown ? Palette.nsText.withAlphaComponent(0.09) : nil
        button.onClick = open
        button.setAccessibilitySelected(shown)
        addPinnedSubview(button)
    }
}

private final class UpRowView: MacView {
    init(path: String, up: @escaping @MainActor () -> Void) {
        let iconBox = NSView()
        iconBox.translatesAutoresizingMaskIntoConstraints = false
        iconBox.constrainSize(width: 16, height: 16)
        let chevron = MacIconView(.chevronLeft, size: 14, tint: Palette.nsTextSecondary)
        iconBox.addSubview(chevron)
        chevron.center(in: iconBox)

        let pathLabel = MacLabel(
            path,
            size: .body,
            color: Palette.nsTextSecondary,
            lines: 1,
            lineBreakMode: .byTruncatingHead
        )
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8),
            arrangedSubviews: [iconBox, pathLabel, spacer]
        )
        let button = MacButton(label: "Back from \(path)", help: "Back", cornerRadius: Radius.control, content: row)
        button.onClick = up
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(height: FolderRowView.height)
        addPinnedSubview(button)
    }
}

private final class BrowseRowView: MacView {
    init(name: String, lit: Bool, browse: @escaping @MainActor () -> Void) {
        let iconBox = NSView()
        iconBox.translatesAutoresizingMaskIntoConstraints = false
        iconBox.constrainSize(width: 16, height: 16)
        let icon = MacIconView(.folder, size: 14, tint: Palette.nsTextSecondary)
        iconBox.addSubview(icon)
        icon.center(in: iconBox)

        let label = MacLabel(FilesWords.browse(name), size: .body, color: Palette.nsText, lines: 1)
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8),
            arrangedSubviews: [iconBox, label, spacer]
        )
        let button = MacButton(label: FilesWords.browse(name), cornerRadius: Radius.control, content: row)
        button.isActive = lit
        button.onClick = browse
        self.button = button
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(height: FolderRowView.height)
        addPinnedSubview(button)
    }

    private let button: MacButton

    func setLit(_ lit: Bool) {
        button.isActive = lit
    }
}

/// One folder: a click takes a repository or a folder used before, and
/// looks in any other. Its arrow looks in the first kind too.
private final class FolderRowView: MacView {
    static let height: CGFloat = 30

    private let row: PlaceRow
    private let desk: DeskDoing
    private let button: MacButton
    private var lookInButton: MacBarButton?
    private var isHovered = false
    private var isLit: Bool

    func setLit(_ lit: Bool) {
        guard isLit != lit else { return }
        isLit = lit
        button.isActive = lit
        syncLookInVisibility()
    }

    static func id(_ row: PlaceRow) -> String { "\(row.device.hashValue)/\(row.folder.path)" }

    init(
        row: PlaceRow,
        device: String?,
        deviceMark: AmuxIcon,
        placed: Bool,
        desk: DeskDoing
    ) {
        self.row = row
        self.desk = desk
        self.isLit = row.lit
        let folder = row.folder
        let online = row.press.ready != nil

        let leadingMark: NSView
        if let repository = folder.mark {
            leadingMark = RepositoryTileView(repository: repository, size: 16)
        } else {
            let box = NSView()
            box.translatesAutoresizingMaskIntoConstraints = false
            box.constrainSize(width: 16, height: 16)
            let icon = MacIconView(.folder, size: 13, tint: Palette.nsTextTertiary)
            box.addSubview(icon)
            icon.center(in: box)
            leadingMark = box
        }

        let nameLabel = MacLabel("", size: .body, color: Palette.nsText, lines: 1)
        nameLabel.attributedStringValue = PlacePickerView.litAttributedString(folder.name)
        nameLabel.setContentCompressionResistancePriority(.defaultHigh, for: .horizontal)

        var items: [NSView] = [leadingMark, nameLabel]

        if placed {
            let pathLabel = MacLabel(
                folder.shown,
                size: .meta,
                color: Palette.nsTextTertiary,
                lines: 1,
                lineBreakMode: .byTruncatingHead
            )
            pathLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            items.append(pathLabel)
        }

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.constrainMinSize(width: 6)
        items.append(spacer)

        if let device {
            let devIcon = MacIconView(deviceMark, size: 13, tint: Palette.nsTextSecondary)
            let devName = MacLabel(device, size: .meta, color: Palette.nsTextSecondary, lines: 1)
            let devStack = MacHStackView(spacing: 5, alignment: .centerY, arrangedSubviews: [devIcon, devName])
            devStack.setContentCompressionResistancePriority(.required, for: .horizontal)
            items.append(devStack)
        }

        if row.chosen {
            items.append(MacIconView(.check, size: 13, tint: Palette.nsTextSecondary))
        }

        let trailingPad = NSView()
        trailingPad.translatesAutoresizingMaskIntoConstraints = false
        trailingPad.constrainSize(width: 20, height: 1)
        items.append(trailingPad)

        let stack = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 4),
            arrangedSubviews: items
        )
        self.button = MacButton(label: folder.plainName, help: folder.shown, cornerRadius: Radius.control, content: stack)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(height: Self.height)

        button.disabledAlpha = 0.5
        button.isEnabled = online
        button.isActive = row.lit
        button.setAccessibilitySelected(row.chosen)
        button.onClick = { [desk] in desk.press(row.press) }
        button.onHoverChanged = { [weak self] hovering in
            guard let self else { return }
            self.isHovered = hovering
            self.syncLookInVisibility()
        }
        addPinnedSubview(button)

        if !folder.takes {
            let chevronBox = NSView()
            chevronBox.translatesAutoresizingMaskIntoConstraints = false
            chevronBox.constrainSize(width: 24, height: Self.height)
            let chevron = MacIconView(.chevronRight, size: 12, tint: Palette.nsTextTertiary)
            chevronBox.addSubview(chevron)
            chevron.center(in: chevronBox)
            addSubview(chevronBox)
            NSLayoutConstraint.activate([
                chevronBox.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -4),
                chevronBox.centerYAnchor.constraint(equalTo: centerYAnchor),
            ])
        } else if row.lookIn.ready != nil {
            let lookBtn = MacBarButton(symbol: .chevronRight, help: "Look in \(folder.plainName)", size: 12) { [desk] in
                desk.press(row.lookIn)
            }
            lookInButton = lookBtn
            addSubview(lookBtn)
            NSLayoutConstraint.activate([
                lookBtn.trailingAnchor.constraint(equalTo: trailingAnchor),
                lookBtn.centerYAnchor.constraint(equalTo: centerYAnchor),
            ])
            syncLookInVisibility()
        }
    }

    private func syncLookInVisibility() {
        lookInButton?.isHidden = !(isHovered || isLit)
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let menu = NSMenu()
        if let keep = desk.menuItem("Keep in Repositories", offer: row.keep) {
            menu.addItem(keep)
        }
        if let letGo = desk.menuItem("Remove from Repositories", offer: row.letGo) {
            menu.addItem(letGo)
        }
        if let remove = desk.menuItem("Remove from Recent", offer: row.remove) {
            menu.addItem(remove)
        }
        return menu.items.isEmpty ? nil : menu
    }
}
