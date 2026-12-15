import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import Foundation
import SwiftUI

/// A page of the agent's workspace, or an `.html` file of its, in its tab.
public struct PageTabPart: View {
    let page: UInt64
    let chat: ChatMirror

    public init(page: UInt64, chat: ChatMirror) {
        self.page = page
        self.chat = chat
    }

    public var body: some View {
        let previews = chat.parts.previews
        Group {
            if let previews, let view = previews.pages.first(where: { $0.id == page }) {
                PreviewPane(
                    chat: chat.id, page: view, device: previews.device, web: PageWebs.shared.web(chat.id, page)
                )
                .id(page)
            } else {
                ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .onChange(of: previews.map { Set($0.pages.map(\.id)) }, initial: true) { _, pages in
            PageWebs.shared.keep(chat.id, pages: pages ?? [])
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
