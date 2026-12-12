import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI

/// What the agent offers to change, as the settings view lists it: the
/// models, the current model's efforts, the permissions and the modes, each from the agent's catalogue with the current value marked. A
/// pick is sent at once and the mark moves when the agent reports the new
/// value. Where the view says a setting changes otherwise, the card shows
/// the current value and says how.
struct SettingsCard: View {
    @Environment(\.design) private var design
    let view: SettingsView
    /// The agent's program as its host names it.
    let provider: ProviderLabel?
    let change: (SettingChange) -> Void
    let close: () -> Void
    @State private var height: CGFloat = 0
    /// The older versions a provider still serves, listed once asked for.
    @State private var showOlder = false
    private static let tallest: CGFloat = 470

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .center) {
                Text("Agent settings")
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                Spacer(minLength: 6)
                Button(action: close) {
                    Icon(.x, size: 17)
                        .foregroundStyle(design.inkMuted.color)
                        .thumbTarget(x: 12, y: 12)
                }
                .buttonStyle(.amuxControl)
                .accessibilityLabel("Close")
                .identified("chat.settings.close", label: "Close")
                .reclaimingThumbTarget(x: 12, y: 12)
            }
            // The sections in a scroll view as tall as they are, up to the
            // cap. The height is measured inside the scroll view, where nothing
            // squeezes them; the frame only caps it, so on a screen with less
            // room the scroll view shrinks and its last rows stay in reach.
            ScrollView {
                sections.onGeometryChange(for: CGFloat.self, of: \.size.height) { height = $0 }
            }
            .scrollIndicators(.hidden)
            .scrollBounceBehavior(.basedOnSize)
            .frame(maxHeight: min(height, Self.tallest))
        }
        .padding(16)
        .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
        .identified("chat.settings", value: provider?.provider)
    }

    private var sections: some View {
        VStack(alignment: .leading, spacing: 16) {
            if !view.models.isEmpty { models }
            if !view.efforts.isEmpty { efforts }
            if !view.permissions.isEmpty { permissions }
            if !shownModes.isEmpty { modes }
        }
    }

    // MARK: - Model

    private var picksModel: Bool { view.changeable.model }

    @ViewBuilder
    private var models: some View {
        VStack(alignment: .leading, spacing: 4) {
            heading(String(localized: "MODEL"))
            if picksModel {
                ForEach(Array(newest.enumerated()), id: \.element.value) { index, choice in
                    if index > 0 { rule }
                    modelRow(choice)
                }
                if !older.isEmpty {
                    rule
                    olderToggle
                    if showOlder {
                        ForEach(older, id: \.value) { choice in
                            rule
                            modelRow(choice)
                        }
                    }
                }
            } else {
                if let current = view.models.first(where: { $0.current }) {
                    fact(current.displayName, id: "chat.settings.model")
                }
            }
        }
    }

    /// The newest model of each line, and the current one, up front.
    private var newest: [ModelChoice] { view.models.filter { !$0.older } }
    /// The older versions, under "Older models".
    private var older: [ModelChoice] { view.models.filter(\.older) }

    private func modelRow(_ choice: ModelChoice) -> some View {
        radio(
            id: "chat.settings.model.\(choice.value)",
            title: choice.displayName,
            badge: choice.default ? String(localized: "Default") : nil,
            detail: choice.unlisted ? String(localized: "Reported by the agent") : choice.description,
            current: choice.current, warn: false
        ) { change(.model(choice.value)) }
    }

    private var olderToggle: some View {
        Button {
            showOlder.toggle()
        } label: {
            HStack(spacing: 10) {
                Icon(showOlder ? .chevronDown : .chevronRight, size: 15)
                    .foregroundStyle(design.inkMuted.color)
                    .frame(width: 20)
                Text("Older models")
                    .designFont(.body, design)
                    .foregroundStyle(design.inkMuted.color)
                Spacer(minLength: 0)
            }
            .padding(.vertical, 9)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.amuxControl)
        .identified("chat.settings.older-models", label: "Older models", value: showOlder ? "shown" : nil)
    }

    // MARK: - Effort

    /// A track needs somewhere to move to: one effort is stated, not picked.
    private var picksEffort: Bool { view.changeable.effort && view.efforts.count > 1 }

    @ViewBuilder
    private var efforts: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                heading(String(localized: "EFFORT"))
                Spacer(minLength: 6)
                if picksEffort, let fallback = view.efforts.first(where: { $0.default }) {
                    Text("Default \(ChatWords.effort(fallback.value))")
                        .designFont(.caption, design)
                        .foregroundStyle(design.inkFaint.color)
                }
            }
            if picksEffort {
                EffortAxis(efforts: view.efforts) { change(.effort($0)) }
            } else {
                if let current = view.efforts.first(where: { $0.current }) {
                    fact(ChatWords.effort(current.value), id: "chat.settings.effort")
                }
            }
        }
    }

    // MARK: - Permissions

    /// The permissions a pick can set, and the current one whether or not
    /// it can be picked.
    private var pickable: [PermissionChoice] {
        view.permissions.filter { $0.settable || $0.current }
    }

    @ViewBuilder
    private var permissions: some View {
        VStack(alignment: .leading, spacing: 4) {
            heading(ChatWords.permissionsHeading(provider?.name))
            if !view.changeable.permission {
                if let current = view.permissions.first(where: { $0.current }) {
                    fact(ChatWords.permission(current), id: "chat.settings.mode")
                }
            } else {
                ForEach(Array(pickable.enumerated()), id: \.offset) { index, choice in
                    if index > 0 { rule }
                    radio(
                        id: "chat.settings.mode.\(choice.value)",
                        title: ChatWords.permission(choice),
                        detail: ChatWords.permissionDetail(choice),
                        current: choice.current, warn: choice.neverAsks
                    ) { change(.permission(choice.value)) }
                }
            }
        }
    }

    // MARK: - Modes

    /// The modes a pick can set and the current one, where modes are picked;
    /// otherwise the current one alone.
    private var shownModes: [ModeChoice] {
        view.changeable.mode
            ? view.modes.filter { !$0.unlisted || $0.current }
            : view.modes.filter(\.current)
    }

    /// How the agent works (Codex's default or plan), beside how much it
    /// may do: a second pick.
    private var modes: some View {
        VStack(alignment: .leading, spacing: 4) {
            heading(String(localized: "MODE"))
            ForEach(Array(shownModes.enumerated()), id: \.offset) { index, choice in
                if index > 0 { rule }
                radio(
                    id: "chat.settings.workmode.\(choice.value)",
                    title: ChatWords.mode(choice),
                    detail: choice.unlisted ? String(localized: "Reported by the agent") : "",
                    current: choice.current, warn: false
                ) { if !choice.unlisted { change(.mode(choice.value)) } }
            }
        }
    }

    // MARK: - Pieces

    /// The hairline between two choices, from the text column to the edge.
    private var rule: some View {
        Rectangle()
            .fill(design.hairline.color)
            .frame(height: design.metrics.hairline)
            .padding(.leading, 30)
    }

    private func heading(_ text: String) -> some View {
        Text(text)
            .designFont(.caption, design)
            .foregroundStyle(design.inkFaint.color)
    }

    private func fact(_ text: String, id: String) -> some View {
        Text(text)
            .designFont(.mono, design)
            .foregroundStyle(design.ink.color)
            .identified(id, label: text)
    }

    /// One choice as a list row: the current one's radio filled; the one
    /// that stops asking in red.
    private func radio(
        id: String, title: String, badge: String? = nil, detail: String, current: Bool, warn: Bool,
        pick: @escaping () -> Void
    ) -> some View {
        Button {
            if !current { pick() }
        } label: {
            HStack(alignment: .center, spacing: 10) {
                Radio(chosen: current)
                    .frame(width: 20)
                VStack(alignment: .leading, spacing: 2) {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(title)
                            .designFont(.body, design)
                            .foregroundStyle(warn ? design.removed.color : design.ink.color)
                        if let badge {
                            Text(badge)
                                .designFont(.caption, design)
                                .foregroundStyle(design.inkFaint.color)
                        }
                    }
                    if !detail.isEmpty, detail != title {
                        Text(detail)
                            .designFont(.detail, design)
                            .foregroundStyle(design.inkMuted.color)
                            .lineLimit(2)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                Spacer(minLength: 0)
            }
            .padding(.vertical, 9)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.amuxControl)
        .accessibilityAddTraits(current ? [.isSelected] : [])
        .identified(id, label: title, value: current ? "current" : nil)
    }
}

/// The current model's efforts as one segmented track, lowest first, drawn
/// as the You tab draws Appearance: a tap picks one, there is nothing to drag.
private struct EffortAxis: View {
    @Environment(\.design) private var design
    let efforts: [EffortChoice]
    let pick: (String) -> Void

    var body: some View {
        HStack(spacing: 0) {
            ForEach(efforts, id: \.value) { effort in
                Button {
                    if !effort.current { pick(effort.value) }
                } label: {
                    Text(ChatWords.effort(effort.value))
                        .designFont(.caption, design)
                        .foregroundStyle(effort.current ? design.ground.color : design.inkMuted.color)
                        .lineLimit(1)
                        .minimumScaleFactor(0.7)
                        // Room inside each stop, so a long level shrinks before it
                        // reaches the stop's edge when six share the row.
                        .padding(.horizontal, 5)
                        .padding(.vertical, 7)
                        .frame(maxWidth: .infinity)
                        .background {
                            if effort.current { Capsule().fill(design.ink.color) }
                        }
                        .thumbTarget(y: 7)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.amuxControl)
                .accessibilityAddTraits(effort.current ? [.isSelected] : [])
                .identified(
                    "chat.settings.effort.\(effort.value)", label: ChatWords.effort(effort.value),
                    value: effort.current ? "current" : nil)
                .reclaimingThumbTarget(y: 7)
            }
        }
        .padding(2)
        .background(Capsule().fill(design.sunken.color))
    }
}
