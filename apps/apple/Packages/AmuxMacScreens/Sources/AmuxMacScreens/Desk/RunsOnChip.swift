import AmuxAppCore
import AmuxValues
import AmuxWords
import SwiftUI

/// What the agent runs on, beside its composer: its model and effort in a
/// few words, and the permission or mode where they are not the agent's
/// usual ones. Pressed, it opens the unified multi-column flyover with
/// models, efforts, permissions and modes all together.
struct RunsOnChip: View {
    let chatId: ChatId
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
            let warns = runsOn.controls.permission?.neverAsks == true
            let label = ChipLabel(
                icon: glyph, text: chip.model.isEmpty ? nil : chip.model, detail: detail.isEmpty ? nil : detail,
                tint: warns ? Palette.caution : .primary, menu: settings.shown)
            if settings.shown {
                Button { desk.press(settings) } label: { label }
                    .buttonStyle(HoverButtonStyle())
                    .fixedSize()
                    .disabled(settings.ready == nil)
                    .whyNot(settings.why)
                    .popover(
                        isPresented: desk.shown(card.picking != nil, putAway: card.stopPicking), arrowEdge: .top
                    ) {
                        if let picking = card.picking {
                            ModelPicker(
                                settings: settingsView(from: runsOn),
                                initialSetting: picking,
                                chooseModel: { _, value in
                                    desk.act(.card(chatId, .set(.model(value))))
                                },
                                chooseEffort: { _, value in
                                    desk.act(.card(chatId, .set(.effort(value))))
                                },
                                choosePermission: { _, value in
                                    desk.act(.card(chatId, .set(.permission(value))))
                                },
                                chooseMode: { _, value in
                                    desk.act(.card(chatId, .set(.mode(value))))
                                }
                            )
                        }
                    }
                    .help("Model, effort, permission and mode")
            } else {
                label.fixedSize()
            }
        }
    }

    /// Adapts `RunsOn` into the `SettingsView` shape shared with `ModelPicker`.
    private func settingsView(from runsOn: RunsOn) -> SettingsView {
        SettingsView(
            models: runsOn.models.map(\.choice),
            efforts: runsOn.efforts.map(\.choice),
            permissions: runsOn.permissions.map(\.choice),
            modes: runsOn.modes.map(\.choice),
            changeable: Changeability(
                model: runsOn.models.contains { $0.pick.ready != nil },
                effort: runsOn.efforts.contains { $0.pick.ready != nil }
                    || runsOn.models.contains { !$0.choice.efforts.isEmpty && $0.pick.ready != nil },
                permission: runsOn.permissions.contains { $0.pick.ready != nil },
                mode: runsOn.modes.contains { $0.pick.ready != nil }
            ),
            commands: []
        )
    }
}
