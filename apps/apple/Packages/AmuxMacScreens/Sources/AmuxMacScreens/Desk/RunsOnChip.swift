import AmuxAppCore
import AmuxValues
import AmuxWords
import SwiftUI

/// What the agent runs on, beside its composer: its model and effort in a
/// few words, and the permission or mode where they are not the agent's
/// usual ones. Pressed, it opens the first list of what can be picked; the
/// list open is the one the agent's card names.
struct RunsOnChip: View {
    let card: CardView
    /// The agent's program, whose mark leads the words.
    let provider: String
    @Environment(\.desk) private var desk

    var body: some View {
        let runsOn = card.runsOn
        let settings = runsOn.settings
        if let chip = ChatWords.chip(runsOn.controls) ?? (settings.shown ? (model: "", detail: "", unusual: []) : nil) {
            let glyph = ProviderMark.glyph(provider)
            let detail = ([chip.detail] + chip.unusual).filter { !$0.isEmpty }.joined(separator: " · ")
            let label = ChipLabel(
                icon: glyph, text: chip.model.isEmpty ? nil : chip.model, detail: detail.isEmpty ? nil : detail,
                tint: .primary, menu: settings.shown)
            if settings.shown {
                Button { desk.press(settings) } label: { label }
                    .buttonStyle(HoverButtonStyle())
                    .fixedSize()
                    .disabled(settings.ready == nil)
                    .whyNot(settings.why)
                    .popover(
                        isPresented: desk.shown(card.picking != nil, putAway: card.stopPicking), arrowEdge: .top
                    ) {
                        if let picking = card.picking { RunsOnLists(runsOn: runsOn, picking: picking) }
                    }
                    .help("Model, effort, permission and mode")
            } else {
                label.fixedSize()
            }
        }
    }
}

/// The list open of what the agent runs on, under a tab for each list
/// there is, each line marked where it is the one in force. A pick applies
/// at once.
private struct RunsOnLists: View {
    let runsOn: RunsOn
    let picking: AgentSetting
    @Environment(\.desk) private var desk

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 2) {
                tab("Model", .model, runsOn.openModels)
                tab("Effort", .effort, runsOn.openEfforts)
                tab("Permission", .permission, runsOn.openPermissions)
                tab("Mode", .mode, runsOn.openModes)
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 0) { lines }
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(maxHeight: 400)
            .fixedSize(horizontal: false, vertical: true)
        }
        .padding(8)
        .frame(width: 300)
    }

    @ViewBuilder private func tab(_ title: String, _ setting: AgentSetting, _ open: Offer) -> some View {
        if open.shown {
            Button { if picking != setting { desk.press(open) } } label: {
                Text(title).font(.ui(.meta, weight: .medium))
                    .foregroundStyle(picking == setting ? Palette.text : Palette.textSecondary)
                    .padding(.horizontal, 8)
                    .frame(height: 24)
                    .contentShape(Rectangle())
            }
            .buttonStyle(HoverButtonStyle(active: picking == setting))
            .disabled(open.ready == nil)
            .whyNot(open.why)
        }
    }

    @ViewBuilder private var lines: some View {
        switch picking {
        case .model:
            ForEach(runsOn.models, id: \.choice.value) { line in
                Line(
                    words: line.choice.displayName, detail: line.choice.description,
                    current: line.choice.current, pick: line.pick)
            }
        case .effort:
            ForEach(runsOn.efforts, id: \.choice.value) { line in
                Line(
                    words: ChatWords.effort(line.choice.value), detail: "", current: line.choice.current,
                    pick: line.pick)
            }
        case .permission:
            ForEach(Array(runsOn.permissions.enumerated()), id: \.offset) { _, line in
                Line(
                    words: ChatWords.permission(line.choice), detail: ChatWords.permissionDetail(line.choice),
                    current: line.choice.current, pick: line.pick)
            }
        case .mode:
            ForEach(runsOn.modes, id: \.choice.value) { line in
                Line(words: ChatWords.mode(line.choice), detail: "", current: line.choice.current, pick: line.pick)
            }
        }
    }

    /// One thing that can run: pressable where picking it changes something.
    private struct Line: View {
        let words: String
        let detail: String
        let current: Bool
        let pick: Offer
        @Environment(\.desk) private var desk

        var body: some View {
            let row = HStack(alignment: .firstTextBaseline, spacing: 8) {
                Icon(.check, size: 12, optical: false).opacity(current ? 1 : 0).frame(width: 14)
                VStack(alignment: .leading, spacing: 1) {
                    Text(words).lineLimit(1)
                    if !detail.isEmpty {
                        Text(detail).font(.ui(.meta)).foregroundStyle(Palette.textSecondary).lineLimit(2)
                    }
                }
                Spacer(minLength: 0)
            }
            .font(.ui(.body))
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
            .accessibilityAddTraits(current ? .isSelected : [])
            if pick.shown {
                Button { desk.press(pick) } label: { row }
                    .buttonStyle(HoverButtonStyle())
                    .disabled(pick.ready == nil)
                    .whyNot(pick.why)
            } else {
                row.foregroundStyle(current ? Palette.text : Palette.textSecondary)
            }
        }
    }
}
