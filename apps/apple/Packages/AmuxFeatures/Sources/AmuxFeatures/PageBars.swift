import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI

// What the pages of files and the review have at their top and bottom.

/// A page's title over a line about it, on the bar's glass beside the way
/// back, as a chat's is.
///
/// The bar does not shrink an item to fit, and given more than its width
/// folds every item into a menu of its own, so the title is capped to what
/// `buttons` at the other end leave.
struct BarTitle<Detail: View>: View {
    @Environment(\.design) private var design
    let title: String
    let screen: CGFloat?
    let buttons: Int
    @ViewBuilder let detail: Detail

    private var width: CGFloat {
        guard let screen else { return 130 }
        return max(96, screen - 146 - (buttons == 0 ? 0 : CGFloat(buttons) * 44))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(verbatim: title)
                .designFont(.bodyEmphasis, design)
                .foregroundStyle(design.ink.color)
                .lineLimit(1)
                .truncationMode(.middle)
            detail
                .designFont(.caption, design)
                .monospacedDigit()
                .foregroundStyle(design.inkMuted.color)
                .lineLimit(1)
        }
        // The bar does not grow with the text: past the largest ordinary
        // size the title would no longer fit it.
        .dynamicTypeSize(...DynamicTypeSize.xLarge)
        .padding(.horizontal, Space.m)
        .modifier(Capped(width: width))
        // The bar offers an item next to no width to find its least, and the
        // title would take it.
        .fixedSize(horizontal: true, vertical: false)
        .frame(height: 36)
    }
}

/// What is under a bar at the foot of a page of code, fading into the ground
/// so that lines are not read through and beneath the bar.
struct FootFade: ViewModifier {
    @Environment(\.design) private var design
    let shown: Bool

    func body(content: Content) -> some View {
        content.background(alignment: .bottom) {
            if shown {
                LinearGradient(
                    stops: [
                        .init(color: design.ground.color.opacity(0), location: 0),
                        .init(color: design.ground.color.opacity(0.94), location: 0.4),
                        .init(color: design.ground.color, location: 0.7),
                    ], startPoint: .top, endPoint: .bottom)
                    .padding(.top, -28)
                    .ignoresSafeArea(edges: .bottom)
                    .allowsHitTesting(false)
            }
        }
    }
}

/// An icon alone, as big as a finger.
struct RoundButton: View {
    @Environment(\.design) private var design
    let icon: AmuxIcon
    let label: String
    let identifier: String
    let action: () -> Void

    init(_ icon: AmuxIcon, label: String, identifier: String, action: @escaping () -> Void) {
        self.icon = icon
        self.label = label
        self.identifier = identifier
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            Icon(icon, size: 20, fixed: true)
                .foregroundStyle(design.ink.color)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.amuxControl)
        .accessibilityLabel(label)
        .identified(identifier, label: label)
    }
}

/// A page's search, under the thumb. Once it is in use the button beside it
/// leaves it.
struct SearchBar: View {
    @Environment(\.design) private var design
    let prompt: String
    @Binding var words: String
    var focused: FocusState<Bool>.Binding
    let searching: Bool
    let identifier: String
    /// The keyboard's Return.
    var submit: () -> Void = {}
    let close: () -> Void

    var body: some View {
        HStack(spacing: Space.s) {
            HStack(spacing: 10) {
                Icon(.search, size: 18, fixed: true)
                    .foregroundStyle(design.inkMuted.color)
                    .accessibilityHidden(true)
                TextField(prompt, text: $words)
                    .designFont(.body, design)
                    .foregroundStyle(design.ink.color)
                    .focused(focused)
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
                    .submitLabel(.search)
                    .onSubmit(submit)
                    .identified(identifier, label: prompt, value: words)
                if searching, !words.isEmpty {
                    Button { words = "" } label: {
                        Icon(.x, size: 14, fixed: true)
                            .foregroundStyle(design.inkMuted.color)
                            .frame(width: 32, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.amuxControl)
                    .accessibilityLabel("Clear")
                    .identified("\(identifier).clear", label: String(localized: "Clear"))
                }
            }
            .padding(.leading, 16)
            .padding(.trailing, searching && !words.isEmpty ? 6 : 16)
            .frame(minHeight: 48)
            .contentShape(Capsule())
            .onTapGesture { focused.wrappedValue = true }
            .frosted(Capsule(), as: .glass)
            if searching {
                RoundButton(
                    .x, label: String(localized: "Cancel"), identifier: "\(identifier).close", action: close)
                    .frame(width: 48, height: 48)
                    .frosted(Circle(), as: .glass)
            }
        }
        .padding(.horizontal, design.metrics.gutter)
        .padding(.bottom, Space.s)
    }
}

/// The lines picked, at the foot of the page, with what can be done with
/// them.
struct PickedBar: View {
    @Environment(\.design) private var design
    let words: String
    let action: String
    var enabled = true
    let identifiers: (lines: String, clear: String, act: String)
    let clear: () -> Void
    let act: () -> Void

    var body: some View {
        HStack(spacing: 2) {
            RoundButton(.x, label: String(localized: "Cancel"), identifier: identifiers.clear, action: clear)
            Text(verbatim: words)
                .designFont(.body, design)
                .monospacedDigit()
                .foregroundStyle(design.inkMuted.color)
                .lineLimit(1)
                .minimumScaleFactor(0.7)
                .identified(identifiers.lines, label: words)
            Spacer(minLength: Space.s)
            Button(action: act) {
                Text(verbatim: action)
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(enabled ? design.ground.color : design.inkFaint.color)
                    .lineLimit(1)
                    .fixedSize()
                    .padding(.horizontal, 18)
                    .frame(minHeight: 40)
                    .background(Capsule().fill(enabled ? design.ink.color : design.sunken.color))
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.amuxControl)
            .disabled(!enabled)
            .identified(identifiers.act, label: action, enabled: enabled)
        }
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .padding(.leading, 6)
        .padding(.trailing, 5)
        .padding(.vertical, 3)
        .frosted(Capsule(), as: .glass)
        .padding(.horizontal, design.metrics.gutter)
        .padding(.bottom, Space.s)
    }
}

/// Words that were searched, what matched in them lit.
struct LitText: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var type
    let runs: [FoundRun]
    let role: Design.Role
    var ink: Ramp?

    init(_ runs: [FoundRun], _ role: Design.Role, ink: Ramp? = nil) {
        self.runs = runs
        self.role = role
        self.ink = ink
    }

    var body: some View {
        Text(runs.reduce(into: AttributedString()) { words, run in
            var piece = AttributedString(run.text)
            piece.font = Font(design.uiFont(role, at: type, weight: run.lit ? .semibold : nil))
            piece.foregroundColor = (run.lit ? design.accent : ink ?? design.ink).color
            words += piece
        })
    }
}

/// A list's heading over plain rows, and how many it has.
struct ListHeading: View {
    @Environment(\.design) private var design
    let title: String
    var count: String?

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(verbatim: title)
            Spacer(minLength: Space.s)
            if let count { Text(verbatim: count).monospacedDigit().foregroundStyle(design.inkFaint.color) }
        }
        .designFont(.caption, design)
        .foregroundStyle(design.inkMuted.color)
        .padding(.horizontal, design.metrics.gutter)
        .padding(.top, 18)
        .padding(.bottom, 6)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

/// The line between rows, from where their words start to the screen's edge.
struct RowRule: View {
    @Environment(\.design) private var design
    var leading: CGFloat

    var body: some View {
        Rectangle()
            .fill(design.hairline.color)
            .frame(height: design.metrics.hairline)
            .padding(.leading, leading)
    }
}
