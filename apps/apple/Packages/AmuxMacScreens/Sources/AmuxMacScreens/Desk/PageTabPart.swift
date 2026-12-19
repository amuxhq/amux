import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit
import Foundation

/// A page of the agent's workspace, or an `.html` file of its, in its tab.
public final class PageTabPartView: MacView {
    private var page: UInt64
    private var chat: ChatMirror
    private let desk: DeskDoing

    private var paneView: PreviewPaneView?
    private var panePageId: UInt64?
    private var paneChatId: ChatId?
    private var lastKeptPages: Set<UInt64>?
    private let spinner = NSProgressIndicator()

    public init(page: UInt64, chat: ChatMirror, desk: DeskDoing) {
        self.page = page
        self.chat = chat
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        spinner.translatesAutoresizingMaskIntoConstraints = false
        spinner.style = .spinning
        spinner.controlSize = .small
        addSubview(spinner)
        spinner.center(in: self)

        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    public func update(page: UInt64, chat: ChatMirror) {
        self.page = page
        self.chat = chat
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    override public func updateProperties() {
        super.updateProperties()
        let previews = chat.parts.previews
        let pageIds = Set(previews?.pages.map(\.id) ?? [])
        if lastKeptPages != pageIds {
            lastKeptPages = pageIds
            PageWebs.shared.keep(chat.id, pages: pageIds)
        }

        if let previews, let view = previews.pages.first(where: { $0.id == page }) {
            spinner.stopAnimation(nil)
            spinner.isHidden = true
            let web = PageWebs.shared.web(chat.id, page)
            if let existing = paneView, panePageId == page, paneChatId == chat.id {
                existing.update(chat: chat.id, page: view, device: previews.device, web: web)
            } else {
                paneView?.removeFromSuperview()
                let made = PreviewPaneView(
                    chat: chat.id, page: view, device: previews.device, web: web, desk: desk
                )
                addPinnedSubview(made)
                paneView = made
                panePageId = page
                paneChatId = chat.id
            }
        } else {
            paneView?.removeFromSuperview()
            paneView = nil
            panePageId = nil
            paneChatId = nil
            spinner.isHidden = false
            spinner.startAnimation(nil)
        }
    }
}

/// What the core says to the web pages, which only they can answer: a file
/// a page asked for, and whose web data is kept. The app's platform hands
/// these over as the core's effects say them; the pages' web views answer.
@MainActor
public final class PageRequests {
    public static let shared = PageRequests()
    public var pageFile: (@MainActor (UInt64, AmuxAppCore.PageFile) -> Void)? = { PageWebs.shared.answer($0, $1) }
    public var keepData: (@MainActor (Data, [String]) -> Void)? = { PageWebs.shared.keepData($0, $1) }
}
