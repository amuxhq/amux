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
        Text("Page").frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// What the core says to the web pages, which only they can answer: a file
/// a page asked for, and whose web data is kept. The app's platform hands
/// these over as the core's effects say them.
@MainActor
public final class PageRequests {
    public static let shared = PageRequests()
    public var pageFile: ((UInt64, AmuxAppCore.PageFile) -> Void)?
    public var keepData: ((Data, [String]) -> Void)?
}
