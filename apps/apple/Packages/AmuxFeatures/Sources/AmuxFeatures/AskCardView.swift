import AmuxCore
import AmuxDesign
import AmuxWords
import Foundation
import SwiftUI

/// What the person did on an ask card.
public enum AskAction: Equatable, Sendable {
    /// The choice at this position on the card, with the note it takes.
    case choose(Int, note: String?)
    /// One response per question, in order: a pick (none skips it) and
    /// its note.
    case respond([QuestionResponse])
    /// The person's own words instead of answering, with what they had
    /// answered so far.
    case reply(String, soFar: [QuestionResponse])
    /// A form's Submit, with one value per field in the form's order.
    case submit([FormValue])
    /// The interrupt: the turn ends, the ask is dismissed, the agent stays.
    case stop
    /// The answer was not confirmed: send it again, or forget it.
    case resend
    case discard
}

/// Where a card starts, for a capture of one part-way through: a note being
/// written, a question's "Something else" open, an option highlighted, or
/// the answers under review.
public enum AskPreset: Equatable, Sendable {
    case noting(Int)
    case other(String)
    case highlighted(UInt32)
    case reviewing([QuestionResponse])
    case autoAccept
    /// The first question's note being written.
    case questionNote(String)
    /// A reply instead being written.
    case replying(String)
}

/// Where an ask card keeps its interactive Rust reducer draft so leaving the
/// chat and coming back finds it as it was.
public struct AskKeeping: Sendable {
    let kept: AskDraft?
    let keep: @MainActor @Sendable (AskDraft) -> Void

    public init(kept: AskDraft?, keep: @escaping @MainActor @Sendable (AskDraft) -> Void) {
        self.kept = kept
        self.keep = keep
    }

    /// Kept only while the card is on screen.
    public static let none = AskKeeping(kept: nil) { _ in }
}

/// Runs `StatelessRequest.askInit` / `.askReduce` synchronously over the Rust bridge.
private enum AskBridge {
    static func start(card: AskCard, kept: AskDraft?, preset: AskPreset?) -> AskTransition {
        var transition = Bridge.request(
            .askInit(spec: card.spec, kept: kept, preselectRecommended: false),
            as: AskTransition.self
        ).answer ?? empty(for: card, kept: kept)
        guard let preset else { return transition }
        switch preset {
        case .noting:
            transition = reduce(card: card, current: transition, event: .openDenyNote)
        case .autoAccept:
            transition = reduce(card: card, current: transition, event: .setPlanAutoAccept(true))
        case .replying(let text):
            transition = reduce(card: card, current: transition, event: .openReply)
            transition = reduce(card: card, current: transition, event: .setReply(text))
        case .other(let text):
            transition = reduce(card: card, current: transition, event: .openOther(question: 0))
            transition = reduce(card: card, current: transition, event: .setOther(question: 0, text: text))
        case .highlighted(let position):
            transition = reduce(
                card: card, current: transition,
                event: .toggleOption(question: 0, option: position, autoAdvance: false, advance: .sequential))
        case .questionNote(let text):
            transition = reduce(card: card, current: transition, event: .openQuestionNote(question: 0))
            transition = reduce(card: card, current: transition, event: .setQuestionNote(question: 0, text: text))
        case .reviewing(let answers):
            for (index, answer) in answers.enumerated() {
                let q = UInt32(index)
                let chosen = answer.picked ?? []
                let typed = answer.other.flatMap { $0.isEmpty ? nil : $0 }
                if chosen.isEmpty && typed == nil {
                    transition = reduce(
                        card: card, current: transition,
                        event: .skipQuestion(question: q, advance: .sequential))
                } else {
                    for opt in chosen {
                        transition = reduce(
                            card: card, current: transition,
                            event: .toggleOption(question: q, option: opt, autoAdvance: false, advance: .sequential))
                    }
                    if let typed {
                        transition = reduce(card: card, current: transition, event: .setOther(question: q, text: typed))
                    }
                }
                if let note = answer.note, !note.isEmpty {
                    transition = reduce(card: card, current: transition, event: .setQuestionNote(question: q, text: note))
                }
            }
            transition = reduce(card: card, current: transition, event: .goToReview)
        }
        return transition
    }

    static func reduce(card: AskCard, current: AskTransition, event: AskEvent) -> AskTransition {
        Bridge.request(
            .askReduce(spec: card.spec, draft: current.draft, event: event), as: AskTransition.self
        ).answer ?? AskTransition(draft: current.draft, view: current.view, submit: nil)
    }

    static func action(from submit: AskSubmit) -> AskAction {
        switch submit {
        case .choice(let choice, let note): .choose(Int(choice), note: note.isEmpty ? nil : note)
        case .questions(let responses): .respond(responses)
        case .reply(let text, let soFar): .reply(text, soFar: soFar)
        case .form(let values): .submit(values)
        }
    }

    private static func empty(for card: AskCard, kept: AskDraft? = nil) -> AskTransition {
        let draft = kept?.askKey == card.key ? kept! : AskDraft(
            askKey: card.key, mode: .normal, note: "", reply: "", planAutoAccept: false,
            grantForSession: false, linkOpened: false, step: 0, reviewing: false,
            questions: [], formValues: [], formTouched: [], formSubmitAttempted: false)
        return AskTransition(
            draft: draft,
            view: AskViewState(
                mode: draft.mode, canSendReply: false, access: nil, denyNote: nil, form: nil,
                link: nil, permission: nil, plan: nil, questions: nil),
            submit: nil)
    }
}

/// The head ask, docked where the composer was. Every kind fills one
/// anatomy: the head (an accent mark with the kind's glyph, what it wants,
/// "1 of 3", and the ⋯ menu that always carries Stop), the subject verbatim
/// in a sunken box, why it asks, the choices it offers as rows stated as
/// outcomes, and a pair of buttons with the likely one filled.
public struct AskCardView: View {
    @Environment(\.design) private var design
    let card: AskCard
    let preset: AskPreset?
    let keeping: AskKeeping
    let act: (AskAction) -> Void

    /// `keeping` holds the ask's reducer draft somewhere that outlives the
    /// card, so leaving the chat and coming back finds it as it was.
    public init(
        card: AskCard, preset: AskPreset? = nil, keeping: AskKeeping = .none,
        act: @escaping (AskAction) -> Void
    ) {
        self.card = card
        self.preset = preset
        self.keeping = keeping
        self.act = act
    }

    public var body: some View {
        Group {
            if case .sending = card.state {
                HStack(spacing: 10) {
                    Image(systemName: "arrow.up.circle")
                        .font(.system(size: 15))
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
                    if showsBody { AskBodyView(card: card, preset: preset, keeping: keeping, act: act) }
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
                    title: String(localized: "Interrupt"), systemImage: "stop.circle",
                    destructive: true
                ) { act(.stop) }]
            ) {
                Image(systemName: "ellipsis")
                    .font(.system(size: 13, weight: .semibold))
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
            let why = ChatModel.refusal(reason)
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
                    choiceButton(String(localized: "Resend"), kind: .primary, id: "ask.resend") {
                        act(.resend)
                    }
                    choiceButton(String(localized: "Discard"), kind: .outline, id: "ask.discard") {
                        act(.discard)
                    }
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
    let glyph: String

    var body: some View {
        Image(systemName: glyph)
            .font(.system(size: 12, weight: .semibold))
            .foregroundStyle(design.onAccent.color)
            .frame(width: 24, height: 24)
            .background(Circle().fill(design.accent.color))
            .accessibilityHidden(true)
    }

    static func glyph(_ body: AskBody) -> String {
        switch body {
        case .command, .edit, .tool: "hand.raised.fill"
        case .question: "questionmark"
        case .plan: "list.bullet"
        case .form: "list.bullet.rectangle"
        case .link: "link"
        case .access: "lock.fill"
        case .unknown: "exclamationmark"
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
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 12) {
                Image(systemName: "repeat")
                    .font(.system(size: 13, weight: .semibold))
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
                Image(systemName: "chevron.right")
                    .font(.system(size: 12, weight: .semibold))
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
        .accessibilityLabel([title, detail].compactMap { $0 }.joined(separator: ", "))
        .identified(id, label: [title, detail].compactMap { $0 }.joined(separator: " "))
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

/// The subject, why it asks, the offered choices and the buttons, driven by
/// Rust's shared `askReduce` state machine.
private struct AskBodyView: View {
    @Environment(\.design) private var design
    @Environment(\.openURL) private var openURL
    let card: AskCard
    let preset: AskPreset?
    let keeping: AskKeeping
    let act: (AskAction) -> Void
    @State private var transition: AskTransition
    @State private var wholeDiff = false

    init(
        card: AskCard, preset: AskPreset?, keeping: AskKeeping,
        act: @escaping (AskAction) -> Void
    ) {
        self.card = card
        self.preset = preset
        self.keeping = keeping
        self.act = act
        _transition = State(initialValue: AskBridge.start(card: card, kept: keeping.kept, preset: preset))
    }

    private var draft: AskDraft { transition.draft }
    private var viewState: AskViewState { transition.view }

    private func send(_ event: AskEvent) {
        let next = AskBridge.reduce(card: card, current: transition, event: event)
        transition = next
        keeping.keep(next.draft)
        if let submit = next.submit {
            act(AskBridge.action(from: submit))
        }
    }

    var body: some View {
        if case .question(let asked) = card.body {
            // A question card scrolls and pins its own buttons, which change
            // from step to step.
            QuestionCard(
                card: card, questions: asked, transition: $transition,
                sendEvent: send)
        } else {
            PinnedFooter {
                subject
                if viewState.mode == .replyInstead {
                    ReplyStep(
                        text: Binding(get: { draft.reply }, set: { send(.setReply($0)) })
                    ) { send(.closeReply) }
                } else if viewState.mode == .denyNote {
                    noteRows
                } else {
                    choiceRows
                    // An agent that takes the person's own words in place
                    // of any answer (an ACP agent's) offers them on every
                    // ask, a form's and a link's included.
                    if card.replyInstead {
                        link(String(localized: "Reply instead"), id: "ask.reply", value: "") {
                            send(.openReply)
                        }
                    }
                }
            } footer: {
                if viewState.mode == .replyInstead {
                    ReplyStep.send(draft.reply) { send(.sendReply) }
                } else if viewState.mode == .denyNote {
                    noteButtons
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
        case .edit(let path, _, let added, let removed, let patch, let reason, _, _):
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
            if localPage {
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
                Image(systemName: "chevron.right")
                    .font(.system(size: 11, weight: .semibold))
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
        case .form(_, _, let asked): formButtons(asked)
        case .link(_, _, let url, let localPage): linkButtons(url, opensHere: !localPage)
        case .unknown:
            choiceButton(String(localized: "Interrupt"), kind: .outline, id: "ask.stop") {
                act(.stop)
            }
        case .command, .edit, .tool: permissionButtons
        }
    }

    /// The scopes the agent offered, as rows above Allow and Deny.
    @ViewBuilder
    private var permissionRows: some View {
        if let perm = viewState.permission, !perm.scopes.isEmpty {
            VStack(spacing: 8) {
                ForEach(perm.scopes, id: \.self) { rawIndex in
                    let index = Int(rawIndex)
                    let row = ChatWords.scopeRow(card.choices[index])
                    ChoiceRow(title: row.title, detail: row.detail, id: "ask.choice.\(index)") {
                        send(.choose(rawIndex))
                    }
                }
            }
        }
    }

    /// Allow beside Deny. Deny opens its own step when Rust's reducer marks
    /// `denyOpensStep`; a single deny without a note answers at once.
    @ViewBuilder
    private var permissionButtons: some View {
        if let perm = viewState.permission {
            ButtonPair {
                if let primary = perm.primary {
                    let idx = Int(primary)
                    choiceButton(ChatWords.button(card.choices[idx]), kind: .primary, id: "ask.choice.\(idx)") {
                        send(.choose(primary))
                    }
                }
                if let deny = perm.denies.first {
                    if !perm.denyOpensStep {
                        let idx = Int(deny)
                        choiceButton(ChatWords.button(card.choices[idx]), kind: .outline, id: "ask.choice.\(idx)") {
                            send(.choose(deny))
                        }
                    } else {
                        choiceButton(String(localized: "Deny…"), kind: .outline, id: "ask.deny") {
                            send(.openDenyNote)
                        }
                    }
                }
            }
        }
    }

    /// The switch to the permission the agent offers to move to as the work
    /// starts.
    @ViewBuilder
    private var planRows: some View {
        if let plan = viewState.plan {
            let autoAcceptBinding = Binding(
                get: { draft.planAutoAccept },
                set: { send(.setPlanAutoAccept($0)) })
            if plan.showSwitch, let switched = plan.switched {
                let title = ChatWords.planSwitch(card.choices[Int(switched)])
                Toggle(isOn: autoAcceptBinding) {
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
                .oneSwitch(
                    String(localized: "\(title), As the work starts"),
                    isOn: autoAcceptBinding)
                .identified("ask.plan.auto", value: draft.planAutoAccept ? "on" : "off")
            } else if let switched = plan.switched {
                let caption = ChatWords.planSwitches(card.choices[Int(switched)])
                Text(caption)
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
                    .lineLimit(1)
                    .identified("ask.plan.switches", label: caption)
            }
        }
    }

    /// Approve, and Send back.
    @ViewBuilder
    private var planButtons: some View {
        if let plan = viewState.plan {
            ButtonPair {
                if plan.activeApprove != nil {
                    choiceButton(String(localized: "Approve"), kind: .primary, id: "ask.approve") {
                        send(.approvePlan)
                    }
                }
                ForEach(plan.denies, id: \.self) { rawIndex in
                    let index = Int(rawIndex)
                    choiceButton(
                        ChatWords.choice(card.choices[index]), kind: .outline,
                        id: "ask.choice.\(index)"
                    ) { send(.choose(rawIndex)) }
                }
            }
        }
    }

    /// For this turn or this session.
    @ViewBuilder
    private var accessRows: some View {
        if let access = viewState.access, access.showDuration {
            let forSessionBinding = Binding(
                get: { draft.grantForSession },
                set: { send(.setGrantForSession($0)) })
            Picker(String(localized: "How long"), selection: forSessionBinding) {
                Text("This turn").tag(false)
                Text("This session").tag(true)
            }
            .pickerStyle(.segmented)
            .identified("ask.grant.length", value: draft.grantForSession ? "session" : "turn")
        }
    }

    /// Grant, or deny.
    @ViewBuilder
    private var accessButtons: some View {
        if let access = viewState.access {
            ButtonPair {
                if access.activeGrant != nil {
                    choiceButton(String(localized: "Grant"), kind: .primary, id: "ask.grant") {
                        send(.grantAccess)
                    }
                }
                ForEach(access.denies, id: \.self) { rawIndex in
                    let index = Int(rawIndex)
                    choiceButton(
                        ChatWords.choice(card.choices[index]), kind: .outline,
                        id: "ask.choice.\(index)"
                    ) { send(.choose(rawIndex)) }
                }
            }
        }
    }

    /// Native fields from the tool server's schema, validated by Rust's ask reducer.
    private func formRows(_ asked: [FormField]) -> some View {
        let formState = viewState.form
        return VStack(alignment: .leading, spacing: 12) {
            ForEach(Array(asked.enumerated()), id: \.offset) { index, field in
                let value = index < draft.formValues.count ? draft.formValues[index] : field.initial
                let entry = FormEntry(field: field, value: value)
                let shown = formState?.shownProblems.first {
                    Int($0.field) == index && $0.problem != .required
                }?.problem
                FormFieldView(entry: entry, problem: shown) { newValue in
                    send(.setFormValue(field: UInt32(index), value: newValue))
                }
            }
        }
    }

    private func formButtons(_ asked: [FormField]) -> some View {
        let canSubmit = viewState.form?.canSubmit == true
        return ButtonPair {
            ForEach(Array(card.choices.enumerated()), id: \.offset) { index, choice in
                if choice.outcome == .submit {
                    choiceButton(
                        String(localized: "Submit"), kind: .primary, id: "ask.submit",
                        enabled: canSubmit
                    ) { send(.submitForm) }
                } else {
                    choiceButton(
                        ChatWords.choice(choice), kind: .outline, id: "ask.choice.\(index)"
                    ) { send(.choose(UInt32(index))) }
                }
            }
        }
    }

    /// Open the link, then say it is done. A link that is not a web page or
    /// an email address has no Open button; its address is still shown.
    @ViewBuilder
    private func linkButtons(_ url: String, opensHere: Bool) -> some View {
        if let linkState = viewState.link {
            VStack(spacing: 8) {
                if opensHere, linkState.showOpen, let link = OpenableLink(string: url), !linkState.opened {
                    choiceButton(String(localized: "Open link"), kind: .primary, id: "ask.open") {
                        send(.markLinkOpened)
                        openURL(link.url)
                    }
                }
                ButtonPair {
                    if let done = linkState.done {
                        let idx = Int(done)
                        choiceButton(
                            ChatWords.choice(card.choices[idx]),
                            kind: linkState.opened ? .primary : .outline,
                            id: "ask.choice.\(idx)"
                        ) { send(.choose(done)) }
                    }
                    ForEach(linkState.declines, id: \.self) { rawIndex in
                        let idx = Int(rawIndex)
                        choiceButton(
                            ChatWords.choice(card.choices[idx]), kind: .outline, id: "ask.choice.\(idx)"
                        ) { send(.choose(rawIndex)) }
                    }
                }
            }
        }
    }

    /// The deny step, or the note a plan's send-back needs: driven by `viewState.denyNote`.
    @ViewBuilder
    private var noteRows: some View {
        let deny = viewState.denyNote
        let required = deny?.noteRequired == true
        if deny?.takesNote == true {
            VStack(alignment: .leading, spacing: 10) {
                HStack(alignment: .firstTextBaseline) {
                    Text(required ? String(localized: "What should change") : String(localized: "Tell it why (optional)"))
                        .designFont(.monoSmall, design)
                        .foregroundStyle(design.inkMuted.color)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 6)
                    backButton
                }
                TextField(
                    "",
                    text: Binding(get: { draft.note }, set: { send(.setNote($0)) }),
                    axis: .vertical
                )
                .lineLimit(2...6)
                .designFont(.body, design)
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
                .background {
                    RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                        .fill(design.raised.color)
                        .strokeBorder(design.ink.color, lineWidth: 1)
                }
                .accessibilityLabel(required ? String(localized: "What should change") : String(localized: "Tell it why (optional)"))
                .identified("ask.note", value: draft.note)
            }
        } else {
            HStack {
                Spacer()
                backButton
            }
        }
    }

    /// The choices that end the note step side by side, ordered by Rust's reducer.
    @ViewBuilder
    private var noteButtons: some View {
        if let deny = viewState.denyNote {
            ButtonPair {
                ForEach(deny.choices, id: \.index) { item in
                    let index = Int(item.index)
                    let choice = card.choices[index]
                    choiceButton(
                        ChatWords.choice(Choice(outcome: choice.outcome, primary: choice.primary, takesNote: false, refuses: choice.refuses)),
                        kind: item.primary ? .primary : .outline,
                        id: "ask.choice.\(index)",
                        enabled: item.canSubmit
                    ) {
                        send(.confirmDeny(item.index))
                    }
                }
            }
        }
    }

    private var backButton: some View {
        Button {
            send(.closeDenyNote)
        } label: {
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
    static let wash = 0.18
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

/// One field of a tool server's form, as the shared view reads it from the
/// schema, with what it holds now.
struct FormEntry: Equatable {
    let field: FormField
    var value: FormValue

    var name: String { field.name }
    var title: String { field.title }
    var required: Bool { field.required }
    var kind: FormFieldKind { field.kind }

    /// The form's fields, each holding what was kept from an earlier drawing,
    /// else what the shared view starts it at.
    static func entries(_ fields: [FormField], kept: [FormValue]? = nil) -> [FormEntry] {
        // Kept values belong to this form only while there is one per field.
        let kept = kept?.count == fields.count ? kept : nil
        return fields.enumerated().map { index, field in
            FormEntry(field: field, value: kept?[index] ?? field.initial)
        }
    }

    /// The problem to show under a field: one the person can act on in the
    /// field itself, once it was changed. A required field left empty is
    /// marked on its label and holds Submit back instead.
    static func shown(_ problems: [FormProblem]?, at index: Int, of entry: FormEntry) -> FieldProblem? {
        guard entry.value != entry.field.initial,
              let problem = problems?.first(where: { Int($0.field) == index })?.problem,
              problem != .required
        else { return nil }
        return problem
    }

    /// Typed text, for a text or number field.
    var typed: String {
        if case .text(let text) = value { return text }
        return ""
    }

    var on: Bool {
        if case .toggle(let on) = value { return on }
        return false
    }

    var chosen: UInt32? {
        if case .choice(let at) = value { return at }
        return nil
    }

    var picked: [UInt32] {
        if case .many(let picked) = value { return picked }
        return []
    }

    /// What the field holds, as the driver reads it: the text, "true" or
    /// "false", the chosen option, or the picked ones a line each.
    var reading: String {
        switch kind {
        case .text, .number: return typed
        case .toggle: return on ? "true" : "false"
        case .choice(let options): return chosen.flatMap { options.indices.contains(Int($0)) ? options[Int($0)] : nil } ?? ""
        case .many(let options, _, _):
            return picked.filter { options.indices.contains(Int($0)) }.map { options[Int($0)] }.joined(separator: "\n")
        }
    }
}

private struct FormFieldView: View {
    @Environment(\.design) private var design
    let entry: FormEntry
    let problem: FieldProblem?
    let set: (FormValue) -> Void

    private var on: Binding<Bool> {
        Binding(get: { entry.on }, set: { set(.toggle($0)) })
    }

    /// One option of a field that takes several, on or off.
    private func picks(_ option: UInt32) -> Binding<Bool> {
        Binding(
            get: { entry.picked.contains(option) },
            set: { on in
                let rest = entry.picked.filter { $0 != option }
                set(.many((on ? rest + [option] : rest).sorted()))
            })
    }

    private var label: String { entry.required ? "\(entry.title) *" : entry.title }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            control
            if let problem {
                Text(ChatWords.fieldProblem(problem))
                    .designFont(.detail, design)
                    .foregroundStyle(design.accent.color)
                    .identified("ask.field.\(entry.name).problem")
            }
        }
    }

    @ViewBuilder
    private var control: some View {
        switch entry.kind {
        case .toggle:
            Toggle(isOn: on) {
                Text(entry.title).designFont(.body, design)
            }
            .tint(design.accent.color)
            .oneSwitch(entry.title, isOn: on)
            .identified("ask.field.\(entry.name)", value: entry.reading)
        case .choice(let options):
            HStack {
                Text(label).designFont(.body, design)
                Spacer()
                // Nothing is chosen until the person chooses, unless the
                // server named a default.
                Picker(entry.title, selection: Binding(get: { entry.chosen }, set: { set(.choice($0)) })) {
                    Text(String(localized: "Choose")).tag(UInt32?.none)
                    ForEach(options.indices, id: \.self) { Text(options[$0]).tag(UInt32?(UInt32($0))) }
                }
                .pickerStyle(.menu)
                .tint(design.ink.color)
                .identified("ask.field.\(entry.name)", value: entry.reading)
            }
        case .many(let options, _, _):
            VStack(alignment: .leading, spacing: 4) {
                Text(label)
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
                ForEach(options.indices, id: \.self) { index in
                    let picked = picks(UInt32(index))
                    Toggle(isOn: picked) {
                        Text(options[index]).designFont(.body, design)
                    }
                    .tint(design.accent.color)
                    .oneSwitch(options[index], isOn: picked)
                }
            }
            .identified("ask.field.\(entry.name)", value: entry.reading)
        case .text, .number:
            VStack(alignment: .leading, spacing: 4) {
                Text(label)
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
                TextField(entry.title, text: Binding(get: { entry.typed }, set: { set(.text($0)) }))
                    // Digits with a sign and a point whatever the region: the
                    // shared check reads a number as "-2.5".
                    .keyboardType(entry.kind.isNumber ? .numbersAndPunctuation : .default)
                    .designFont(.body, design)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 10)
                    .background {
                        RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                            .fill(design.raised.color)
                            .strokeBorder(design.hairline.color, lineWidth: 1)
                    }
                    .identified("ask.field.\(entry.name)", value: entry.reading)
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
/// Thin renderer over Rust's `QuestionsViewState` and `AskDraft.questions`.
struct QuestionCard: View {
    @Environment(\.design) private var design
    let card: AskCard
    let questions: [QuestionView]
    @Binding var transition: AskTransition
    let sendEvent: (AskEvent) -> Void

    private var draft: AskDraft { transition.draft }
    private var qView: QuestionsViewState? { transition.view.questions }
    private var step: Int { Int(qView?.step ?? draft.step) }
    private var reviewing: Bool { qView?.reviewing ?? draft.reviewing }
    private var replying: Bool { transition.view.mode == .replyInstead }

    var body: some View {
        PinnedFooter {
            if replying {
                ReplyStep(
                    text: Binding(get: { draft.reply }, set: { sendEvent(.setReply($0)) })
                ) { sendEvent(.closeReply) }
            } else {
                if qView?.showSteps == true { steps }
                if reviewing {
                    review
                } else if questions.indices.contains(step) {
                    question(questions[step], at: step)
                }
            }
        } footer: {
            if replying {
                ReplyStep.send(draft.reply) { sendEvent(.sendReply) }
            } else {
                if reviewing {
                    reviewButtons
                } else if questions.indices.contains(step) {
                    questionButtons(questions[step], at: step)
                }
                textLink(String(localized: "Reply instead"), id: "ask.reply") {
                    sendEvent(.openReply)
                }
            }
        }
    }

    private func stepInfo(_ index: Int) -> QuestionStepState? {
        guard let steps = qView?.steps, steps.indices.contains(index) else { return nil }
        return steps[index]
    }

    private func draftItem(_ index: Int) -> QuestionDraftItem? {
        draft.questions.indices.contains(index) ? draft.questions[index] : nil
    }

    private func stepState(_ index: Int) -> String {
        guard let info = stepInfo(index) else { return "open" }
        if info.answered { return "answered" }
        return info.decided ? "skipped" : "open"
    }

    /// The questions' headers as steps: done ones carry a check, the one
    /// on screen is filled, and the last step is the review.
    private var steps: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 6) {
                ForEach(Array(questions.enumerated()), id: \.offset) { index, question in
                    Button {
                        sendEvent(.goToStep(UInt32(index)))
                    } label: {
                        stepChip(
                            question.header.isEmpty ? String(localized: "Question \(index + 1)") : question.header,
                            current: !reviewing && index == step,
                            done: stepInfo(index)?.decided == true)
                    }
                    .buttonStyle(.amuxControl)
                    .identified("ask.step.\(index)", value: stepState(index))
                }
                Button { sendEvent(.goToReview) } label: {
                    stepChip(String(localized: "Review"), current: reviewing, done: false)
                }
                .buttonStyle(.amuxControl)
                .identified("ask.step.review")
            }
        }
        .scrollIndicators(.hidden)
    }

    private func stepChip(_ title: String, current: Bool, done: Bool) -> some View {
        HStack(spacing: 5) {
            if done && !current {
                Image(systemName: "checkmark")
                    .font(.system(size: 10, weight: .bold))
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

    private func previewed(_ question: QuestionView, at index: Int) -> Int? {
        if let chosen = stepInfo(index)?.previewOption.map(Int.init),
           question.options.indices.contains(chosen),
           !question.options[chosen].preview.isEmpty {
            return chosen
        }
        return question.options.firstIndex { !$0.preview.isEmpty }
    }

    @ViewBuilder
    private func question(_ question: QuestionView, at index: Int) -> some View {
        Text(design.inline(question.questionRuns))
            .designFont(.body, design)
            .foregroundStyle(design.ink.color)
            .fixedSize(horizontal: false, vertical: true)
            .identified("ask.question", label: ProseText.plain(question.questionRuns))
        if let shown = previewed(question, at: index) {
            let option = question.options[shown]
            VStack(alignment: .leading, spacing: 4) {
                Text(design.inline(option.labelRuns))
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
            ForEach(Array(question.options.enumerated()), id: \.offset) { position, option in
                optionButton(question, option, UInt32(position), at: index)
            }
            if question.allowOther { other(question, at: index) }
        }
        noteField(at: index)
    }

    /// Skip and Send (or Next), pinned under the question.
    @ViewBuilder
    private func questionButtons(_ question: QuestionView, at index: Int) -> some View {
        let item = draftItem(index)
        let typing = item?.other != nil
        let count = item?.picked.count ?? 0
        let last = questions.count == 1
        let tapAnswers = qView?.tapAnswers == true
        ButtonPair {
            choiceButton(String(localized: "Skip"), kind: .outline, id: "ask.skip") {
                sendEvent(.skipQuestion(question: UInt32(index), advance: .sequential))
            }
            if !tapAnswers || typing {
                choiceButton(
                    question.multiSelect && count > 0
                        ? (last ? String(localized: "Send · \(count) selected") : String(localized: "Next · \(count) selected"))
                        : (last ? String(localized: "Send") : String(localized: "Next")),
                    kind: .primary, id: "ask.next", enabled: stepInfo(index)?.canAdvance == true
                ) {
                    sendEvent(.advanceQuestion(question: UInt32(index), allowEmptyMulti: false, advance: .sequential))
                }
            }
        }
    }

    /// A note on this question, for the agent to read with its answer.
    @ViewBuilder
    private func noteField(at index: Int) -> some View {
        if let item = draftItem(index) {
            if item.noteOpen {
                TextField(
                    String(localized: "A note on this answer"),
                    text: Binding(
                        get: { item.note },
                        set: { sendEvent(.setQuestionNote(question: UInt32(index), text: $0)) }),
                    axis: .vertical
                )
                .lineLimit(1...4)
                .designFont(.body, design)
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
                .background {
                    RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                        .fill(design.raised.color)
                        .strokeBorder(design.hairline.color, lineWidth: 1)
                }
                .identified("ask.note.\(index)", value: item.note)
            } else {
                textLink(String(localized: "Add a note"), id: "ask.addNote.\(index)") {
                    sendEvent(.openQuestionNote(question: UInt32(index)))
                }
            }
        }
    }

    private func optionButton(
        _ question: QuestionView, _ option: OptionView, _ position: UInt32, at index: Int
    ) -> some View {
        let selected = draftItem(index)?.picked.contains(position) == true
        return Button {
            sendEvent(.toggleOption(
                question: UInt32(index), option: position, autoAdvance: true, advance: .sequential))
        } label: {
            OptionRow(
                label: option.labelRuns, detail: option.description != option.label ? option.descriptionRuns : [],
                recommended: option.recommended, multi: question.multiSelect, selected: selected)
        }
        .buttonStyle(.amuxControl)
        .identified("ask.option.\(position)", label: ProseText.plain(option.labelRuns), value: selected ? "selected" : nil)
    }

    @ViewBuilder
    private func other(_ question: QuestionView, at index: Int) -> some View {
        if let currentOther = draftItem(index)?.other {
            let binding = Binding(
                get: { currentOther },
                set: { sendEvent(.setOther(question: UInt32(index), text: $0)) })
            Group {
                if question.secret {
                    SecureField(String(localized: "Something else"), text: binding)
                } else {
                    TextField(String(localized: "Something else"), text: binding)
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
            .identified("ask.other", value: question.secret ? nil : currentOther)
        } else {
            Button {
                sendEvent(.openOther(question: UInt32(index)))
            } label: {
                OptionRow(
                    label: [InlineRun(String(localized: "Something else…"))], detail: [], recommended: false,
                    multi: question.multiSelect, selected: false, quiet: true)
            }
            .buttonStyle(.amuxControl)
            .identified("ask.option.other")
        }
    }

    /// Every answer on one screen; tap one to change it.
    @ViewBuilder
    private var review: some View {
        VStack(alignment: .leading, spacing: 12) {
            ForEach(Array(questions.enumerated()), id: \.offset) { index, question in
                let info = stepInfo(index)
                Button {
                    sendEvent(.goToStep(UInt32(index)))
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(design.inline(question.header.isEmpty ? question.questionRuns : question.headerRuns + [InlineRun(" · ")] + question.questionRuns))
                            .designFont(.detail, design)
                            .foregroundStyle(design.inkMuted.color)
                            .lineLimit(2)
                        Text(summaryWords(info?.summary ?? .unanswered, question: question, at: index))
                            .designFont(.body, design)
                            .foregroundStyle(info?.decided == true ? design.ink.color : design.accent.color)
                        let note = (draftItem(index)?.note ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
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
            enabled: qView?.canSendAll == true
        ) {
            sendEvent(.submitQuestions)
        }
    }

    private func summaryWords(_ summary: QuestionAnswerSummary, question: QuestionView, at index: Int) -> String {
        switch summary {
        case .unanswered:
            return String(localized: "Not answered")
        case .skipped:
            return String(localized: "Skipped")
        case .secretAnswered:
            return String(localized: "answered (hidden)")
        case .answered(let labels, let other):
            var parts = (draftItem(index)?.picked ?? []).compactMap { position -> String? in
                question.options.indices.contains(Int(position))
                    ? ProseText.plain(question.options[Int(position)].labelRuns) : nil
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
                Image(systemName: "chevron.right")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(design.inkMuted.color)
            }
            .frame(minHeight: 44)
        }
        .buttonStyle(.amuxControl)
        .identified(id, label: title)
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
                    Text(design.inline(detail))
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
        Text(design.inline(label))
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
                Image(systemName: "checkmark")
                    .font(.system(size: 10, weight: .bold))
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

    /// Send reply, enabled once there are words to send.
    @MainActor
    static func send(_ text: String, action: @escaping () -> Void) -> some View {
        let blank = text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return choiceButton(
            String(localized: "Send reply"), kind: .primary, id: "ask.reply.send", enabled: !blank, action: action)
    }
}
