import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit

/// The tools the open agent has, each opening in a tab: what a tab for
/// choosing shows. Each says what it is for, not what goes on in it, which
/// its tab and the chat's card say; one that can't be opened stays listed
/// and says why. Terminal opens the one used last or a new one, and holds a
/// row for each of the workspace's terminals no tab shows.
public final class ToolsPageView: MacView {
    private var tools: ToolsView
    private var terminals: TerminalsView?
    private let desk: DeskDoing

    private let scrollView = NSScrollView()
    private let documentContainer = CenteringDocumentView()
    private let rowsStack = MacFillVStackView(spacing: 8)

    private let reviewRow = ToolRowCardView()
    private let filesRow = ToolRowCardView()
    private let terminalRow = ToolRowCardView()
    private let browserRow = ToolRowCardView()

    public init(tools: ToolsView, terminals: TerminalsView?, desk: DeskDoing) {
        self.tools = tools
        self.terminals = terminals
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.hasVerticalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay
        scrollView.contentView.drawsBackground = false
        scrollView.documentView = documentContainer

        documentContainer.addSubview(rowsStack)
        for row in [reviewRow, filesRow, terminalRow, browserRow] {
            rowsStack.addArrangedSubview(row)
        }
        documentContainer.setContentView(rowsStack)

        addPinnedSubview(scrollView)
        applyAppearance()
        rebuild()
    }

    public func update(tools: ToolsView, terminals: TerminalsView?) {
        self.tools = tools
        self.terminals = terminals
        rebuild()
    }

    override public func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsContent)
    }

    override public func layout() {
        super.layout()
        documentContainer.layoutInViewport(scrollView.contentView.bounds.size)
    }

    private func rebuild() {
        reviewRow.isHidden = !tools.review.shown
        if tools.review.shown {
            reviewRow.configure(
                symbol: .review, title: "Review", detail: "The agent’s changes",
                open: openAction(tools.review), terminals: [], desk: desk
            )
        }

        filesRow.isHidden = !tools.files.shown
        if tools.files.shown {
            filesRow.configure(
                symbol: .folder, title: FilesWords.files, detail: "The agent’s folder",
                open: openAction(tools.files), terminals: [], desk: desk
            )
        }

        let terminalOffer = terminals?.open ?? .hidden
        let untabbed = terminals?.shells.filter { $0.tab == nil } ?? []
        terminalRow.configure(
            symbol: .terminal, title: "Terminal", detail: Self.terminalDetail(terminalOffer),
            open: openAction(terminalOffer), terminals: untabbed, desk: desk
        )

        let browserDetail = tools.previews.why == .noPreview
            ? "This device doesn’t show its pages"
            : "Pages running on \(tools.device)"
        browserRow.configure(
            symbol: .globe, title: "Browser", detail: browserDetail,
            open: openAction(tools.previews), terminals: [], desk: desk
        )

        needsLayout = true
    }

    private func openAction(_ offer: DeskOffer) -> (@MainActor () -> Void)? {
        guard offer.ready != nil else { return nil }
        return { [desk] in desk.press(offer) }
    }

    private func openAction(_ offer: Offer) -> (@MainActor () -> Void)? {
        guard offer.ready != nil else { return nil }
        return { [desk] in desk.press(offer) }
    }

    static func terminalDetail(_ offer: Offer) -> String {
        switch offer {
        case .disabled(.noTerminals): "The agent’s device runs no terminals"
        case .disabled(.outOfReach): "The agent’s device can’t be reached"
        default: "A shell in the agent’s folder"
        }
    }
}

/// Flipped document view that vertically centers its content when shorter than
/// the viewport, and scrolls naturally when taller.
private final class CenteringDocumentView: NSView {
    private weak var contentView: NSView?
    private var widthConstraint: NSLayoutConstraint?
    private var topConstraint: NSLayoutConstraint?

    nonisolated override var isFlipped: Bool { true }

    func setContentView(_ view: NSView) {
        contentView = view
        view.translatesAutoresizingMaskIntoConstraints = false
        let width = view.widthAnchor.constraint(equalToConstant: 360)
        let top = view.topAnchor.constraint(equalTo: topAnchor, constant: 24)
        NSLayoutConstraint.activate([
            width,
            top,
            view.centerXAnchor.constraint(equalTo: centerXAnchor),
        ])
        widthConstraint = width
        topConstraint = top
    }

    func layoutInViewport(_ viewport: NSSize) {
        guard let contentView, viewport.width > 0 else { return }
        let pad: CGFloat = 24
        let contentWidth = max(80, min(360, viewport.width - pad * 2))
        if widthConstraint?.constant != contentWidth {
            widthConstraint?.constant = contentWidth
        }
        layoutSubtreeIfNeeded()
        let contentHeight = max(contentView.fittingSize.height, 0)
        let docHeight = max(viewport.height, contentHeight + pad * 2)
        let y = contentHeight + pad * 2 < viewport.height
            ? ((viewport.height - contentHeight) / 2).rounded()
            : pad
        if topConstraint?.constant != y {
            topConstraint?.constant = y
        }
        let target = CGRect(x: 0, y: 0, width: viewport.width, height: docHeight)
        if frame != target {
            frame = target
        }
    }
}

/// One tool: its mark, and its name over what it is for. Terminal has the
/// ones to go back to in rows of their own below that.
private final class ToolRowCardView: MacView {
    /// Where the words start, after the mark.
    private static let inset: CGFloat = 14 + 20 + 12

    private let stack = MacFillVStackView(spacing: 0)
    private let mainButton: MacButton
    private let iconView = MacIconView(.review, size: 18, tint: Palette.nsTextSecondary)
    private let titleLabel = MacLabel("", size: .body, weight: .medium, lines: 1)
    private let detailLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0, lineBreakMode: .byWordWrapping)
    private let terminalsContainer = MacFillVStackView(spacing: 0)

    init() {
        let iconBox = NSView()
        iconBox.translatesAutoresizingMaskIntoConstraints = false
        iconBox.constrainSize(width: 20, height: 20)
        iconBox.addSubview(iconView)
        iconView.center(in: iconBox)

        let textStack = MacVStackView(spacing: 2, alignment: .leading, arrangedSubviews: [titleLabel, detailLabel])
        let row = MacHStackView(
            spacing: 12,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 11, left: 14, bottom: 11, right: 14),
            arrangedSubviews: [iconBox, textStack]
        )
        self.mainButton = MacButton(label: "", cornerRadius: 0, content: row)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.card
        layer?.cornerCurve = .continuous
        layer?.borderWidth = 0.5
        layer?.masksToBounds = true

        stack.addArrangedSubview(mainButton)
        stack.addArrangedSubview(terminalsContainer)
        addPinnedSubview(stack)
        applyAppearance()
    }

    func configure(
        symbol: AmuxIcon,
        title: String,
        detail: String,
        open: (@MainActor () -> Void)?,
        terminals: [AmuxAppCore.TerminalItem],
        desk: DeskDoing
    ) {
        iconView.glyph = .icon(symbol)
        iconView.tint = open == nil ? Palette.nsTextTertiary : Palette.nsTextSecondary
        titleLabel.stringValue = title
        titleLabel.textColor = open == nil ? Palette.nsTextSecondary : Palette.nsText
        detailLabel.stringValue = detail
        mainButton.setAccessibilityLabel(title)
        mainButton.isEnabled = open != nil
        mainButton.alphaValue = 1 // Keep crisp tertiary text rather than double-dimming.
        mainButton.onClick = open

        for child in terminalsContainer.arrangedSubviews {
            terminalsContainer.removeArrangedSubview(child)
            child.removeFromSuperview()
        }
        terminalsContainer.isHidden = terminals.isEmpty
        if !terminals.isEmpty {
            let sepHolder = NSView()
            sepHolder.translatesAutoresizingMaskIntoConstraints = false
            let line = MacHairlineView(axis: .horizontal, color: Palette.nsEdge, thickness: 0.5)
            sepHolder.addSubview(line)
            NSLayoutConstraint.activate([
                line.leadingAnchor.constraint(equalTo: sepHolder.leadingAnchor, constant: Self.inset),
                line.trailingAnchor.constraint(equalTo: sepHolder.trailingAnchor),
                line.topAnchor.constraint(equalTo: sepHolder.topAnchor),
                line.bottomAnchor.constraint(equalTo: sepHolder.bottomAnchor),
            ])
            terminalsContainer.addArrangedSubview(sepHolder)

            for terminal in terminals {
                terminalsContainer.addArrangedSubview(
                    OpenTerminalRowView(terminal: terminal, inset: Self.inset, desk: desk)
                )
            }
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsCard)
        layer?.borderColor = resolvedCGColor(Palette.nsEdge)
    }
}

/// A terminal to go back to, on one line: what runs in it, turning as its
/// tab would, or how its last command failed.
private final class OpenTerminalRowView: MacView {
    private let button: MacButton

    init(terminal: AmuxAppCore.TerminalItem, inset: CGFloat, desk: DeskDoing) {
        let nameLabel = MacLabel(
            terminal.name,
            size: terminal.name == terminal.command ? .small : .meta,
            mono: terminal.name == terminal.command,
            color: Palette.nsText,
            lines: 1
        )
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        var items: [NSView] = [nameLabel, spacer]
        switch ToolTabItem.Standing(terminal) {
        case .working:
            let spinner = NSProgressIndicator()
            spinner.translatesAutoresizingMaskIntoConstraints = false
            spinner.style = .spinning
            spinner.controlSize = .mini
            spinner.startAnimation(nil)
            items.append(spinner)
        case .failed(let code):
            let fail = MacLabel("exit \(code)", size: .meta, color: Palette.nsFailure, lines: 1)
            fail.setContentHuggingPriority(.required, for: .horizontal)
            fail.setContentCompressionResistancePriority(.required, for: .horizontal)
            items.append(fail)
        case .quiet:
            break
        }

        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: inset, bottom: 0, right: 14),
            arrangedSubviews: items
        )
        self.button = MacButton(label: terminal.name, help: "Show the terminal", cornerRadius: 0, content: row)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        button.onClick = { desk.press(terminal.show) }
        addPinnedSubview(button)
        constrainSize(height: 32)
    }
}

/// Vertical `MacVStackView` whose arranged subviews stretch to the stack's
/// inner width, including across hide/show cycles with `detachesHiddenViews`.
final class MacFillVStackView: MacVStackView {
    private let tracked = NSHashTable<NSView>.weakObjects()
    private let constraintsByView = NSMapTable<NSView, NSLayoutConstraint>.weakToStrongObjects()

    init(spacing: CGFloat = 0, insets: NSEdgeInsets = NSEdgeInsetsZero, arrangedSubviews: [NSView] = []) {
        super.init(spacing: spacing, alignment: .leading, insets: insets, arrangedSubviews: [])
        for view in arrangedSubviews {
            addArrangedSubview(view)
        }
    }

    override func addArrangedSubview(_ view: NSView) {
        tracked.add(view)
        super.addArrangedSubview(view)
        ensureFillConstraint(for: view)
    }

    override func insertArrangedSubview(_ view: NSView, at index: Int) {
        tracked.add(view)
        super.insertArrangedSubview(view, at: index)
        ensureFillConstraint(for: view)
    }

    override func removeArrangedSubview(_ view: NSView) {
        tracked.remove(view)
        constraintsByView.object(forKey: view)?.isActive = false
        constraintsByView.removeObject(forKey: view)
        super.removeArrangedSubview(view)
    }

    override func didAddSubview(_ subview: NSView) {
        super.didAddSubview(subview)
        if tracked.contains(subview) {
            ensureFillConstraint(for: subview)
        }
    }

    private func ensureFillConstraint(for view: NSView) {
        guard view.superview === self else { return }
        if let existing = constraintsByView.object(forKey: view), existing.isActive { return }
        let c = view.widthAnchor.constraint(equalTo: widthAnchor, constant: -(edgeInsets.left + edgeInsets.right))
        c.priority = .init(999)
        c.isActive = true
        constraintsByView.setObject(c, forKey: view)
    }
}

/// Horizontal `MacHStackView` whose arranged subviews stretch to the stack's
/// inner height, including across hide/show cycles with `detachesHiddenViews`.
final class MacFillHStackView: MacHStackView {
    private let tracked = NSHashTable<NSView>.weakObjects()
    private let constraintsByView = NSMapTable<NSView, NSLayoutConstraint>.weakToStrongObjects()

    init(spacing: CGFloat = 0, insets: NSEdgeInsets = NSEdgeInsetsZero, arrangedSubviews: [NSView] = []) {
        super.init(spacing: spacing, alignment: .top, insets: insets, arrangedSubviews: [])
        for view in arrangedSubviews {
            addArrangedSubview(view)
        }
    }

    override func addArrangedSubview(_ view: NSView) {
        tracked.add(view)
        super.addArrangedSubview(view)
        ensureFillConstraint(for: view)
    }

    override func insertArrangedSubview(_ view: NSView, at index: Int) {
        tracked.add(view)
        super.insertArrangedSubview(view, at: index)
        ensureFillConstraint(for: view)
    }

    override func removeArrangedSubview(_ view: NSView) {
        tracked.remove(view)
        constraintsByView.object(forKey: view)?.isActive = false
        constraintsByView.removeObject(forKey: view)
        super.removeArrangedSubview(view)
    }

    override func didAddSubview(_ subview: NSView) {
        super.didAddSubview(subview)
        if tracked.contains(subview) {
            ensureFillConstraint(for: subview)
        }
    }

    private func ensureFillConstraint(for view: NSView) {
        guard view.superview === self else { return }
        if let existing = constraintsByView.object(forKey: view), existing.isActive { return }
        let c = view.heightAnchor.constraint(equalTo: heightAnchor, constant: -(edgeInsets.top + edgeInsets.bottom))
        c.priority = .init(999)
        c.isActive = true
        constraintsByView.setObject(c, forKey: view)
    }
}
