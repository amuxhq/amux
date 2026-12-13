import AmuxValues
import AmuxWords
import SwiftUI

/// The machines SSH reaches from this Mac, and the one being added.
public struct SshContent: Equatable, Sendable {
    public var machines: [SshMachine]
    /// The person's other devices by name, which one added is paired with
    /// too.
    public var others: [String]
    public var adding: MachineAdding?
    /// The machine added last, for what it still needs done there.
    public var added: AddedMachine?

    public init(
        machines: [SshMachine] = [], others: [String] = [], adding: MachineAdding? = nil,
        added: AddedMachine? = nil
    ) {
        self.machines = machines
        self.others = others
        self.adding = adding
        self.added = added
    }

    /// Those to offer beside `ready`: one that can be asked to pair is
    /// offered as that instead.
    func offered(beside ready: [HostView]) -> [SshMachine] {
        machines.filter { machine in
            !ready.contains { $0.name.caseInsensitiveCompare(machine.name) == .orderedSame }
        }
    }

    /// The machine called `name`, when it can be added from here.
    func machine(named name: String) -> SshMachine? {
        machines.first { $0.addable && $0.name.caseInsensitiveCompare(name) == .orderedSame }
    }
}

/// A machine being added, as it was asked for and where that stands.
public struct MachineAdding: Equatable, Sendable {
    public var machine: AddMachine
    /// Nil until the daemon has said anything.
    public var progress: AddProgress?

    public init(machine: AddMachine, progress: AddProgress? = nil) {
        self.machine = machine
        self.progress = progress
    }

    var shown: String { machine.name.isEmpty ? machine.target : machine.name }
}

/// What adding a machine can ask for.
public struct SshActions {
    /// Adds a machine, or tries the last one again.
    public var add: @MainActor (AddMachine) -> Void
    /// Answers what ssh asks.
    public var answer: @MainActor (String) -> Void
    /// Stops after the step under way, or puts away why it stopped.
    public var stop: @MainActor () -> Void

    public init(
        add: @escaping @MainActor (AddMachine) -> Void = { _ in },
        answer: @escaping @MainActor (String) -> Void = { _ in },
        stop: @escaping @MainActor () -> Void = {}
    ) {
        self.add = add
        self.answer = answer
        self.stop = stop
    }
}

extension SshMachine {
    /// amux adds a machine with a shell script, which Windows has no shell
    /// for.
    var addable: Bool { platform != .windows }

    /// "Linux · Tailscale", "SSH config".
    var words: String {
        guard addable else { return "Windows · install amux there" }
        return [platform?.name, onTailnet ? "Tailscale" : "SSH config"].compactMap { $0 }.joined(separator: " · ")
    }
}

/// The machine a sheet is up for: one on the list, or one typed in.
struct SheetMachine: Identifiable {
    /// What ssh is given unless the person changes it.
    let target: String
    /// The same with who it signs in as, where that is known.
    let connectsAs: String
    let name: String
    var id: String { connectsAs }

    init(_ machine: SshMachine) {
        target = machine.target
        connectsAs = machine.user.isEmpty ? machine.target : "\(machine.user)@\(machine.target)"
        name = machine.name
    }

    /// `typed` is `user@host`, or a host alone.
    init(typed: String) {
        target = typed
        connectsAs = typed
        let host = typed.split(separator: "@").last.map(String.init) ?? typed
        // An address is no name; the machine's own does until it is given one.
        let address = host.contains(":") || host.allSatisfy { $0.isNumber || $0 == "." }
        name = address ? "" : host.split(separator: ".").first.map(String.init) ?? host
    }
}

/// The machines SSH reaches, and a field for one that is not listed.
struct SshGroup: View {
    let machines: [SshMachine]
    let open: @MainActor (SheetMachine) -> Void
    @State private var typed = ""

    var body: some View {
        Titled("Add over SSH") {
            ForEach(machines, id: \.target) { machine in
                row(.server) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(machine.name).font(.ui(.row, weight: .medium)).lineLimit(1)
                        Text(machine.words).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                    }
                    Spacer(minLength: 12)
                    if machine.addable {
                        Button("Add…") { open(SheetMachine(machine)) }
                            .buttonStyle(PillButtonStyle())
                            .accessibilityLabel("Add \(machine.name)")
                    }
                }
            }
            row(.terminal) {
                TextField("user@host", text: $typed)
                    .textFieldStyle(.plain)
                    .font(.ui(.row))
                    .onSubmit(openTyped)
                Button("Add…", action: openTyped)
                    .buttonStyle(PillButtonStyle())
                    .disabled(target.isEmpty)
            }
        }
        Text(
            "Installs amux if it isn’t there, then pairs. From your SSH config and Tailscale; nothing is contacted until you press Add.")
        .font(.ui(.meta))
        .foregroundStyle(Palette.textSecondary)
        .fixedSize(horizontal: false, vertical: true)
        .padding(.leading, 2)
        .padding(.top, -16)
    }

    private var target: String { typed.trimmingCharacters(in: .whitespaces) }

    private func openTyped() {
        if !target.isEmpty { open(SheetMachine(typed: target)) }
    }

    private func row(_ icon: AmuxIcon, @ViewBuilder _ content: () -> some View) -> some View {
        HStack(spacing: 12) {
            DeviceTile(icon: icon)
            content()
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
    }
}

/// What a machine is called and given, before anything is contacted.
public struct AddMachineSheet: View {
    let machine: SheetMachine
    let account: String?
    let others: [String]
    let add: @MainActor (AddMachine) -> Void
    let done: @MainActor () -> Void
    @State private var connectsAs: String
    @State private var name: String
    @State private var signIn = true
    @State private var introduce = true
    @State private var startAtBoot = true

    /// A machine on the list.
    public init(
        _ machine: SshMachine, account: String?, others: [String], add: @escaping @MainActor (AddMachine) -> Void = { _ in },
        done: @escaping @MainActor () -> Void = {}
    ) {
        self.init(SheetMachine(machine), account: account, others: others, add: add, done: done)
    }

    init(
        _ machine: SheetMachine, account: String?, others: [String], add: @escaping @MainActor (AddMachine) -> Void,
        done: @escaping @MainActor () -> Void
    ) {
        self.machine = machine
        self.account = account
        self.others = others
        self.add = add
        self.done = done
        _connectsAs = State(initialValue: machine.connectsAs)
        _name = State(initialValue: machine.name)
    }

    public var body: some View {
        let called = machine.name.isEmpty ? machine.target : machine.name
        VStack(alignment: .leading, spacing: 18) {
            HStack(alignment: .top, spacing: 14) {
                Icon(.server, size: 18)
                    .foregroundStyle(Palette.textSecondary)
                    .frame(width: 36, height: 36)
                    .background(
                        RoundedRectangle(cornerRadius: Radius.well, style: .continuous).fill(Color.primary.opacity(0.065)))
                VStack(alignment: .leading, spacing: 6) {
                    Text("Add \(called)").font(.ui(.title, weight: .semibold)).lineLimit(2)
                    Text("Connects over SSH, installs amux if it isn’t there, and pairs with this Mac.")
                        .foregroundStyle(Palette.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            VStack(alignment: .leading, spacing: 8) {
                Separated {
                    field("Connects as", text: $connectsAs)
                    field("Name", text: $name, prompt: "Its own")
                }
                .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.card))
                .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.line))
                Text("What your devices call it. If amux is already there, it keeps the name it has.")
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 2)
            }
            VStack(alignment: .leading, spacing: 12) {
                if let account {
                    Toggle(isOn: $signIn) { Choice(title: "Sign it in to your account", detail: account) }
                }
                OthersTick(names: others, on: $introduce)
                Toggle("Start amux when it restarts", isOn: $startAtBoot)
            }
            .toggleStyle(AccentCheckbox())
            HStack(spacing: 8) {
                Spacer()
                Button("Cancel", role: .cancel, action: done)
                    .buttonStyle(PillButtonStyle())
                    .keyboardShortcut(.cancelAction)
                Button("Add", action: begin)
                    .buttonStyle(PillButtonStyle(prominent: true))
                    .keyboardShortcut(.defaultAction)
                    .disabled(target.isEmpty)
            }
        }
        .font(.ui(.body))
        .padding(20)
        .frame(width: 440)
        .textTiers()
        .background(Palette.raised)
    }

    private var target: String { connectsAs.trimmingCharacters(in: .whitespaces) }

    private func begin() {
        // Left alone it is the name ssh knows it by, whose own settings say
        // who it signs in as.
        let kept = target == machine.connectsAs
        let user = target.contains("@") ? target.split(separator: "@").first.map(String.init) : nil
        add(
            AddMachine(
                target: kept ? machine.target : target, user: user ?? "",
                name: name.trimmingCharacters(in: .whitespaces), introduce: introduce && !others.isEmpty,
                account: signIn ? account : nil, startAtBoot: startAtBoot))
        done()
    }

    private func field(_ label: String, text: Binding<String>, prompt: String = "") -> some View {
        HStack(spacing: 12) {
            Text(label).foregroundStyle(Palette.textSecondary).frame(width: 90, alignment: .leading)
            TextField(label, text: text, prompt: Text(prompt)).textFieldStyle(.plain).labelsHidden()
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 36)
    }
}

/// A machine being added: each step as it is done, what ssh asks on the way
/// and why it stopped. Once added, the device's own page takes its place.
struct AddingPage: View {
    let adding: MachineAdding
    let actions: SshActions

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                Text("Adding \(adding.shown)").font(.ui(.heading, weight: .semibold))
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(Array((adding.progress?.steps ?? []).enumerated()), id: \.offset) { _, step in
                        StepRow(step: step)
                    }
                    if let question = adding.progress?.question {
                        Rectangle().fill(Palette.line).frame(height: 1).padding(.vertical, 8)
                        SshQuestionField(question: question, answer: actions.answer)
                            .id(question.text)
                            .padding(.horizontal, 14)
                            .padding(.bottom, 8)
                    }
                }
                .padding(.vertical, 8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.card))
                .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.line))
                if let failed = adding.progress?.failed {
                    Text(failed)
                        .foregroundStyle(Palette.failure)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                    HStack(spacing: 8) {
                        Button("Try Again") { actions.add(adding.machine) }
                            .buttonStyle(PillButtonStyle(prominent: true))
                        Button("Back") { actions.stop() }
                            .buttonStyle(PillButtonStyle())
                            .keyboardShortcut(.cancelAction)
                    }
                } else {
                    Button("Stop") { actions.stop() }.buttonStyle(PillButtonStyle())
                }
            }
            .font(.ui(.body))
            .frame(maxWidth: 620, alignment: .leading)
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 24)
            .frame(maxWidth: .infinity)
        }
    }
}

private struct StepRow: View {
    let step: AddStep

    var body: some View {
        HStack(spacing: 10) {
            mark.frame(width: 18, height: 18)
            Text(step.words)
                .foregroundStyle(step.state == .next ? Palette.textTertiary : Palette.text)
                .textSelection(.enabled)
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 32)
        .accessibilityElement(children: .combine)
        .accessibilityValue(said)
    }

    @ViewBuilder private var mark: some View {
        switch step.state {
        case .done: Icon(.check, size: 14).foregroundStyle(Palette.textSecondary)
        case .now: ProgressView().controlSize(.small)
        case .next: Circle().strokeBorder(Palette.textQuaternary).frame(width: 12, height: 12)
        case .failed: Icon(.triangleAlert, size: 14).foregroundStyle(Palette.failure)
        }
    }

    private var said: String {
        switch step.state {
        case .done: "Done"
        case .now: "Under way"
        case .next: "Not started"
        case .failed: "Didn’t work"
        }
    }
}

/// What ssh asks, in its own words, and where to answer it. The answer goes
/// to ssh and is kept nowhere.
private struct SshQuestionField: View {
    let question: SshQuestion
    let answer: @MainActor (String) -> Void
    @State private var reply = ""
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(question.text)
                .font(.mono(.callout))
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                Group {
                    if question.secret {
                        SecureField("Answer", text: $reply)
                    } else {
                        TextField("Answer", text: $reply)
                    }
                }
                .textFieldStyle(.roundedBorder)
                .labelsHidden()
                .focused($focused)
                .onSubmit { answer(reply) }
                .frame(maxWidth: 260)
                Button("Answer") { answer(reply) }.buttonStyle(PillButtonStyle())
            }
        }
        .onAppear { focused = true }
    }
}
