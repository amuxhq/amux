import AmuxDesign
import AmuxWords
import UIKit

/// What the bar over a drawn page has, as the core describes it.
public struct DrawnBar {
    public let title: String
    public let under: String?
    /// What is under the title is a path: where it is too long, its start goes.
    public let path: Bool
    /// Lines added and removed, before what is `under` the title.
    public let changed: DrawnChange?
    /// The title stands large at the top of the page until it is scrolled.
    public let large: Bool
    /// The system's own search field is in it, for the list of agents.
    public let searches: Bool
    /// What the page does when it is pulled down from its beginning.
    public let pulls: DrawnBarPull?
    /// What a press on the title does.
    public let opens: (() -> Void)?
    public let start: [DrawnBarButton]
    public let end: [DrawnBarButton]
    /// Under the bar: the agent that started this one.
    public let parent: DrawnBarParent?

    /// Nothing of it would be seen.
    var isEmpty: Bool { title.isEmpty && under == nil && start.isEmpty && end.isEmpty }

    public init(
        title: String, under: String?, path: Bool, changed: DrawnChange?, large: Bool, searches: Bool,
        pulls: DrawnBarPull?, opens: (() -> Void)?,
        start: [DrawnBarButton], end: [DrawnBarButton], parent: DrawnBarParent?
    ) {
        self.title = title
        self.under = under
        self.path = path
        self.changed = changed
        self.large = large
        self.searches = searches
        self.pulls = pulls
        self.opens = opens
        self.start = start
        self.end = end
        self.parent = parent
    }
}

public struct DrawnBarParent {
    public let said: String
    /// It or another of its family waits for the person.
    public let waits: Bool
    public let act: (() -> Void)?

    public init(said: String, waits: Bool, act: (() -> Void)?) {
        self.said = said
        self.waits = waits
        self.act = act
    }
}

/// What is on the page is read again.
public struct DrawnBarPull {
    public let act: () -> Void
    /// It is being read, whoever asked for it.
    public let going: Bool

    public init(act: @escaping () -> Void, going: Bool) {
        self.act = act
        self.going = going
    }
}

public struct DrawnChange {
    public let added: UInt32
    public let removed: UInt32

    public init(added: UInt32, removed: UInt32) {
        self.added = added
        self.removed = removed
    }
}

public enum DrawnBarShows {
    case icon(AmuxIcon)
    case account(name: String, picture: URL?, signedIn: Bool)
    case changed(DrawnChange)
}

public struct DrawnBarButton {
    public let shows: DrawnBarShows
    public let name: String
    /// Off where it has no choices either.
    public let act: (() -> Void)?
    /// In parts, with a line between them.
    public let choices: [[DrawnBarChoice]]

    public init(shows: DrawnBarShows, name: String, act: (() -> Void)?, choices: [[DrawnBarChoice]]) {
        self.shows = shows
        self.name = name
        self.act = act
        self.choices = choices
    }
}

public struct DrawnBarChoice {
    public let shows: DrawnBarShows
    public let name: String
    public let more: String?
    public let ticked: Bool
    public let warns: Bool
    /// Named to the system as its own Paste, so it does not ask whether the
    /// app may read what another one copied.
    public let pastes: Bool
    public let act: (() -> Void)?

    public init(
        shows: DrawnBarShows, name: String, more: String?, ticked: Bool, warns: Bool, pastes: Bool,
        act: (() -> Void)?
    ) {
        self.shows = shows
        self.name = name
        self.more = more
        self.ticked = ticked
        self.warns = warns
        self.pastes = pastes
        self.act = act
    }
}

/// Keeps a navigation item as a drawn page has its bar. A button there already
/// is changed rather than made again, so that nothing in the bar blinks.
@MainActor
final class DrawnBarItem {
    private let item: UINavigationItem
    private let design: Design
    /// Goes before anything the bar does.
    private let before: () -> Void
    /// Scrolls the page to its top.
    private let toTop: () -> Void
    private var bar: DrawnBar?
    private lazy var under = LargeSubtitleView(design: design)
    private lazy var title = {
        let title = NavTitleView(design: design)
        title.addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(titleTapped)))
        return title
    }()
    private lazy var opener = ChatTitleButton(design: design)
    private lazy var disc = InitialsDiscView(
        name: "", pictureURL: nil, signedIn: true, filled: true, size: AccountDisc.size, design: design)
    private lazy var account = customItem(AmuxMenuButton(
        label: "", design: design, content: disc), size: AccountDisc.size)
    private lazy var changes = ChatChangesButton(design: design)
    private lazy var changesItem = UIBarButtonItem(customView: changes)
    private var icons: [AmuxIcon: UIBarButtonItem] = [:]
    private var pictures: Task<Void, Never>?

    init(
        _ item: UINavigationItem, design: Design, before: @escaping () -> Void, toTop: @escaping () -> Void
    ) {
        self.item = item
        self.design = design
        self.before = before
        self.toTop = toTop
        item.backButtonDisplayMode = .minimal
    }

    @objc private func titleTapped() { toTop() }

    func show(_ bar: DrawnBar, traits: UITraitCollection) {
        self.bar = bar
        showTitle(bar, traits: traits)
        let start = bar.start.map { button($0, traits: traits) }
        let end = bar.end.reversed().map { button($0, traits: traits) }
        if item.leftBarButtonItems ?? [] != start { item.leftBarButtonItems = start }
        if item.rightBarButtonItems ?? [] != end { item.rightBarButtonItems = end }
    }

    private func showTitle(_ bar: DrawnBar, traits: UITraitCollection) {
        item.largeTitleDisplayMode = bar.large ? .always : .never
        if bar.large {
            item.title = bar.title
            item.subtitle = bar.under
            if item.largeSubtitleView !== under { item.largeSubtitleView = under }
            under.text = bar.under ?? ""
            return
        }
        guard bar.under != nil || bar.opens != nil else {
            item.titleView = nil
            item.title = bar.title
            return
        }
        // The page beneath is named by it where its way back is held.
        item.title = bar.title
        if bar.opens != nil {
            opener.onTap = { [weak self] in
                self?.before()
                self?.bar?.opens?()
            }
            opener.update(name: bar.title, under: bar.under ?? "")
            if item.titleView !== opener { item.titleView = opener }
            return
        }
        let small = design.uiFont(.caption, traits: traits)
        let words = NSMutableAttributedString()
        if let changed = bar.changed {
            words.append(DeltaView.attributed(
                added: changed.added, removed: changed.removed, role: .caption, design: design, traits: traits))
            words.append(NSAttributedString(string: "  ", attributes: [.font: small]))
        }
        words.append(NSAttributedString(
            string: bar.under ?? "", attributes: [.font: small, .foregroundColor: design.inkMuted.uiColor]))
        if bar.path {
            let cut = NSMutableParagraphStyle()
            cut.lineBreakMode = .byTruncatingHead
            words.addAttribute(.paragraphStyle, value: cut, range: NSRange(location: 0, length: words.length))
        }
        title.update(title: bar.title, subtitle: bar.under ?? "", attributedSubtitle: words)
        title.accessibilityTraits = [.header]
        if item.titleView !== title { item.titleView = title }
    }

    private func button(_ button: DrawnBarButton, traits: UITraitCollection) -> UIBarButtonItem {
        let press = UIAction { [weak self] _ in
            self?.before()
            button.act?()
        }
        let menu = button.choices.isEmpty ? nil : menu(button.choices, traits: traits)
        switch button.shows {
        case .icon(let icon):
            let made = icons[icon] ?? UIBarButtonItem(image: icon.uiImage(size: 22))
            icons[icon] = made
            made.primaryAction = menu == nil ? press : nil
            // An action brings its own picture, which is none.
            made.image = icon.uiImage(size: 22)
            made.menu = menu
            made.tintColor = design.ink.uiColor
            made.isEnabled = button.act != nil || menu != nil
            named(made, button.name)
            return made
        case .account(let name, let picture, let signedIn):
            disc.update(name: name, pictureURL: picture, signedIn: signedIn, filled: true)
            (account.customView as? AmuxMenuButton)?.menu = menu
            account.customView?.accessibilityLabel = button.name
            account.customView?.accessibilityValue = name
            named(account, button.name)
            load(button.choices, traits: traits)
            return account
        case .changed(let change):
            changes.onTap = { [weak self] in
                self?.before()
                button.act?()
            }
            changes.update(added: change.added, removed: change.removed, label: button.name)
            return changesItem
        }
    }

    private func named(_ item: UIBarButtonItem, _ name: String) {
        item.accessibilityLabel = name
    }

    private func customItem(_ view: UIView, size: CGFloat) -> UIBarButtonItem {
        view.constrainSize(width: size, height: size)
        return UIBarButtonItem(customView: view)
    }

    private func menu(_ parts: [[DrawnBarChoice]], traits: UITraitCollection) -> UIMenu {
        let parts = parts.map { part in part.map { action($0, traits: traits) } }
        if parts.count == 1 { return UIMenu(children: parts[0]) }
        return UIMenu(children: parts.map { UIMenu(options: .displayInline, children: $0) })
    }

    private func action(_ choice: DrawnBarChoice, traits: UITraitCollection) -> UIAction {
        let image: UIImage? = switch choice.shows {
        case .icon(let icon): icon.uiImage(size: 18)
        case .account(let name, let picture, let signedIn):
            AccountDisc.disc(
                initials: InitialsDiscView.initials(of: name),
                picture: picture.flatMap { AccountPictureCache.shared.image(for: $0) },
                signedIn: signedIn, design: design, traits: traits)
        case .changed: nil
        }
        let action = UIAction(title: choice.name, image: image, identifier: choice.pastes ? .paste : nil) {
            [weak self] _ in
            self?.before()
            choice.act?()
        }
        action.subtitle = choice.more
        action.state = choice.ticked ? .on : .off
        if choice.warns { action.attributes.insert(.destructive) }
        // The one in front is there to be seen, though a press changes nothing.
        if choice.act == nil, !choice.ticked { action.attributes.insert(.disabled) }
        return action
    }

    /// The pictures in a menu are drawn as it is made, so one that comes later
    /// needs it made again.
    private func load(_ parts: [[DrawnBarChoice]], traits: UITraitCollection) {
        let wanted = parts.joined().compactMap { choice -> URL? in
            guard case .account(_, let picture?, _) = choice.shows else { return nil }
            return AccountPictureCache.shared.hasAttempted(picture) ? nil : picture
        }
        guard !wanted.isEmpty else { return }
        pictures?.cancel()
        pictures = Task { [weak self] in
            var came = false
            for url in wanted where await AccountPictureCache.shared.load(url) != nil { came = true }
            guard came, !Task.isCancelled, let self, let bar = self.bar else { return }
            self.show(bar, traits: traits)
        }
    }
}
