import AmuxValues
import AmuxWords
import SwiftUI

/// Where the first agents' rows will stand, fading out down the sidebar.
struct PlacesToCome: View {
    var body: some View {
        VStack(spacing: 8) {
            ForEach([1, 0.65, 0.3], id: \.self) { shows in
                HStack(spacing: 10) {
                    RoundedRectangle(cornerRadius: 5, style: .continuous).frame(width: 18, height: 18)
                    VStack(alignment: .leading, spacing: 7) {
                        Capsule().frame(width: 112, height: 5)
                        Capsule().frame(width: 72, height: 4).opacity(0.6)
                    }
                    Spacer(minLength: 0)
                }
                .foregroundStyle(Palette.well)
                .padding(.horizontal, 12)
                .frame(height: 52)
                .overlay(
                    RoundedRectangle(cornerRadius: Radius.row, style: .continuous)
                        .strokeBorder(Palette.edge, style: StrokeStyle(lineWidth: 1, dash: [4, 4])))
                .opacity(shows)
            }
        }
        .accessibilityHidden(true)
    }
}

/// The way to the New Agent page, over the agents: "New agent" while
/// nothing is written there, else what is, so a message begun and left is
/// in sight and a click away.
struct NewAgentRow: View {
    /// How the message waiting on the page begins; nil while nothing is
    /// written there.
    let waiting: String?
    let selected: Bool
    let open: () -> Void
    @State private var hovering = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.row, style: .continuous)
        Button(action: open) {
            HStack(spacing: 8) {
                Icon(.newAgent, size: 16).foregroundStyle(Palette.textSecondary)
                Text(waiting ?? "New agent")
                    .font(.ui(.row, weight: .medium))
                    .lineLimit(1)
                Spacer(minLength: 6)
                Text(waiting == nil ? "⌘N" : "Draft")
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textTertiary)
            }
            .padding(.horizontal, 10)
            .frame(height: 34)
            .background(shape.fill(selected ? Palette.selection : (hovering ? Palette.hover : .clear)))
            .overlay(shape.strokeBorder(selected ? Palette.selectionRing : .clear))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .help("New agent (⌘N)")
        .accessibilityLabel(waiting.map { "New agent, draft: \($0)" } ?? "New agent")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

extension FleetRow {
    /// The agent itself waits on the person, rather than one it started.
    public var waitsOnYou: Bool { card.state == .needsYou && !memberAsks }
}

extension EnvironmentValues {
    /// `Place.browsing`, for the composer of the chat open beside the list.
    @Entry var browsingList = false
}

/// Something a row offers under the pointer.
struct QuickAction {
    let symbol: AmuxIcon
    let help: String
    let action: () -> Void
}

/// A thread of work as a card of three lines: where it works (its
/// repository's monogram and name, its device too when the list spans
/// more than one, a pin when pinned) with its status's mark at the right;
/// its name; then the agent's own words for where it stands, with the
/// provider's glyph at the right. Every row is the same height, so the list
/// reads evenly, and the ones with something new read bright.
struct FleetRowView: View, Equatable {
    let row: FleetRow
    let now: Date
    let selected: Bool
    var quick: [QuickAction] = []
    var shape = Shape.card

    nonisolated static func == (lhs: FleetRowView, rhs: FleetRowView) -> Bool {
        lhs.row == rhs.row
            && lhs.now == rhs.now
            && lhs.selected == rhs.selected
            && lhs.shape == rhs.shape
            && lhs.quick.count == rhs.quick.count
            && zip(lhs.quick, rhs.quick).allSatisfy { $0.symbol == $1.symbol && $0.help == $1.help }
    }

    enum Shape {
        case card
        /// One line: a settled agent, out of the way.
        case settled
        /// One line, quieter still: an agent at work, under the heading that
        /// says so.
        case working
    }

    /// How tall the line of an agent at work is.
    static let line: CGFloat = 28

    @State private var hovering = false

    var body: some View {
        if shape == .card { fullBody } else { slimBody }
    }

    private var slimBody: some View {
        let working = shape == .working
        return HStack(alignment: .firstTextBaseline, spacing: 8) {
            RepositoryTile(repository: row.card.repository, size: 14, native: row.native, quiet: true)
                .opacity(working ? 0.7 : 1)
            Text(row.name)
                .font(.ui(working ? .body : .row))
                .foregroundStyle(
                    !working ? Palette.text.opacity(0.75) : selected ? Palette.text : Palette.textSecondary)
                .lineLimit(1)
            Spacer(minLength: 4)
            if !working || hovering { trailing }
        }
        .padding(.horizontal, 10)
        .frame(height: working ? Self.line : 36)
        .background(ground(selected: selected))
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .help(described)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(selected ? [.isSelected, .isButton] : .isButton)
    }

    private func ground(selected: Bool) -> some View {
        let shape = RoundedRectangle(cornerRadius: Radius.row, style: .continuous)
        return shape.fill(selected ? Palette.selection : (hovering ? Palette.hover : .clear))
            .overlay(shape.strokeBorder(selected ? Palette.selectionRing : .clear))
    }

    private var face: FleetCardFace { FleetCardFace(row: row, now: now) }

    private var fullBody: some View {
        let face = self.face
        return VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 6) {
                RepositoryTile(repository: row.card.repository, size: 14, native: row.native)
                Text(face.place)
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textSecondary)
                    .lineLimit(1)
                if face.pinned {
                    Icon(.pin, size: 11).foregroundStyle(Palette.textTertiary)
                }
                Spacer(minLength: 4)
                trailing(face)
            }
            .frame(height: 16)
            Text(face.name)
                .font(.ui(.row, weight: face.dimmed ? .regular : .medium))
                .foregroundStyle(face.dimmed ? Palette.text.opacity(0.75) : Palette.text)
                .lineLimit(1)
                .frame(height: 20)
                // Bright says it to the eye alone.
                .accessibilityLabel(row.card.unseen ? "\(face.name), new" : face.name)
            HStack(spacing: 6) {
                thirdLine(face)
                Spacer(minLength: 4)
                if let provider = face.provider {
                    if let glyph = ProviderMark.glyph(provider.id) {
                        // In the provider's own colour, as people know it.
                        Icon(glyph, size: 12, brand: true)
                            .foregroundStyle(Palette.textTertiary)
                            .help(provider.name)
                    } else {
                        Text(provider.name)
                            .font(.ui(.meta))
                            .foregroundStyle(Palette.textTertiary)
                            .lineLimit(1)
                            .layoutPriority(-1)
                    }
                }
            }
            .frame(height: 16)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(ground(selected: selected))
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .help(described)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(selected ? [.isSelected, .isButton] : .isButton)
    }

    /// The agent's own words; nothing when it has said nothing yet.
    @ViewBuilder private func thirdLine(_ face: FleetCardFace) -> some View {
        if let words = face.words {
            Text(words.text)
                .font(.ui(.meta))
                .foregroundStyle(color(words.tone))
                .lineLimit(1)
                .truncationMode(.tail)
        }
    }

    @ViewBuilder private var trailing: some View { trailing(face) }

    /// Under the pointer, the row's own actions; else its status's mark,
    /// where it has one.
    @ViewBuilder private func trailing(_ face: FleetCardFace) -> some View {
        if hovering, !quick.isEmpty {
            HStack(spacing: 0) {
                ForEach(Array(quick.enumerated()), id: \.offset) { _, action in
                    Button(action: action.action) {
                        Icon(action.symbol, size: 13)
                            .foregroundStyle(Palette.textSecondary)
                            .frame(width: 20, height: 18)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(HoverButtonStyle())
                    .help(action.help)
                    .accessibilityLabel(action.help)
                }
            }
            // Buttons with no words: centred on the row's words, not hung
            // from their baseline.
            .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4.5 }
        } else if let status = face.status {
            // Drawn, not said: the icon names it, the colour says how
            // urgent, and the third line says the rest.
            Icon(Self.icon(status.mark), size: 14, optical: false)
                .foregroundStyle(color(status.tone))
                .frame(width: 22, height: 22)
                .background {
                    if status.mark == .needsYou { Circle().fill(color(status.tone).opacity(0.14)) }
                }
                .padding(.vertical, -3)
                // Centred over the provider's 12-point mark below, the
                // circle reaching into the row's margin.
                .padding(.trailing, -5)
                .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4.5 }
                .help(status.word)
                .accessibilityLabel(status.word)
        }
    }

    private static func icon(_ mark: FleetCardFace.Mark) -> AmuxIcon {
        switch mark {
        case .needsYou: .needsYou
        case .working: .working
        case .done: .done
        case .failed: .failed
        case .offline: .offline
        }
    }

    /// The row in full, for the tooltip, its name first: the one line the
    /// row cuts short. The one place that says how long.
    private var described: String {
        let age = row.age(at: now)
        return [
            row.name, face.words?.text ?? "",
            "\(PlaceNames.host(row.hostName)) · \(PlaceNames.path(row.workingDirectory))",
            row.state == .working ? "Working for \(age)" : "\(age) ago",
        ]
            .filter { !$0.isEmpty }.joined(separator: "\n")
    }

    private func color(_ tone: FleetCardFace.Tone) -> Color {
        switch tone {
        case .you: Palette.you
        case .working: Palette.textTertiary
        case .done: Palette.text
        case .failure: Palette.failure
        case .caution: Palette.caution
        case .quiet: Palette.textSecondary
        case .faint: Palette.textTertiary
        }
    }
}

/// The row at the sidebar's foot, under a hairline, that swaps the list for
/// the other one: "Settled 4 ›", and from there "‹ Agents 5".
struct FootRow: View {
    let title: String
    let count: Int
    /// The list is the one gone back to, so its arrow comes first.
    let back: Bool
    let open: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            Rectangle().fill(Palette.line).frame(height: 1)
            Button(action: open) {
                HStack(spacing: 6) {
                    if back { arrow(.chevronLeft) }
                    Text(title)
                    Spacer()
                    Text("\(count)").foregroundStyle(Palette.textTertiary).monospacedDigit()
                    if !back { arrow(.chevronRight) }
                }
                .font(.ui(.meta, weight: .medium))
                .foregroundStyle(Palette.textSecondary)
                .padding(.horizontal, 10)
                .frame(height: 30)
                .contentShape(Rectangle())
            }
            .buttonStyle(HoverButtonStyle())
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
        }
    }

    private func arrow(_ symbol: AmuxIcon) -> some View {
        Icon(symbol, size: 12).foregroundStyle(Palette.textTertiary)
    }
}

/// The heading over the agents at work, "Working 3", which folds and unfolds
/// them.
struct WorkingHeading: View {
    let count: Int
    let open: Bool
    let toggle: () -> Void

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: 6) {
                // As far from its word as a tile from its name under it.
                Icon(.working, size: 14, optical: false).foregroundStyle(Palette.textTertiary)
                    .padding(.trailing, 2)
                Text("Working")
                Spacer()
                Text("\(count)").foregroundStyle(Palette.textTertiary).monospacedDigit()
                Icon(open ? .chevronDown : .chevronRight, size: 12).foregroundStyle(Palette.textTertiary)
            }
            .font(.ui(.meta, weight: .medium))
            .foregroundStyle(Palette.textSecondary)
            .padding(.horizontal, 10)
            .frame(height: 30)
            .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle())
        .accessibilityLabel("\(count) working")
        .accessibilityValue(open ? "Expanded" : "Collapsed")
    }
}

/// Search as a plain row, the field showing only once it is used, so an
/// idle sidebar holds rows, not an empty box. Return, the down arrow and
/// Escape go to what it searches, where it says what they do; Escape
/// otherwise clears it.
struct SearchField: View {
    @Binding var text: String
    var prompt = "Search"
    var focused: FocusState<Bool>.Binding?
    /// Return: open the first of what it found.
    var submit: (() -> Void)?
    /// The down arrow: go on into what it found.
    var down: (() -> Void)?
    /// The up arrow, where the arrows move through what it found.
    var up: (() -> Void)?
    /// The shortcut that reaches it, shown while it is empty and unfocused.
    var hint: String? = "⌘F"
    /// Escape: clear it and leave it.
    var leave: (() -> Void)?
    @FocusState private var own: Bool
    @State private var hovering = false

    var body: some View {
        HStack(spacing: 8) {
            Icon(.search, size: 15)
                .foregroundStyle(Palette.textSecondary)
                .frame(width: 18)
            field
                .textFieldStyle(.plain)
                .font(.ui(.body))
                .onSubmit { submit?() }
                .onKeyPress(.downArrow) {
                    guard let down else { return .ignored }
                    down()
                    return .handled
                }
                .onKeyPress(.upArrow) {
                    guard let up else { return .ignored }
                    up()
                    return .handled
                }
                .onKeyPress(.escape) {
                    text = ""
                    leave?()
                    return .handled
                }
            if !text.isEmpty {
                Button {
                    text = ""
                } label: {
                    Icon(.x, size: 12).foregroundStyle(Palette.textTertiary)
                }
                .buttonStyle(.plain)
                .help("Clear search")
            } else if !isFocused, let hint {
                Text(hint).font(.ui(.caption)).foregroundStyle(Palette.textTertiary)
            }
        }
        .padding(.horizontal, 8)
        .frame(height: 28)
        .background(
            RoundedRectangle(cornerRadius: Radius.row, style: .continuous)
                .fill(isFocused || !text.isEmpty ? Palette.well : (hovering ? Palette.hover : .clear)))
        .onHover { hovering = $0 }
    }

    @ViewBuilder private var field: some View {
        if let focused {
            TextField(prompt, text: $text).focused(focused)
        } else {
            TextField(prompt, text: $text).focused($own)
        }
    }

    private var isFocused: Bool { focused?.wrappedValue ?? own }
}
