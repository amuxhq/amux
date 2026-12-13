import AmuxCore
import AmuxValues
import AmuxWords
import AppKit
import SwiftUI
import XCTest

@testable import AmuxMacScreens

/// Another chat comes at once, with its own tool window open or shut: only
/// opening or shutting the tools slides. A chat's messages once slid over
/// to make way for the card as the chat was opened.
@MainActor
final class ChatSwitch: XCTestCase {
    @MainActor @Observable fileprivate final class Holder {
        var place = Place()
        var chats: [AgentKey: (chat: MacChat, feed: ChatFeedView)] = [:]
    }

    private struct Window: View {
        @Bindable var holder: Holder
        let card: ChatCard?

        var body: some View {
            MainScreen(content: MainContent(profiles: []), place: $holder.place) {
                if let agent = holder.place.agent, let open = holder.chats[agent] {
                    ChatPane(chat: open.chat, row: nil, feed: open.feed, card: card)
                }
            } inspector: {
                Color.clear
            }
        }
    }

    func testAChatComesAtOnce() async throws {
        let card = try XCTUnwrap(ChatCard(
            git: BranchView(name: "branch", base: nil), folder: "/src/amux", here: false, native: false, changes: nil,
            overview: nil, family: nil, terminals: [], previews: []))
        let holder = Holder()
        let a = AgentKey(host: [1], agent: [1]), b = AgentKey(host: [1], agent: [2])
        for agent in [a, b] {
            let model = ChatModel(source: Held(rows: (1...40).map(FeedJump.row)), loadingHintAfter: .zero)
            holder.chats[agent] = (MacChat(model: model, host: "this Mac"), ChatFeedView())
        }
        holder.place.agent = a
        holder.place.show(.review)
        holder.place.agent = b

        let size = CGSize(width: 1512, height: 900)
        let window = OffDisplayWindow(
            contentRect: CGRect(origin: .zero, size: size),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        window.contentView = NSHostingView(
            rootView: Window(holder: holder, card: card).frame(width: size.width, height: size.height))
        window.orderBack(nil)
        defer {
            window.contentView = nil
            window.close()
        }
        try await Task.sleep(for: .milliseconds(600))
        // Each chat has been drawn once, as any the person goes back to has.
        holder.place.agent = a
        try await Task.sleep(for: .milliseconds(600))

        var shut: [Sample] = [], open: [Sample] = []
        for _ in 1...2 {
            shut += try await positions(after: { holder.place.agent = b }, holder, window)
            open += try await positions(after: { holder.place.agent = a }, holder, window)
        }
        XCTAssertEqual(Set(shut).count, 1, "the chat with its tools shut moves as it comes: \(shut)")
        XCTAssertEqual(Set(open).count, 1, "the chat with its tools open moves as it comes: \(open)")
        XCTAssertNotEqual(shut.first, open.first, "the tools beside one chat make no difference")
    }

    private struct Sample: Hashable {
        let rows: CGRect
        let reply: CGRect
    }

    /// Where the chat stands in each frame after `act`.
    private func positions(after act: () -> Void, _ holder: Holder, _ window: NSWindow) async throws -> [Sample] {
        act()
        let start = ProcessInfo.processInfo.systemUptime
        var seen: [Sample] = []
        while ProcessInfo.processInfo.systemUptime - start < 0.6 {
            try await Task.sleep(for: .milliseconds(2))
            guard let now = sample(holder, window), now != seen.last else { continue }
            seen.append(now)
        }
        return seen
    }

    private func sample(_ holder: Holder, _ window: NSWindow) -> Sample? {
        guard let agent = holder.place.agent, let feed = holder.chats[agent]?.feed, feed.window != nil,
            let row = feed.documentView?.subviews.first(where: { !$0.isHidden }),
            let reply = Self.all(window.contentView).compactMap({ $0 as? NSTextView }).first(where: { $0.isEditable })
        else { return nil }
        return Sample(
            rows: row.convert(row.bounds, to: nil).integral, reply: reply.convert(reply.bounds, to: nil).integral)
    }

    private static func all(_ view: NSView?) -> [NSView] {
        guard let view else { return [] }
        return [view] + view.subviews.flatMap(all)
    }
}
