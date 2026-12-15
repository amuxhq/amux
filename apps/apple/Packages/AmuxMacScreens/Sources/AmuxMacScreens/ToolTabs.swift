import AmuxAppCore
import AmuxValues
import AmuxWords
import SwiftUI

/// A tab in the tool column's strip.
struct ToolTabItem: Identifiable {
    let id: UInt64
    /// None for a new tab, which is no tool yet.
    let symbol: AmuxIcon?
    let title: String
    /// What the tab's terminal does, or how its last command went.
    var standing = Standing.quiet
    let close: @MainActor () -> Void

    enum Standing: Equatable {
        case quiet, working
        case failed(Int32)

        init(_ item: AmuxAppCore.TerminalItem?) {
            self = switch item {
            case let item? where item.state == .running: .working
            case let item?: item.exitCode.map { $0 == 0 ? .quiet : .failed($0) } ?? .quiet
            case nil: .quiet
            }
        }
    }
}

/// The tool column's tabs on the title row above it. Each is as wide as its
/// title, with the + for a new one straight after the last, as a browser
/// has it; what belongs to the whole column (`end`) keeps to the far right.
/// Tabs that no longer fit narrow together, and past their narrowest the
/// strip scrolls, the + staying in view at its end.
struct ToolStrip<End: View>: View {
    let tabs: [ToolTabItem]
    let selected: UInt64?
    let select: @MainActor (UInt64) -> Void
    let newTab: @MainActor () -> Void
    @ViewBuilder let end: End
    @State private var position = ScrollPosition()
    @State private var offset: CGFloat = 0

    var body: some View {
        HStack(spacing: 4) {
            GeometryReader { proxy in
                // The + and the gap before it.
                let room = proxy.size.width - 32
                let least = TabRow.least(tabs.count)
                HStack(spacing: 4) {
                    if least > room {
                        ScrollView(.horizontal) { row.frame(width: least) }
                            .scrollIndicators(.never)
                            .scrollPosition($position)
                            .onScrollGeometryChange(for: CGFloat.self) { $0.contentOffset.x } action: { _, now in
                                offset = now
                            }
                            // The open tab stays in view as the column's
                            // width changes, asked for once the scroll view
                            // has it.
                            .onScrollGeometryChange(for: CGFloat.self) { $0.containerSize.width } action: { _, room in
                                reveal(in: room)
                            }
                            .onChange(of: selected) { reveal(in: room) }
                            .onChange(of: tabs.count) { reveal(in: room) }
                    } else {
                        row
                    }
                    // The tools page offers with no tabs what + would open.
                    if !tabs.isEmpty {
                        BarButton(symbol: .plus, help: "New Tab", size: 15, action: newTab)
                    }
                }
                .frame(width: proxy.size.width, height: proxy.size.height, alignment: .leading)
            }
            .frame(height: 28)
            end
        }
        .padding(.leading, 8)
    }

    private func reveal(in room: CGFloat) {
        guard let at = tabs.firstIndex(where: { $0.id == selected }) else { return }
        position.scrollTo(x: TabRow.offset(showing: at, of: tabs.count, in: room, from: offset))
    }

    private var row: some View {
        TabRow {
            ForEach(tabs) { tab in
                ToolTab(item: tab, selected: tab.id == selected) { select(tab.id) }
            }
        }
    }
}

/// Tabs side by side, each as wide as its title up to a limit. When they
/// don't fit, the widest give way first, to the narrowest a title reads at.
struct TabRow: Layout {
    static let gap: CGFloat = 4
    static let narrowest: CGFloat = 104
    static let widest: CGFloat = 200

    /// The room `count` tabs take at their narrowest.
    static func least(_ count: Int) -> CGFloat { max(0, CGFloat(count) * (narrowest + gap) - gap) }

    /// How far a strip of `count` tabs at their narrowest scrolls to have
    /// the one at `index` wholly in `room`: no further than it must from
    /// where it is, so a tab in view stays under the pointer that chose it.
    static func offset(showing index: Int, of count: Int, in room: CGFloat, from now: CGFloat) -> CGFloat {
        let start = CGFloat(index) * (narrowest + gap)
        let shown = min(max(now, start + narrowest - room), start)
        return max(0, min(shown, least(count) - room))
    }

    /// The tabs' widths in `room`, from the ones they would have.
    static func widths(_ ideal: [CGFloat], in room: CGFloat) -> [CGFloat] {
        let ideal = ideal.map { min($0, widest) }
        var left = room - gap * CGFloat(max(0, ideal.count - 1))
        guard ideal.reduce(0, +) > left else { return ideal }
        // Scrolling: all one width, so where each lies is known.
        guard least(ideal.count) < room else { return ideal.map { _ in narrowest } }
        // The narrowest first: each has an even share of what is left, and
        // what it doesn't need goes to the wider ones after it.
        var widths = ideal
        for (done, at) in ideal.indices.sorted(by: { ideal[$0] < ideal[$1] }).enumerated() {
            let share = left / CGFloat(ideal.count - done)
            widths[at] = min(ideal[at], max(share, narrowest))
            left -= widths[at]
        }
        return widths
    }

    private func widths(_ proposal: ProposedViewSize, _ subviews: Subviews) -> [CGFloat] {
        Self.widths(subviews.map { $0.sizeThatFits(.unspecified).width }, in: proposal.width ?? .infinity)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        // No wider than the titles ask, even for tabs whose titles are
        // shorter than the narrowest a tab goes: a stack that asks for the
        // least they take would keep that much, with a gap before the +.
        let width = min(
            widths(proposal, subviews).reduce(0, +), widths(.unspecified, subviews).reduce(0, +))
        return CGSize(
            width: width + Self.gap * CGFloat(max(0, subviews.count - 1)),
            height: subviews.map { $0.sizeThatFits(.unspecified).height }.max() ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        for (subview, width) in zip(subviews, widths(ProposedViewSize(bounds.size), subviews)) {
            subview.place(
                at: CGPoint(x: x, y: bounds.midY), anchor: .leading, proposal: ProposedViewSize(width: width, height: nil))
            x += width + Self.gap
        }
    }
}

/// One of the tool column's tabs. The one showing is raised off the frame
/// as the sidebar's open row is; the others are words, and fill under the
/// pointer. Every tab keeps its close button in view, so none is hunted for
/// and no title moves as the pointer passes.
struct ToolTab: View {
    let item: ToolTabItem
    let selected: Bool
    let select: @MainActor () -> Void
    @State private var hovering = false

    var body: some View {
        HStack(spacing: 6) {
            if item.standing == .working {
                // In the mark's place, so the title stays where it is as
                // commands come and go.
                ProgressView().controlSize(.mini).frame(width: 14, height: 14)
            } else if let symbol = item.symbol {
                Icon(symbol, size: 14)
                    .foregroundStyle(selected ? Palette.text : Palette.textSecondary)
            }
            Text(item.title)
                .font(.ui(.body))
                .foregroundStyle(selected ? Palette.text : Palette.textSecondary)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            if case .failed(let code) = item.standing {
                Text("exit \(code)").font(.ui(.meta)).foregroundStyle(Palette.failure).fixedSize()
            }
            Button(action: item.close) {
                Icon(.x, size: 12, optical: false)
                    .foregroundStyle(selected || hovering ? Palette.textSecondary : Palette.textTertiary)
                    .frame(width: 18, height: 18)
                    .contentShape(Rectangle())
            }
            .buttonStyle(HoverButtonStyle(radius: Radius.tag))
            .help("Close Tab")
            .accessibilityLabel("Close \(item.title)")
        }
        .padding(.leading, 10)
        .padding(.trailing, 5)
        .frame(height: 28)
        .background(
            RoundedRectangle(cornerRadius: Radius.control, style: .continuous)
                .fill(selected ? Palette.selection : hovering ? Palette.hover : .clear))
        .overlay(
            RoundedRectangle(cornerRadius: Radius.control, style: .continuous)
                .strokeBorder(selected ? Palette.selectionRing : .clear, lineWidth: 0.5))
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .onTapGesture(perform: select)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(item.title)
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction(.default, select)
    }
}

/// A small button in amux's blue on the title row, for the one thing the
/// window asks of the person there: restarting into an update. An action,
/// so a rounded square like the window's other buttons.
struct AccentButtonStyle: ButtonStyle {
    @State private var hovering = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.ui(.meta, weight: .medium))
            .foregroundStyle(.white)
            .padding(.horizontal, 10)
            .frame(height: 22)
            .background(
                RoundedRectangle(cornerRadius: Radius.control, style: .continuous)
                    .fill(Palette.accent.opacity(hovering ? 0.88 : 1)))
            .opacity(configuration.isPressed ? 0.75 : 1)
            .contentShape(Rectangle())
            .onHover { hovering = $0 }
    }
}
