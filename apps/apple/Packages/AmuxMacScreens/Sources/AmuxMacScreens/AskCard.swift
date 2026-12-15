import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// What the agent waits on, in the composer's place: what it wants, in
/// full, and every answer the core offers to it. The card holds the keys
/// when the core puts them there, and Return and Escape then answer as the
/// core says they do.
struct AskCardView: View {
    let chat: ChatId
    let asks: AsksView
    /// Stops the turn, the only way past an ask this build cannot read.
    let stop: Offer

    @Environment(\.desk) private var desk
    @Environment(\.codeHighlighting) private var highlighting
    @FocusState private var focused: Bool

    private var card: AskCard { asks.card }

    /// It asks a question rather than for leave.
    private var questions: Bool {
        switch card.body {
        case .question, .form: true
        default: false
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 8) {
                Icon(questions ? .messageCircleQuestion : .shield, size: 14)
                    .foregroundStyle(questions ? Palette.question : Palette.you)
                Text(ChatWords.headline(card)).foregroundStyle(Palette.textSecondary)
                Spacer()
                if let position = ChatWords.position(card) {
                    Text(position).foregroundStyle(Palette.textTertiary)
                }
            }
            .font(.ui(.meta, weight: .medium))
            // An ask often names a command or a path to take elsewhere.
            content.textSelection(.enabled)
            if let turn = asks.switch {
                Toggle(isOn: Binding(get: { turn.on }, set: { _ in desk.press(turn.turn) })) {
                    Text(switchWords(turn))
                }
                .disabled(turn.turn.ready == nil)
                .font(.ui(.body))
            }
            state
            buttons
        }
        // What the agent asks is read as its prose is: the chat's size,
        // ink and leading, not a control's.
        .font(.ui(.prose))
        .foregroundStyle(Palette.prose)
        .lineSpacing(6)
        .padding(20)
        .background(RoundedRectangle(cornerRadius: Radius.panel, style: .continuous).fill(Palette.card))
        // The hand says it waits on the person; the card itself stays calm.
        .overlay(RoundedRectangle(cornerRadius: Radius.panel, style: .continuous).strokeBorder(Palette.edge))
        .elevation(.floating)
        .focusable()
        .focusEffectDisabled()
        .focused($focused)
        .keysTarget(.ask(chat), focused: $focused)
        .onKeyPress(.return) { pressed(asks.byReturn) }
        .onKeyPress(.escape) { pressed(asks.byEscape) }
        // Until the ask has been there to read, every key starts its wait
        // again, wherever it is typed.
        .background { if !asks.takesKeys { KeyPresses { desk.act(.asks(chat, .keyPressed)) } } }
    }

    private func pressed(_ offer: Offer) -> KeyPress.Result {
        guard offer.ready != nil else { return .ignored }
        desk.press(offer)
        return .handled
    }

    /// The choice an answer gives, as the card lists it.
    private func choice(_ outcome: ChoiceOutcome) -> AmuxValues.Choice {
        card.choices.first { $0.outcome == outcome }
            ?? AmuxValues.Choice(outcome: outcome, primary: false, takesNote: false, refuses: false)
    }

    private func switchWords(_ turn: SwitchView) -> String {
        if case .approvePlan = turn.with { return ChatWords.planSwitch(choice(turn.with)) }
        return ChatWords.choice(choice(turn.with))
    }

    private func field(_ field: AskField) -> FieldId { .ask(chat, card.key, field) }

    // MARK: - What it wants

    @ViewBuilder private var content: some View {
        switch card.body {
        case .command(let command, let cwd, let reason, let description):
            if !description.isEmpty || !reason.isEmpty {
                Text(description.isEmpty ? reason : description)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Mono(text: command, folder: cwd.isEmpty ? nil : PlaceNames.path(cwd))
        case .edit(let path, _, let added, let removed, let patch, _, let reason, _):
            if !reason.isEmpty { Text(reason).foregroundStyle(Palette.textSecondary) }
            HStack(spacing: 6) {
                Text(path).font(.mono(.meta)).lineLimit(1).truncationMode(.head)
                Text("+\(added)").foregroundStyle(Palette.added)
                Text("−\(removed)").foregroundStyle(Palette.removed)
            }
            .font(.ui(.meta))
            Patch(path: path, patch: patch)
        case .tool(_, _, let arguments):
            if !arguments.isEmpty { Mono(text: arguments, lines: 12) }
        case .question(let all):
            if let offers = asks.questions {
                ForEach(Array(zip(all, offers.each).enumerated()), id: \.offset) { at, pair in
                    AskQuestion(chat: chat, ask: card.key, at: UInt32(at), question: pair.0, offers: pair.1)
                }
            }
        case .plan(let title, let body):
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    if let title { Text(title).font(.ui(.title, weight: .semibold)) }
                    MacProse(markdown: body, highlighting: highlighting)
                }
                .padding(.trailing, 8)
            }
            .frame(maxHeight: 280)
        case .form(_, let message, let fields):
            if !message.isEmpty { Text(message).foregroundStyle(Palette.textSecondary) }
            VStack(alignment: .leading, spacing: 8) {
                ForEach(Array(zip(fields, asks.form).enumerated()), id: \.offset) { at, pair in
                    AskFormField(field: pair.0, view: pair.1, id: field(.form(UInt32(at))))
                }
            }
        case .link(_, let message, let url, _):
            Text(message).foregroundStyle(Palette.textSecondary)
            if let link = asks.link {
                HStack(spacing: 8) {
                    Text(url).font(.ui(.meta)).foregroundStyle(Palette.textSecondary).lineLimit(1)
                        .truncationMode(.middle)
                    ActButton(link.open) { Text(link.opened ? "Open Again" : "Open Link") }
                        .buttonStyle(PillButtonStyle(small: true))
                }
                if let device = link.onlyOn {
                    Text("It opens only in a browser on \(device).")
                        .font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                }
            }
        case .access(let reason, let read, let write, let network, let hosts):
            if !reason.isEmpty { Text(reason).foregroundStyle(Palette.textSecondary) }
            VStack(alignment: .leading, spacing: 2) {
                if !read.isEmpty { Text("Read \(read.joined(separator: ", "))") }
                if !write.isEmpty { Text("Write \(write.joined(separator: ", "))") }
                if network { Text(hosts.isEmpty ? "Network" : "Network to \(hosts.joined(separator: ", "))") }
            }
            .font(.mono(.meta))
        case .unknown:
            Text("The agent is asking something this version of amux can’t read. Stop the turn to move on.")
                .foregroundStyle(Palette.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder private var state: some View {
        switch card.state {
        case .sending:
            HStack(spacing: 6) {
                ProgressView().controlSize(.mini)
                Text("Sending…").foregroundStyle(Palette.textSecondary)
            }
            .font(.ui(.meta))
        case .rejected(let refusal):
            Text(refusal.detail ?? "Your answer wasn’t accepted").font(.ui(.meta)).foregroundStyle(Palette.failure)
        case .notConfirmed:
            HStack(spacing: 8) {
                Text("Your answer may not have arrived").foregroundStyle(Palette.caution)
                Spacer(minLength: 0)
                ActButton("Discard", asks.discard).buttonStyle(PillButtonStyle(small: true))
                ActButton("Send Again", asks.resend).buttonStyle(PillButtonStyle(prominent: true, small: true))
            }
            .font(.ui(.meta))
        case .open, .dismissed:
            EmptyView()
        }
    }

    // MARK: - Answers

    @ViewBuilder private var buttons: some View {
        switch asks.mode {
        case .replyInstead: replyRow
        case .denyNote: noteRow
        case .normal:
            if case .unknown = card.body {
                HStack {
                    Spacer(minLength: 0)
                    ActButton("Stop", stop).buttonStyle(PillButtonStyle(prominent: true))
                }
            } else if let all = asks.questions {
                HStack(spacing: 8) {
                    ActButton("Reply Instead", asks.reply).buttonStyle(PillButtonStyle())
                    Spacer()
                    ActButton("Skip", all.skipAll).buttonStyle(PillButtonStyle())
                    ActButton(all.send) { hinted("Answer", key: asks.byReturn.shown ? "⏎" : nil) }
                        .buttonStyle(PillButtonStyle(prominent: true))
                }
            } else {
                answers
            }
        }
    }

    /// One row at the right, the refusals first and the first of them on
    /// Escape, the expected answer last and on Return, as a Mac dialog
    /// orders its buttons. The other answers ride on the expected one's
    /// chevron, so the row never wraps.
    private var answers: some View {
        HStack(spacing: 8) {
            // An agent that takes the person's own words in place of any
            // answer (an ACP agent's) offers them on every ask.
            ActButton("Reply Instead", asks.reply).buttonStyle(PillButtonStyle())
            Spacer(minLength: 0)
            ForEach(Array(asks.refusals.enumerated()), id: \.offset) { at, refusal in
                answer(refusal, key: at == 0 && asks.byEscape.shown ? "Esc" : nil)
            }
            if let main = asks.main {
                HStack(spacing: 1) {
                    answer(main, key: asks.byReturn.shown ? "⏎" : nil, prominent: true, split: !asks.others.isEmpty)
                    if !asks.others.isEmpty { more }
                }
            } else {
                ForEach(Array(asks.others.enumerated()), id: \.offset) { _, other in answer(other, key: nil) }
            }
        }
    }

    private var more: some View {
        Menu {
            ForEach(Array(asks.others.enumerated()), id: \.offset) { _, other in
                ActButton(ChatWords.button(choice(other.outcome)), other.press)
            }
        } label: {
            Icon(.chevronDown, size: 12)
                .foregroundStyle(Palette.onPrimary)
                .frame(width: 26, height: 28)
                .background(
                    UnevenRoundedRectangle(
                        bottomTrailingRadius: Radius.control, topTrailingRadius: Radius.control, style: .continuous
                    ).fill(Palette.primary))
                .contentShape(Rectangle())
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .fixedSize()
        .help("More options")
        .disabled(card.state == .sending)
    }

    /// An answer as a pill with the key that gives it.
    private func answer(_ answer: AnswerOffer, key: String?, prominent: Bool = false, split: Bool = false)
        -> some View
    {
        ActButton(answer.press) { hinted(ChatWords.button(choice(answer.outcome)), key: key) }
            .buttonStyle(PillButtonStyle(prominent: prominent, joined: split))
    }

    private func hinted(_ title: String, key: String?) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(title)
            if let key { Text(key).font(.ui(.caption)).opacity(0.6) }
        }
    }

    /// Turning it down, with the note that goes with the refusal where one
    /// may.
    @ViewBuilder private var noteRow: some View {
        if let note = asks.note {
            HStack(spacing: 8) {
                if let given = note.field {
                    GivenField(
                        field(.note), given: given,
                        prompt: note.required ? "What should change" : "Say why (optional)"
                    )
                    .textFieldStyle(.roundedBorder)
                    .onSubmit { desk.press(note.send.press) }
                }
                ActButton("Cancel", asks.back).buttonStyle(PillButtonStyle())
                ForEach(Array(note.others.enumerated()), id: \.offset) { _, other in
                    ActButton(title(other), other.press).buttonStyle(PillButtonStyle())
                }
                ActButton(note.send.press) { hinted(title(note.send), key: asks.byReturn.shown ? "⏎" : nil) }
                    .buttonStyle(PillButtonStyle(prominent: true))
            }
        }
    }

    private func title(_ answer: AnswerOffer) -> String {
        ChatWords.button(choice(answer.outcome)).replacingOccurrences(of: "…", with: "")
    }

    /// The person's own words in place of an answer.
    @ViewBuilder private var replyRow: some View {
        if let reply = asks.replying {
            HStack(spacing: 8) {
                GivenField(field(.reply), given: reply.field, prompt: "Reply in your own words")
                    .textFieldStyle(.roundedBorder)
                    .onSubmit { desk.press(reply.send) }
                ActButton("Cancel", asks.back).buttonStyle(PillButtonStyle())
                ActButton(reply.send) { hinted("Reply", key: asks.byReturn.shown ? "⏎" : nil) }
                    .buttonStyle(PillButtonStyle(prominent: true))
            }
        }
    }
}

/// One question: its options to pick, room for another answer and for a
/// note.
private struct AskQuestion: View {
    let chat: ChatId
    let ask: String
    let at: UInt32
    let question: QuestionView
    let offers: QuestionOffers
    @Environment(\.desk) private var desk

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            words(question.questionRuns, else: question.question).fixedSize(horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: 10) {
                ForEach(Array(zip(question.options, offers.options).enumerated()), id: \.offset) { index, pair in
                    option(pair.0, pair.1, preview: offers.preview == UInt32(index))
                }
            }
            if let other = offers.other {
                AskWriting(field: .ask(chat, ask, .other(at)), given: other, prompt: "Something else", secret: question.secret)
            } else if offers.somethingElse.shown {
                ActButton("Something else…", offers.somethingElse).buttonStyle(PillButtonStyle(small: true))
            }
            if let note = offers.note {
                AskWriting(field: .ask(chat, ask, .questionNote(at)), given: note, prompt: "Add a note", secret: false)
            } else if offers.addNote.shown {
                ActButton("Add a Note", offers.addNote).buttonStyle(PillButtonStyle(small: true))
            }
        }
    }

    private func option(_ option: OptionView, _ offer: PickOffer, preview: Bool) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Button { desk.press(offer.pick) } label: {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Icon(mark(offer.picked), size: 14)
                        .foregroundStyle(offer.picked ? Palette.accent : Palette.textSecondary)
                    VStack(alignment: .leading, spacing: 3) {
                        words(option.labelRuns, else: option.label).font(.ui(.row)).foregroundStyle(Palette.text)
                        if !option.description.isEmpty {
                            words(option.descriptionRuns, else: option.description)
                                .font(.ui(.body)).foregroundStyle(Palette.textSecondary)
                                .lineSpacing(2)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(offer.pick.ready == nil)
            // Selectable words would take the click that picks it.
            .textSelection(.disabled)
            if preview, !option.preview.isEmpty { Mono(text: option.preview, lines: 12) }
        }
    }

    /// The words as the agent formatted them, its `code` in the code face
    /// as the chat sets it; the plain words where none came.
    private func words(_ runs: [InlineRun], else plain: String) -> Text {
        guard !runs.isEmpty else { return Text(verbatim: plain) }
        var text = ProseText.attributed(runs)
        for run in text.runs where run.inlinePresentationIntent?.contains(.code) == true {
            text[run.range].font = .mono(.callout)
            text[run.range].foregroundColor = Palette.textSecondary
        }
        return Text(text)
    }

    private func mark(_ on: Bool) -> AmuxIcon {
        if question.multiSelect { return on ? .squareCheck : .square }
        return on ? .circleDot : .circle
    }
}

/// A form's field, over the schema's field and the core's entry for it.
private struct AskFormField: View {
    let field: FormField
    let view: FormFieldView
    let id: FieldId
    @Environment(\.desk) private var desk

    private var label: String { field.required ? "\(field.title) *" : field.title }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            switch view.entry {
            case .toggle(let on, let turn):
                Toggle(field.title, isOn: Binding(get: { on }, set: { _ in desk.press(turn) }))
                    .disabled(turn.ready == nil)
            case .oneOf(let options, let none):
                Picker(
                    label,
                    selection: Binding(
                        get: { options.firstIndex(where: \.picked) },
                        set: { picked in desk.press(picked.map { options[$0].pick } ?? none) })
                ) {
                    Text("Choose").tag(Int?.none)
                    ForEach(Array(names.enumerated()), id: \.offset) { at, name in Text(name).tag(Int?(at)) }
                }
            case .anyOf(let options):
                Text(label).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                ForEach(Array(zip(names, options).enumerated()), id: \.offset) { _, pair in
                    Toggle(pair.0, isOn: Binding(get: { pair.1.picked }, set: { _ in desk.press(pair.1.pick) }))
                        .disabled(pair.1.pick.ready == nil)
                }
            case .text(let given):
                Text(label).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                GivenField(id, given: given, prompt: field.title).textFieldStyle(.roundedBorder)
            }
            if let problem = view.problem {
                Text(ChatWords.fieldProblem(problem))
                    .font(.ui(.caption))
                    .foregroundStyle(Palette.failure)
            }
        }
    }

    private var names: [String] {
        switch field.kind {
        case .choice(let options), .many(let options, _, _): options
        default: []
        }
    }
}

/// Words written on an ask, which the core keeps: typed hidden where the
/// question is secret.
private struct AskWriting: View {
    let field: FieldId
    let given: Given
    let prompt: String
    let secret: Bool
    @Environment(\.desk) private var desk
    @State private var text = ""
    @State private var rev: UInt64?

    var body: some View {
        if secret {
            SecureField(prompt, text: $text).textFieldStyle(.roundedBorder).modifier(follow)
        } else {
            GivenField(field, given: given, prompt: prompt).textFieldStyle(.roundedBorder)
        }
    }

    /// The same following of the core's words as a plain field's.
    private var follow: Following {
        Following(field: field, given: given, text: $text, rev: $rev, desk: desk)
    }

    struct Following: ViewModifier {
        let field: FieldId
        let given: Given
        @Binding var text: String
        @Binding var rev: UInt64?
        let desk: DeskDoing

        func body(content: Content) -> some View {
            content
                .onChange(of: given.rev, initial: true) { _, now in
                    guard now != rev else { return }
                    rev = now
                    text = given.words.text
                }
                .onChange(of: text) { _, now in
                    guard let rev, now != given.words.text else { return }
                    desk.act(fieldTyped(field: field, words: AmuxAppCore.Words(text: now, files: []), rev: rev))
                }
        }
    }
}

/// A command or arguments in mono, a few lines at most.
/// Code set into the card; a command with the folder it runs in before
/// it, as a shell prompt shows it.
private struct Mono: View {
    let text: String
    var folder: String?
    var lines = 6
    /// Some of the command lies past the right edge.
    @State private var more = false

    var body: some View {
        // Scrolled sideways rather than wrapped: a command broken inside a
        // flag misreads. A fade at the edge says there is more of it, so a
        // cut-off flag is not read as the whole command.
        ScrollView(.horizontal, showsIndicators: false) {
            prompt
                .font(.mono(.callout))
                .lineLimit(lines)
                .lineSpacing(3)
                .textSelection(.enabled)
                .fixedSize()
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
        }
            .onScrollGeometryChange(for: Bool.self) { geometry in
                geometry.contentOffset.x + geometry.containerSize.width < geometry.contentSize.width - 1
            } action: { _, now in
                more = now
            }
            .overlay(alignment: .trailing) {
                if more {
                    LinearGradient(colors: [Palette.inset.opacity(0), Palette.inset], startPoint: .leading, endPoint: .trailing)
                        .frame(width: 32)
                        .padding(1)
                        .allowsHitTesting(false)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: Radius.well, style: .continuous).fill(Palette.inset))
            .overlay(RoundedRectangle(cornerRadius: Radius.well, style: .continuous).strokeBorder(Palette.line))
    }

    private var prompt: Text {
        guard let folder else { return Text(text) }
        return Text("\(folder) ❯ ").foregroundStyle(Palette.textTertiary) + Text(text)
    }
}

/// Published by a view with the keys that uses Return and Escape itself,
/// as the review's lines do to comment and to let go of what is picked:
/// an ask beside it leaves those keys to it.
struct KeepsAnswerKeys: FocusedValueKey {
    typealias Value = Bool
}

extension FocusedValues {
    var keepsAnswerKeys: Bool? {
        get { self[KeepsAnswerKeys.self] }
        set { self[KeepsAnswerKeys.self] = newValue }
    }
}

/// Says, while it is drawn, of every key pressed in the app, whichever view
/// the key is for; the key goes on to it.
private struct KeyPresses: NSViewRepresentable {
    let pressed: () -> Void

    func makeNSView(context: Context) -> Watch { Watch() }

    func updateNSView(_ view: Watch, context: Context) { view.pressed = pressed }

    final class Watch: NSView {
        var pressed: () -> Void = {}
        private var monitor: Any?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = window == nil ? nil : NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                MainActor.assumeIsolated { self?.pressed() }
                return event
            }
        }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
}

/// An edit's patch, file by file: each file's lines added and removed in
/// their colours, their code coloured as that file reads, hunk by hunk and
/// each side of a change read apart, as the shared view colours it.
private struct Patch: View {
    /// The edit's file, which names the language of the patch of a
    /// one-file edit, whose part carries no file of its own.
    let path: String
    let patch: [FilePatch]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(patch.enumerated()), id: \.offset) { _, file in
                    FilePatchLines(path: file.file?.path ?? path, file: file)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(maxHeight: 220)
        .background(RoundedRectangle(cornerRadius: Radius.well, style: .continuous).fill(Palette.inset))
    }
}

/// One file's part of a ``Patch``: its name in a patch of several files,
/// then its hunks exactly as the shared view handed them, a rule between
/// each and the next, since they are separate places in the file.
private struct FilePatchLines: View {
    @Environment(\.codeHighlighting) private var highlighting
    let path: String
    let file: FilePatch
    @State private var answer: HighlightedCode?

    var body: some View {
        let request = CodeHighlighting.Request.patch(path: path, hunks: file.hunks)
        let texts = file.hunks.flatMap { $0.lines.map(\.text) }
        let runs = (highlighting.kept(request) ?? answer)?.runs(texts) ?? HighlightedCode.plain(texts)
        let firsts = Self.firsts(file.hunks)
        VStack(alignment: .leading, spacing: 0) {
            if let header = file.file {
                Text(header.path).font(.ui(.caption, weight: .semibold)).padding(.vertical, 4)
            }
            ForEach(Array(file.hunks.enumerated()), id: \.offset) { number, hunk in
                if number > 0 {
                    Rectangle().fill(Palette.line).frame(height: 1).padding(.vertical, 4)
                }
                ForEach(Array(hunk.lines.enumerated()), id: \.offset) { index, line in
                    PatchText(kind: line.kind, text: line.text, runs: runs[firsts[number] + index])
                }
            }
        }
        .task(id: request) { await highlighting.follow(request) { answer = $0 } }
    }

    /// Where each hunk's lines start among the file's, as the answer
    /// holds them: hunk after hunk.
    private static func firsts(_ hunks: [PatchHunk]) -> [Int] {
        var at = 0
        return hunks.map { hunk in
            defer { at += hunk.lines.count }
            return at
        }
    }
}

/// One line of a diff: its sign, its text, and its colour behind it.
struct PatchText: View {
    let kind: LineKind
    let text: String
    /// The text's code coloured, when it has been; plain otherwise.
    var runs: [CodeRun]?

    var body: some View {
        // Wrapped, never cut: a review that hides the end of a line hides
        // what changed in it. The indent is a column of its own, so a
        // wrapped line hangs under its code and keeps its shape.
        let (indent, code) = Self.split(text)
        HStack(alignment: .firstTextBaseline, spacing: 0) {
            Text(sign).frame(width: 16).foregroundStyle(signTint)
            if !indent.isEmpty { Text(indent).fixedSize() }
            Group {
                if let runs {
                    Text(CodeText.attributed(Self.dropping(text.count - code.count, from: runs), Palette.syntax))
                } else {
                    Text(code)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .font(.mono(.small))
        .padding(.vertical, 1)
        .background(tint)
    }

    private var sign: String {
        switch kind {
        case .added: "+"
        case .removed: "−"
        case .context: " "
        }
    }

    /// The line's indent, as no-break spaces with tabs four wide, and the
    /// code after it.
    static func split(_ text: String) -> (indent: String, code: String) {
        let indent = text.prefix { $0 == " " || $0 == "\t" }
        let width = indent.reduce(0) { $0 + ($1 == "\t" ? 4 : 1) }
        return (String(repeating: "\u{00A0}", count: width), String(text.dropFirst(indent.count)))
    }

    /// `runs` without their first `count` characters: the coloured code
    /// after an indent drawn as a column of its own.
    static func dropping(_ count: Int, from runs: [CodeRun]) -> [CodeRun] {
        var left = count
        return runs.compactMap { run in
            guard left > 0 else { return run }
            let cut = min(left, run.text.count)
            left -= cut
            let rest = String(run.text.dropFirst(cut))
            return rest.isEmpty ? nil : CodeRun(text: rest, kind: run.kind)
        }
    }

    /// How strongly a changed line's green or red lies under it: enough to
    /// read as a change, light enough that its code's colours still read.
    static let wash = 0.1

    var tint: Color {
        switch kind {
        case .added: Palette.added.opacity(Self.wash)
        case .removed: Palette.removed.opacity(Self.wash)
        case .context: .clear
        }
    }

    private var signTint: Color {
        switch kind {
        case .added: Palette.added
        case .removed: Palette.removed
        case .context: Palette.textSecondary
        }
    }
}

