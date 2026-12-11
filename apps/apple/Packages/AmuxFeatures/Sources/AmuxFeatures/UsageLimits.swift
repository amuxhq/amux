import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI

/// The colours a limit takes as it runs out. They are the one use of yellow:
/// a limit nearly out is worth a look and nothing is waiting on the person
/// yet, which is what the accent would say.
enum LimitInk {
    /// Yellow light enough to read as yellow is too light for words on a
    /// light ground, so the words take a darker one.
    private static let words = Ramp(0x9A6700, 0xF5B83D)
    private static let fill = Ramp(0xE0A20B, 0xF5B83D)

    static func level(_ standing: LimitStanding, _ design: Design) -> Color {
        switch standing {
        case .fine: design.inkMuted.color
        case .nearlyOut: fill.color
        case .blocked: design.removed.color
        }
    }

    static func words(_ standing: LimitStanding, _ design: Design, fine: Color) -> Color {
        switch standing {
        case .fine: fine
        case .nearlyOut: words.color
        case .blocked: design.removed.color
        }
    }
}

/// How much is left of the account nearest its limit, as one ring: the
/// solid arc is its tightest window, the faint one behind it the next
/// tightest. It empties clockwise, as a timer does.
///
/// With no limits to show, which is as ordinary as having them, it is a
/// bar chart of the same size, which claims no level.
struct UsageGlyph: View {
    @Environment(\.design) private var design
    let ring: UsageRing?
    var size: CGFloat = 26

    var body: some View {
        if let ring {
            let width = size * 0.15
            ZStack {
                Circle().stroke(design.ink.color.opacity(0.16), lineWidth: width)
                if let next = ring.nextLeftPercent {
                    arc(next, width).foregroundStyle(design.ink.color.opacity(0.32))
                }
                // Never less than a tip, so a limit that is used up still
                // has something to be red.
                arc(max(ring.leftPercent, 8), width).foregroundStyle(
                    ring.standing == .fine ? design.inkMuted.color : LimitInk.level(ring.standing, design))
            }
            .padding(width / 2 + size * 0.08)
            .frame(width: size, height: size)
            .accessibilityHidden(true)
        } else {
            // Stacked, since a bar gives a lone image other margins than it
            // gives the ring, and the two stand in the same place.
            ZStack { Icon(.usage, size: size, fixed: true) }
                .frame(width: size, height: size)
                .foregroundStyle(design.inkMuted.color)
        }
    }

    private func arc(_ percent: UInt8, _ width: CGFloat) -> some View {
        Circle()
            .trim(from: 1 - Double(min(percent, 100)) / 100, to: 1)
            .stroke(style: StrokeStyle(lineWidth: width, lineCap: .butt))
            .rotationEffect(.degrees(-90))
    }
}

/// What is left of one window, filled from the left, with a tick where it
/// would stand had it been used evenly since it started: a fill short of
/// the tick is being used faster than it lasts.
struct LimitMeter: View {
    @Environment(\.design) private var design
    let limit: LimitView
    private static let height: CGFloat = 6

    var body: some View {
        GeometryReader { room in
            let tint = LimitInk.level(limit.standing, design)
            ZStack(alignment: .leading) {
                Capsule()
                    .fill(limit.standing == .blocked ? tint.opacity(0.35) : design.ink.color.opacity(0.1))
                    .frame(height: Self.height)
                if limit.leftPercent > 0 {
                    Capsule().fill(tint)
                        .frame(
                            width: max(Self.height, room.size.width * Double(limit.leftPercent) / 100),
                            height: Self.height)
                }
                if let pace = limit.pace {
                    Capsule().fill(design.ink.color)
                        .frame(width: 2, height: Self.height + 6)
                        .offset(x: min(room.size.width - 2, room.size.width * Double(pace.evenLeftPercent) / 100 - 1))
                }
            }
            .frame(maxHeight: .infinity)
        }
        .frame(height: Self.height + 6)
        .accessibilityHidden(true)
    }
}

/// One window: its name, what is left of it, and when it starts again or
/// runs out first.
struct LimitLine: View {
    @Environment(\.design) private var design
    let limit: LimitView
    let now: Date

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            // Side by side while they fit; the reset under the name once the
            // reader's text is too large for one line.
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    window
                    Spacer(minLength: 8)
                    resets
                    left
                }
                VStack(alignment: .leading, spacing: 2) {
                    HStack(alignment: .firstTextBaseline) {
                        window
                        Spacer(minLength: 8)
                        left
                    }
                    resets
                }
            }
            LimitMeter(limit: limit)
            if let pace = UsageWords.pace(limit, now: now) {
                Text(pace)
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkMuted.color)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .accessibilityElement(children: .combine)
    }

    private var window: some View {
        Text(UsageWords.window(limit)).designFont(.body, design).foregroundStyle(design.ink.color).lineLimit(1)
    }

    @ViewBuilder private var resets: some View {
        if let resets = UsageWords.resets(limit, now: now) {
            Text(resets).designFont(.caption, design).foregroundStyle(design.inkMuted.color).lineLimit(1)
        }
    }

    private var left: some View {
        Text(UsageWords.left(limit))
            .designFont(.body, design)
            .monospacedDigit()
            .foregroundStyle(LimitInk.words(limit.standing, design, fine: design.ink.color))
            .lineLimit(1)
    }
}
