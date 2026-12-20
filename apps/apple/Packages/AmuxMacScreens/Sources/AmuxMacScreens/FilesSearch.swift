import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// Finding a file of the open agent's without leaving its chat, while the
/// core has that search open: a field over the window and what it finds
/// under it. With nothing typed it lists what the agent changed and what
/// was opened lately. A click outside it, or Escape, closes it.
public final class FilesSearchView: MacView, NSTextFieldDelegate {
    private var of: FilesOf
    private var find: FindView
    private var device: String
    private let desk: DeskDoing

    private var rev: UInt64?
    private var lastGivenText = ""
    private var cursor: String?
    private var currentRows: [DrawnRow] = []
    private weak var registeredKeys: FocusFollower<KeysTarget>?
    private var registeredTarget: KeysTarget?

    private let shadowBox = MacView()
    private let panelSurface = MacSurfaceView(
        fill: Palette.nsCard, border: Palette.nsLine, borderWidth: 1, cornerRadius: Radius.panel, clipsToBounds: true
    )
    private let panelStack = MacVStackView(spacing: 0, alignment: .width)
    let textField = NSTextField()
    private let deviceLabel = MacLabel("", size: .meta, color: Palette.nsTextTertiary, lines: 1)
    private let divider = MacHairlineView(axis: .horizontal)
    private let listView = DrawnListView()
    private var listHeightConstraint: NSLayoutConstraint?

    public init(of: FilesOf, find: FindView, device: String, desk: DeskDoing) {
        self.of = of
        self.find = find
        self.device = device
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setupViews()
        syncAll()
    }

    public func update(of: FilesOf, find: FindView, device: String) {
        let targetChanged = self.of != of || self.find.at != find.at
        self.of = of
        self.find = find
        self.device = device
        if targetChanged { remountKeys() }
        syncAll()
    }

    private var fieldId: FieldId { .findFiles(of, find.at) }

    private func setupViews() {
        shadowBox.translatesAutoresizingMaskIntoConstraints = false
        shadowBox.layer?.cornerRadius = Radius.panel
        shadowBox.layer?.cornerCurve = .continuous
        Elevation.floating.apply(to: shadowBox.layer)

        let iconView = MacIconView(.search, size: 16, tint: Palette.nsTextTertiary)

        textField.translatesAutoresizingMaskIntoConstraints = false
        textField.isBordered = false
        textField.drawsBackground = false
        textField.focusRingType = .none
        textField.font = Faces.ui(.proseHeading3)
        textField.textColor = Palette.nsText
        textField.placeholderString = FilesWords.search
        textField.cell?.usesSingleLineMode = true
        textField.cell?.isScrollable = true
        textField.delegate = self
        textField.setContentHuggingPriority(.defaultLow, for: .horizontal)
        textField.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        deviceLabel.setContentHuggingPriority(.required, for: .horizontal)
        deviceLabel.setContentCompressionResistancePriority(.required, for: .horizontal)

        let headerRow = MacHStackView(
            spacing: 10, alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 14, bottom: 0, right: 14),
            arrangedSubviews: [iconView, textField, deviceLabel]
        )
        headerRow.constrainSize(height: 46)

        let lh = listView.heightAnchor.constraint(equalToConstant: 0)
        lh.isActive = true
        listHeightConstraint = lh

        panelStack.addArrangedSubview(headerRow)
        panelStack.addArrangedSubview(divider)
        panelStack.addArrangedSubview(listView)

        panelSurface.addPinnedSubview(panelStack)
        shadowBox.addPinnedSubview(panelSurface)
        addSubview(shadowBox)

        NSLayoutConstraint.activate([
            shadowBox.topAnchor.constraint(equalTo: topAnchor, constant: 96),
            shadowBox.centerXAnchor.constraint(equalTo: centerXAnchor),
            shadowBox.widthAnchor.constraint(equalToConstant: 560),
        ])
    }

    override public func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            remountKeys()
        } else {
            unmountKeys()
        }
    }

    private func remountKeys() {
        unmountKeys()
        guard window != nil else { return }
        let target = KeysTarget.field(fieldId)
        let keys = MacEnvironment.current.keys
        registeredKeys = keys
        registeredTarget = target
        keys?.mount(target) { [weak self] in
            guard let self, let window = self.window else { return false }
            return window.makeFirstResponder(self.textField)
        }
    }

    private func unmountKeys() {
        if let target = registeredTarget {
            registeredKeys?.unmount(target)
        }
        registeredKeys = nil
        registeredTarget = nil
    }

    private func syncAll() {
        deviceLabel.stringValue = device

        lastGivenText = find.words.words.text
        if find.words.rev != rev {
            rev = find.words.rev
            if textField.stringValue != find.words.words.text {
                textField.stringValue = find.words.words.text
            }
        }

        let rows = FilesRows.found(find.found, on: device)
        currentRows = rows
        let activeCursor = cursor ?? rows.first(where: \.stops)?.id
        let hasRows = !rows.isEmpty
        divider.isHidden = !hasRows
        listView.isHidden = !hasRows
        if hasRows {
            listHeightConstraint?.constant = min(DrawnListView.height(rows), 470 - 47)
            listView.show(
                rows,
                cursor: activeCursor,
                ground: Palette.nsCard,
                actions: DrawnListActions(press: { [weak self] row, aside in self?.press(row, aside) })
            )
        }
    }

    override public func mouseDown(with event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        if !shadowBox.frame.contains(point) {
            desk.press(find.close)
        }
    }

    /// A file opens, in a tab of its own when `aside`; a folder shows in the
    /// Files tab. Either closes the search.
    private func press(_ row: DrawnRow, _ aside: Bool) {
        guard let path = row.target else { return }
        if row.id.hasPrefix("m/") {
            desk.act(.files(of, .find(find.at, .whole(path))))
        } else if row.icon == .folder {
            desk.act(.files(of, .folder(path)))
            desk.press(find.close)
        } else {
            let line = row.shape == .text ? row.number.flatMap { UInt32($0) } : nil
            desk.act(.files(of, .open(link: FileLink(path: path, line: line, lastLine: nil), aside: aside)))
        }
    }

    // MARK: - NSTextFieldDelegate

    public func controlTextDidBeginEditing(_ obj: Notification) {
        (registeredKeys ?? MacEnvironment.current.keys)?.took(.field(fieldId))
    }

    public func controlTextDidEndEditing(_ obj: Notification) {
        (registeredKeys ?? MacEnvironment.current.keys)?.lost(.field(fieldId))
    }

    public func controlTextDidChange(_ obj: Notification) {
        cursor = nil
        guard let rev else { return }
        let now = textField.stringValue
        guard now != lastGivenText else { return }
        lastGivenText = now
        desk.act(fieldTyped(field: fieldId, words: AmuxAppCore.Words(text: now, files: []), rev: rev))
    }

    public func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        let activeCursor = cursor ?? currentRows.first(where: \.stops)?.id
        switch commandSelector {
        case #selector(NSResponder.moveDown(_:)):
            cursor = currentRows.step(from: activeCursor, by: 1)
            syncAll()
            return true
        case #selector(NSResponder.moveUp(_:)):
            cursor = currentRows.step(from: activeCursor, by: -1)
            syncAll()
            return true
        case #selector(NSResponder.insertNewline(_:)):
            if let row = currentRows.first(where: { $0.id == activeCursor }) {
                let aside = NSApp.currentEvent?.modifierFlags.contains(.command) ?? false
                press(row, aside)
            }
            return true
        case #selector(NSResponder.cancelOperation(_:)):
            desk.press(find.close)
            return true
        default:
            return false
        }
    }
}
