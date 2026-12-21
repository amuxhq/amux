import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// The provider accounts beside the middle, while Usage is in front: the
/// whole of what was used, then each account, those signed in to first.
public final class UsageSidebarPartView: MacView {
    private let mirror: DeskMirror
    private let desk: DeskDoing

    private let rootStack = MacVStackView(spacing: 0, alignment: .leading)
    private let topBar: MacWindowBar
    private let scrollView = NSScrollView()
    private let documentView = MacView()
    private let listStack = MacVStackView(spacing: 2, alignment: .leading)
    private var lastAccounts: [AmuxAppCore.AccountLine]?
    private var overviewRow: UsageRowView?
    private var accountRowCache: [ByteKey: UsageRowView] = [:]
    private var openCloseOffer: Offer?

    public init(mirror: DeskMirror, desk: DeskDoing) {
        self.mirror = mirror
        self.desk = desk

        let title = MacLabel("Usage", size: .row, weight: .medium, color: Palette.nsTextSecondary, lines: 1)
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        self.topBar = MacWindowBar(leading: 14, rule: false, arrangedSubviews: [title, spacer])

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setupViews()
    }

    private func setupViews() {
        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay
        scrollView.setContentHuggingPriority(.defaultLow, for: .vertical)
        scrollView.setContentCompressionResistancePriority(.defaultLow, for: .vertical)

        documentView.translatesAutoresizingMaskIntoConstraints = false
        listStack.edgeInsets = NSEdgeInsets(top: 0, left: 8, bottom: 8, right: 8)
        documentView.addPinnedSubview(listStack)
        scrollView.documentView = documentView

        let clip = scrollView.contentView
        NSLayoutConstraint.activate([
            documentView.topAnchor.constraint(equalTo: clip.topAnchor),
            documentView.leadingAnchor.constraint(equalTo: clip.leadingAnchor),
            documentView.trailingAnchor.constraint(equalTo: clip.trailingAnchor),
            documentView.widthAnchor.constraint(equalTo: clip.widthAnchor),
        ])

        rootStack.addArrangedSubview(topBar)
        rootStack.addArrangedSubview(scrollView)
        topBar.widthAnchor.constraint(equalTo: rootStack.widthAnchor).isActive = true
        scrollView.widthAnchor.constraint(equalTo: rootStack.widthAnchor).isActive = true
        addPinnedSubview(rootStack)
    }

    public override func updateProperties() {
        guard let page = mirror.shared.pages.usage else {
            scrollView.isHidden = true
            return
        }
        scrollView.isHidden = false
        openCloseOffer = page.open?.close
        let openKey = page.open?.account.key

        if page.accounts == lastAccounts, let overviewRow {
            overviewRow.update(selected: openKey == nil)
            for (key, row) in accountRowCache {
                row.update(selected: openKey == key)
            }
            return
        }
        lastAccounts = page.accounts

        for sub in listStack.arrangedSubviews {
            listStack.removeArrangedSubview(sub)
            sub.removeFromSuperview()
        }
        accountRowCache.removeAll()

        // Overview row
        let overviewMark = MacIconView(.usage, size: 17, tint: Palette.nsTextSecondary, optical: false)
        let overviewWords = MacLabel("Overview", size: .row, weight: .medium, color: Palette.nsText, lines: 1)
        let overview = UsageRowView(
            selected: openKey == nil,
            mark: overviewMark,
            words: overviewWords,
            accessibilityLabel: "Overview"
        )
        overview.onSelect = { [weak self] in
            guard let self, let close = self.openCloseOffer else { return }
            self.desk.press(close)
        }
        self.overviewRow = overview
        let overviewWrap = NSView()
        overviewWrap.translatesAutoresizingMaskIntoConstraints = false
        overviewWrap.addPinnedSubview(overview, insets: NSEdgeInsets(top: 6, left: 0, bottom: 0, right: 0))
        listStack.addArrangedSubview(overviewWrap)
        overviewWrap.widthAnchor.constraint(equalTo: listStack.widthAnchor, constant: -16).isActive = true

        addSection("Accounts", page.accounts.filter(\.account.signedIn), open: page.open)
        addSection("Signed out", page.accounts.filter { !$0.account.signedIn }, open: page.open)
    }

    private func addSection(_ title: String, _ lines: [AmuxAppCore.AccountLine], open: AccountPage?) {
        guard !lines.isEmpty else { return }
        let heading = MacSectionTitle(title)
        listStack.addArrangedSubview(heading)
        heading.widthAnchor.constraint(equalTo: listStack.widthAnchor, constant: -16).isActive = true

        for line in lines {
            let account = line.account
            let selected = open?.account.key == account.key
            let tile = ProviderTileView(provider: account.provider, name: account.providerName)
            let words = makeAccountWords(account)
            let leftText = account.tightestLimit.map { UsageWords.left($0) }
            let a11y = [account.providerName, leftText, UsageWords.detail(account)]
                .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: ", ")
            let row = UsageRowView(selected: selected, mark: tile, words: words, accessibilityLabel: a11y)
            row.onSelect = { [desk] in desk.press(line.open) }
            accountRowCache[account.key] = row
            listStack.addArrangedSubview(row)
            row.widthAnchor.constraint(equalTo: listStack.widthAnchor, constant: -16).isActive = true
        }
    }

    private func makeAccountWords(_ account: UsageAccount) -> NSView {
        let nameLabel = MacLabel(account.providerName, size: .row, weight: .medium, color: Palette.nsText, lines: 1)
        nameLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let topSpacer = NSView()
        topSpacer.translatesAutoresizingMaskIntoConstraints = false
        topSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        topSpacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 4).isActive = true

        var topViews: [NSView] = [nameLabel, topSpacer]
        if let tightest = account.tightestLimit {
            let leftLabel = MacLabel(
                UsageWords.left(tightest),
                size: .meta,
                digits: true,
                color: Palette.nsLimit(tightest.standing, ink: Palette.nsTextSecondary),
                lines: 1
            )
            leftLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
            topViews.append(leftLabel)
        }
        let topRow = MacHStackView(spacing: 6, alignment: .centerY, arrangedSubviews: topViews)
        topRow.constrainSize(height: 20)

        let detailLabel = MacLabel(
            UsageWords.detail(account),
            size: .meta,
            color: Palette.nsTextSecondary,
            lines: 1,
            lineBreakMode: .byTruncatingMiddle
        )
        detailLabel.constrainSize(height: 16)
        detailLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let stack = MacVStackView(spacing: 2, alignment: .leading, arrangedSubviews: [topRow, detailLabel])
        topRow.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        detailLabel.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        return stack
    }
}

/// What the accounts have left and what the agents used, in the middle.
public final class UsagePartView: MacView {
    private let mirror: DeskMirror
    private let desk: DeskDoing

    private let loadingSpinner = NSProgressIndicator()
    private var paneView: UsagePaneView?
    private var clockTimer: Timer?

    public init(mirror: DeskMirror, desk: DeskDoing) {
        self.mirror = mirror
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        loadingSpinner.translatesAutoresizingMaskIntoConstraints = false
        loadingSpinner.style = .spinning
        loadingSpinner.controlSize = .small
        loadingSpinner.isDisplayedWhenStopped = false
        addSubview(loadingSpinner)
        loadingSpinner.center(in: self)
    }

    isolated deinit {
        clockTimer?.invalidate()
        clockTimer = nil
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        syncTimer()
    }

    public override func didChangeSurfaceActive(_ active: Bool) {
        super.didChangeSurfaceActive(active)
        syncTimer()
    }

    private func syncTimer() {
        if window != nil && isSurfaceActive {
            guard clockTimer == nil else { return }
            // On the minute, when what the page says of the time changes.
            let minute = Date(timeIntervalSinceReferenceDate: (Date.now.timeIntervalSinceReferenceDate / 60).rounded(.up) * 60)
            let timer = Timer(fire: minute, interval: 60, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.setNeedsUpdateProperties() }
            }
            RunLoop.main.add(timer, forMode: .common)
            clockTimer = timer
        } else {
            clockTimer?.invalidate()
            clockTimer = nil
        }
    }

    public override func updateProperties() {
        guard let page = mirror.shared.pages.usage else {
            loadingSpinner.stopAnimation(nil)
            paneView?.isHidden = true
            return
        }

        if page.loading {
            paneView?.isHidden = true
            loadingSpinner.startAnimation(nil)
            return
        }

        loadingSpinner.stopAnimation(nil)
        let now = Date()
        if let paneView {
            paneView.isHidden = false
            paneView.update(page: page, now: now)
        } else {
            let pane = UsagePaneView(page: page, now: now, desk: desk)
            addPinnedSubview(pane)
            paneView = pane
        }
    }
}
