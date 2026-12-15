import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// The Settings window as the core has it: this Mac's everyday settings, in
/// the words setting up used, the accounts on it, and its records to save.
public struct SettingsScreen: View {
    let page: SettingsPage?
    let accounts: AccountsView?
    /// The account in front, for a sign-in under way.
    let account: AmuxAppCore.AccountView?
    let export: ExportView?

    public init(
        page: SettingsPage?, accounts: AccountsView?, account: AmuxAppCore.AccountView?, export: ExportView?
    ) {
        self.page = page
        self.accounts = accounts
        self.account = account
        self.export = export
    }

    public var body: some View {
        Group {
            if let page, let settings = page.settings {
                SettingsForm(
                    page: page, settings: settings, accounts: accounts, account: account, export: export)
            } else if page?.unread == true {
                VStack(spacing: 8) {
                    Text("amux isn’t running").font(.ui(.title, weight: .semibold))
                    Text("Its settings show once it answers.").foregroundStyle(Palette.textSecondary)
                }
                .padding(Metrics.gutter)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                HStack(spacing: 8) {
                    Working(size: 12)
                    Text("Connecting…").foregroundStyle(Palette.textSecondary)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .font(.ui(.body))
        .textTiers()
        .background(Palette.content)
        .frame(width: 540)
        .frame(minHeight: 680)
    }
}

private struct SettingsForm: View {
    let page: SettingsPage
    let settings: SettingLines
    let accounts: AccountsView?
    let account: AmuxAppCore.AccountView?
    let export: ExportView?
    @Environment(\.desk) private var desk
    @FocusState private var naming: Bool

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                if page.unread {
                    Text("amux isn’t answering, so these may be out of date.")
                        .font(.ui(.meta))
                        .foregroundStyle(Palette.caution)
                }
                SettingsGroup("This Mac") {
                    SettingRow("Name", note: "How this Mac appears on your other devices.") {
                        GivenField(.deviceName, given: settings.name, prompt: "Name")
                            .labelsHidden()
                            .textFieldStyle(.plain)
                            .multilineTextAlignment(.trailing)
                            .frame(maxWidth: 200)
                            .focused($naming)
                            .onSubmit { desk.act(.settings(.takeName)) }
                            .onExitCommand { desk.act(.settings(.leaveName)) }
                            .onChange(of: naming) { _, focused in if !focused { desk.act(.settings(.takeName)) } }
                    }
                    if let start = settings.startAtLogin {
                        SettingRow("Start amux when you log in") {
                            SwitchControl("Start amux when you log in", line: start)
                        }
                    }
                    SettingRow(
                        "Keep this Mac awake while it’s plugged in",
                        note: "On battery, only while an agent is working."
                    ) {
                        SwitchControl("Keep this Mac awake", line: settings.keepAwake)
                    }
                }

                SettingsGroup(
                    "Repositories", footer: "Agents work in these, whether you start them here or from your phone.",
                    trailing: { Button("Add Repository…", action: addFolders) }
                ) {
                    if settings.repositories.isEmpty && settings.adding.isEmpty {
                        SettingRow("No repositories yet") { EmptyView() }
                    }
                    ForEach(settings.repositories, id: \.path) { line in
                        RepositoryRow(path: line.path, remove: line.remove)
                    }
                    ForEach(settings.adding, id: \.self) { path in
                        RepositoryRow(path: path, remove: nil)
                    }
                }

                SettingsGroup(
                    "Help improve amux",
                    footer: settings.nightly.on
                        ? "Nightly builds send usage counts and reports, so both stay on while you get them." : nil
                ) {
                    SettingRow("Send usage counts", note: "Counts and choices. Never your chats, code, or file names.") {
                        SwitchControl("Send usage counts", line: settings.telemetry)
                    }
                    SettingRow(
                        "Send a report automatically when something goes wrong",
                        note: "Never your chats, code, or file names."
                    ) {
                        SwitchControl("Send reports", line: settings.autoReports)
                    }
                    SettingRow("Nightly builds", note: "Newer builds every few hours, ahead of stable.") {
                        SwitchControl("Nightly builds", line: settings.nightly)
                    }
                }
                .confirmationDialog(
                    "Turn on nightly builds?",
                    isPresented: desk.shown(page.nightlyQuestion != nil, putAway: page.nightlyQuestion?.no),
                    titleVisibility: .visible
                ) {
                    if let question = page.nightlyQuestion {
                        Button("Turn On") { desk.press(question.yes) }
                        Button("Cancel", role: .cancel) { desk.press(question.no) }
                    }
                } message: {
                    Text("Nightly builds send usage counts and reports automatically, so both turn on.")
                }

                SettingsGroup("Accounts", trailing: { addAccount }) {
                    AccountLines(accounts: accounts, account: account)
                }

                if !settings.experiments.isEmpty {
                    SettingsGroup(
                        "Experiments",
                        footer: settings.experiments.contains(where: \.applying)
                            ? "amux restarts to apply the change. Agents keep running." : nil
                    ) {
                        ForEach(settings.experiments, id: \.name) { experiment in
                            SettingRow(experiment.name.capitalizedFirst, note: experiment.description) {
                                if experiment.applying {
                                    // amux restarts to run what the switch now
                                    // says; until it has, neither on nor off is
                                    // true.
                                    HStack(spacing: 6) {
                                        ProgressView().controlSize(.small)
                                        Text("Applying…").foregroundStyle(Palette.textSecondary)
                                    }
                                } else {
                                    SwitchControl(experiment.name.capitalizedFirst, line: experiment.switch)
                                }
                            }
                        }
                    }
                }

                if let export {
                    SettingsGroup("Troubleshooting") {
                        SettingRow(
                            "Save amux’s records", note: "A file of what amux noted, to send with a problem you report."
                        ) {
                            ActButton("Save…", export.export)
                        }
                        if let failed = export.failed {
                            SettingRow("The records weren’t saved", note: NoticeWords.notTaken(failed)) { EmptyView() }
                        }
                    }
                }

                if let problem = page.problem {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text("\(NoticeWords.setting(problem.setting)): \(NoticeWords.notTaken(problem.why))")
                            .foregroundStyle(Palette.failure)
                            .textSelection(.enabled)
                        ActButton(problem.putAway) { Icon(.x, size: 11).foregroundStyle(Palette.textSecondary) }
                            .buttonStyle(.plain)
                            .help("Dismiss")
                            .accessibilityLabel("Dismiss")
                    }
                }
            }
            .padding(.horizontal, 24)
            .padding(.vertical, 24)
        }
        // The main window's ground and controls, so Settings reads as the
        // same app: black, with blue switches and the window's pills.
        .background(Palette.content)
        .toggleStyle(AccentSwitch())
        .buttonStyle(PillButtonStyle(small: true))
        .onAppear {
            // The window opens with nothing in hand: the name field would
            // otherwise take the focus and show its words selected.
            Task { @MainActor in naming = false }
        }
        .modifier(LeavingAlerts(question: accounts?.question))
    }

    @ViewBuilder private var addAccount: some View {
        if let accounts { ActButton("Add Account…", accounts.add) }
    }

    /// Folders picked in the system's own dialog join the repositories.
    private func addFolders() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = true
        panel.prompt = "Add"
        guard panel.runModal() == .OK else { return }
        desk.act(.settings(.addFolders(panel.urls.map(\.standardizedFileURL.path))))
    }
}

/// A setting's switch: what it is as amux last said, and pressing it asks
/// for the other way. One the person cannot change is drawn faint.
private struct SwitchControl: View {
    let title: String
    let line: SwitchLine
    @Environment(\.desk) private var desk

    init(_ title: String, line: SwitchLine) {
        self.title = title
        self.line = line
    }

    var body: some View {
        Toggle(title, isOn: desk.flip(line.on, line.flip))
            .disabled(line.flip.ready == nil)
            .opacity(line.flip.ready == nil ? 0.45 : 1)
    }
}

/// The profiles on this Mac: who each is signed in as, and what can be done
/// with it.
private struct AccountLines: View {
    let accounts: AccountsView?
    let account: AmuxAppCore.AccountView?

    var body: some View {
        let lines = accounts?.accounts ?? account.map { [$0.account] } ?? []
        if lines.isEmpty {
            // No profile yet: amux is starting, or not running at all.
            SettingRow("Waiting for amux…") { EmptyView() }
        }
        ForEach(lines, id: \.profile) { line in
            AccountLine(line: line, signing: line.signingIn || (line.inFront && account?.signingIn != nil) ? account?.signingIn : nil)
        }
    }
}

private struct AccountLine: View {
    let line: ProfileLine
    let signing: SigningInView?

    var body: some View {
        HStack(spacing: 12) {
            ProfilePicture(url: line.pictureUrl, name: shownName, size: 28)
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(shownName).lineLimit(1)
                    if line.inFront && signing == nil {
                        Text("In front").font(.ui(.caption)).foregroundStyle(Palette.textTertiary)
                    }
                }
                if let signing {
                    signingIn(signing)
                } else {
                    Text(detail).font(.ui(.meta)).foregroundStyle(Palette.textSecondary).lineLimit(1)
                }
            }
            Spacer()
            if let signing {
                ActButton("Cancel", signing.cancel)
            } else {
                ActButton("Use", line.switch)
                ActButton("Get Pro…", line.getPro)
                ActButton("Sign In…", line.signIn)
                ActButton("Sign Out", line.signOut)
                ActButton("Remove…", line.remove)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .frame(minHeight: 44)
    }

    private var shownName: String {
        if !line.name.isEmpty { return line.name }
        if !line.email.isEmpty { return line.email }
        return line.label
    }

    private var detail: String {
        let email = line.name.isEmpty || line.email.isEmpty ? nil : line.email
        let standing: String =
            switch line.standing {
            case .noAccount: "Not signed in. Sign in to reach this Mac from your phone on any network, with Pro."
            case .signedOut: line.email.isEmpty ? "Signed out" : "Signed out of \(line.email)"
            case .connecting: "Connecting…"
            case .free: "Free"
            case .pro: "Pro"
            case .retrying: "Can’t reach amux’s service. Trying again…"
            case .signInAgain: "Sign in again to stay connected"
            case .needsUpdate: "Update amux to stay connected"
            }
        return [email, standing].compactMap { $0 }.joined(separator: " · ")
    }

    private func signingIn(_ signing: SigningInView) -> some View {
        HStack(spacing: 6) {
            Text("Continue in your browser…")
                .font(.ui(.meta))
                .foregroundStyle(Palette.textSecondary)
            if let code = signing.code, !code.code.isEmpty {
                Text(code.code)
                    .font(.mono(.meta, weight: .semibold))
                    .tracking(1)
                    .textSelection(.enabled)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 1)
                    .background(
                        RoundedRectangle(cornerRadius: Radius.well, style: .continuous)
                            .fill(Palette.well))
            }
        }
    }
}

/// What is asked before an account goes from this Mac.
private struct LeavingAlerts: ViewModifier {
    let question: LeavingQuestion?
    @Environment(\.desk) private var desk

    func body(content: Content) -> some View {
        content
            .alert(title, isPresented: desk.shown(asked, putAway: cancel)) {
                switch question {
                case .remove(_, _, let remove, let cancel)?:
                    Button("Cancel", role: .cancel) { desk.press(cancel) }
                    Button("Remove", role: .destructive) { desk.press(remove) }
                case .renews(_, _, _, let stop, let cancel)?:
                    Button("Cancel", role: .cancel) { desk.press(cancel) }
                    Button("Stop Renewing…") { desk.press(stop) }
                default:
                    EmptyView()
                }
            } message: {
                switch question {
                case .remove?:
                    Text("This Mac forgets the account’s devices. The account and its agents stay.")
                case .renews(_, _, let at, _, _)?:
                    Text("Nothing is deleted while a subscription renews. Stop it on \(NoticeWords.seller(at)) first.")
                default:
                    EmptyView()
                }
            }
    }

    /// Deleting an account is never asked here: it is done on a phone.
    private var asked: Bool {
        switch question {
        case .remove?, .renews?: true
        case .delete?, nil: false
        }
    }

    private var cancel: Offer? {
        switch question {
        case .remove(_, _, _, let cancel)?, .renews(_, _, _, _, let cancel)?, .delete(_, _, _, _, _, let cancel)?:
            cancel
        case nil: nil
        }
    }

    private var title: String {
        switch question {
        case .remove(_, let email, _, _)?: email.isEmpty ? "Remove this account?" : "Remove \(email)?"
        case .renews(_, let email, _, _, _)?: email.isEmpty ? "The subscription renews" : "\(email)’s subscription renews"
        default: ""
        }
    }
}

/// A titled group of settings on one card, split by hairlines, as the
/// host page groups its facts; a footnote and an action may follow it.
private struct SettingsGroup<Content: View, Trailing: View>: View {
    let title: String
    var footer: String?
    @ViewBuilder let trailing: Trailing
    @ViewBuilder let content: Content

    init(
        _ title: String, footer: String? = nil, @ViewBuilder trailing: () -> Trailing = { EmptyView() },
        @ViewBuilder content: () -> Content
    ) {
        self.title = title
        self.footer = footer
        self.trailing = trailing()
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.ui(.meta, weight: .medium)).foregroundStyle(Palette.textSecondary).padding(.leading, 2)
            Separated { content }
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.card))
                .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.line))
            HStack(alignment: .firstTextBaseline) {
                if let footer {
                    Text(footer).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                }
                Spacer(minLength: 12)
                trailing
            }
            .padding(.horizontal, 2)
        }
    }
}

/// One setting: its title over a quiet note on the left, its control on
/// the right, centred against both.
private struct SettingRow<Control: View>: View {
    let title: String
    var note: String?
    @ViewBuilder let control: Control

    init(_ title: String, note: String? = nil, @ViewBuilder control: () -> Control) {
        self.title = title
        self.note = note
        self.control = control()
    }

    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).foregroundStyle(Palette.text)
                if let note {
                    Text(note).font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 12)
            control
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .frame(minHeight: 44)
    }
}

/// A repository new agents start in: its name over where it is, and a
/// remove button while the pointer is on it; one still being added has a
/// spinner in its place.
private struct RepositoryRow: View {
    let path: String
    let remove: Offer?
    @State private var hovering = false

    var body: some View {
        HStack(spacing: 10) {
            Icon(.folder, size: 14, optical: false).foregroundStyle(Palette.textSecondary)
            VStack(alignment: .leading, spacing: 2) {
                Text((path as NSString).lastPathComponent).foregroundStyle(Palette.text).lineLimit(1)
                Text(tilde((path as NSString).deletingLastPathComponent))
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textSecondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            .help(path)
            Spacer(minLength: 12)
            if let remove {
                ActButton(remove) {
                    Icon(.x, size: 12)
                        .foregroundStyle(Palette.textSecondary)
                        .frame(width: 24, height: 24)
                        .contentShape(Rectangle())
                }
                .buttonStyle(HoverButtonStyle())
                .help("Remove \(tilde(path))")
                .accessibilityLabel("Remove \(tilde(path))")
                .opacity(hovering ? 1 : 0)
            } else {
                ProgressView().controlSize(.small).frame(width: 24, height: 24)
            }
        }
        .padding(.leading, 14)
        .padding(.trailing, 8)
        .padding(.vertical, 8)
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
    }
}

/// A switch in ink whether or not the window is in front, as the
/// main window's controls are; the system's goes grey in a background
/// window. It draws the switch alone: the row says what it switches, and
/// the label stays as its accessible name.
struct AccentSwitch: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack {
            Capsule()
                .fill(configuration.isOn ? Palette.primary : Color.primary.opacity(0.16))
                .frame(width: 34, height: 20)
                .overlay(alignment: configuration.isOn ? .trailing : .leading) {
                    Circle().fill(configuration.isOn ? Palette.onPrimary : .white).frame(width: 16, height: 16).padding(2)
                        .shadow(color: .black.opacity(0.2), radius: 1, y: 0.5)
                }
                .animation(.snappy(duration: 0.15), value: configuration.isOn)
                .onTapGesture { configuration.isOn.toggle() }
        }
        .accessibilityRepresentation {
            Toggle(isOn: configuration.$isOn) { configuration.label }
        }
    }
}
