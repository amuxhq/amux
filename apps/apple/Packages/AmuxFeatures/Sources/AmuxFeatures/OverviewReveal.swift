import AmuxCore
import AmuxDesign
import AmuxValues
import AmuxWords
import SwiftUI

/// How far the overview has come in over the chat, from the right: none
/// while the chat is all there is, all of it once it is open, and between
/// while a finger drags it or it leans in to show it is there. It settles
/// open past a third of the way, or on a quick flick inward, and shut the
/// same way from open.
struct OverviewReveal: Equatable {
    /// How much of it a finger holds in view; nil at rest.
    var dragged: CGFloat?
    /// How much of it shows on its own while it leans in.
    var leaning: CGFloat = 0
    var open = false

    func shown(of whole: CGFloat) -> CGFloat {
        min(max(dragged ?? (open ? whole : leaning), 0), whole)
    }

    /// Where a drag ends, given how much of the card shows, whether it was
    /// open when the finger took it, and the finger's speed inward (toward
    /// the left): flung far enough either way, else by how far it got.
    static func settles(
        open shown: CGFloat, of whole: CGFloat, wasOpen: Bool, velocity: CGFloat
    ) -> Bool {
        if velocity > 350 { return true }
        if velocity < -350 { return false }
        return shown > whole * (wasOpen ? 0.62 : 0.38)
    }
}

/// How much of the overview is on the screen at this moment, the steps of an
/// animation among them, which the state it is animating to does not say.
final class OverviewPlace {
    fileprivate(set) var shown: CGFloat = 0
}

/// When the overview leans in on its own to show it is there. It is a
/// lesson, taught where there is something to see: the first time the tab
/// appears in a chat, in no more than three chats, and never again once the
/// person has opened the overview by any way in.
struct OverviewLesson {
    static let most = 3
    private static let learnedKey = "overview.learned"
    private static let chatsKey = "overview.lessons"

    let defaults: UserDefaults

    /// Whether to lean in now, in the chat of `agent`; a yes counts as one
    /// of the times it has.
    func begins(in agent: AgentKey?) -> Bool {
        guard let agent, !defaults.bool(forKey: Self.learnedKey) else { return false }
        var chats = defaults.stringArray(forKey: Self.chatsKey) ?? []
        guard chats.count < Self.most, !chats.contains(agent.description) else { return false }
        chats.append(agent.description)
        defaults.set(chats, forKey: Self.chatsKey)
        return true
    }

    func learned() {
        guard !defaults.bool(forKey: Self.learnedKey) else { return }
        defaults.set(true, forKey: Self.learnedKey)
        defaults.removeObject(forKey: Self.chatsKey)
    }
}

/// The card, its tab and the dimmed chat behind them, laid out for how much
/// of the card shows. Animating `shown` draws it at every step between, so
/// the tab rides on the card's edge however the card is moving, and the card
/// is not built at all while none of it shows.
struct OverviewLayer<Card: View, Tab: View>: View, Animatable {
    /// How much of the card's width, and its inset, is in view.
    var shown: CGFloat
    let whole: CGFloat
    /// Open, and so taking every touch: while it only leans in, or is on its
    /// way out, the chat under it still answers.
    let open: Bool
    /// Told how much shows, at every step drawn.
    let place: OverviewPlace
    let cardWidth: CGFloat
    /// How far above the card's foot the tab rests: over the reply box.
    let tabHeight: CGFloat
    let close: () -> Void
    /// Takes the open card away under a finger anywhere over it or the chat
    /// it dims.
    let dismiss: CardSwipe
    @ViewBuilder let card: Card
    @ViewBuilder let tab: Tab
    @State private var cardHeight: CGFloat = 0

    static var inset: CGFloat { 12 }
    static var foot: CGFloat { 10 }

    nonisolated var animatableData: CGFloat {
        get { shown }
        set { shown = newValue }
    }

    var body: some View {
        let _ = (place.shown = shown)
        ZStack(alignment: .bottomTrailing) {
            if shown > 0 {
                ZStack(alignment: .bottomTrailing) {
                    Color.black.opacity(Glass.scrim * shown / whole)
                        .ignoresSafeArea()
                        .onTapGesture(perform: close)
                        .accessibilityHidden(true)
                    card
                        .frame(width: cardWidth)
                        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { cardHeight = $0 }
                        .padding(.trailing, Self.inset)
                        .padding(.bottom, Self.foot)
                        .offset(x: whole - shown)
                }
                .background { if open { BackSwipeHeld() } }
                .allowsHitTesting(open)
                .gesture(dismiss)
                .transition(.identity)
            }
            tab
                .padding(.bottom, tabFoot)
                // Half a point over the card's edge, so the two outlines meet
                // as one.
                .offset(x: -max(0, shown - 0.5))
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
    }

    /// The tab stays on the card's straight edge even beside a card shorter
    /// than what stands at the chat's foot.
    private var tabFoot: CGFloat {
        guard shown > 0, cardHeight > 0 else { return tabHeight }
        let most = Self.foot + max(0, cardHeight - OverviewTab.height - 26)
        return tabHeight + (min(tabHeight, most) - tabHeight) * min(1, shown / 60)
    }
}

/// The overview's edge, showing while something is live in the chat: a tab
/// on the right edge of the screen, over the reply box, that a finger pulls
/// the card in by. It says what is live as it arrives, then shrinks to a
/// handle in the margin. Made as the card is, because it is the card's: it
/// rides on the card's edge as the card comes in.
///
/// It takes the accent only when the person's turn has come in one of the
/// agent's subagents, and keeps it at rest.
struct OverviewTab: View {
    @Environment(\.design) private var design
    let work: LiveWork
    /// Shrunk to the handle, its words put away.
    let slim: Bool
    /// On the card's edge, rather than the screen's.
    let riding: Bool
    @State private var wordsWidth: CGFloat = 0

    static let height: CGFloat = 40
    static let handle: CGFloat = 15

    var body: some View {
        let ink = work.needsYou ? design.onAccent.color : design.ink.color
        let fill = work.needsYou ? design.accent.color : design.raised.color
        HStack(spacing: 7) {
            Icon(work.icon, size: 16)
                .foregroundStyle(work.needsYou ? design.onAccent.color : design.inkMuted.color)
            Text(verbatim: work.words)
                .designFont(.detail, design)
                .fontWeight(.medium)
                .monospacedDigit()
                .foregroundStyle(ink)
                .lineLimit(1)
                // A long name gives way before what it is the name of.
                .truncationMode(.middle)
        }
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        .padding(.leading, 22)
        .padding(.trailing, 13)
        .modifier(Capped(width: 250))
        // At its own width however narrow the handle it is drawn in.
        .fixedSize(horizontal: true, vertical: false)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { wordsWidth = $0 }
        .opacity(slim ? 0 : 1)
        .frame(width: slim ? Self.handle : max(wordsWidth, Self.handle), height: Self.height, alignment: .leading)
        .overlay(alignment: .leading) {
            Capsule()
                .fill(work.needsYou ? design.onAccent.color.opacity(0.65) : design.inkFaint.color.opacity(0.75))
                .frame(width: 3, height: 16)
                .padding(.leading, 6)
        }
        .clipShape(TabOutline(closed: true))
        .background {
            let outline = TabOutline(closed: true)
            ZStack {
                // A ring of the ground keeps the tab apart from words it
                // stands over, without a shadow to blur its edge.
                if !riding { outline.stroke(design.ground.color, lineWidth: 5) }
                outline.fill(fill)
                if !work.needsYou {
                    TabOutline(closed: false)
                        .stroke(design.hairline.color, lineWidth: 2 * design.metrics.hairline)
                        .clipShape(outline)
                }
            }
        }
    }
}

/// The tab's outline: round on its leading corners, and open at the
/// trailing edge where it joins the card or the screen's side.
private struct TabOutline: Shape {
    let closed: Bool

    func path(in rect: CGRect) -> Path {
        let radius = min(13, rect.height / 2)
        var path = Path()
        path.move(to: CGPoint(x: rect.maxX, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.minX + radius, y: rect.minY))
        path.addArc(
            center: CGPoint(x: rect.minX + radius, y: rect.minY + radius), radius: radius,
            startAngle: .degrees(-90), endAngle: .degrees(180), clockwise: true)
        path.addLine(to: CGPoint(x: rect.minX, y: rect.maxY - radius))
        path.addArc(
            center: CGPoint(x: rect.minX + radius, y: rect.maxY - radius), radius: radius,
            startAngle: .degrees(180), endAngle: .degrees(90), clockwise: true)
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY))
        if closed { path.closeSubpath() }
        return path
    }
}
