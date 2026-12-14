import AmuxValues
import AmuxWords
import SwiftUI

/// What the agent waits on, in the composer's place: what it wants, in
/// full, and the answers it offers, driven by Rust's shared ask reducer.
struct AskCardView: View {
    let card: AskCard
    let chat: any ChatSurface
    /// How long an ask stands with no key pressed before it takes Return and
    /// Escape, as long as in the terminal client (`ASK_ARMS_MS`): steady
    /// typing never answers what was not read.
    var wait = Duration.milliseconds(500)

    @State private var transition: AskTransition?
    /// The refusal choice the user clicked to enter the `.denyNote` step, so
    /// pressing Return confirms that same choice instead of falling back to the
    /// last refusal.
    @State private var notedChoice: UInt32?
    /// A text field outside the card has the keys: Return and Escape are
    /// its own, never an answer.
    @State private var typingElsewhere = false
    /// The view with the keys uses Return and Escape itself.
    @FocusedValue(\.keepsAnswerKeys) private var keysKept
    /// The ask that has been there to read, by its key: until then Return
    /// and Escape answer nothing. Once it takes them it keeps them.
    @State private var ready: String?
    /// Keys pressed while the ask is not ready, each starting its wait
    /// again.
    @State private var pressed = 0
    @Environment(\.codeHighlighting) private var highlighting

    private var current: AskTransition {
        if let transition, transition.draft.askKey == card.key { return transition }
        return chat.askTransition(for: card)
    }

    private var draft: AskDraft { current.draft }
    private var viewState: AskViewState { current.view }

    private func send(_ event: AskEvent) {
        let next = chat.reduceAsk(for: card, event: event)
        transition = next
        if next.view.mode != .denyNote {
            notedChoice = nil
        }
    }

    /// It asks a question rather than for leave.
    private var asks: Bool {
        switch card.body {
        case .question, .form: true
        default: false
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 8) {
                Icon(asks ? .messageCircleQuestion : .shield, size: 14)
                    .foregroundStyle(asks ? Palette.question : Palette.you)
                Text(ChatWords.headline(card)).foregroundStyle(Palette.textSecondary)
                Spacer()
                if let position = ChatWords.position(card) {
                    Text(position).foregroundStyle(Palette.textTertiary)
                }
            }
            .font(.ui(.meta, weight: .medium))
            // An ask often names a command or a path to take elsewhere.
            content.textSelection(.enabled)
            state
            switch card.body {
            case .question(let questions): questionButtons(questions)
            case .form: formButtons
            case .unknown: stopButton
            default: choices
            }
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
        .background(KeysReader { _, elsewhere in typingElsewhere = elsewhere })
        .background { if ready != card.key { KeyPresses { pressed += 1 } } }
        .task(id: Wait(ask: card.key, pressed: pressed)) {
            guard ready != card.key else { return }
            try? await Task.sleep(for: wait)
            if !Task.isCancelled { ready = card.key }
        }
        .onChange(of: card.key, initial: true) { _, _ in
            notedChoice = nil
            transition = chat.askTransition(for: card)
        }
    }

    /// Return and Escape answer only while nothing else wants them: no text
    /// field outside the card has the keys, and no view that takes them
    /// itself, such as the review's lines. So a search, a comment or a
    /// draft never allows or refuses a command by accident. Nor does a
    /// Return meant for a message as the ask took the composer's place, or
    /// for the ask before it: see ``wait``.
    private var keysFree: Bool { !typingElsewhere && keysKept != true && ready == card.key }

    /// What starts the wait again: another ask, or another key.
    private struct Wait: Equatable {
        let ask: String
        let pressed: Int
    }

    /// `key`, while the card may have it.
    private func shortcut(_ key: KeyboardShortcut) -> KeyboardShortcut? { keysFree ? key : nil }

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
        case .question(let questions):
            ForEach(Array(questions.enumerated()), id: \.offset) { index, question in
                let item = index < draft.questions.count ? draft.questions[index] : nil
                Question(
                    question: question,
                    picked: Set(item?.picked ?? []),
                    other: Binding(
                        get: { item?.other ?? "" },
                        set: { send(.setOther(question: UInt32(index), text: $0)) }),
                    onToggle: { option in
                        send(.toggleOption(
                            question: UInt32(index), option: option, autoAdvance: false,
                            advance: .sequential))
                    })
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
                ForEach(Array(fields.enumerated()), id: \.offset) { index, field in
                    let value = index < draft.formValues.count ? draft.formValues[index] : field.initial
                    let problem = viewState.form?.shownProblems.first { Int($0.field) == index }?.problem
                    MacFormFieldView(field: field, value: value, problem: problem) { updated in
                        send(.setFormValue(field: UInt32(index), value: updated))
                    }
                }
            }
        case .link(_, let message, let url, _):
            Text(message).foregroundStyle(Palette.textSecondary)
            if let link = URL(string: url) { Link(url, destination: link).font(.ui(.meta)) }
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
            Text("Your answer may not have arrived").font(.ui(.meta)).foregroundStyle(Palette.caution)
        case .open, .dismissed:
            EmptyView()
        }
    }

    // MARK: - Answers

    /// An ask this build can't read takes no answer: stopping the turn is
    /// the only way past it.
    private var stopButton: some View {
        HStack {
            Spacer(minLength: 0)
            Button("Stop") { chat.interrupt() }
                .buttonStyle(PillButtonStyle(prominent: true))
        }
    }

    @ViewBuilder private var formButtons: some View {
        if viewState.mode == .replyInstead {
            replyRow
        } else if viewState.mode == .denyNote, let deny = viewState.denyNote {
            denyNoteRow(deny)
        } else {
            HStack(spacing: 8) {
                if card.replyInstead {
                    Button("Reply Instead") { send(.openReply) }
                        .buttonStyle(PillButtonStyle())
                        .disabled(card.state == .sending)
                }
                Spacer(minLength: 0)
                if let decline = viewState.form?.declineChoice {
                    let choice = card.choices[Int(decline)]
                    Button(ChatWords.button(choice)) {
                        if choice.takesNote {
                            notedChoice = decline
                            send(.choose(decline))
                        } else {
                            send(.confirmDeny(decline))
                        }
                    }
                    .buttonStyle(PillButtonStyle())
                    .disabled(card.state == .sending)
                    .keyboardShortcut(shortcut(.cancelAction))
                }
                Button("Submit") { send(.submitForm) }
                    .buttonStyle(PillButtonStyle(prominent: true))
                    .disabled(card.state == .sending || viewState.form?.canSubmit != true)
                    .keyboardShortcut(shortcut(.defaultAction))
            }
        }
    }

    @ViewBuilder private func denyNoteRow(_ deny: DenyNoteView) -> some View {
        let selectedChoice = deny.choices.first(where: { $0.index == notedChoice })
            ?? deny.choices.first(where: \.primary)
            ?? deny.choices.last
        HStack(spacing: 8) {
            if deny.takesNote {
                TextField(
                    deny.noteRequired ? "What should change" : "Say why (optional)",
                    text: Binding(get: { draft.note }, set: { send(.setNote($0)) })
                )
                .textFieldStyle(.roundedBorder)
                .onSubmit {
                    if let selectedChoice, selectedChoice.canSubmit {
                        send(.confirmDeny(selectedChoice.index))
                    }
                }
            }
            Button("Cancel") { send(.closeDenyNote) }
                .buttonStyle(PillButtonStyle())
                .keyboardShortcut(shortcut(.cancelAction))
            ForEach(deny.choices, id: \.index) { item in
                let idx = Int(item.index)
                let isDefault = item.index == selectedChoice?.index
                Button(ChatWords.button(card.choices[idx]).replacingOccurrences(of: "…", with: "")) {
                    send(.confirmDeny(item.index))
                }
                .buttonStyle(PillButtonStyle(prominent: isDefault))
                .disabled(card.state == .sending || !item.canSubmit)
                .keyboardShortcut(isDefault ? shortcut(.defaultAction) : nil)
            }
        }
    }

    @ViewBuilder private var choices: some View {
        if viewState.mode == .replyInstead {
            replyRow
        } else if viewState.mode == .denyNote, let deny = viewState.denyNote {
            denyNoteRow(deny)
        } else {
            // One row at the right, the refusals first and the first of
            // them on Escape, the expected answer last and on Return, as a
            // Mac dialog orders its buttons. The other answers ride on the
            // expected one's chevron, so the row never wraps.
            HStack(spacing: 8) {
                // An agent that takes the person's own words in place of
                // any answer (an ACP agent's) offers them on every ask.
                if card.replyInstead {
                    Button("Reply Instead") { send(.openReply) }
                        .buttonStyle(PillButtonStyle())
                        .disabled(card.state == .sending)
                }
                Spacer(minLength: 0)
                ForEach(refusals, id: \.self) { index in
                    choiceButton(index, hint: index == refusals.first ? "Esc" : nil)
                }
                if let primary {
                    HStack(spacing: 1) {
                        choiceButton(primary, hint: "⏎", split: !otherChoices.isEmpty)
                        if !otherChoices.isEmpty {
                            Menu {
                                ForEach(otherChoices, id: \.self) { index in
                                    Button(ChatWords.button(card.choices[index])) { send(.choose(UInt32(index))) }
                                }
                            } label: {
                                Icon(.chevronDown, size: 12)
                                    .foregroundStyle(Palette.onPrimary)
                                    .frame(width: 26, height: 28)
                                    .background(
                                        UnevenRoundedRectangle(
                                            bottomTrailingRadius: Radius.control, topTrailingRadius: Radius.control,
                                            style: .continuous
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
                    }
                } else {
                    ForEach(otherChoices, id: \.self) { index in
                        choiceButton(index, hint: nil)
                    }
                }
            }
        }
    }

    private var refusals: [Int] {
        if let perm = viewState.permission { return perm.denies.map(Int.init) }
        if let plan = viewState.plan { return plan.denies.map(Int.init) }
        if let access = viewState.access { return access.denies.map(Int.init) }
        if let link = viewState.link { return link.declines.map(Int.init) }
        return card.choices.indices.filter { card.choices[$0].refuses }
    }

    /// The expected answer, when the card has one the person is led to.
    private var primary: Int? {
        guard !card.defaultToNo else { return nil }
        if let perm = viewState.permission { return perm.primary.map(Int.init) }
        if let plan = viewState.plan { return plan.activeApprove.map(Int.init) }
        if let access = viewState.access { return access.activeGrant.map(Int.init) }
        if let link = viewState.link { return link.done.map(Int.init) }
        return card.choices.indices.first { card.choices[$0].primary && !card.choices[$0].refuses }
    }

    /// The answers that are neither a refusal nor the expected one.
    private var otherChoices: [Int] {
        if let perm = viewState.permission {
            var out: [Int] = []
            if let p = perm.primary, Int(p) != primary {
                out.append(Int(p))
            }
            out.append(contentsOf: perm.scopes.map(Int.init))
            return out
        }
        return card.choices.indices.filter { !card.choices[$0].refuses && $0 != primary }
    }

    /// A choice as a pill with the key that answers it.
    private func choiceButton(_ index: Int, hint: String?, split: Bool = false) -> some View {
        let choice = card.choices[index]
        let prominent = index == primary
        return Button {
            if choice.refuses {
                if choice.takesNote {
                    notedChoice = UInt32(index)
                    send(.choose(UInt32(index)))
                } else {
                    // Mac displays every refusal directly on the main row, so
                    // refusals that don't take a note submit in one click.
                    send(.confirmDeny(UInt32(index)))
                }
            } else {
                send(.choose(UInt32(index)))
            }
        } label: {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(ChatWords.button(choice))
                if let hint {
                    Text(hint).font(.ui(.caption)).opacity(0.6)
                }
            }
        }
        .buttonStyle(PillButtonStyle(prominent: prominent, joined: split))
        .disabled(card.state == .sending)
        .keyboardShortcut(key(for: index))
    }

    /// The key a choice answers to: Return for the expected one, Escape for
    /// the first refusal; one choice to each, so the key always answers.
    private func key(for index: Int) -> KeyboardShortcut? {
        if index == primary { return shortcut(.defaultAction) }
        if index == refusals.first { return shortcut(.cancelAction) }
        return nil
    }

    @ViewBuilder private func questionButtons(_ questions: [QuestionView]) -> some View {
        if viewState.mode == .replyInstead {
            replyRow
        } else {
            HStack(spacing: 8) {
                Button("Reply Instead") { send(.openReply) }
                    .buttonStyle(PillButtonStyle())
                Spacer()
                Button("Skip") { send(.skipAllQuestions) }
                    .buttonStyle(PillButtonStyle())
                Button("Answer") { send(.submitQuestions) }
                    .buttonStyle(PillButtonStyle(prominent: true))
                    .keyboardShortcut(shortcut(.defaultAction))
                    .disabled(
                        card.state == .sending
                            || !(viewState.questions?.steps.contains(where: \.answered) ?? false))
            }
        }
    }

    /// The person's own words in place of an answer, with what they had
    /// answered so far; Rust's reducer builds the submission payload.
    private var replyRow: some View {
        HStack(spacing: 8) {
            TextField(
                "Reply in your own words",
                text: Binding(get: { draft.reply }, set: { send(.setReply($0)) })
            )
            .textFieldStyle(.roundedBorder)
            .onSubmit { send(.sendReply) }
            Button("Cancel") { send(.closeReply) }
                .buttonStyle(PillButtonStyle())
                .keyboardShortcut(shortcut(.cancelAction))
            Button("Reply") { send(.sendReply) }
                .buttonStyle(PillButtonStyle(prominent: true))
                .keyboardShortcut(shortcut(.defaultAction))
                .disabled(!viewState.canSendReply)
        }
    }
}

/// One question: its options to pick, and room for another answer.
private struct Question: View {
    let question: QuestionView
    let picked: Set<UInt32>
    @Binding var other: String
    let onToggle: (UInt32) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            words(question.questionRuns, else: question.question).fixedSize(horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: 10) {
            ForEach(Array(question.options.enumerated()), id: \.offset) { index, option in
                let number = UInt32(index)
                Button {
                    onToggle(number)
                } label: {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Icon(mark(number), size: 14)
                            .foregroundStyle(picked.contains(number) ? Palette.accent : Palette.textSecondary)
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
                // Selectable words would take the click that picks it.
                .textSelection(.disabled)
            }
            }
            if question.allowOther {
                if question.secret {
                    SecureField("Something else", text: $other).textFieldStyle(.roundedBorder)
                } else {
                    TextField("Something else", text: $other).textFieldStyle(.roundedBorder)
                }
            }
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

    private func mark(_ number: UInt32) -> AmuxIcon {
        let on = picked.contains(number)
        if question.multiSelect { return on ? .squareCheck : .square }
        return on ? .circleDot : .circle
    }
}

/// Interactive Mac form field rendered over Rust's `FormField` + `FormValue`.
private struct MacFormFieldView: View {
    let field: FormField
    let value: FormValue
    let problem: FieldProblem?
    let onChange: (FormValue) -> Void

    private var label: String { field.required ? "\(field.title) *" : field.title }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            switch field.kind {
            case .toggle:
                let on = if case .toggle(let flag) = value { flag } else { false }
                Toggle(field.title, isOn: Binding(get: { on }, set: { onChange(.toggle($0)) }))
            case .choice(let options):
                let chosen = if case .choice(let idx) = value { idx } else { UInt32?.none }
                Picker(label, selection: Binding(get: { chosen }, set: { onChange(.choice($0)) })) {
                    Text("Choose").tag(UInt32?.none)
                    ForEach(options.indices, id: \.self) { idx in
                        Text(options[idx]).tag(UInt32?(UInt32(idx)))
                    }
                }
            case .many(let options, _, _):
                let picked = if case .many(let items) = value { items } else { [UInt32]() }
                Text(label).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                ForEach(options.indices, id: \.self) { idx in
                    let pos = UInt32(idx)
                    Toggle(
                        options[idx],
                        isOn: Binding(
                            get: { picked.contains(pos) },
                            set: { on in
                                let rest = picked.filter { $0 != pos }
                                onChange(.many((on ? rest + [pos] : rest).sorted()))
                            }))
                }
            case .text, .number:
                let typed = if case .text(let s) = value { s } else { "" }
                Text(label).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                TextField(field.title, text: Binding(get: { typed }, set: { onChange(.text($0)) }))
                    .textFieldStyle(.roundedBorder)
            }
            if let problem {
                Text(ChatWords.fieldProblem(problem))
                    .font(.ui(.caption))
                    .foregroundStyle(Palette.failure)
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

/// Reads, behind a view, the window it is in and whether a text field
/// outside the view has that window's keys, again each time the keys move.
/// SwiftUI says what has focus only among the views that ask; the window's
/// first responder says it for every field, the sidebar's search and a
/// review comment as much as the view's own.
struct KeysReader: NSViewRepresentable {
    let changed: (_ window: NSWindow?, _ typingElsewhere: Bool) -> Void

    func makeNSView(context: Context) -> Reader { Reader() }

    func updateNSView(_ view: Reader, context: Context) { view.changed = changed }

    final class Reader: NSView {
        var changed: (NSWindow?, Bool) -> Void = { _, _ in }
        private var watch: NSKeyValueObservation?
        private var said: (window: ObjectIdentifier?, elsewhere: Bool)?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            watch = window?.observe(\.firstResponder, options: [.initial, .new]) { [weak self] _, _ in
                // Told while the keys move, so said once they have.
                DispatchQueue.main.async { MainActor.assumeIsolated { self?.report() } }
            }
        }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        private func report() {
            let now = (window: window.map(ObjectIdentifier.init), elsewhere: typingElsewhere)
            guard said.map({ $0.window != now.window || $0.elsewhere != now.elsewhere }) ?? true else { return }
            said = now
            changed(window, now.elsewhere)
        }

        /// What is typed in — the field editor standing in a text field, a
        /// text view of its own, or a terminal — has the keys, and lies
        /// outside this view.
        var typingElsewhere: Bool {
            guard let window, let text = window.firstResponder as? NSView, text is NSText || text is TerminalGridView,
                  text.window === window
            else { return false }
            let field = text.convert(text.bounds, to: nil)
            return !convert(bounds, to: nil).contains(CGPoint(x: field.midX, y: field.midY))
        }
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

/// Buttons laid out in a row, wrapping onto the next line when they do not
/// fit.
private struct FlowButtons<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        FlowLayout(spacing: 8) { content }
            .controlSize(.regular)
    }
}

struct FlowLayout: Layout {
    var spacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        var x: CGFloat = 0
        var y: CGFloat = 0
        var line: CGFloat = 0
        var widest: CGFloat = 0
        for view in subviews {
            let size = view.sizeThatFits(.unspecified)
            if x > 0, x + size.width > width {
                y += line + spacing
                x = 0
                line = 0
            }
            x += size.width + spacing
            line = max(line, size.height)
            widest = max(widest, x - spacing)
        }
        return CGSize(width: min(widest, width), height: y + line)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        var y = bounds.minY
        var line: CGFloat = 0
        for view in subviews {
            let size = view.sizeThatFits(.unspecified)
            if x > bounds.minX, x + size.width > bounds.maxX {
                y += line + spacing
                x = bounds.minX
                line = 0
            }
            view.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(size))
            x += size.width + spacing
            line = max(line, size.height)
        }
    }
}
