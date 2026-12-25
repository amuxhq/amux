import AmuxAppCore
import AmuxMirror
import GameController
import UIKit

/// What of the app's stands on a drawn page beside its fields.
public enum PageHosts {
    /// What the keyboard types this view of a terminal through.
    case keys(number: UInt64, chat: ChatId, view: UInt64)
    /// The web view of this page of a chat's.
    case web(number: UInt64, chat: ChatId, page: UInt64)
}

/// How a page's web view stands.
public struct PageWebStands: Equatable {
    /// What the page calls itself.
    public let title: String?
    public let back: Bool
    public let forward: Bool
    /// How much of a load under way is done, to 1.
    public let loading: Double?
}

/// Puts what a drawn page hosts in its place there.
@MainActor
final class PageHosted: NSObject {
    private let hosts: PageHosts
    private let page: DrawnPage
    private let phone: PhoneDoing
    private weak var stands: UIView?
    private var told: PageWebStands?

    init?(_ page: DrawnPage, phone: PhoneDoing) {
        guard let hosts = page.hosts() else { return nil }
        (self.hosts, self.page, self.phone) = (hosts, page, phone)
        super.init()
        guard case .keys(let number, let chat, let view) = hosts else { return }
        let typing = TerminalTyping()
        typing.press = { phone.act(.terminals(chat, .key(view: view, press: $0))) }
        // The page holds the view that holds this.
        typing.focusChanged = { [weak self] in self?.page.fieldHasKeyboard(number, $0) }
        typing.pastes = { [weak self] in self?.paste() }
        put(typing, at: number)
        keyboardConnected()
        for name in [Notification.Name.GCKeyboardDidConnect, .GCKeyboardDidDisconnect] {
            NotificationCenter.default.addObserver(
                self, selector: #selector(keyboardConnected), name: name, object: nil)
        }
    }

    /// Whether the keyboard is the page's own, and not lent to a field on it.
    var isTyped: Bool { if case .keys = hosts { true } else { false } }

    @objc private func keyboardConnected() { page.attached(GCKeyboard.coalesced != nil) }

    /// Has the web view go where the core says, and tells the page how it
    /// stands.
    func follow(_ previews: PreviewsView?) {
        guard case .web(let number, let chat, let id) = hosts,
              let shown = previews?.pages.first(where: { $0.id == id })
        else { return }
        let web = PhonePageWebs.shared.web(chat, id)
        web.act = { [phone] in phone.act(.previews(chat, $0)) }
        web.follow(shown)
        if let view = web.webView, view !== stands || view.superview == nil { put(view, at: number) }
        let now = PageWebStands(
            title: web.title.isEmpty ? nil : web.title,
            back: web.canGoBack, forward: web.canGoForward, loading: web.loading ? web.progress : nil)
        guard now != told else { return }
        told = now
        page.webStands(now)
    }

    func turn(forward: Bool) {
        guard case .web(_, let chat, let id) = hosts else { return }
        let web = PhonePageWebs.shared.web(chat, id)
        forward ? web.goForward() : web.goBack()
    }

    func paste() {
        guard case .keys(_, let chat, let view) = hosts, let text = UIPasteboard.general.string, !text.isEmpty
        else { return }
        phone.act(.terminals(chat, .paste(view: view, text: text)))
    }

    private func put(_ view: UIView, at number: UInt64) {
        stands?.removeFromSuperview()
        stands = view
        // Placed by its frame, by the page.
        view.translatesAutoresizingMaskIntoConstraints = true
        page.fieldPlace(number)?.addSubview(view)
    }
}
