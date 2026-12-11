import AmuxValues
import AmuxWords
import SwiftUI

extension Palette {
    /// What is left of a limit, as a level: grey while there is room, yellow
    /// once nearly out, and the failure's red while the provider refuses
    /// work.
    static func level(_ standing: LimitStanding) -> Color {
        switch standing {
        case .fine: textSecondary
        case .nearlyOut: nearlyOutFill
        case .blocked: failure
        }
    }

    /// The same beside it in words, which are `ink` while there is room.
    static func limit(_ standing: LimitStanding, ink: Color = text) -> Color {
        switch standing {
        case .fine: ink
        case .nearlyOut: nearlyOut
        case .blocked: failure
        }
    }

    /// A provider's part of a chart, in the colour every client draws it.
    static func chart(_ rgb: UInt32) -> Color {
        Color(
            .sRGB, red: Double((rgb >> 16) & 0xFF) / 255, green: Double((rgb >> 8) & 0xFF) / 255,
            blue: Double(rgb & 0xFF) / 255)
    }
}

/// How much is left of the account nearest its limit, as one ring: the
/// solid arc is its tightest window, the faint one behind it the next
/// tightest. It empties clockwise, as a timer does.
///
/// With no limits to show, which is as ordinary as having them, it is a
/// plain dial of the same size, which claims no level.
struct UsageGlyph: View {
    let ring: UsageRing?
    /// The colour of a level with nothing to say, for the button's state.
    var ink: Color = Palette.textSecondary
    var size: CGFloat = 18
    var solid = false

    var body: some View {
        if let ring {
            let width = size * 0.16
            ZStack {
                if ring.standing == .blocked {
                    // Nothing is left to draw an arc of, so the empty ring
                    // itself says it.
                    Circle().stroke(Palette.level(.blocked), lineWidth: width)
                } else {
                    Circle().stroke(ink.opacity(0.18), lineWidth: width)
                    if let next = ring.nextLeftPercent { arc(next, width: width).foregroundStyle(ink.opacity(0.35)) }
                    arc(ring.leftPercent, width: width)
                        .foregroundStyle(ring.standing == .fine ? ink : Palette.level(ring.standing))
                }
            }
            .padding(width / 2 + size * 0.08)
            .frame(width: size, height: size)
            .accessibilityHidden(true)
        } else {
            Icon(.usage, size: size, solid: solid).foregroundStyle(ink)
        }
    }

    private func arc(_ percent: UInt8, width: CGFloat) -> some View {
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
    let limit: LimitView
    var height: CGFloat = 5

    var body: some View {
        GeometryReader { room in
            let tint = Palette.level(limit.standing)
            ZStack(alignment: .leading) {
                Capsule().fill(limit.standing == .blocked ? tint.opacity(0.35) : Palette.text.opacity(0.1))
                    .frame(height: height)
                if limit.leftPercent > 0 {
                    Capsule().fill(tint)
                        .frame(width: max(height, room.size.width * Double(limit.leftPercent) / 100), height: height)
                }
                if let pace = limit.pace {
                    Capsule().fill(Palette.text)
                        .frame(width: 2, height: height + 6)
                        .offset(x: min(room.size.width - 2, room.size.width * Double(pace.evenLeftPercent) / 100 - 1))
                }
            }
            .frame(maxHeight: .infinity)
        }
        .frame(height: height + 6)
        .help(limit.pace == nil ? nil : "The mark is where an even pace would be")
        .accessibilityHidden(true)
    }
}

/// One window: its name, what is left of it, and when it starts again or
/// runs out first.
struct LimitLine: View {
    let limit: LimitView
    let now: Date

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(UsageWords.window(limit)).lineLimit(1)
                Spacer(minLength: 8)
                if let resets = UsageWords.resets(limit, now: now) {
                    Text(resets).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                        .lineLimit(1).layoutPriority(1)
                }
                Text(UsageWords.left(limit)).fixedSize()
                    .foregroundStyle(Palette.limit(limit.standing))
                    .monospacedDigit()
            }
            LimitMeter(limit: limit)
            if let pace = UsageWords.pace(limit, now: now) {
                Text(pace).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

/// The rail's way to the Usage page, at its foot: the glyph, and while the
/// pointer rests on it, every account behind it.
struct UsageButton: View {
    let page: UsagePage
    let selected: Bool
    let hover: @MainActor (Bool) -> Void
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            UsageGlyph(
                ring: page.usage?.ring, ink: selected ? Palette.text : Palette.textSecondary, solid: selected)
                .frame(width: Metrics.railButton, height: Metrics.railButton)
                .background(
                    RoundedRectangle(cornerRadius: Radius.rail, style: .continuous)
                        .fill(selected || hovering ? Palette.hover : .clear))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover {
            hovering = $0
            hover($0)
        }
        // The popover names it where there is one.
        .help(page.current.isEmpty ? "Usage (⌘3)" : nil)
        .accessibilityLabel(UsageWords.glyph(page.usage))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// Every account signed in to and every window of it, beside the glyph
/// while the pointer rests there.
struct UsagePopover: View {
    let page: UsagePage
    let open: @MainActor (UsageAccount?) -> Void

    var body: some View {
        VStack(spacing: 0) {
            // A short window scrolls them, rather than cut the first off.
            ViewThatFits(in: .vertical) {
                accounts
                ScrollView { accounts }.scrollBounceBehavior(.basedOnSize)
            }
            Rectangle().fill(Palette.line).frame(height: 1)
            Button { open(nil) } label: {
                HStack {
                    Text("Open Usage")
                    Spacer()
                    Text("⌘3").foregroundStyle(Palette.textTertiary)
                }
                .padding(.horizontal, 10)
                .frame(height: 30)
                .contentShape(Rectangle())
            }
            .buttonStyle(HoverButtonStyle())
            .padding(4)
        }
        .font(.ui(.body))
        .frame(width: 340)
        .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.card))
        .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.line))
        .elevation(.floating)
    }

    private var accounts: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(page.current.enumerated()), id: \.element.key) { index, account in
                if index > 0 { Rectangle().fill(Palette.line).frame(height: 1) }
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 8) {
                        if let mark = ProviderMark.glyph(account.provider) { Icon(mark, size: 14, brand: true) }
                        Text(account.providerName).fontWeight(.medium)
                        Text(UsageWords.detail(account)).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                            .lineLimit(1).truncationMode(.middle)
                    }
                    if account.limits.isEmpty {
                        Text(UsageWords.noLimits(account)).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                    }
                    ForEach(Array(account.limits.enumerated()), id: \.offset) { _, limit in
                        LimitLine(limit: limit, now: page.now)
                    }
                    if let resets = UsageWords.toRedeem(account) {
                        HStack(spacing: 6) {
                            Icon(.refreshCw, size: 12)
                            Text(resets)
                        }
                        .font(.ui(.meta))
                        .foregroundStyle(Palette.textSecondary)
                    }
                }
                .padding(14)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
                .onTapGesture { open(account) }
            }
        }
    }
}
