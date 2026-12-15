import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import Foundation
import SwiftUI

/// What the plus offers.
public enum AttachChoice: String, Equatable, Sendable {
    case photo
    case file
}

/// A message being written, to an agent or for one not started yet.
@MainActor
public protocol DraftSurface: AnyObject {
    /// The words, each attachment at its place among them.
    var message: Draft { get set }
    /// Takes a file or a picture to go with the message, for the field to
    /// place; nil when it is refused, which the screen says.
    func take(_ data: Data, name: String, mime: String, image: Bool) -> DraftAttachment?
    /// Whether words pasted at once stand as one attachment rather than in
    /// the line.
    func pastesAsAttachment(_ words: String) -> Bool
    /// An attachment's bytes, once they are here.
    func bytes(of blob: BlobRef) -> Data?
}

/// The composer: the review's chip; the field, with the draft's attachments
/// standing among its words; and under it the plus, the model chip, the
/// microphone and one round button that sends or stops. It looks the same
/// whatever the agent is doing: what runs is shown in the feed, and an agent
/// that stopped and can be resumed takes the draft like any other, sending
/// resuming it. Drafting never waits; sending waits for the rows to be current
/// and the agent live.
struct ComposerBox: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    @Environment(\.openURL) private var openURL
    /// The least side of every control's target in the row under the field.
    static let slot: CGFloat = 44
    /// The height every control under the field is drawn at: the plus, the
    /// model chip, the microphone and the send or stop button.
    static let round: CGFloat = 34
    /// How far each drawn control's target reaches past its edges, to make
    /// the least target: the layout is by the drawn shapes and the targets
    /// reach out over the gaps between them.
    static let reach: CGFloat = (slot - round) / 2
    /// The one gap between drawn controls: each neighbour's reach, so
    /// targets meet without overlapping.
    static let gap: CGFloat = reach * 2

    let chat: ChatMirror
    let id: ChatId
    let placeholder: String
    /// Whether the plus card stands open above the composer.
    let plusOpen: Bool
    let togglePlus: () -> Void
    /// Opens the settings card, from the model chip or the plus card.
    let openSettings: () -> Void
    /// Opens the agent's review page, from the review's chip.
    let openReview: () -> Void
    /// Where a photo or file picked for the draft goes in, and how IME is
    /// committed before sending.
    let handle: CoreComposerHandle
    var focused: Binding<Bool>
    /// Where the draft's chips stand in the field.
    @State private var chips: [DraftChipPlace] = []

    private var composer: AmuxAppCore.ComposerView { chat.composerStatic }
    private var dictating: Bool { composer.dictation == .starting || composer.dictation == .listening }
    private var attaching: Bool { composer.chips.contains(where: \.attaching) }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let sentence = Self.dictationSentence(composer.dictation) {
                dictationLine(sentence, phase: composer.dictation)
            }
            if attaching || composer.comments != nil {
                aboveField
            }
            // No clear button: chat apps keep none, and one beside the words
            // wipes a long draft on a stray tap.
            CoreComposerField(
                chat: chat, placeholder: placeholder, lines: 1...8, handle: handle,
                design: design, typeSize: typeSize, focused: focused, chipsMoved: { chips = $0 })
                .identified(
                    "chat.field", label: placeholder,
                    value: (composer.field?.words.text ?? "").replacingOccurrences(of: "\u{FFFC}", with: ""))
                .overlay(alignment: .topLeading) { chipElements }
            // At an accessibility text size the model's words get a line of
            // their own: beside the buttons there is room for a few letters.
            if typeSize.isAccessibilitySize {
                ComposerModelChip(chat: chat, openSettings: openSettings, accessibilityRow: true)
            }
            // Laid out by what is drawn: every control the same height, one
            // gap between their edges. Each one's target reaches out past
            // its shape over the gaps, so it is no smaller than a thumb; the
            // gap is what two such targets need side by side, so a press
            // between two discs is never shared.
            HStack(spacing: ComposerBox.gap) {
                Button(action: togglePlus) {
                    Icon(.plus, size: 21)
                        .foregroundStyle(design.ink.color)
                        .rotationEffect(.degrees(plusOpen ? 45 : 0))
                        .frame(width: ComposerBox.round, height: ComposerBox.round)
                        .background(Circle().fill(design.sunken.color))
                        .thumbTarget(x: ComposerBox.reach, y: ComposerBox.reach)
                }
                .buttonStyle(.amuxControl)
                .accessibilityLabel("Attach")
                .identified("chat.attach", label: String(localized: "Attach"), value: plusOpen ? "open" : "closed")
                .reclaimingThumbTarget(x: ComposerBox.reach, y: ComposerBox.reach)
                if !typeSize.isAccessibilitySize {
                    ComposerModelChip(chat: chat, openSettings: openSettings, accessibilityRow: false)
                }
                Spacer(minLength: 0)
                if composer.dictate.shown {
                    Button {
                        handle.finish()
                        phone.press(composer.dictate)
                    } label: {
                        Icon(dictating ? .stop : .mic, size: (dictating ? 13 : 16) * 1.3)
                            .foregroundStyle(dictating ? design.accent.color : design.ink.color)
                            .frame(width: ComposerBox.round, height: ComposerBox.round)
                            .background(Circle().fill(design.sunken.color))
                            .thumbTarget(x: ComposerBox.reach, y: ComposerBox.reach)
                    }
                    .buttonStyle(.amuxControl)
                    .disabled(composer.dictate.ready == nil)
                    .accessibilityLabel(dictationLabel)
                    .identified("chat.dictate", label: dictationLabel, value: dictating ? "listening" : "idle")
                    .reclaimingThumbTarget(x: ComposerBox.reach, y: ComposerBox.reach)
                }
                primary
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 14)
        .padding(.bottom, 12)
        .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
        .onDisappear { if dictating { phone.press(composer.dictate) } }
    }

    private var dictationLabel: String {
        dictating ? String(localized: "Stop Dictation") : String(localized: "Dictate")
    }

    private static func dictationSentence(_ phase: Dictation) -> String? {
        switch phase {
        case .off: nil
        case .starting: String(localized: "Getting ready to listen. Your draft stays here.")
        case .listening: String(localized: "Listening. Tap Stop Dictation when you’re done.")
        case .denied: String(localized: "Dictation needs microphone and speech access. You can allow them in Settings.")
        case .unavailable: String(localized: "Dictation isn’t available right now. You can keep typing.")
        }
    }

    private static func dictationPhaseName(_ phase: Dictation) -> String {
        switch phase {
        case .off: "idle"
        case .starting: "starting"
        case .listening: "listening"
        case .denied: "denied"
        case .unavailable: "unavailable"
        }
    }

    /// What dictation is doing, and when it was refused, the way to Settings.
    private func dictationLine(_ sentence: String, phase: Dictation) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(sentence)
                .designFont(.caption, design)
                .foregroundStyle(design.inkMuted.color)
                .fixedSize(horizontal: false, vertical: true)
            if phase == .denied {
                Button {
                    if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
                } label: {
                    Text("Open Settings")
                        .designFont(.caption, design)
                        .foregroundStyle(design.accent.color)
                        .thumbTarget(x: 4, y: 12)
                }
                .buttonStyle(.amuxControl)
                .identified("chat.dictationSettings", label: String(localized: "Open Settings"))
                .reclaimingThumbTarget(x: 4, y: 12)
            }
        }
        .identified("chat.dictation", label: sentence, value: Self.dictationPhaseName(phase))
    }

    /// The review's chip, and while an attachment is still being stored,
    /// that it is: the message cannot go until it is.
    private var aboveField: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let chip = composer.comments {
                let review = chat.parts.review
                let discardQuestion: (comments: UInt32, confirm: AmuxAppCore.Offer, cancel: AmuxAppCore.Offer)? =
                    if review?.page == nil, case .discard(let comments, let confirm, let cancel)? = review?.question {
                        (comments, confirm, cancel)
                    } else {
                        nil
                    }
                ReviewChipView(chip: chip, open: openReview) {
                    if let discard = review?.discard, discard.ready != nil {
                        phone.press(discard)
                    } else {
                        phone.act(.review(id, .askDiscard))
                    }
                }
                .confirmationDialog(
                    ChatWords.discardDrafts(discardQuestion?.comments ?? chip.comments),
                    isPresented: phone.shown(discardQuestion != nil, putAway: discardQuestion?.cancel),
                    titleVisibility: .visible
                ) {
                    if let confirm = discardQuestion?.confirm {
                        Button(String(localized: "Discard Drafts"), role: .destructive) {
                            phone.press(confirm)
                        }
                        .identified("chat.review.discard.confirm", label: String(localized: "Discard Drafts"))
                    }
                } message: {
                    Text(ChatWords.discardDraftsDetail)
                }
            }
            if attaching {
                Text("Attaching…")
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkFaint.color)
                    .identified("chat.attaching")
            }
        }
    }

    private var chipElements: some View {
        DraftChipElements(chips: chips) { handle.remove(at: $0) }
    }

    /// What the one round button under the field does.
    enum Primary: Equatable {
        /// Ends the turn under way: there is nothing to send.
        case interrupt
        /// Sends, or queues while the agent works, or starts a stopped agent
        /// again with the message.
        case send
    }

    /// A message is the draft or the review's chip alone, which goes with or
    /// without words, so either one sends rather than interrupts.
    static func primary(hasMessage: Bool, working: Bool) -> Primary {
        !hasMessage && working ? .interrupt : .send
    }

    @ViewBuilder
    private var primary: some View {
        switch composer.button {
        case .stop(let offer):
            // It ends the turn, not the agent: Settle is the menu's, and ends it.
            round(.stop, label: String(localized: "Interrupt"), id: "chat.stop", enabled: offer.ready != nil) {
                handle.finish()
                phone.press(offer)
            }
        case .queue(let offer):
            round(.send, label: String(localized: "Queue"), id: "chat.send", enabled: offer.ready != nil) {
                handle.finish()
                phone.press(offer)
                // What comes next is reading the reply, which the keyboard
                // would cover half of.
                focused.wrappedValue = false
            }
        case .send(let offer):
            round(.send, label: String(localized: "Send"), id: "chat.send", enabled: offer.ready != nil) {
                handle.finish()
                phone.press(offer)
                focused.wrappedValue = false
            }
        }
    }

    private func round(
        _ glyph: AmuxIcon, label: String, id: String, enabled: Bool, action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Icon(glyph, size: 18)
                .foregroundStyle(enabled ? design.ground.color : design.inkFaint.color)
                .frame(width: ComposerBox.round, height: ComposerBox.round)
                .background(Circle().fill(enabled ? design.ink.color : design.sunken.color))
                .thumbTarget(x: ComposerBox.reach, y: ComposerBox.reach)
        }
        .buttonStyle(.amuxControl)
        .disabled(!enabled)
        .accessibilityLabel(label)
        .identified(id, label: label, enabled: enabled)
        .reclaimingThumbTarget(x: ComposerBox.reach, y: ComposerBox.reach)
    }
}

/// The review's chip among the draft's attachments while the agent's review
/// holds drafts: "Review · 3 comments", and when the agent changed code
/// after they were written, that too. A tap opens the review page; its ✕
/// discards the drafts once the person confirms, since there is no sending
/// without them. Accented apart from the files beside it: it is the
/// person's own work, kept on the agent's computer, not something picked.
struct ReviewChipView: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .caption) private var removeGlyph: CGFloat = 10
    let chip: ReviewChip
    let open: () -> Void
    let discard: () -> Void

    var body: some View {
        let words = ChatWords.reviewChip(chip)
        let spoken = chip.moved ? "\(words), \(ChatWords.reviewChipMoved)" : words
        let reach = max(0, (44 - removeGlyph) / 2).rounded(.up)
        HStack(spacing: 7) {
            Button(action: open) {
                HStack(spacing: 7) {
                    Icon(.messageSquareText, size: 16)
                        .foregroundStyle(design.accent.color)
                    layout(words)
                }
                .thumbTarget(y: 8)
            }
            .buttonStyle(.amuxControl)
            .reclaimingThumbTarget(y: 8)
            .accessibilityLabel(spoken)
            .accessibilityHint("Opens the review")
            .identified("chat.review.chip", label: spoken, value: chip.moved ? "moved" : nil)
            Button(action: discard) {
                Icon(.x, size: (removeGlyph) * 1.3)
                    .foregroundStyle(design.inkFaint.color)
                    .frame(width: removeGlyph, height: removeGlyph)
                    .thumbTarget(x: reach, y: reach)
            }
            .buttonStyle(.amuxControl)
            .accessibilityLabel(String(localized: "Discard Drafts"))
            .identified("chat.review.discard", label: String(localized: "Discard Drafts"))
            .reclaimingThumbTarget(x: reach, y: reach)
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 5)
        .background {
            Capsule().fill(design.accent.color.opacity(0.12))
                .overlay(Capsule().strokeBorder(design.accent.color.opacity(0.35), lineWidth: 1))
        }
    }

    /// The count, then what changed: beside it where the line holds both,
    /// else under it, rather than cutting either short.
    @ViewBuilder
    private func layout(_ words: String) -> some View {
        let count = Text(verbatim: words).foregroundStyle(design.ink.color)
        if chip.moved {
            let moved = Text(verbatim: ChatWords.reviewChipMoved).foregroundStyle(design.inkMuted.color)
            let stacked = VStack(alignment: .leading, spacing: 1) {
                count.lineLimit(2)
                moved.lineLimit(2)
            }
            Group {
                if typeSize.isAccessibilitySize {
                    stacked
                } else {
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 0) {
                            count.lineLimit(1)
                            Text(verbatim: " · ").foregroundStyle(design.inkFaint.color)
                            moved.lineLimit(1)
                        }
                        .fixedSize()
                        stacked
                    }
                }
            }
            .designFont(.caption, design)
        } else {
            count.designFont(.caption, design).lineLimit(typeSize.isAccessibilitySize ? 2 : 1)
        }
    }
}

/// Where the composer stands in a provider subagent's chat. Claude and
/// Codex let only the parent's model talk to a subagent they run, so there
/// is no field: what runs it and that it takes no messages, and its own
/// Stop where the provider stops one subagent on request; what it is doing
/// shows in its feed. An ask it raises takes this card's place, as any
/// ask does.
struct NativeComposer: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let chat: ChatMirror

    private var agentCard: FleetCard? { chat.parts.agent.card }
    private var stop: AmuxAppCore.Offer { chat.composerStatic.stop }

    var body: some View {
        let runner = ChatWords.nativeRunner(agentCard?.providerName)
        let detail = ended ?? ChatWords.nativeTakesNoMessages
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .center, spacing: 12) {
                Icon(.gitBranch, size: 18)
                    .foregroundStyle(design.inkMuted.color)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(runner)
                        .designFont(.bodyEmphasis, design)
                        .foregroundStyle(design.ink.color)
                        .fixedSize(horizontal: false, vertical: true)
                    Text(detail)
                        .designFont(.detail, design)
                        .foregroundStyle(design.inkMuted.color)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityElement(children: .combine)
                .identified("chat.native", label: runner, value: detail)
                control
            }
            if let refused {
                // The provider's own words for why the last stop did not
                // take; Stop beside them tries again.
                Text(refused)
                    .designFont(.detail, design)
                    .foregroundStyle(design.removed.color)
                    .fixedSize(horizontal: false, vertical: true)
                    .identified("chat.native.refused", label: refused)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 14)
        .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
    }

    /// How it ended, once it has: the line under the head says so in place
    /// of the reason there is no field.
    private var ended: String? {
        guard let cause = agentCard?.exitCause else { return nil }
        return ChatWords.exited(cause)
    }

    private var refused: String? {
        if let notDone = chat.parts.card?.notDone, case .stop = notDone.asked {
            return notDone.why.map(ChatWords.refusal) ?? ChatWords.notConfirmed
        }
        return nil
    }

    @ViewBuilder
    private var control: some View {
        if stop.working {
            Text("Stopping…")
                .designFont(.detail, design)
                .foregroundStyle(design.inkMuted.color)
                .fixedSize()
                .identified("chat.native.stopping", label: String(localized: "Stopping…"))
        } else if stop.ready != nil {
            Button { phone.press(stop) } label: {
                ActionLabel(String(localized: "Stop"), kind: .outline)
            }
            .buttonStyle(.amuxControl)
            .fixedSize()
            .identified("chat.native.stop", label: String(localized: "Stop"))
        }
    }
}

/// Each chip in a draft's field as VoiceOver and the driving door reach it,
/// and its ✕, whose target is grown to a thumb's: the field draws them, and
/// says where. Laid over the field.
struct DraftChipElements: View {
    let chips: [DraftChipPlace]
    let remove: (Int) -> Void

    init(chips: [DraftChipPlace], remove: @escaping (Int) -> Void) {
        self.chips = chips
        self.remove = remove
    }

    init(chips: [DraftChipPlace], field: DraftFieldHandle) {
        self.chips = chips
        self.remove = { field.remove(at: $0) }
    }

    var body: some View {
        ZStack(alignment: .topLeading) {
            ForEach(Array(chips.enumerated()), id: \.offset) { _, chip in
                Color.clear
                    .frame(width: chip.frame.width, height: chip.frame.height)
                    .accessibilityElement()
                    .accessibilityLabel(chip.label)
                    .identified("chat.attachment", label: chip.label)
                    .allowsHitTesting(false)
                    .offset(x: chip.frame.minX, y: chip.frame.minY)
                let reach = max(0, (44 - chip.cross.height) / 2).rounded(.up)
                Button { remove(chip.at) } label: {
                    Color.clear
                        .frame(width: chip.cross.width, height: chip.cross.height)
                        .contentShape(Rectangle())
                        .thumbTarget(x: reach, y: reach)
                }
                .buttonStyle(.amuxControl)
                .accessibilityLabel(String(localized: "Remove \(chip.label)"))
                .identified("chat.attachment.remove", label: String(localized: "Remove"))
                .reclaimingThumbTarget(x: reach, y: reach)
                .offset(x: chip.cross.minX, y: chip.cross.minY)
            }
        }
    }
}

/// What docks above the composer: the prompts the person sent that the
/// agent has not taken yet, queued (Send Now, Withdraw) or on their way
/// (Resend, Discard where one may not have arrived), each acted on where
/// it was typed. Everything else around the chat is in the overview.
struct ChatDock: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let composer: AmuxAppCore.ComposerView
    /// The agent's host, which a prompt waits for while the link is down.
    let host: String

    init(composer: AmuxAppCore.ComposerView, host: String = "") {
        self.composer = composer
        self.host = host
    }

    var body: some View {
        let queue = composer.queue
        let underway = composer.underway.filter { $0.prompt.lands == .queue || $0.discard.shown }
        if !queue.isEmpty || !underway.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(queue.enumerated()), id: \.offset) { index, item in
                    if index > 0 { rule }
                    queued(item, index: index)
                }
                ForEach(Array(underway.enumerated()), id: \.offset) { index, item in
                    if !queue.isEmpty || index > 0 { rule }
                    onItsWay(item, index: index)
                }
            }
            .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
            .identified("chat.dock")
        }
    }

    private var rule: some View {
        Rectangle().fill(design.hairline.color).frame(height: design.metrics.hairline)
    }

    // MARK: Prompts on their way

    private func queued(_ item: QueuedView, index: Int) -> some View {
        let id = "chat.queued.\(index)"
        let row = item.row
        return trayRow(
            text: ChatWords.text(of: row.text), state: ChatWords.queued(row), warn: false, id: id
        ) {
            Icon(.clock, size: 18)
                .foregroundStyle(design.inkMuted.color)
        } actions: {
            if item.sendNow.shown {
                icon(.circleArrowUp, String(localized: "Send Now"), id: "\(id).sendNow", enabled: item.sendNow.ready != nil) {
                    phone.press(item.sendNow)
                }
            }
            if item.withdraw.shown {
                icon(.pencil, String(localized: "Withdraw"), id: "\(id).withdraw", enabled: item.withdraw.ready != nil) {
                    phone.press(item.withdraw)
                }
            }
        }
    }

    /// A prompt of this client's on its way to the queue, drawn as queued
    /// already, or, when it may not have arrived, with Resend and Discard.
    private func onItsWay(_ item: UnderwayView, index: Int) -> some View {
        let id = "chat.underway.\(index)"
        let prompt = item.prompt
        let lost = prompt.underway == .mayNotHaveArrived
        return trayRow(
            text: ChatWords.text(of: prompt.text),
            state: ChatWords.underway(prompt.underway, host: host) ?? String(localized: "queued"),
            warn: lost, id: id
        ) {
            if lost {
                Icon(.circleAlert, size: 18)
                    .foregroundStyle(design.accent.color)
            } else {
                Icon(.clock, size: 18)
                    .foregroundStyle(design.inkMuted.color)
            }
        } actions: {
            if item.resend.shown {
                icon(.refreshCw, String(localized: "Resend"), id: "\(id).resend", enabled: item.resend.ready != nil) {
                    phone.press(item.resend)
                }
            }
            if item.discard.shown {
                icon(.x, String(localized: "Discard"), id: "\(id).discard", enabled: item.discard.ready != nil) {
                    phone.press(item.discard)
                }
            }
        }
    }

    /// A prompt on one line after its glyph, its state under it, and its
    /// acts as glyphs at the end of the row.
    private func trayRow<Glyph: View, Actions: View>(
        text: String, state: String, warn: Bool, id: String,
        @ViewBuilder glyph: () -> Glyph, @ViewBuilder actions: () -> Actions
    ) -> some View {
        HStack(alignment: .center, spacing: 12) {
            glyph().frame(width: 18)
            VStack(alignment: .leading, spacing: 2) {
                Text(text)
                    .designFont(.body, design)
                    .foregroundStyle(design.ink.color)
                    .lineLimit(1)
                Text(state)
                    .designFont(.caption, design)
                    .foregroundStyle(warn ? design.accent.color : design.inkFaint.color)
                    .lineLimit(2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 4)
            HStack(spacing: 0) { actions() }
                .padding(.trailing, -10)
        }
        .padding(.leading, 16)
        .padding(.trailing, 16)
        .padding(.vertical, 8)
        .frame(minHeight: 52)
        .accessibilityElement(children: .contain)
        .identified(id, label: text, value: state)
    }

    private func icon(
        _ glyph: AmuxIcon, _ title: String, id: String, enabled: Bool = true, action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Icon(glyph, size: 21)
                .foregroundStyle(enabled ? design.inkMuted.color : design.inkFaint.color)
                .frame(width: 40, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.amuxControl)
        .disabled(!enabled)
        .accessibilityLabel(title)
        .identified(id, label: title, enabled: enabled)
    }
}

/// What the plus offers: a photo or a file to attach, and the permission mode,
/// each one tap from the composer.
struct PlusCard: View {
    @Environment(\.design) private var design
    let runsOn: RunsOn?
    let onPickPhotos: () -> Void
    let onPickFiles: () -> Void
    let onTakePhoto: () -> Void
    let openPermissions: () -> Void

    var body: some View {
        VStack(spacing: 10) {
            HStack(spacing: 10) {
                tile(String(localized: "Photo"), id: "chat.attach.photo", action: onPickPhotos) {
                    Icon(.image, size: 29).foregroundStyle(design.ink.color)
                }
                if UIImagePickerController.isSourceTypeAvailable(.camera) {
                    tile(String(localized: "Camera"), id: "chat.attach.camera", action: onTakePhoto) {
                        Image(systemName: "camera")
                            .font(.system(size: 23, weight: .regular))
                            .foregroundStyle(design.ink.color)
                            .frame(height: 29)
                    }
                }
                tile(String(localized: "File"), id: "chat.attach.file", action: onPickFiles) {
                    Icon(.file, size: 29).foregroundStyle(design.ink.color)
                }
            }
            if let runsOn, !runsOn.permissions.isEmpty {
                permissions(runsOn)
            }
        }
        .padding(10)
        .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
        .identified("chat.plus")
    }

    private func permissions(_ runsOn: RunsOn) -> some View {
        let current = runsOn.permissions.first { $0.choice.current }.map { ChatWords.permission($0.choice) }
        let label = current.map { String(localized: "Permissions · \($0)") } ?? String(localized: "Permissions")
        return Button(action: openPermissions) {
            HStack(spacing: 12) {
                Icon(.lock, size: 21)
                    .foregroundStyle(design.ink.color)
                    .frame(width: 20)
                Text("Permissions")
                    .designFont(.body, design)
                    .foregroundStyle(design.ink.color)
                    .lineLimit(1)
                    .layoutPriority(2)
                Spacer(minLength: 8)
                if let current {
                    Text(verbatim: current)
                        .designFont(.monoSmall, design)
                        .foregroundStyle(design.inkMuted.color)
                        .lineLimit(1)
                        .layoutPriority(1)
                }
                Icon(.chevronRight, size: 16)
                    .foregroundStyle(design.inkFaint.color)
            }
            .padding(.horizontal, 16)
            .frame(maxWidth: .infinity, minHeight: 52)
            .background(
                RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                    .fill(design.sunken.color))
            .contentShape(Rectangle())
        }
        .buttonStyle(.amuxControl)
        .identified("chat.permissions", label: label)
    }

    private func tile<Glyph: View>(
        _ title: String, id: String, action: @escaping () -> Void, @ViewBuilder glyph: () -> Glyph
    ) -> some View {
        Button(action: action) {
            VStack(spacing: 8) {
                glyph()
                Text(title)
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
            }
            .frame(maxWidth: .infinity, minHeight: 84)
            .background(
                RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                    .fill(design.sunken.color))
            .contentShape(Rectangle())
        }
        .buttonStyle(.amuxControl)
        .identified(id, label: title)
    }
}

/// The agent's commands matching the "/word" or "$word" being typed, one
/// row each; a tap puts the command in the draft.
struct SlashRows: View {
    @Environment(\.design) private var design
    let commands: [CommandOffer]
    let pick: (CommandOffer) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(commands, id: \.command.name) { offer in
                let command = offer.command
                Button { pick(offer) } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text(verbatim: command.sigil + command.name)
                                .designFont(.mono, design)
                                .foregroundStyle(design.ink.color)
                                .lineLimit(1)
                            if !command.argumentHint.isEmpty {
                                Text(verbatim: command.argumentHint)
                                    .designFont(.monoSmall, design)
                                    .foregroundStyle(design.inkFaint.color)
                                    .lineLimit(1)
                            }
                            Spacer(minLength: 0)
                        }
                        if !command.description.isEmpty {
                            Text(verbatim: command.description)
                                .designFont(.detail, design)
                                .foregroundStyle(design.inkMuted.color)
                                .lineLimit(1)
                        }
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.amuxControl)
                .accessibilityLabel(ChatWords.command(command))
                .identified("chat.slash.\(command.name)", label: ChatWords.command(command))
            }
        }
        .padding(.vertical, 4)
        .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous), as: .glass)
    }
}

/// Stands in place of the composer when the agent cannot take a message
/// until something outside this chat changes: its sign-in.
struct FootCard: View {
    @Environment(\.design) private var design
    let kind: String
    let title: String
    let detail: String

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Icon(.circleAlert)
                .foregroundStyle(design.accent.color)
            VStack(alignment: .leading, spacing: 3) {
                Text(title)
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                if !detail.isEmpty {
                    Text(ChatWords.withCode(detail))
                        .designFont(.detail, design)
                        .foregroundStyle(design.inkMuted.color)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(16)
        .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
        .identified("chat.foot.\(kind)", label: title, value: ChatWords.withoutCodeMarks(detail))
    }
}

/// The model pill is a leaf of its own, so a settings change does not
/// invalidate `ComposerBox` or re-measure its `TextField`.
private struct ComposerModelChip: View {
    let chat: ChatMirror
    let openSettings: () -> Void
    let accessibilityRow: Bool

    var body: some View {
        if let runsOn = chat.parts.card?.runsOn, let chip = pillWords(runsOn) {
            let pill = modelChip(
                chip,
                warns: runsOn.controls.permission?.neverAsks == true,
                enabled: runsOn.settings.ready != nil)
            if accessibilityRow {
                pill.frame(maxWidth: .infinity, alignment: .leading)
            } else {
                pill
            }
        }
    }

    private func pillWords(_ runsOn: RunsOn) -> (model: String, detail: String, unusual: [String])? {
        if let chip = ChatWords.chip(runsOn.controls) { return chip }
        guard runsOn.settings.shown, let name = chat.parts.agent.card?.providerName else { return nil }
        return (name, "", [])
    }

    private func modelChip(
        _ chip: (model: String, detail: String, unusual: [String]), warns: Bool, enabled: Bool
    ) -> some View {
        let label = ([chip.model, chip.detail] + chip.unusual).filter { !$0.isEmpty }
            .joined(separator: " · ")
        let provider = chat.parts.agent.card.map { ProviderLabel(provider: $0.provider, name: $0.providerName) }
        return Button(action: openSettings) {
            ModelPill(
                provider: provider, name: chip.model, detail: chip.detail,
                unusual: chip.unusual, warns: warns)
                .thumbTarget(y: ComposerBox.reach)
        }
        .buttonStyle(.amuxControl)
        .disabled(!enabled)
        .identified("chat.model", label: label)
        .reclaimingThumbTarget(y: ComposerBox.reach)
        // Ahead of the gap after it: the chip shortens its words only once
        // the row has no room left beside the buttons.
        .layoutPriority(1)
    }
}

/// What the composer says it runs: the provider's mark, then the model in
/// ink and its effort quieter after a space, as the Mac says them
/// ("Opus 5.5 High"); a permission or mode out of the usual after a dot.
struct ModelPill: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var typeSize
    let provider: ProviderLabel?
    let name: String
    let detail: String
    let unusual: [String]
    let warns: Bool

    var body: some View {
        if typeSize.isAccessibilitySize {
            marked {
                words(name, detail: detail, joint: "\u{00A0}· ")
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.vertical, 6)
            .frame(minHeight: ComposerBox.round)
            .background {
                RoundedRectangle(cornerRadius: ComposerBox.round / 2, style: .continuous)
                    .fill(design.sunken.color)
            }
        } else {
            // The chip is fitted whole, not its words inside it: a stack
            // hands each part what is left after the others, and for a text
            // whose width is a third of a point that comes back a rounding
            // short, so the words would read as not fitting the very room
            // that was made for them.
            ViewThatFits(in: .horizontal) {
                marked { words(name, detail: detail) }
                marked { words(name) }
                marked {
                    HStack(spacing: 0) {
                        Text(verbatim: name)
                            .foregroundStyle(design.ink.color)
                            .truncationMode(.tail)
                            .frame(minWidth: 52, alignment: .leading)
                        words("", after: true).layoutPriority(1)
                    }
                }
            }
            .lineLimit(1)
            .frame(minHeight: ComposerBox.round)
            .background { Capsule().fill(design.sunken.color) }
        }
    }

    /// `content` between the provider's mark, which says what the agent is
    /// before what it runs, and the chevron.
    private func marked(@ViewBuilder _ content: () -> some View) -> some View {
        HStack(spacing: 5) {
            if let provider, ProviderMarks.has(provider.provider) {
                ProviderMarkView(provider: provider.provider, name: provider.name, size: 13)
            }
            content().designFont(.caption, design)
            Icon(.chevronDown, size: 12)
                .foregroundStyle(design.inkFaint.color)
        }
        .padding(.horizontal, 12)
    }

    private func words(
        _ name: String, detail: String = "", after: Bool = false, joint: String = " · "
    ) -> some View {
        var led = after || !name.isEmpty
        var words = Text(verbatim: name).foregroundStyle(design.ink.color)
        if !detail.isEmpty {
            words = words + Text(verbatim: (led ? " " : "") + detail).foregroundStyle(design.inkMuted.color)
            led = true
        }
        for (index, word) in unusual.enumerated() {
            let red = warns && index == 0
            words = words + Text(verbatim: (led ? joint : "") + word)
                .foregroundStyle(red ? design.removed.color : design.ink.color)
            led = true
        }
        return words.truncationMode(.tail)
    }
}

// MARK: - Core-backed composer text field

/// Reaches the active composer text view from outside: commits IME composition
/// before a button press, reports caret position, and removes chips by index.
@MainActor
final class CoreComposerHandle {
    fileprivate weak var view: CoreComposerTextView?

    func finish() { view?.finish() }
    func remove(at index: Int) { view?.remove(at: index) }
    func caret() -> UInt32? { view?.caret() }
}

/// An attachment chip backed by `AmuxAppCore.Chip` and conforming to `FilePiece`
/// so `CoreField` round-trips its `FileId` across every edit.
@MainActor
final class CoreFileChip: NSTextAttachment, FilePiece, @unchecked Sendable {
    let chip: Chip
    var file: FileId { chip.file }
    let below: CGFloat
    private let height: CGFloat
    private let style: ChipStyle
    private let bytes: @MainActor (BlobRef) -> Data?
    private let name: NSAttributedString
    private let detail: NSAttributedString
    private let natural: CGFloat
    private let detailWidth: CGFloat

    init(_ chip: Chip, style: ChipStyle, bytes: @escaping @MainActor (BlobRef) -> Data?) {
        self.chip = chip
        self.style = style
        self.bytes = bytes
        height = ceil(style.words.ascender - style.words.descender)
        below = ceil(-style.words.descender)
        let parts = ChatWords.chipParts(chip.view)
        let middle = NSMutableParagraphStyle()
        middle.lineBreakMode = .byTruncatingMiddle
        name = NSAttributedString(
            string: parts.name.split(whereSeparator: \.isNewline).joined(separator: " "),
            attributes: [.font: style.name, .foregroundColor: style.ink, .paragraphStyle: middle])
        detail = NSAttributedString(string: parts.detail, attributes: [.font: style.detail, .foregroundColor: style.faint])
        detailWidth = detail.length == 0 ? 0 : ceil(detail.size().width) + 5
        let lead = height + 1
        natural = lead + ceil(name.size().width) + detailWidth + height
        super.init(data: nil, ofType: nil)
        accessibilityLabel = ChatWords.chip(chip.view)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not kept in an archive") }

    func cross(in box: CGRect) -> CGRect {
        CGRect(x: box.maxX - height, y: box.minY, width: height, height: box.height)
    }

    override func attachmentBounds(
        for textContainer: NSTextContainer?, proposedLineFragment lineFrag: CGRect, glyphPosition position: CGPoint,
        characterIndex charIndex: Int
    ) -> CGRect {
        let room = max(60, lineFrag.width - 2 * (textContainer?.lineFragmentPadding ?? 0))
        return CGRect(x: 0, y: -below, width: min(natural, room), height: height)
    }

    override func image(
        forBounds imageBounds: CGRect, textContainer: NSTextContainer?, characterIndex charIndex: Int
    ) -> UIImage? {
        let redraw = CoreChipRedraw(textContainer?.layoutManager, at: charIndex)
        nonisolated(unsafe) let attachment = self
        return MainActor.assumeIsolated { attachment.draw(imageBounds.size, ready: redraw.callAsFunction) }
    }

    @MainActor
    private func draw(_ size: CGSize, ready: @escaping @MainActor () -> Void) -> UIImage {
        let traits = UITraitCollection.current
        let format = UIGraphicsImageRendererFormat.preferred()
        format.scale = traits.displayScale > 0 ? traits.displayScale : 3
        format.opaque = false
        var picture: CGImage?
        if let blob = chip.view.pictured { picture = Thumbnail.picture(blob, bytes: bytes, ready: ready) }
        return UIGraphicsImageRenderer(size: size, format: format).image { _ in
            traits.performAsCurrent {
                let frame = CGRect(origin: .zero, size: size)
                let shape = UIBezierPath(roundedRect: frame.insetBy(dx: 0.5, dy: 0.5), cornerRadius: 6)
                style.fill.setFill()
                shape.fill()
                style.border.setStroke()
                shape.lineWidth = 1
                shape.stroke()
                let well = CGRect(x: 0, y: 0, width: height, height: height)
                if let picture {
                    let side = height - 6
                    let box = CGRect(x: 3, y: 3, width: side, height: side)
                    ChipDrawing.fill(box, with: picture, radius: 3)
                } else {
                    ChipDrawing.symbol(
                        ChatWords.chipGlyph(chip.view), size: min(13, height * 0.55), in: well, tint: style.muted)
                }
                let words = CGRect(
                    x: height + 1, y: 0, width: max(0, size.width - height - 1 - height - detailWidth),
                    height: size.height)
                ChipDrawing.words(name, font: style.name, in: words, capsOf: style.name)
                if detail.length > 0 {
                    ChipDrawing.words(
                        detail, font: style.detail,
                        in: CGRect(x: words.maxX + 5, y: 0, width: detailWidth - 5, height: size.height),
                        capsOf: style.name)
                }
                ChipDrawing.symbol(.x, size: min(10, height * 0.42), in: cross(in: frame), tint: style.muted)
            }
        }
    }
}

private final class CoreChipRedraw: @unchecked Sendable {
    private weak var manager: NSLayoutManager?
    private let at: Int

    init(_ manager: NSLayoutManager?, at: Int) {
        self.manager = manager
        self.at = at
    }

    @MainActor func callAsFunction() {
        manager?.invalidateDisplay(forCharacterRange: NSRange(location: at, length: 1))
    }
}

/// The composer's `UITextView` driven directly by `AmuxMirror.CoreField`:
/// words and `CoreFileChip`s round-trip through `Act.composer(id, .write(...))`.
private struct CoreComposerField: UIViewRepresentable {
    @Environment(\.phone) private var phone
    let chat: ChatMirror
    let placeholder: String
    let lines: ClosedRange<Int>
    let handle: CoreComposerHandle
    let design: Design
    let typeSize: DynamicTypeSize
    @Binding var focused: Bool
    var identifier = "chat.field"
    var chipsMoved: ([DraftChipPlace]) -> Void = { _ in }

    func makeUIView(context: Context) -> CoreComposerTextView {
        CoreComposerTextView(chat: chat, phone: phone)
    }

    func makeCoordinator() -> Focus { Focus() }

    final class Focus {
        var wanted: Bool?
    }

    func updateUIView(_ view: CoreComposerTextView, context: Context) {
        view.phone = phone
        view.style(design: design, typeSize: typeSize)
        view.placeholder = placeholder
        view.accessibilityIdentifier = identifier
        view.chipsMoved = chipsMoved
        let binding = $focused
        let focus = context.coordinator
        view.focusChanged = { has in
            DispatchQueue.main.async { if binding.wrappedValue != has { binding.wrappedValue = has } }
        }
        handle.view = view
        view.bind(chat)
        if focus.wanted != focused {
            focus.wanted = focused
            view.wantsFocus = focused
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: CoreComposerTextView, context: Context) -> CGSize? {
        guard let width = proposal.width, width.isFinite, width > 0 else { return nil }
        // Read here so SwiftUI re-measures when core updates words or chips.
        _ = chat.composerStatic.field
        _ = chat.composerStatic.chips
        return CGSize(width: width, height: uiView.height(forWidth: width, lines: lines))
    }
}

@MainActor
private final class CoreComposerTextView: UITextView, UITextViewDelegate {
    var phone: PhoneDoing
    var chipsMoved: ([DraftChipPlace]) -> Void = { _ in }
    var focusChanged: (Bool) -> Void = { _ in }
    var placeholder = "" {
        didSet {
            guard placeholder != oldValue else { return }
            placeholderLabel.text = placeholder
            accessibilityLabel = placeholder
        }
    }
    var wantsFocus = false {
        didSet { DispatchQueue.main.async { [weak self] in self?.takeFocus() } }
    }

    private var chat: ChatMirror
    private var coreField: CoreField!
    private var lastRev: UInt64?
    private let undos = UndoManager()
    private let words = NSTextStorage()
    private let manager = NSLayoutManager()
    private let container = NSTextContainer(size: CGSize(width: 100, height: CGFloat.greatestFiniteMagnitude))
    private let placeholderLabel = UILabel()
    private var styled: (design: String, size: DynamicTypeSize)?
    private var plain: [NSAttributedString.Key: Any] = [:]
    private var design = Design.app
    private var typeSize = DynamicTypeSize.large
    private var chipStyle: ChipStyle?
    private var reveal = false
    private var shownChips: [DraftChipPlace] = []

    private var composer: AmuxAppCore.ComposerView { chat.composerStatic }

    init(chat: ChatMirror, phone: PhoneDoing) {
        self.chat = chat
        self.phone = phone
        container.lineFragmentPadding = 0
        container.widthTracksTextView = true
        manager.addTextContainer(container)
        words.addLayoutManager(manager)
        super.init(frame: .zero, textContainer: container)
        backgroundColor = .clear
        textContainerInset = UIEdgeInsets(top: Self.inset, left: 0, bottom: Self.inset, right: 0)
        isScrollEnabled = true
        alwaysBounceVertical = false
        showsVerticalScrollIndicator = true
        smartQuotesType = .no
        smartDashesType = .no
        smartInsertDeleteType = .no
        autocapitalizationType = .sentences
        dataDetectorTypes = []
        adjustsFontForContentSizeCategory = false
        delegate = self
        placeholderLabel.numberOfLines = 1
        placeholderLabel.isAccessibilityElement = false
        addSubview(placeholderLabel)
        let tap = UITapGestureRecognizer(target: self, action: #selector(tappedCross(_:)))
        crossTap.view = self
        tap.delegate = crossTap
        addGestureRecognizer(tap)
        style(design: .app, typeSize: .large)
        rebuildCoreField()
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in
            self.manager.invalidateDisplay(forCharacterRange: NSRange(location: 0, length: self.words.length))
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    static let inset: CGFloat = 3

    override var undoManager: UndoManager? { undos }

    override var accessibilityValue: String? {
        get { words.length == 0 ? super.accessibilityValue : wordsWithChips(words) }
        set { super.accessibilityValue = newValue }
    }

    private func rebuildCoreField() {
        coreField = CoreField(
            self, plain: plain,
            piece: { [unowned self] file in makePiece(file) },
            given: { [unowned self] in composer.field },
            typed: { [unowned self] words, rev in write(.typed(words: words, rev: rev)) })
        lastRev = composer.field?.rev
        if markedTextRange == nil { restyle() }
        resized()
    }

    private func makePiece(_ file: FileId) -> any FilePiece {
        guard let style = chipStyle else { preconditionFailure("style not initialized") }
        let chip = composer.chips.first(where: { $0.file == file })
            ?? Chip(file: file, view: .empty, attaching: false)
        return CoreFileChip(chip, style: style) { [weak self] blob in
            self?.phone.blob(blob.hash)
        }
    }

    func bind(_ next: ChatMirror) {
        if chat !== next {
            let switched = chat.id != next.id
            chat = next
            if switched { undos.removeAllActions() }
            lastRev = nil
            coreField.reset()
        }
        level()
    }

    func level() {
        let rev = composer.field?.rev
        coreField.level()
        let revChanged = rev != lastRev
        if revChanged {
            lastRev = rev
            if markedTextRange == nil { restyle() }
            resized()
        }
        guard markedTextRange == nil, let style = chipStyle else { return }
        var chipUpdated = false
        words.enumerateAttribute(.attachment, in: NSRange(location: 0, length: words.length)) { value, range, _ in
            guard let shown = value as? CoreFileChip,
                let chip = composer.chips.first(where: { $0.file == shown.file }), chip != shown.chip
            else { return }
            let replacement = CoreFileChip(chip, style: style) { [weak self] blob in
                self?.phone.blob(blob.hash)
            }
            words.addAttribute(.attachment, value: replacement, range: range)
            chipUpdated = true
        }
        if chipUpdated { setNeedsLayout() }
    }

    func finish() { coreField.finish() }

    func caret() -> UInt32 {
        coreField.finish()
        if selectedRange.length > 0 { replace(selectedRange, with: NSAttributedString()) }
        return coreField.caret
    }

    private func write(_ what: MessageAct) {
        phone.act(.composer(chat.id, .write(what)))
    }

    func textViewDidChange(_ textView: UITextView) { changed() }

    private func changed() {
        if markedTextRange == nil { restyle() }
        coreField.edited()
        let rev = composer.field?.rev
        if rev != lastRev {
            lastRev = rev
            if markedTextRange == nil { restyle() }
        }
        resized()
    }

    private func resized() {
        placeholderLabel.isHidden = words.length > 0
        reveal = true
        setNeedsLayout()
    }

    // MARK: - Styling

    func style(design: Design, typeSize: DynamicTypeSize) {
        guard styled.map({ $0.design != design.name || $0.size != typeSize }) ?? true else { return }
        styled = (design.name, typeSize)
        self.design = design
        self.typeSize = typeSize
        let font = design.uiFont(.body, at: typeSize)
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = 3
        plain = [.font: font, .foregroundColor: design.ink.uiColor, .paragraphStyle: paragraph]
        chipStyle = ChipStyle(
            words: font, ink: design.ink.uiColor, muted: design.inkMuted.uiColor, faint: design.inkFaint.uiColor,
            fill: design.raised.uiColor, border: design.hairline.uiColor, waiting: design.sunken.uiColor)
        tintColor = design.accent.uiColor
        placeholderLabel.font = font
        placeholderLabel.textColor = design.inkFaint.uiColor
        if coreField != nil { rebuildCoreField() }
        typingAttributes = plain
        setNeedsLayout()
    }

    private func restyle() {
        var at = 0
        words.beginEditing()
        for run in draftRuns(text: words.string) {
            let start = max(Int(run.start), at)
            let end = min(Int(run.end), words.length)
            guard start < end else { continue }
            if at < start { applyStyle(NSRange(location: at, length: start - at), plain) }
            applyStyle(NSRange(location: start, length: end - start), plain.merging(inkStyle(run.ink)) { $1 })
            at = end
        }
        if at < words.length { applyStyle(NSRange(location: at, length: words.length - at), plain) }
        words.endEditing()
        typingAttributes = plain
    }

    private func applyStyle(_ range: NSRange, _ wanted: [NSAttributedString.Key: Any]) {
        var at = range.location
        while at < NSMaxRange(range) {
            var same = NSRange()
            let has = words.attributes(at: at, longestEffectiveRange: &same, in: range)
            let differs = wanted.contains { key, value in
                (has[key] as? NSObject)?.isEqual(value) != true
            }
            if differs { words.addAttributes(wanted, range: same) }
            at = NSMaxRange(same)
        }
    }

    private func inkStyle(_ ink: DraftInk) -> [NSAttributedString.Key: Any] {
        var out: [NSAttributedString.Key: Any] = [:]
        if ink.mark || ink.rail {
            out[.foregroundColor] = design.inkFaint.uiColor
        } else if ink.code || ink.quote {
            out[.foregroundColor] = design.inkMuted.uiColor
        }
        let weight: UIFont.Weight = ink.bold ? .semibold : .regular
        if ink.code {
            out[.font] = design.uiCode(
                beside: .body, traits: UITraitCollection(preferredContentSizeCategory: Design.category(typeSize)),
                weight: weight, italic: ink.italic)
        } else if ink.bold || ink.italic {
            out[.font] = design.uiFont(.body, at: typeSize, weight: weight, italic: ink.italic)
        }
        return out
    }

    // MARK: - Layout

    private var lineHeight: CGFloat {
        let font = plain[.font] as? UIFont ?? .preferredFont(forTextStyle: .body)
        return font.lineHeight + 3
    }

    func height(forWidth width: CGFloat, lines: ClosedRange<Int>) -> CGFloat {
        let inner = max(1, width - textContainerInset.left - textContainerInset.right)
        if abs(container.size.width - inner) > 0.25 {
            container.size = CGSize(width: inner, height: .greatestFiniteMagnitude)
        }
        manager.ensureLayout(for: container)
        let used = words.length == 0 ? lineHeight : max(
            manager.usedRect(for: container).maxY,
            manager.extraLineFragmentTextContainer === container ? manager.extraLineFragmentRect.maxY : 0)
        let line = lineHeight
        let clamped = min(max(used, line * CGFloat(lines.lowerBound)), line * CGFloat(lines.upperBound))
        return ceil(clamped + textContainerInset.top + textContainerInset.bottom)
    }

    private var lastHeight: CGFloat = 0

    override func caretRect(for position: UITextPosition) -> CGRect {
        var caret = super.caretRect(for: position)
        let font = (typingAttributes[.font] as? UIFont) ?? font
        if let font { caret.size.height = min(caret.height, ceil(font.lineHeight)) }
        return caret
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        placeholderLabel.frame = CGRect(
            x: textContainerInset.left, y: textContainerInset.top,
            width: max(0, bounds.width - textContainerInset.left - textContainerInset.right), height: lineHeight)
        if abs(bounds.height - lastHeight) > 0.5 {
            lastHeight = bounds.height
            reveal = true
        }
        if reveal {
            reveal = false
            revealCaret()
        }
        tellChips()
    }

    private func revealCaret() {
        guard bounds.height > 0 else { return }
        manager.ensureLayout(for: container)
        let content = manager.usedRect(for: container).maxY + textContainerInset.top + textContainerInset.bottom
        if content <= bounds.height + 0.5 {
            if contentOffset != .zero { contentOffset = .zero }
            return
        }
        guard let range = selectedTextRange else { return }
        let caret = caretRect(for: range.end)
        guard !caret.isNull, !caret.isInfinite else { return }
        let low = caret.maxY + textContainerInset.bottom - bounds.height
        let high = caret.minY - textContainerInset.top
        var y = contentOffset.y
        if y < low { y = low }
        if y > high { y = high }
        y = min(max(0, y), max(0, contentSize.height - bounds.height))
        if abs(y - contentOffset.y) > 0.5 { contentOffset.y = y }
    }

    private func tellChips() {
        var places: [DraftChipPlace] = []
        let shown = bounds
        words.enumerateAttribute(.attachment, in: NSRange(location: 0, length: words.length)) { value, range, _ in
            guard let chip = value as? CoreFileChip else { return }
            let glyph = manager.glyphIndexForCharacter(at: range.location)
            let box = manager.attachmentBox(forGlyph: glyph, below: chip.below)
                .offsetBy(dx: textContainerInset.left, dy: textContainerInset.top)
            guard box.intersects(shown) else { return }
            let seen = box.offsetBy(dx: -contentOffset.x, dy: -contentOffset.y)
            places.append(DraftChipPlace(
                at: range.location, label: ChatWords.chip(chip.chip.view), frame: seen, cross: chip.cross(in: seen)))
        }
        guard places != shownChips else { return }
        shownChips = places
        let told = chipsMoved
        DispatchQueue.main.async { told(places) }
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) { tellChips() }

    // MARK: - Focus

    override func didMoveToWindow() {
        super.didMoveToWindow()
        takeFocus()
    }

    private func takeFocus() {
        guard window != nil else { return }
        if wantsFocus, !isFirstResponder {
            _ = becomeFirstResponder()
        } else if !wantsFocus, isFirstResponder {
            _ = resignFirstResponder()
        }
    }

    func textViewDidBeginEditing(_ textView: UITextView) { focusChanged(true) }
    func textViewDidEndEditing(_ textView: UITextView) { focusChanged(false) }

    // MARK: - Chips & Editing

    func replace(_ range: NSRange, with text: NSAttributedString) {
        let removed = words.attributedSubstring(from: range)
        let selection = selectedRange
        undos.registerUndo(withTarget: self) { view in
            view.replace(NSRange(location: range.location, length: text.length), with: removed)
            view.selectedRange = selection
        }
        inputDelegate?.textWillChange(self)
        words.replaceCharacters(in: range, with: text)
        inputDelegate?.textDidChange(self)
        selectedRange = NSRange(location: range.location + text.length, length: 0)
        changed()
    }

    func remove(at index: Int) {
        guard index < words.length, words.attribute(.attachment, at: index, effectiveRange: nil) is CoreFileChip
        else { return }
        replace(NSRange(location: index, length: 1), with: NSAttributedString())
    }

    private final class CrossTap: NSObject, UIGestureRecognizerDelegate {
        weak var view: CoreComposerTextView?

        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            MainActor.assumeIsolated {
                guard let view else { return false }
                return view.crossHit(recognizer.location(in: view)) != nil
            }
        }
    }

    private let crossTap = CrossTap()

    fileprivate func crossHit(_ point: CGPoint) -> Int? {
        guard manager.numberOfGlyphs > 0 else { return nil }
        let inContainer = CGPoint(x: point.x - textContainerInset.left, y: point.y - textContainerInset.top)
        let glyph = manager.glyphIndex(for: inContainer, in: container)
        let at = manager.characterIndexForGlyph(at: glyph)
        guard at < words.length,
            let chip = words.attribute(.attachment, at: at, effectiveRange: nil) as? CoreFileChip
        else { return nil }
        let box = manager.attachmentBox(forGlyph: glyph, below: chip.below)
        guard box.insetBy(dx: 0, dy: -6).contains(inContainer) else { return nil }
        let cross = chip.cross(in: box).insetBy(dx: -6, dy: -8)
        return cross.contains(inContainer) ? at : nil
    }

    @objc private func tappedCross(_ recognizer: UITapGestureRecognizer) {
        guard let at = crossHit(recognizer.location(in: self)) else { return }
        remove(at: at)
    }

    // MARK: - Paste & Copy

    var pasteboard = UIPasteboard.general

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if action == #selector(paste(_:)) { return pasteboard.hasStrings || pasteboard.hasImages }
        return super.canPerformAction(action, withSender: sender)
    }

    override func paste(_ sender: Any?) {
        if let pasted = pasteboard.string {
            let said = pasted
                .replacingOccurrences(of: "\r\n", with: "\n")
                .replacingOccurrences(of: "\r", with: "\n")
                .filter { $0 != "\u{FFFC}" }
            if pastesAsAttachment(pasted: said) {
                let before = words.string as NSString
                let loc = min(selectedRange.location, before.length)
                if loc > 0 {
                    let prev = UnicodeScalar(before.character(at: loc - 1))
                    if let prev, !CharacterSet.whitespacesAndNewlines.contains(prev) {
                        insertText(" ")
                    }
                }
                write(.attachText(text: said, at: caret()))
                level()
                let after = words.string as NSString
                let end = min(selectedRange.location, after.length)
                let needsTrail = end >= after.length || (UnicodeScalar(after.character(at: end)).map {
                    !CharacterSet.whitespacesAndNewlines.contains($0)
                } ?? true)
                if needsTrail {
                    insertText(" ")
                }
            } else {
                insertText(said)
            }
        } else if let picture = pasteboard.image, let png = picture.pngData() {
            let picked = phone.picked.bytes(png, name: freshName(), mime: "image/png")
            write(.attach(files: [picked], at: caret()))
            level()
        }
    }

    private func freshName() -> String {
        let taken = Set(composer.chips.compactMap { $0.view.pictured?.name })
        let name = String(localized: "Pasted image")
        return ([name + ".png"] + (2...max(2, taken.count + 2)).map { "\(name) \($0).png" })
            .first { !taken.contains($0) } ?? name + ".png"
    }

    override func copy(_ sender: Any?) {
        let text = words.attributedSubstring(from: selectedRange)
        guard text.length > 0 else { return }
        pasteboard.string = wordsWithChips(text)
    }

    override func cut(_ sender: Any?) {
        guard selectedRange.length > 0 else { return }
        copy(sender)
        replace(selectedRange, with: NSAttributedString())
    }

    private func wordsWithChips(_ text: NSAttributedString) -> String {
        var out = ""
        text.enumerateAttribute(.attachment, in: NSRange(location: 0, length: text.length)) { value, range, _ in
            if let chip = value as? CoreFileChip {
                out += "[\(ChatWords.chipParts(chip.chip.view).name)]"
            } else {
                out += (text.string as NSString).substring(with: range)
            }
        }
        return NativeText.asWritten(out)
    }
}
