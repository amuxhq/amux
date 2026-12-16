import AmuxAppCore
import AmuxValues
import AmuxWords
import SwiftUI

/// The machines SSH reaches from this Mac that amux can be put on, and a
/// field for one that is not listed.
struct SshGroup: View {
    let devices: DevicesView
    @Environment(\.desk) private var desk

    var body: some View {
        Titled("Add over SSH") {
            ForEach(devices.ssh, id: \.target) { machine in
                row(.server) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(machine.name).font(.ui(.row, weight: .medium)).lineLimit(1)
                        Text(Self.words(machine)).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                    }
                    Spacer(minLength: 12)
                    ActButton("Add…", machine.add)
                        .buttonStyle(PillButtonStyle())
                        .accessibilityLabel("Add \(machine.name)")
                }
            }
            row(.terminal) {
                SshField(field: .sshTarget(devices.profile), given: devices.sshTyped, prompt: "user@host")
                    .textFieldStyle(.plain)
                    .font(.ui(.row))
                    .onSubmit { desk.press(devices.addTyped) }
                ActButton("Add…", devices.addTyped).buttonStyle(PillButtonStyle())
            }
        }
        Text("Installs amux if it isn’t there, then pairs. From your SSH config and Tailscale; nothing is contacted until you press Add.")
            .font(.ui(.meta))
            .foregroundStyle(Palette.textSecondary)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.leading, 2)
            .padding(.top, -16)
    }

    private func row(_ icon: AmuxIcon, @ViewBuilder _ content: () -> some View) -> some View {
        HStack(spacing: 12) {
            DeviceTile(icon: icon)
            content()
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
    }

    /// "Linux · Tailscale", "SSH config".
    private static func words(_ machine: SshOffer) -> String {
        [machine.platform.name, machine.onTailnet ? "Tailscale" : "SSH config"].compactMap { $0 }
            .joined(separator: " · ")
    }
}

/// How a machine is to be added, asked before anything is contacted: what
/// ssh is given, what it is called, and what is done once it is paired.
struct AddMachineSheet: View {
    let choices: AddChoices
    let profile: ByteKey
    @Environment(\.desk) private var desk

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            HStack(alignment: .top, spacing: 14) {
                Icon(HostWords.symbol(choices.platform), size: 18)
                    .foregroundStyle(Palette.textSecondary)
                    .frame(width: 36, height: 36)
                    .background(
                        RoundedRectangle(cornerRadius: Radius.well, style: .continuous).fill(Color.primary.opacity(0.065)))
                VStack(alignment: .leading, spacing: 6) {
                    Text("Add \(choices.target)").font(.ui(.title, weight: .semibold)).lineLimit(2)
                    Text("Connects over SSH, installs amux if it isn’t there, and pairs with this Mac.")
                        .foregroundStyle(Palette.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            VStack(alignment: .leading, spacing: 8) {
                Separated {
                    field("Connects as") {
                        SshField(field: .sshConnectsAs(profile), given: choices.connectsAs, prompt: "")
                    }
                    field("Name") { SshField(field: .sshName(profile), given: choices.name, prompt: "Its own") }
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
                if let signIn = choices.signIn {
                    Toggle(isOn: desk.flip(signIn.on, signIn.turn)) {
                        Choice(title: "Sign it in to your account", detail: choices.account ?? "")
                    }
                    .whyNot(signIn.turn.why)
                }
                if let introduce = choices.introduce {
                    OthersTick(names: choices.others, on: desk.flip(introduce.on, introduce.turn))
                        .whyNot(introduce.turn.why)
                }
                Toggle("Start amux when it restarts", isOn: desk.flip(choices.startAtBoot.on, choices.startAtBoot.turn))
                    .whyNot(choices.startAtBoot.turn.why)
            }
            .toggleStyle(AccentCheckbox())
            HStack(spacing: 8) {
                Spacer()
                ActButton("Cancel", choices.cancel)
                    .buttonStyle(PillButtonStyle())
                    .keyboardShortcut(.cancelAction)
                ActButton("Add", choices.add)
                    .buttonStyle(PillButtonStyle(prominent: true))
                    .keyboardShortcut(.defaultAction)
            }
        }
        .font(.ui(.body))
        .padding(20)
        .frame(width: 440)
        .textTiers()
        .background(Palette.raised)
    }

    private func field(_ label: String, @ViewBuilder _ content: () -> some View) -> some View {
        HStack(spacing: 12) {
            Text(label).foregroundStyle(Palette.textSecondary).frame(width: 90, alignment: .leading)
            content().textFieldStyle(.plain).labelsHidden()
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 36)
    }
}

/// A machine being added: each step as it is done, what ssh asks on the way
/// and how it ended.
struct AddingPage: View {
    let adding: AddingView
    let profile: ByteKey

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                Text("Adding \(adding.name)").font(.ui(.heading, weight: .semibold))
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(adding.steps, id: \.step) { step in
                        StepRow(words: AddWords.step(step, of: adding), state: step.state)
                    }
                    if let question = adding.question {
                        Rectangle().fill(Palette.line).frame(height: 1).padding(.vertical, 8)
                        SshQuestionField(question: question, profile: profile)
                            .id(question.text)
                            .padding(.horizontal, 14)
                            .padding(.bottom, 8)
                    }
                }
                .padding(.vertical, 8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.card))
                .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.line))
                end
            }
            .font(.ui(.body))
            .frame(maxWidth: 620, alignment: .leading)
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 24)
            .frame(maxWidth: .infinity)
        }
    }

    @ViewBuilder private var end: some View {
        switch adding.end {
        case .added(let runThere, let others)?:
            VStack(alignment: .leading, spacing: 8) {
                Text(PairingWords.paired(PlaceNames.host(adding.name), will: others))
                    .fixedSize(horizontal: false, vertical: true)
                if !runThere.isEmpty {
                    Text("amux is running, but won’t start by itself until you run this there:")
                        .foregroundStyle(Palette.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                    Command(runThere)
                }
            }
            ActButton("Done", adding.putAway).buttonStyle(PillButtonStyle(prominent: true))
        case .failed(let step, let why)?:
            Text(AddWords.failed(why, at: step, name: adding.name))
                .foregroundStyle(Palette.failure)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                ActButton("Try Again", adding.again).buttonStyle(PillButtonStyle(prominent: true))
                ActButton("Back", adding.putAway)
                    .buttonStyle(PillButtonStyle())
                    .keyboardShortcut(.cancelAction)
            }
        case nil:
            ActButton("Stop", adding.stop).buttonStyle(PillButtonStyle())
        }
    }
}

/// How adding a machine says each step, and why it stopped.
enum AddWords {
    static func step(_ step: AddStepView, of adding: AddingView) -> String {
        let done = step.state == .done
        return switch step.step {
        case .connect:
            !done ? "Connecting over SSH"
                : adding.user.isEmpty ? "Connected over SSH" : "Connected over SSH as \(adding.user)"
        case .install:
            !done ? "Installing amux"
                : adding.found.map { $0.installed ? "Installed amux \($0.version)" : "amux \($0.version) was there already" }
                    ?? "Installed amux"
        case .start: done ? "amux is running" : "Starting amux"
        case .pair: done ? "Paired" : "Pairing"
        case .signIn:
            if let own = adding.ownAccount {
                done ? "Already signed in as \(own)" : "Signing in"
            } else if let account = adding.account {
                done ? "Signed in as \(account)" : "Signing in as \(account)"
            } else {
                done ? "Signed in" : "Signing in"
            }
        }
    }

    static func failed(_ why: AmuxAppCore.AddFailed, at step: AmuxAppCore.AddStep, name: String) -> String {
        switch why {
        case .tooOld: "The amux on \(name) is too old to be added. Run `amux update` there, then try again."
        case .thisDevice: "\(name) is this device."
        case .said(let words): "\(doing(step)) didn’t work: \(words)."
        }
    }

    private static func doing(_ step: AmuxAppCore.AddStep) -> String {
        switch step {
        case .connect: "Connecting over SSH"
        case .install: "Installing amux"
        case .start: "Starting amux"
        case .pair: "Pairing"
        case .signIn: "Signing in"
        }
    }
}

private struct StepRow: View {
    let words: String
    let state: AddStepState

    var body: some View {
        HStack(spacing: 10) {
            mark.frame(width: 18, height: 18)
            Text(words)
                .foregroundStyle(state == .next ? Palette.textTertiary : Palette.text)
                .textSelection(.enabled)
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 32)
        .accessibilityElement(children: .combine)
        .accessibilityValue(said)
    }

    @ViewBuilder private var mark: some View {
        switch state {
        case .done: Icon(.check, size: 14).foregroundStyle(Palette.textSecondary)
        case .now: ProgressView().controlSize(.small)
        case .next: Circle().strokeBorder(Palette.textQuaternary).frame(width: 12, height: 12)
        case .failed: Icon(.triangleAlert, size: 14).foregroundStyle(Palette.failure)
        }
    }

    private var said: String {
        switch state {
        case .done: "Done"
        case .now: "Under way"
        case .next: "Not started"
        case .failed: "Didn’t work"
        }
    }
}

/// What ssh asks, in its own words, and where to answer it. The core keeps
/// the answer until it goes to ssh, and keeps it nowhere after.
private struct SshQuestionField: View {
    let question: SshQuestionView
    let profile: ByteKey
    @Environment(\.desk) private var desk
    @State private var text = ""
    @State private var rev: UInt64?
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
                        SecureField("Answer", text: $text)
                    } else {
                        TextField("Answer", text: $text)
                    }
                }
                .textFieldStyle(.roundedBorder)
                .labelsHidden()
                .focused($focused)
                .keysTarget(.field(.sshReply(profile)), focused: $focused)
                .onSubmit { desk.press(question.send) }
                .frame(maxWidth: 260)
                ActButton("Answer", question.send).buttonStyle(PillButtonStyle())
            }
        }
        // The words the core keeps, as GivenField keeps them; a secure field
        // is not one of its kind.
        .onChange(of: question.reply.rev, initial: true) { _, now in
            guard now != rev else { return }
            rev = now
            text = question.reply.words.text
        }
        .onChange(of: text) { _, now in
            guard let rev, now != question.reply.words.text else { return }
            desk.act(fieldTyped(field: .sshReply(profile), words: AmuxAppCore.Words(text: now, files: []), rev: rev))
        }
    }
}

/// A field of adding over SSH whose words the core keeps, which takes the
/// keys when the core asks and says when it has them.
private struct SshField: View {
    let field: FieldId
    let given: Given
    let prompt: String
    @FocusState private var focused: Bool

    var body: some View {
        GivenField(field, given: given, prompt: prompt)
            .focused($focused)
            .keysTarget(.field(field), focused: $focused)
    }
}
