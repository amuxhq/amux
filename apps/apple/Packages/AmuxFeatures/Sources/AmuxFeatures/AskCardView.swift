import AmuxAppCore
import AmuxDesign
import AmuxValues
import AmuxWords
import Foundation
import SwiftUI

/// The head ask, docked where the composer was. Every kind fills one
/// anatomy: the head (an accent mark with the kind's glyph, what it wants,
/// "1 of 3", and the ⋯ menu that always carries Stop), the subject verbatim
/// in a sunken box, why it asks, the choices it offers as rows stated as
/// outcomes, and a pair of buttons with the likely one filled.
public struct AskCardView: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let chat: ChatId
    let asks: AsksView
    /// Stops the turn, the only way past an ask this build cannot read.
    let stop: AmuxAppCore.Offer

    public init(chat: ChatId, asks: AsksView, stop: AmuxAppCore.Offer) {
        self.chat = chat
        self.asks = asks
        self.stop = stop
    }

    private var card: AskCard { asks.card }

    public var body: some View {
        Group {
            if case .sending = card.state {
                HStack(spacing: 10) {
                    Icon(.circleArrowUp, size: 20)
                        .foregroundStyle(design.inkMuted.color)
                    Text(String(localized: "Sending your answer · \(ChatWords.headline(card))"))
                        .designFont(.detail, design)
                        .foregroundStyle(design.ink.color)
                        .lineLimit(1)
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 13)
                .identified("ask.sending", label: ChatWords.headline(card))
            } else {
                VStack(alignment: .leading, spacing: 12) {
                    head
                    stateLine
                    if showsBody { AskBodyView(chat: chat, asks: asks, stop: stop) }
                }
                .padding(16)
            }
        }
        .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
        .id(card.key)
        .identified("ask", label: ChatWords.headline(card), value: stateName)
    }

    private var showsBody: Bool {
        switch card.state {
        case .open, .rejected: true
        case .sending, .notConfirmed, .dismissed: false
        }
    }

    private var stateName: String {
        switch card.state {
        case .open: "open"
        case .sending: "sending"
        case .rejected: "rejected"
        case .notConfirmed: "not-confirmed"
        case .dismissed: "dismissed"
        }
    }

    private var head: some View {
        HStack(alignment: .center, spacing: 10) {
            AskMark(glyph: AskMark.glyph(card.body))
            Text(ChatWords.headline(card))
                .designFont(.bodyEmphasis, design)
                .foregroundStyle(design.ink.color)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 6)
            if let position = ChatWords.position(card) {
                Text(position)
                    .designFont(.monoSmall, design)
                    .foregroundStyle(design.inkMuted.color)
                    .lineLimit(1)
                    .fixedSize()
            }
            MenuButton(
                name: String(localized: "More"), identifier: "ask.more",
                items: [MenuItem(
                    title: String(localized: "Interrupt"), icon: .circleStop,
                    destructive: true
                ) {
                    if stop.ready != nil {
                        phone.press(stop)
                    } else {
                        phone.act(.composer(chat, .stop))
                    }
                }]
            ) {
                Icon(.ellipsis, size: 17)
                    .foregroundStyle(design.inkMuted.color)
                    .frame(width: 28, height: 28)
                    .overlay(Circle().strokeBorder(design.hairline.color, lineWidth: 1))
                    .thumbTarget(x: 8, y: 8)
            }
            .reclaimingThumbTarget(x: 8, y: 8)
        }
    }

    @ViewBuilder
    private var stateLine: some View {
        switch card.state {
        case .rejected(let reason):
            let why = ChatWords.refusal(reason)
            Text(String(localized: "Not sent · \(why)"))
                .designFont(.detail, design)
                .foregroundStyle(design.accent.color)
                .fixedSize(horizontal: false, vertical: true)
                .identified("ask.rejected", label: why)
        case .notConfirmed:
            VStack(alignment: .leading, spacing: 12) {
                Text("Your answer was not confirmed. The connection dropped before the agent replied.")
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
                    .fixedSize(horizontal: false, vertical: true)
                ButtonPair {
                    choiceButton(
                        String(localized: "Resend"), kind: .primary, id: "ask.resend",
                        enabled: asks.resend.ready != nil
                    ) { phone.press(asks.resend) }
                    choiceButton(
                        String(localized: "Discard"), kind: .outline, id: "ask.discard",
                        enabled: asks.discard.ready != nil
                    ) { phone.press(asks.discard) }
                }
            }
        case .dismissed:
            Text("The agent exited with this open. Resume it to carry on.")
                .designFont(.detail, design)
                .foregroundStyle(design.inkMuted.color)
                .fixedSize(horizontal: false, vertical: true)
        case .open, .sending:
            EmptyView()
        }
    }
}

/// The accent circle an ask opens with, carrying its kind's glyph.
struct AskMark: View {
    @Environment(\.design) private var design
    let glyph: AmuxIcon

    var body: some View {
        Icon(glyph, size: 16)
            .foregroundStyle(design.onAccent.color)
            .frame(width: 24, height: 24)
            .background(Circle().fill(design.accent.color))
            .accessibilityHidden(true)
    }

    static func glyph(_ body: AskBody) -> AmuxIcon {
        switch body {
        case .command, .edit, .tool: .shield
        case .question: .circleHelp
        case .plan: .list
        case .form: .listChecks
        case .link: .link
        case .access: .lock
        case .unknown: .circleAlert
        }
    }
}

/// A full-width button on a card.
@MainActor
func choiceButton(
    _ title: String, kind: ActionLabel.Kind, id: String, enabled: Bool = true,
    action: @escaping () -> Void
) -> some View {
    Button(action: action) { ActionLabel(title, kind: kind, fill: true) }
        .buttonStyle(.amuxControl)
        .disabled(!enabled)
        .identified(id, label: title, enabled: enabled)
}

/// A card's buttons side by side, sharing the width equally, or one above
/// the other when their words do not fit side by side, as at the largest
/// text sizes.
struct ButtonPair<Content: View>: View {
    @ViewBuilder let content: () -> Content

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { content() }
            VStack(spacing: 8) { content() }
        }
    }
}

/// A card's content over its buttons. The content scrolls once the card is
/// given less height than it needs, as a long question is at a large text
/// size, and the buttons stay in sight under it; until then the card is
/// exactly as tall as what it holds.
struct PinnedFooter<Content: View, Footer: View>: View {
    @ViewBuilder let content: () -> Content
    @ViewBuilder let footer: () -> Footer
    @State private var height: CGFloat?

    /// How far the scrolling part reaches past the content on each side. A
    /// system switch draws its track a couple of points past the frame its
    /// Toggle is laid out in, and a scroll view clips to its own bounds, so
    /// without this room a switch at the end of a row lost its rounded end.
    static var overhang: CGFloat { 6 }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) { content() }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, Self.overhang)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(maxHeight: height)
            .padding(.horizontal, -Self.overhang)
            footer()
        }
    }
}

/// One offered choice as a row: a repeat mark, what happens, and under it how
/// far it reaches. A tap answers with it. The mark says the choice lasts
/// beyond this ask; a tick there read as a choice already made.
struct ChoiceRow: View {
    @Environment(\.design) private var design
    let title: String
    let detail: String?
    let id: String
    var enabled: Bool = true
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 12) {
                Icon(.repeat, size: 17)
                    .foregroundStyle(design.inkMuted.color)
                    .frame(width: 18)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .designFont(.body, design)
                        .foregroundStyle(design.ink.color)
                        .fixedSize(horizontal: false, vertical: true)
                    if let detail {
                        Text(detail)
                            .designFont(.monoSmall, design)
                            .foregroundStyle(design.inkMuted.color)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                Spacer(minLength: 4)
                Icon(.chevronRight, size: 16)
                    .foregroundStyle(design.inkFaint.color)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .frame(maxWidth: .infinity, minHeight: 50, alignment: .leading)
            .background {
                RoundedRectangle(cornerRadius: design.metrics.controlRadius + 2, style: .continuous)
                    .strokeBorder(design.hairline.color, lineWidth: 1)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.amuxControl)
        .disabled(!enabled)
        .accessibilityLabel([title, detail].compactMap { $0 }.joined(separator: ", "))
        .identified(id, label: [title, detail].compactMap { $0 }.joined(separator: " "), enabled: enabled)
    }
}

/// What an ask is about, verbatim, in a sunken mono box.
struct SubjectBox: View {
    @Environment(\.design) private var design
    let text: String
    var lines: Int? = 4
    /// An edit's added and removed line counts, at the end of its path.
    var counts: (added: UInt32, removed: UInt32)?
    /// Where a subject too long for its lines is cut. A path is cut in the
    /// middle, never at its end, so the file's name stays.
    var truncation: Text.TruncationMode = .tail

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(text)
                .designFont(.mono, design)
                .foregroundStyle(design.ink.color)
                .lineLimit(lines)
                .truncationMode(truncation)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
            if let counts {
                Spacer(minLength: 4)
                HStack(spacing: 5) {
                    Text(verbatim: "+\(counts.added)").foregroundStyle(design.added.color)
                    Text(verbatim: "−\(counts.removed)").foregroundStyle(design.removed.color)
                }
                .designFont(.monoSmall, design)
                .fixedSize()
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                .fill(design.sunken.color)
        }
        .identified("ask.subject", label: text)
    }
}

/// Keeps a SwiftUI text field's `@State` string in sync with a core `Given`.
private struct PhoneGivenSync: ViewModifier {
    @Environment(\.phone) private var phone
    let field: FieldId
    let given: Given
    @Binding var text: String
    @State private var rev: UInt64?

    func body(content: Content) -> some View {
        content
            .onChange(of: given.rev, initial: true) { _, now in
                guard now != rev else { return }
                rev = now
                text = given.words.text
            }
            .onChange(of: text) { _, now in
                guard let rev, now != given.words.text else { return }
                phone.act(fieldTyped(field: field, words: AmuxAppCore.Words(text: now, files: []), rev: rev))
            }
    }
}

/// The subject, why it asks, the offered choices and the buttons, driven by
/// `AmuxAppCore.AsksView`.
private struct AskBodyView: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let chat: ChatId
    let asks: AsksView
    let stop: AmuxAppCore.Offer
    @State private var wholeDiff = false
    @State private var noteText = ""
    @State private var replyText = ""

    private var card: AskCard { asks.card }

    private func field(_ askField: AskField) -> FieldId { .ask(chat, card.key, askField) }

    private func choice(_ outcome: ChoiceOutcome) -> AmuxValues.Choice {
        card.choices.first { $0.outcome == outcome }
            ?? AmuxValues.Choice(outcome: outcome, primary: false, takesNote: false, refuses: false)
    }

    private func choiceIndex(_ outcome: ChoiceOutcome) -> Int {
        card.choices.firstIndex { $0.outcome == outcome } ?? 0
    }

    var body: some View {
        if case .question(let asked) = card.body, let questions = asks.questions {
            // A question card scrolls and pins its own buttons, which change
            // from step to step.
            QuestionCard(chat: chat, asks: asks, questions: asked, offers: questions)
        } else {
            PinnedFooter {
                subject
                if asks.mode == .replyInstead, let replying = asks.replying {
                    ReplyStep(text: $replyText) { phone.press(asks.back) }
                        .modifier(PhoneGivenSync(field: field(.reply), given: replying.field, text: $replyText))
                } else if asks.mode == .denyNote, let note = asks.note {
                    noteRows(note)
                } else {
                    choiceRows
                    // An agent that takes the person's own words in place
                    // of any answer (an ACP agent's) offers them on every
                    // ask, a form's and a link's included.
                    if asks.reply.shown {
                        link(String(localized: "Reply instead"), id: "ask.reply", value: "") {
                            phone.press(asks.reply)
                        }
                    }
                }
            } footer: {
                if asks.mode == .replyInstead, let replying = asks.replying {
                    choiceButton(
                        String(localized: "Send reply"), kind: .primary, id: "ask.reply.send",
                        enabled: replying.send.ready != nil
                    ) { phone.press(replying.send) }
                } else if asks.mode == .denyNote, let note = asks.note {
                    noteButtons(note)
                } else {
                    choiceButtons
                }
            }
        }
    }

    // MARK: The subject and why

    @ViewBuilder
    private var subject: some View {
        switch card.body {
        case .command(let command, let cwd, let reason, let description):
            // In full: it is what is being allowed, and the card's body
            // scrolls when it runs long.
            SubjectBox(text: command, lines: nil)
            let purpose = [description.isEmpty ? reason : description,
                           cwd.isEmpty ? "" : String(localized: "in \(cwd)")]
                .filter { !$0.isEmpty }.joined(separator: " · ")
            if !purpose.isEmpty { why(purpose) }
        case .edit(let path, _, let added, let removed, let patch, _, let reason, _):
            SubjectBox(text: path, lines: 2, counts: (added, removed), truncation: .middle)
            let rows = DiffPreview.count(patch)
            if rows > 0 { DiffPreview(path: path, patch: patch, whole: wholeDiff) }
            if rows > DiffPreview.lines {
                link(wholeDiff ? String(localized: "Show less") : String(localized: "Show the whole diff"),
                     id: "ask.diff", value: wholeDiff ? "open" : "folded") { wholeDiff.toggle() }
            }
            if !reason.isEmpty { why(reason) }
        case .tool(_, _, let arguments):
            if !arguments.isEmpty { SubjectBox(text: arguments, lines: 8) }
        case .question:
            EmptyView()
        case .plan:
            // The plan reads under its own heading in the chat; the card is
            // only the decision.
            EmptyView()
        case .form(_, let message, _):
            if !message.isEmpty { why(message) }
        case .link(_, let message, let url, let localPage):
            if !message.isEmpty { why(message) }
            SubjectBox(text: url, lines: 2)
            // The phone reads `localhost` as itself: the page opens only on
            // the agent's machine.
            if let device = asks.link?.onlyOn {
                why(String(localized: "This page is on \(device). Open the link in a browser there."))
            } else if localPage {
                why(String(localized: "This page is on the agent’s device. Open the link in a browser there."))
            }
        case .access(let reason, let read, let write, let network, let hosts):
            if !reason.isEmpty { why(reason) }
            VStack(spacing: 0) {
                ForEach(write, id: \.self) { path in fact(String(localized: "Write to"), path) }
                ForEach(read, id: \.self) { path in fact(String(localized: "Read"), path) }
                if network {
                    fact(
                        String(localized: "Network access"),
                        hosts.isEmpty ? String(localized: "Any host") : hosts.joined(separator: ", "))
                }
            }
            .padding(.horizontal, 14)
            .background {
                RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                    .fill(design.sunken.color)
            }
        case .unknown:
            why(String(localized: "The agent is asking something this version of amux can’t read. Interrupt the turn to move on."))
        }
    }

    private func why(_ text: String) -> some View {
        Text(text)
            .designFont(.detail, design)
            .foregroundStyle(design.inkMuted.color)
            .fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
    }

    /// One thing an access request asks for, on its own line.
    private func fact(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(label)
                .designFont(.body, design)
                .foregroundStyle(design.ink.color)
            Spacer(minLength: 6)
            Text(value)
                .designFont(.monoSmall, design)
                .foregroundStyle(design.inkMuted.color)
                .lineLimit(2)
                .multilineTextAlignment(.trailing)
        }
        .padding(.vertical, 11)
    }

    private func link(_ title: String, id: String, value: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Text(title)
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                Icon(.chevronRight, size: 14)
                    .foregroundStyle(design.inkMuted.color)
            }
            .thumbTarget(x: 4, y: 12)
        }
        .buttonStyle(.amuxControl)
        .identified(id, label: title, value: value)
        .reclaimingThumbTarget(x: 4, y: 12)
    }

    // MARK: The choices

    /// What the card offers above its buttons: scope rows, a plan's switch,
    /// how long a grant lasts, a form's fields.
    @ViewBuilder
    private var choiceRows: some View {
        switch card.body {
        case .plan: planRows
        case .access: accessRows
        case .form(_, _, let asked): formRows(asked)
        case .command, .edit, .tool: permissionRows
        case .question, .link, .unknown: EmptyView()
        }
    }

    /// The buttons that answer, pinned under whatever scrolls.
    @ViewBuilder
    private var choiceButtons: some View {
        switch card.body {
        case .question: EmptyView()
        case .plan: planButtons
        case .access: accessButtons
        case .form: formButtons
        case .link: linkButtons
        case .unknown:
            choiceButton(String(localized: "Interrupt"), kind: .outline, id: "ask.stop", enabled: stop.ready != nil) {
                phone.press(stop)
            }
        case .command, .edit, .tool: permissionButtons
        }
    }

    /// The scopes the agent offered, as rows above Allow and Deny.
    @ViewBuilder
    private var permissionRows: some View {
        if !asks.others.isEmpty {
            VStack(spacing: 8) {
                ForEach(Array(asks.others.enumerated()), id: \.offset) { _, other in
                    let index = choiceIndex(other.outcome)
                    let row = ChatWords.scopeRow(choice(other.outcome))
                    ChoiceRow(title: row.title, detail: row.detail, id: "ask.choice.\(index)", enabled: other.press.ready != nil) {
                        phone.press(other.press)
                    }
                }
            }
        }
    }

    /// Allow beside Deny. Deny opens its own step when there are several
    /// refusals (`asks.refuse` shown); a single refusal goes through `asks.refusals[0]`.
    private var permissionButtons: some View {
        ButtonPair {
            if let main = asks.main {
                let idx = choiceIndex(main.outcome)
                choiceButton(
                    ChatWords.button(choice(main.outcome)), kind: .primary, id: "ask.choice.\(idx)",
                    enabled: main.press.ready != nil
                ) { phone.press(main.press) }
            }
            if asks.refuse.shown {
                choiceButton(String(localized: "Deny…"), kind: .outline, id: "ask.deny", enabled: asks.refuse.ready != nil) {
                    phone.press(asks.refuse)
                }
            } else if let deny = asks.refusals.first {
                let c = choice(deny.outcome)
                let idx = choiceIndex(deny.outcome)
                choiceButton(
                    c.takesNote ? ChatWords.choice(c) : ChatWords.button(c),
                    kind: .outline,
                    id: c.takesNote ? "ask.deny" : "ask.choice.\(idx)",
                    enabled: deny.press.ready != nil
                ) { phone.press(deny.press) }
            }
        }
    }

    /// The switch to the permission the agent offers to move to as the work
    /// starts.
    @ViewBuilder
    private var planRows: some View {
        if let sw = asks.switch {
            let title = ChatWords.planSwitch(choice(sw.with))
            let binding = phone.flip(sw.on, sw.turn)
            Toggle(isOn: binding) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(title)
                        .designFont(.body, design)
                        .foregroundStyle(design.ink.color)
                        .fixedSize(horizontal: false, vertical: true)
                    Text("As the work starts")
                        .designFont(.monoSmall, design)
                        .foregroundStyle(design.inkMuted.color)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .tint(design.accent.color)
            .disabled(sw.turn.ready == nil)
            .oneSwitch(String(localized: "\(title), As the work starts"), isOn: binding)
            .identified("ask.plan.auto", value: sw.on ? "on" : "off")
        } else if let main = asks.main, case .approvePlan(let mode, let name) = main.outcome,
                  !mode.isEmpty || !name.isEmpty
        {
            let caption = ChatWords.planSwitches(choice(main.outcome))
            Text(caption)
                .designFont(.detail, design)
                .foregroundStyle(design.inkMuted.color)
                .lineLimit(1)
                .identified("ask.plan.switches", label: caption)
        }
    }

    /// Approve, and Send back.
    private var planButtons: some View {
        ButtonPair {
            if let main = asks.main {
                choiceButton(
                    String(localized: "Approve"), kind: .primary, id: "ask.approve",
                    enabled: main.press.ready != nil
                ) { phone.press(main.press) }
            }
            if asks.refuse.shown {
                choiceButton(
                    String(localized: "Send back…"), kind: .outline, id: "ask.deny",
                    enabled: asks.refuse.ready != nil
                ) { phone.press(asks.refuse) }
            } else {
                ForEach(Array(asks.refusals.enumerated()), id: \.offset) { _, refusal in
                    let idx = choiceIndex(refusal.outcome)
                    choiceButton(
                        ChatWords.choice(choice(refusal.outcome)), kind: .outline, id: "ask.choice.\(idx)",
                        enabled: refusal.press.ready != nil
                    ) { phone.press(refusal.press) }
                }
            }
        }
    }

    /// For this turn or this session.
    @ViewBuilder
    private var accessRows: some View {
        if let sw = asks.switch {
            Picker(String(localized: "How long"), selection: phone.flip(sw.on, sw.turn)) {
                Text("This turn").tag(false)
                Text("This session").tag(true)
            }
            .pickerStyle(.segmented)
            .disabled(sw.turn.ready == nil)
            .identified("ask.grant.length", value: sw.on ? "session" : "turn")
        }
    }

    /// Grant, or deny.
    private var accessButtons: some View {
        ButtonPair {
            if let main = asks.main {
                choiceButton(
                    String(localized: "Grant"), kind: .primary, id: "ask.grant",
                    enabled: main.press.ready != nil
                ) { phone.press(main.press) }
            }
            if asks.refuse.shown {
                choiceButton(
                    String(localized: "Deny…"), kind: .outline, id: "ask.deny",
                    enabled: asks.refuse.ready != nil
                ) { phone.press(asks.refuse) }
            } else {
                ForEach(Array(asks.refusals.enumerated()), id: \.offset) { _, refusal in
                    let idx = choiceIndex(refusal.outcome)
                    choiceButton(
                        ChatWords.choice(choice(refusal.outcome)), kind: .outline, id: "ask.choice.\(idx)",
                        enabled: refusal.press.ready != nil
                    ) { phone.press(refusal.press) }
                }
            }
        }
    }

    /// Native fields from the tool server's schema, validated by the core.
    private func formRows(_ asked: [FormField]) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            ForEach(Array(zip(asked, asks.form).enumerated()), id: \.offset) { index, pair in
                FormFieldRow(field: pair.0, view: pair.1, id: field(.form(UInt32(index))))
            }
        }
    }

    private var formButtons: some View {
        ButtonPair {
            if let main = asks.main {
                choiceButton(
                    String(localized: "Submit"), kind: .primary, id: "ask.submit",
                    enabled: main.press.ready != nil
                ) { phone.press(main.press) }
            }
            ForEach(Array(asks.refusals.enumerated()), id: \.offset) { _, refusal in
                let idx = choiceIndex(refusal.outcome)
                choiceButton(
                    ChatWords.choice(choice(refusal.outcome)), kind: .outline, id: "ask.choice.\(idx)",
                    enabled: refusal.press.ready != nil
                ) { phone.press(refusal.press) }
            }
        }
    }

    /// Open the link, then say it is done. A link that is not a web page or
    /// an email address has no Open button; its address is still shown.
    @ViewBuilder
    private var linkButtons: some View {
        if let linkState = asks.link {
            VStack(spacing: 8) {
                if linkState.open.shown, !linkState.opened {
                    choiceButton(
                        String(localized: "Open link"), kind: .primary, id: "ask.open",
                        enabled: linkState.open.ready != nil
                    ) { phone.press(linkState.open) }
                }
                ButtonPair {
                    if let main = asks.main {
                        let idx = choiceIndex(main.outcome)
                        choiceButton(
                            ChatWords.choice(choice(main.outcome)),
                            kind: linkState.opened ? .primary : .outline,
                            id: "ask.choice.\(idx)",
                            enabled: main.press.ready != nil
                        ) { phone.press(main.press) }
                    }
                    ForEach(Array(asks.refusals.enumerated()), id: \.offset) { _, refusal in
                        let idx = choiceIndex(refusal.outcome)
                        choiceButton(
                            ChatWords.choice(choice(refusal.outcome)), kind: .outline, id: "ask.choice.\(idx)",
                            enabled: refusal.press.ready != nil
                        ) { phone.press(refusal.press) }
                    }
                }
            }
        }
    }

    /// The deny step, or the note a plan's send-back needs.
    @ViewBuilder
    private func noteRows(_ note: NoteView) -> some View {
        if let given = note.field {
            VStack(alignment: .leading, spacing: 10) {
                HStack(alignment: .firstTextBaseline) {
                    Text(note.required ? String(localized: "What should change") : String(localized: "Tell it why (optional)"))
                        .designFont(.monoSmall, design)
                        .foregroundStyle(design.inkMuted.color)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 6)
                    backButton
                }
                TextField("", text: $noteText, axis: .vertical)
                    .lineLimit(2...6)
                    .designFont(.body, design)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                    .background {
                        RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                            .fill(design.raised.color)
                            .strokeBorder(design.ink.color, lineWidth: 1)
                    }
                    .accessibilityLabel(note.required ? String(localized: "What should change") : String(localized: "Tell it why (optional)"))
                    .identified("ask.note", value: noteText)
                    .modifier(PhoneGivenSync(field: field(.note), given: given, text: $noteText))
            }
        } else {
            HStack {
                Spacer()
                backButton
            }
        }
    }

    /// The choices that end the note step side by side.
    private func noteButtons(_ note: NoteView) -> some View {
        let items: [(offer: AnswerOffer, primary: Bool)] =
            [(note.send, true)] + note.others.map { ($0, false) }
        return ButtonPair {
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                let idx = choiceIndex(item.offer.outcome)
                let base = choice(item.offer.outcome)
                let plain = AmuxValues.Choice(
                    outcome: base.outcome, primary: base.primary, takesNote: false, refuses: base.refuses)
                choiceButton(
                    ChatWords.choice(plain),
                    kind: item.primary ? .primary : .outline,
                    id: "ask.choice.\(idx)",
                    enabled: item.offer.press.ready != nil
                ) { phone.press(item.offer.press) }
            }
        }
    }

    private var backButton: some View {
        Button { phone.press(asks.back) } label: {
            Text("Back")
                .designFont(.detail, design)
                .foregroundStyle(design.inkMuted.color)
                .thumbTarget(x: 6, y: 12)
        }
        .buttonStyle(.amuxControl)
        .identified("ask.note.back", label: String(localized: "Back"))
        .reclaimingThumbTarget(x: 6, y: 12)
    }
}

/// A short diff inline, green and red, with the whole of it one tap away.
/// Where each hunk starts reads as its first line in the new file. Each
/// file's code is coloured as that file reads, hunk by hunk and each side
/// of a change read apart, as the shared view colours it.
struct DiffPreview: View {
    @Environment(\.design) private var design
    static let lines = 12
    /// How strongly a changed line's green or red lies under it: enough to
    /// read as a change, light enough that its code's colours still read.
    static let wash = 0.12
    /// The most an opened diff draws.
    static let most = 400
    /// The edit's file, which names the language of the patch of a
    /// one-file edit, whose part carries no file of its own.
    let path: String
    let patch: [FilePatch]
    let whole: Bool

    /// One drawn row of a file's part: its header in a patch of several
    /// files, where a hunk starts, a break before a hunk the provider gave
    /// no start for, or a line, by its place among the file's lines.
    enum Row: Hashable {
        case file(FileRow)
        case start(newLine: UInt32)
        case gap
        case line(Int)
    }

    /// A file's part as rows, its hunks drawn exactly as the shared view
    /// handed them.
    static func rows(_ file: FilePatch) -> [Row] {
        var rows: [Row] = file.file.map { [.file($0)] } ?? []
        var index = 0
        for (number, hunk) in file.hunks.enumerated() {
            if let start = hunk.start {
                rows.append(.start(newLine: start.new))
            } else if number > 0 {
                rows.append(.gap)
            }
            for _ in hunk.lines {
                rows.append(.line(index))
                index += 1
            }
        }
        return rows
    }

    /// How many rows the whole patch draws, which decides whether it folds.
    static func count(_ patch: [FilePatch]) -> Int {
        patch.reduce(0) { $0 + rows($1).count }
    }

    var body: some View {
        // The rows each file has room for: the first `limit` of the patch.
        let shares = patch.reduce(into: (left: whole ? Self.most : Self.lines, rows: [[Row]]())) { out, file in
            let rows = Array(Self.rows(file).prefix(out.left))
            out.left -= rows.count
            out.rows.append(rows)
        }.rows
        ScrollView(.horizontal) {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(patch.enumerated()), id: \.offset) { index, file in
                    // Every file's part is asked for, shown or folded away,
                    // so opening the diff asks for nothing new.
                    FileDiff(path: file.file?.path ?? path, hunks: file.hunks, rows: shares[index])
                }
            }
            .padding(.vertical, 6)
        }
        .scrollIndicators(.hidden)
        .background {
            RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                .fill(design.sunken.color)
        }
        .clipShape(RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous))
    }
}

/// One file's rows of a ``DiffPreview``, its code coloured as the file at
/// `path` reads.
private struct FileDiff: View {
    @Environment(\.design) private var design
    @Environment(\.codeHighlighting) private var highlighting
    let path: String
    let hunks: [PatchHunk]
    let rows: [DiffPreview.Row]
    @State private var answer: HighlightedCode?

    var body: some View {
        let request = CodeHighlighting.Request.patch(path: path, hunks: hunks)
        let lines = hunks.flatMap(\.lines)
        let texts = lines.map(\.text)
        let runs = (highlighting.kept(request) ?? answer)?.runs(texts) ?? HighlightedCode.plain(texts)
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                Text(text(row, lines, runs))
                    .designFont(.monoSmall, design)
                    .foregroundStyle(ink(row))
                    .padding(.horizontal, 8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(wash(row, lines))
            }
        }
        .task(id: request) { await highlighting.follow(request) { answer = $0 } }
    }

    private func text(_ row: DiffPreview.Row, _ lines: [PatchLine], _ runs: [[CodeRun]]) -> AttributedString {
        switch row {
        case .file(let file): return AttributedString(ChatWords.fileHeader(file))
        case .start(let newLine): return AttributedString(String(localized: "Line \(newLine)"))
        case .gap: return AttributedString("⋯")
        case .line(let index):
            let sign = switch lines[index].kind {
            case .added: "+"
            case .removed: "-"
            case .context: " "
            }
            return AttributedString(sign) + CodeText.attributed(runs[index]) { design.ink($0).color }
        }
    }

    private func ink(_ row: DiffPreview.Row) -> Color {
        switch row {
        case .start, .gap: design.inkFaint.color
        case .file: design.inkMuted.color
        case .line: design.ink.color
        }
    }

    private func wash(_ row: DiffPreview.Row, _ lines: [PatchLine]) -> Color {
        guard case .line(let index) = row else { return .clear }
        switch lines[index].kind {
        case .added: return design.added.color.opacity(DiffPreview.wash)
        case .removed: return design.removed.color.opacity(DiffPreview.wash)
        case .context: return .clear
        }
    }
}

/// One field of a tool server's form, driven by `AmuxAppCore.FormFieldView`.
private struct FormFieldRow: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let field: FormField
    let view: FormFieldView
    let id: FieldId
    @State private var text = ""

    private var label: String { field.required ? "\(field.title) *" : field.title }

    private var optionNames: [String] {
        switch field.kind {
        case .choice(let options), .many(let options, _, _): options
        case .text, .number, .toggle: []
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            control
            if let problem = view.problem, problem != .required {
                Text(ChatWords.fieldProblem(problem))
                    .designFont(.detail, design)
                    .foregroundStyle(design.accent.color)
                    .identified("ask.field.\(field.name).problem")
            }
        }
    }

    @ViewBuilder
    private var control: some View {
        switch view.entry {
        case .toggle(let on, let turn):
            let binding = phone.flip(on, turn)
            Toggle(isOn: binding) {
                Text(field.title).designFont(.body, design)
            }
            .tint(design.accent.color)
            .disabled(turn.ready == nil)
            .oneSwitch(field.title, isOn: binding)
            .identified("ask.field.\(field.name)", value: on ? "true" : "false")
        case .oneOf(let options, let none):
            let chosen = options.firstIndex(where: \.picked)
            let reading = chosen.flatMap { optionNames.indices.contains($0) ? optionNames[$0] : nil } ?? ""
            HStack {
                Text(label).designFont(.body, design)
                Spacer()
                Picker(
                    field.title,
                    selection: Binding(
                        get: { chosen },
                        set: { picked in phone.press(picked.map { options[$0].pick } ?? none) })
                ) {
                    Text(String(localized: "Choose")).tag(Int?.none)
                    ForEach(optionNames.indices, id: \.self) { Text(optionNames[$0]).tag(Int?($0)) }
                }
                .pickerStyle(.menu)
                .tint(design.ink.color)
                .identified("ask.field.\(field.name)", value: reading)
            }
        case .anyOf(let options):
            let reading = zip(optionNames, options).compactMap { $1.picked ? $0 : nil }.joined(separator: "\n")
            VStack(alignment: .leading, spacing: 4) {
                Text(label)
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
                ForEach(Array(zip(optionNames, options).enumerated()), id: \.offset) { _, pair in
                    let binding = phone.flip(pair.1.picked, pair.1.pick)
                    Toggle(isOn: binding) {
                        Text(pair.0).designFont(.body, design)
                    }
                    .tint(design.accent.color)
                    .disabled(pair.1.pick.ready == nil)
                    .oneSwitch(pair.0, isOn: binding)
                }
            }
            .identified("ask.field.\(field.name)", value: reading)
        case .text(let given):
            VStack(alignment: .leading, spacing: 4) {
                Text(label)
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
                TextField(field.title, text: $text)
                    // Digits with a sign and a point whatever the region: the
                    // shared check reads a number as "-2.5".
                    .keyboardType(field.kind.isNumber ? .numbersAndPunctuation : .default)
                    .designFont(.body, design)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                    .background {
                        RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                            .fill(design.raised.color)
                            .strokeBorder(design.hairline.color, lineWidth: 1)
                    }
                    .identified("ask.field.\(field.name)", value: text)
                    .modifier(PhoneGivenSync(field: id, given: given, text: $text))
            }
        }
    }
}

private extension FormFieldKind {
    var isNumber: Bool {
        if case .number = self { return true }
        return false
    }
}

/// Questions: one at a time with the headers as steps, a review of every
/// answer before sending, previews, "Something else…" and secret answers,
/// a note on each question, skipping one, and replying in the person's own
/// words instead. One pick-one question without previews answers on the
/// tap, unless its note is open.
private struct QuestionCard: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let chat: ChatId
    let asks: AsksView
    let questions: [QuestionView]
    let offers: QuestionsView
    @State private var replyText = ""

    private var card: AskCard { asks.card }
    private var step: Int { Int(offers.step) }
    private var reviewing: Bool { offers.reviewing }
    private var replying: Bool { asks.mode == .replyInstead }

    var body: some View {
        PinnedFooter {
            if replying, let reply = asks.replying {
                ReplyStep(text: $replyText) { phone.press(asks.back) }
                    .modifier(PhoneGivenSync(field: .ask(chat, card.key, .reply), given: reply.field, text: $replyText))
            } else {
                if questions.count > 1 { steps }
                if reviewing {
                    review
                } else if questions.indices.contains(step), offers.each.indices.contains(step) {
                    question(questions[step], offers: offers.each[step], at: step)
                }
            }
        } footer: {
            if replying, let reply = asks.replying {
                choiceButton(
                    String(localized: "Send reply"), kind: .primary, id: "ask.reply.send",
                    enabled: reply.send.ready != nil
                ) { phone.press(reply.send) }
            } else {
                if reviewing {
                    reviewButtons
                } else if questions.indices.contains(step), offers.each.indices.contains(step) {
                    questionButtons(questions[step], offers: offers.each[step], at: step)
                }
                if asks.reply.shown {
                    textLink(String(localized: "Reply instead"), id: "ask.reply") {
                        phone.press(asks.reply)
                    }
                }
            }
        }
    }

    private func stepState(_ index: Int) -> String {
        guard offers.each.indices.contains(index) else { return "open" }
        switch offers.each[index].summary {
        case .unanswered: return "open"
        case .skipped: return "skipped"
        case .answered, .secretAnswered: return "answered"
        }
    }

    private func isDecided(_ summary: QuestionAnswerSummary) -> Bool {
        if case .unanswered = summary { return false }
        return true
    }

    /// The questions' headers as steps: done ones carry a check, the one
    /// on screen is filled, and the last step is the review.
    private var steps: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 6) {
                ForEach(Array(zip(questions, offers.each).enumerated()), id: \.offset) { index, pair in
                    Button { phone.press(pair.1.go) } label: {
                        stepChip(
                            pair.0.header.isEmpty ? String(localized: "Question \(index + 1)") : pair.0.header,
                            current: !reviewing && index == step,
                            done: isDecided(pair.1.summary))
                    }
                    .buttonStyle(.amuxControl)
                    .identified("ask.step.\(index)", value: stepState(index))
                }
                if offers.review.shown {
                    Button { phone.press(offers.review) } label: {
                        stepChip(String(localized: "Review"), current: reviewing, done: false)
                    }
                    .buttonStyle(.amuxControl)
                    .identified("ask.step.review")
                }
            }
        }
        .scrollIndicators(.hidden)
    }

    private func stepChip(_ title: String, current: Bool, done: Bool) -> some View {
        HStack(spacing: 5) {
            if done && !current {
                Icon(.check, size: 13)
            }
            Text(title)
                .font(.custom(design.faces.body, size: 13, relativeTo: .footnote).weight(.medium))
                .lineLimit(1)
        }
        .foregroundStyle(current ? design.ground.color : (done ? design.ink.color : design.inkMuted.color))
        .padding(.horizontal, 11)
        .frame(height: 30)
        .background {
            if current {
                Capsule().fill(design.ink.color)
            } else {
                Capsule().strokeBorder(design.hairline.color, lineWidth: 1)
            }
        }
        .frame(minHeight: 44)
        .contentShape(Rectangle())
    }

    private func previewed(_ question: QuestionView, offers: QuestionOffers) -> Int? {
        if let chosen = offers.preview.map(Int.init),
           question.options.indices.contains(chosen),
           !question.options[chosen].preview.isEmpty
        {
            return chosen
        }
        return question.options.firstIndex { !$0.preview.isEmpty }
    }

    @ViewBuilder
    private func question(_ question: QuestionView, offers: QuestionOffers, at index: Int) -> some View {
        Text(design.inline(question.questionRuns, .body))
            .designFont(.body, design)
            .foregroundStyle(design.ink.color)
            .fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
            .identified("ask.question", label: ProseText.plain(question.questionRuns))
        if let shown = previewed(question, offers: offers) {
            let option = question.options[shown]
            VStack(alignment: .leading, spacing: 4) {
                Text(design.inline(option.labelRuns, .caption, muted: true))
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkMuted.color)
                    .fixedSize(horizontal: false, vertical: true)
                Text(option.preview)
                    .designFont(.monoSmall, design)
                    .foregroundStyle(design.ink.color)
                    .padding(10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background {
                        RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                            .fill(design.sunken.color)
                    }
            }
            .identified("ask.preview", label: ProseText.plain(option.labelRuns))
        }
        VStack(spacing: 6) {
            ForEach(Array(zip(question.options, offers.options).enumerated()), id: \.offset) { position, pair in
                optionButton(question, pair.0, pair.1, UInt32(position))
            }
            if question.allowOther {
                QuestionOtherField(
                    field: .ask(chat, card.key, .other(UInt32(index))),
                    question: question, offers: offers)
            }
        }
        QuestionNoteField(
            field: .ask(chat, card.key, .questionNote(UInt32(index))),
            index: index, offers: offers)
    }

    /// Skip and Send (or Next), pinned under the question.
    private func questionButtons(_ question: QuestionView, offers: QuestionOffers, at index: Int) -> some View {
        let typing = offers.other != nil
        let count = offers.options.filter(\.picked).count
        let last = questions.count == 1
        return ButtonPair {
            choiceButton(
                String(localized: "Skip"), kind: .outline, id: "ask.skip",
                enabled: offers.skip.ready != nil
            ) { phone.press(offers.skip) }
            if !self.offers.pickingAnswers || typing {
                choiceButton(
                    question.multiSelect && count > 0
                        ? (last ? String(localized: "Send · \(count) selected") : String(localized: "Next · \(count) selected"))
                        : (last ? String(localized: "Send") : String(localized: "Next")),
                    kind: .primary, id: "ask.next", enabled: offers.next.ready != nil
                ) { phone.press(offers.next) }
            }
        }
    }

    private func optionButton(
        _ question: QuestionView, _ option: OptionView, _ pick: PickOffer, _ position: UInt32
    ) -> some View {
        Button { phone.press(pick.pick) } label: {
            OptionRow(
                label: option.labelRuns, detail: option.description != option.label ? option.descriptionRuns : [],
                recommended: option.recommended, multi: question.multiSelect, selected: pick.picked)
        }
        .buttonStyle(.amuxControl)
        .disabled(pick.pick.ready == nil)
        .identified("ask.option.\(position)", label: ProseText.plain(option.labelRuns), value: pick.picked ? "selected" : nil)
    }

    /// Every answer on one screen; tap one to change it.
    private var review: some View {
        VStack(alignment: .leading, spacing: 12) {
            ForEach(Array(zip(questions, offers.each).enumerated()), id: \.offset) { index, pair in
                let question = pair.0
                let item = pair.1
                let decided = isDecided(item.summary)
                Button { phone.press(item.go) } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(design.inline(
                            question.header.isEmpty
                                ? question.questionRuns
                                : question.headerRuns + [InlineRun(" · ")] + question.questionRuns,
                            .detail, muted: true))
                            .designFont(.detail, design)
                            .foregroundStyle(design.inkMuted.color)
                            .lineLimit(2)
                        Text(summaryWords(item.summary, question: question, item: item))
                            .designFont(.body, design)
                            .foregroundStyle(decided ? design.ink.color : design.accent.color)
                        let note = (item.note?.words.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                        if !note.isEmpty {
                            Text(String(localized: "Note: \(note)"))
                                .designFont(.detail, design)
                                .foregroundStyle(design.inkMuted.color)
                                .lineLimit(2)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.amuxControl)
                .identified("ask.review.\(index)", value: stepState(index))
            }
        }
    }

    private var reviewButtons: some View {
        choiceButton(
            String(localized: "Send answers"), kind: .primary, id: "ask.send",
            enabled: offers.send.ready != nil
        ) { phone.press(offers.send) }
    }

    private func summaryWords(_ summary: QuestionAnswerSummary, question: QuestionView, item: QuestionOffers) -> String {
        switch summary {
        case .unanswered:
            return String(localized: "Not answered")
        case .skipped:
            return String(localized: "Skipped")
        case .secretAnswered:
            return String(localized: "answered (hidden)")
        case .answered(let labels, let other):
            var parts = zip(question.options, item.options).compactMap { option, pick -> String? in
                pick.picked ? ProseText.plain(option.labelRuns) : nil
            }
            if parts.isEmpty { parts = labels }
            if let other, !other.isEmpty { parts.append("“\(other)”") }
            return parts.joined(separator: ", ")
        }
    }

    private func textLink(_ title: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Text(title)
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                Icon(.chevronRight, size: 14)
                    .foregroundStyle(design.inkMuted.color)
            }
            .frame(minHeight: 44)
        }
        .buttonStyle(.amuxControl)
        .identified(id, label: title)
    }
}

/// "Something else" row or input field on a question step.
private struct QuestionOtherField: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let field: FieldId
    let question: QuestionView
    let offers: QuestionOffers
    @State private var text = ""

    var body: some View {
        if let given = offers.other {
            Group {
                if question.secret {
                    SecureField(String(localized: "Something else"), text: $text)
                } else {
                    TextField(String(localized: "Something else"), text: $text)
                }
            }
            .designFont(.body, design)
            .padding(.horizontal, 12)
            .padding(.vertical, 11)
            .background {
                RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                    .fill(design.raised.color)
                    .strokeBorder(design.ink.color, lineWidth: 1)
            }
            .identified("ask.other", value: question.secret ? nil : text)
            .modifier(PhoneGivenSync(field: field, given: given, text: $text))
        } else if offers.somethingElse.shown {
            Button { phone.press(offers.somethingElse) } label: {
                OptionRow(
                    label: [InlineRun(String(localized: "Something else…"))], detail: [], recommended: false,
                    multi: question.multiSelect, selected: false, quiet: true)
            }
            .buttonStyle(.amuxControl)
            .disabled(offers.somethingElse.ready == nil)
            .identified("ask.option.other")
        }
    }
}

/// Optional note link or input field on a question step.
private struct QuestionNoteField: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let field: FieldId
    let index: Int
    let offers: QuestionOffers
    @State private var text = ""

    var body: some View {
        if let given = offers.note {
            TextField(String(localized: "A note on this answer"), text: $text, axis: .vertical)
                .lineLimit(1...4)
                .designFont(.body, design)
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
                .background {
                    RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                        .fill(design.raised.color)
                        .strokeBorder(design.hairline.color, lineWidth: 1)
                }
                .identified("ask.note.\(index)", value: text)
                .modifier(PhoneGivenSync(field: field, given: given, text: $text))
        } else if offers.addNote.shown {
            Button { phone.press(offers.addNote) } label: {
                HStack(spacing: 5) {
                    Text("Add a note")
                        .designFont(.bodyEmphasis, design)
                        .foregroundStyle(design.ink.color)
                    Icon(.chevronRight, size: 14)
                        .foregroundStyle(design.inkMuted.color)
                }
                .frame(minHeight: 44)
            }
            .buttonStyle(.amuxControl)
            .disabled(offers.addNote.ready == nil)
            .identified("ask.addNote.\(index)", label: String(localized: "Add a note"))
        }
    }
}

/// A question's option as a row: its box (round for one pick, square for
/// several), the label with a RECOMMENDED tag lifted out of it, and the
/// description under it.
struct OptionRow: View {
    @Environment(\.design) private var design
    let label: [InlineRun]
    let detail: [InlineRun]
    let recommended: Bool
    let multi: Bool
    let selected: Bool
    var quiet = false

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            box.alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 5 }
            VStack(alignment: .leading, spacing: 2) {
                // The tag beside the label while both fit whole, under it
                // when they do not: neither is ever broken mid-word.
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        labelText.fixedSize()
                        if recommended { tag }
                    }
                    VStack(alignment: .leading, spacing: 4) {
                        labelText
                        if recommended { tag }
                    }
                }
                if !detail.isEmpty {
                    Text(design.inline(detail, .detail, muted: true))
                        .designFont(.detail, design)
                        .foregroundStyle(design.inkMuted.color)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
        .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
        .background {
            RoundedRectangle(cornerRadius: design.metrics.controlRadius + 1, style: .continuous)
                .fill(design.sunken.color)
                .strokeBorder(selected ? design.ink.color : .clear, lineWidth: 1.5)
        }
        .contentShape(Rectangle())
    }

    private var labelText: some View {
        Text(design.inline(label, quiet ? .body : .bodyEmphasis, muted: quiet))
            .designFont(quiet ? .body : .bodyEmphasis, design)
            .foregroundStyle(quiet ? design.inkMuted.color : design.ink.color)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var tag: some View {
        Text("RECOMMENDED")
            .designFont(.sectionTitle, design)
            .foregroundStyle(design.inkMuted.color)
            .fixedSize()
            .padding(.horizontal, 5)
            .padding(.vertical, 2)
            .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(design.hairline.color, lineWidth: 1))
    }

    private var box: some View {
        let shape = RoundedRectangle(cornerRadius: multi ? 5 : 9, style: .continuous)
        return ZStack {
            if selected {
                shape.fill(design.ink.color)
                Icon(.check, size: 13)
                    .foregroundStyle(design.raised.color)
            } else {
                shape.strokeBorder(design.inkFaint.color, lineWidth: 1.5)
            }
        }
        .frame(width: 18, height: 18)
    }
}

/// Writing the person's own words in place of an answer: what it is, Back,
/// and the field. Its button is `send`, pinned with the card's others.
struct ReplyStep: View {
    @Environment(\.design) private var design
    @Binding var text: String
    let back: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline) {
                Text("Reply in your own words")
                    .designFont(.monoSmall, design)
                    .foregroundStyle(design.inkMuted.color)
                Spacer(minLength: 6)
                Button(action: back) {
                    Text("Back")
                        .designFont(.detail, design)
                        .foregroundStyle(design.inkMuted.color)
                        .thumbTarget(x: 6, y: 12)
                }
                .buttonStyle(.amuxControl)
                .identified("ask.reply.back", label: String(localized: "Back"))
                .reclaimingThumbTarget(x: 6, y: 12)
            }
            TextField("", text: $text, axis: .vertical)
                .lineLimit(2...6)
                .designFont(.body, design)
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
                .background {
                    RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                        .fill(design.raised.color)
                        .strokeBorder(design.ink.color, lineWidth: 1)
                }
                .accessibilityLabel(String(localized: "Reply in your own words"))
                .identified("ask.reply.text", value: text)
        }
    }
}
