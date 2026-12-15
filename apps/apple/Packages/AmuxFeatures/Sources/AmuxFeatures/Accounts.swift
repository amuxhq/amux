import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

extension ProfileLine {
    /// Whether this profile is signed in to an account.
    var isSignedIn: Bool { standing != .noAccount && standing != .signedOut }

    /// Whether this profile belongs to a named account (signed in or remembered).
    var isNamed: Bool { standing != .noAccount }

    /// How the account is named on screen.
    var displayName: String {
        if !name.isEmpty { return name }
        if !email.isEmpty { return email }
        return label
    }

    var pictureURL: URL? {
        pictureUrl.isEmpty ? nil : URL(string: pictureUrl)
    }

    /// The second line under the account's name: what this phone actually knows.
    var subtitleLine: String {
        if !isSignedIn { return String(localized: "Signed out") }
        if standing == .signInAgain { return String(localized: "Sign in again") }
        if let devices = seen?.devices, devices > 0 {
            return devices == 1 ? String(localized: "1 device") : String(localized: "\(devices) devices")
        }
        return email
    }

    /// Whether the relay carries this account's hosts, in two words.
    var proSummary: String {
        let pro = standing == .pro || (standing != .free && seen?.pro == true)
        return pro ? String(localized: "Subscribed") : String(localized: "Not subscribed")
    }
}

/// One account, as a row.
///
/// The second line is what this phone actually knows: how many machines the
/// account reaches where there is a connection to have counted them, that it
/// is signed out where it is, and the address otherwise. Nothing here is
/// inferred — an account nobody has connected to says its own name and no more.
struct AccountRow: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let line: ProfileLine

    var body: some View {
        let selected = line.inFront
        let signedIn = line.isSignedIn
        let signingIn = line.signingIn
        let name = line.displayName
        let subtitle = line.subtitleLine
        Button {
            // Signing back in is already under way: a second press would
            // only be refused, and a row dimmed to say so cannot be read.
            guard !signingIn else { return }
            if signedIn {
                phone.press(line.switch)
            } else {
                phone.press(line.signIn)
            }
        } label: {
            HStack(spacing: 12) {
                InitialsDisc(name: name, pictureURL: line.pictureURL, signedIn: signedIn, filled: selected)
                VStack(alignment: .leading, spacing: 1) {
                    Text(name)
                        .designFont(.body, design)
                        .foregroundStyle(signedIn ? design.ink.color : design.inkMuted.color)
                        .lineLimit(1)
                    Text(subtitle)
                        .designFont(.caption, design)
                        .foregroundStyle(design.inkFaint.color)
                        .lineLimit(1)
                }
                Spacer(minLength: 8)
                trailing
            }
            .padding(.vertical, 11)
            .contentShape(Rectangle())
        }
        .buttonStyle(.amuxRow)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(selected ? [.isSelected] : [])
        .identified(
            "account.\(line.email)",
            label: "\(name), \(subtitle)",
            value: signingIn ? "signing in"
                : selected ? "selected" : signedIn ? "signed in" : "signed out",
            enabled: !signingIn)
    }

    @ViewBuilder
    private var trailing: some View {
        if line.signingIn {
            SigningIn(font: .caption)
        } else if line.inFront {
            Icon(.check, size: 17)
                .foregroundStyle(design.accent.color)
                .accessibilityHidden(true)
        } else if !line.isSignedIn {
            Text("Sign In")
                .designFont(.caption, design)
                .foregroundStyle(design.accent.color)
        } else if let waiting = line.seen?.needYou, waiting > 0 {
            // Only ever drawn from a count something actually reported. An
            // account this phone has no connection to says nothing here.
            Text("\(waiting)")
                .designFont(.monoSmall, design)
                .foregroundStyle(design.onAccent.color)
                .padding(.horizontal, 7)
                .padding(.vertical, 2)
                .background(Capsule().fill(design.accent.color))
                .accessibilityLabel("\(waiting) need you")
                // Named in its own right: the row's own name carries what the
                // row says about the account, and the number is a fact about
                // somewhere else that changes while the row does not.
                .identified(
                    "account.\(line.email).waiting",
                    label: "\(waiting) need you", value: "\(waiting)")
        }
    }
}

/// What an account is recognised by before its name is read: its profile
/// picture where it has one, and two letters until that arrives or where it
/// has none.
struct InitialsDisc: View {
    @Environment(\.design) private var design
    let name: String
    let pictureURL: URL?
    let signedIn: Bool
    let filled: Bool
    var size: CGFloat = 30

    var body: some View {
        Text(Self.initials(of: name))
            .font(.system(size: size * 0.36, weight: .semibold))
            .foregroundStyle(filled ? design.onAccent.color : design.inkMuted.color)
            .frame(width: size, height: size)
            .background(Circle().fill(filled ? design.accent.color : design.sunken.color))
            .overlay { AccountPicture(url: pictureURL, size: size) }
            .opacity(signedIn ? 1 : 0.5)
            .accessibilityHidden(true)
    }

    /// Two letters, because one is not enough to tell two accounts apart at a
    /// glance and three stops reading as a monogram. A name of two words gives
    /// one letter from each; a single word gives its first two.
    static func initials(of name: String) -> String {
        let words = name.split(separator: " ").prefix(2)
        guard let first = words.first else { return "?" }
        let letters = words.count > 1
            ? words.compactMap(\.first).map(String.init).joined()
            : String(first.prefix(2))
        return letters.uppercased()
    }
}

/// An account's profile picture as a circle, drawn over whatever stands in
/// for it: nothing at all until it has loaded, or where it fails to.
struct AccountPicture: View {
    let url: URL?
    let size: CGFloat

    var body: some View {
        if let url {
            AsyncImage(url: url) { phase in
                if let image = phase.image {
                    image.resizable().scaledToFill()
                }
            }
            .frame(width: size, height: size)
            .clipShape(Circle())
            .accessibilityHidden(true)
        }
    }
}

/// You: the accounts this phone knows, what the one on screen has, and the
/// things that belong to the phone rather than to any account.
///
/// One page rather than a list of screens. Appearance is a control on its own
/// row instead of a value behind a page, support sits with reporting because
/// "something is wrong" is one intent with two exits, and an account's own
/// actions sit under the list of accounts because they are that list's
/// selected row continued.
public struct YouScreen: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    @Environment(\.openURL) private var openURL
    private let accounts: AccountsView
    private let offers: PhoneOffers
    private let account: AmuxAppCore.AccountView?
    private let settings: SettingsPage?
    private let appearance: AppearanceView?
    private let notifications: NotificationsView?
    private let export: ExportView?
    private let close: @MainActor () -> Void

    private static let supportURL = URL(string: "https://amux.sh/support")!
    private static let cloudHost = "amux.sh"

    public init(
        accounts: AccountsView,
        offers: PhoneOffers,
        account: AmuxAppCore.AccountView? = nil,
        settings: SettingsPage? = nil,
        appearance: AppearanceView? = nil,
        notifications: NotificationsView? = nil,
        export: ExportView? = nil,
        close: @escaping @MainActor () -> Void = {}
    ) {
        self.accounts = accounts
        self.offers = offers
        self.account = account
        self.settings = settings
        self.appearance = appearance
        self.notifications = notifications
        self.export = export
        self.close = close
    }

    private var namedAccounts: [ProfileLine] {
        accounts.accounts.filter(\.isNamed)
    }

    private var selectedAccount: ProfileLine? {
        namedAccounts.first(where: \.inFront)
    }

    public var body: some View {
        ZStack {
            Ground()
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    accountList
                    if let selected = selectedAccount { accountSection(selected) }
                    if hasPhoneSection { phoneSection }
                    helpSection
                }
                .padding(.horizontal, design.metrics.gutter)
                .padding(.bottom, 34)
            }
        }
        .navigationTitle("Settings")
        .toolbarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                BarButton(.x, label: String(localized: "Close"), identifier: "you.close") {
                    close()
                }
            }
        }
        // A screen is a container of the things on it, not a name for all of
        // them: without this every row underneath answers to the screen's name.
        .accessibilityElement(children: .contain)
        .identified("you", value: selectedAccount?.email ?? "none")
    }

    private var accountList: some View {
        VStack(alignment: .leading, spacing: 8) {
            SectionHead(title: "Accounts")
            VStack(spacing: 0) {
                ForEach(namedAccounts, id: \.profile) { line in
                    AccountRow(line: line)
                        .padding(.horizontal, 14)
                        // On the row itself, because the account's own section
                        // below is only ever the selected account's, and an
                        // account signed out of is the one most likely to be
                        // taken off a phone.
                        .contextMenu {
                            if line.remove.shown {
                                Button(role: .destructive) { phone.press(line.remove) } label: {
                                    Label("Remove from This Phone", icon: .circleMinus)
                                }
                                .disabled(line.remove.ready == nil)
                            }
                        }
                        .accessibilityAction(named: "Remove from This Phone") {
                            phone.press(line.remove)
                        }
                    rule(inset: 14)
                }
                if adding {
                    signingInRow(namedAccounts.isEmpty ? "you.signIn" : "you.add")
                } else if namedAccounts.isEmpty {
                    signIn
                } else if accounts.add.shown {
                    Button { phone.press(accounts.add) } label: {
                        HStack(spacing: 12) {
                            Icon(.plus, size: 18)
                                .frame(width: 30)
                            Text("Add Account")
                                .designFont(.body, design)
                            Spacer(minLength: 0)
                        }
                        .foregroundStyle(design.accent.color)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 13)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.amuxRow)
                    .disabled(accounts.add.ready == nil)
                    .identified("you.add", label: "Add Account", enabled: accounts.add.ready != nil)
                }
            }
            if namedAccounts.isEmpty {
                // What an account adds, under the offer of one. Where the
                // browser it opens is going is said by the system as it
                // opens: iOS names amux.sh before anything is typed, and the
                // browser shows its address above the page.
                Text("With an account, this phone can reach your devices through the relay, and a subscription bought on \(Self.cloudHost) carries over.")
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkFaint.color)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 14)
                    .identified("you.signIn.caption")
            }
        }
    }

    /// Whether a sign-in for an account this phone does not list yet is in
    /// flight.
    private var adding: Bool {
        accounts.accounts.contains { $0.standing == .noAccount && $0.signingIn }
            || (account?.signingIn != nil && !namedAccounts.contains(where: \.signingIn))
    }

    /// The first account, offered where the accounts would be. A phone with
    /// nobody signed in is not a broken phone — it pairs and runs agents on
    /// this network — so the caption under it says what an account adds
    /// rather than what is missing. An account this phone remembers is signed
    /// back into from its own row instead.
    private var signIn: some View {
        let offer = firstSignInOffer
        return Button { phone.press(offer) } label: {
            HStack(spacing: 12) {
                Icon(.circleUser, size: 23)
                    .foregroundStyle(design.accent.color)
                    .frame(width: 30)
                Text("Sign In")
                    .designFont(.body, design)
                    .foregroundStyle(design.accent.color)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 13)
            .contentShape(Rectangle())
        }
        .buttonStyle(.amuxRow)
        .disabled(offer.ready == nil)
        .accessibilityElement(children: .combine)
        .identified("you.signIn", label: "Sign In", enabled: offer.ready != nil)
    }

    private var firstSignInOffer: AmuxAppCore.Offer {
        if let front = accounts.accounts.first(where: { $0.inFront && $0.signIn.shown }) {
            return front.signIn
        }
        if let unbound = accounts.accounts.first(where: { $0.standing == .noAccount && $0.signIn.shown }) {
            return unbound.signIn
        }
        return accounts.add
    }

    /// Sign In or Add Account while the sign-in it started is under way: the
    /// browser is up, or the account that came back is being kept. The row
    /// says so in ink where its words were, and is not a button meanwhile —
    /// a second press would only be refused, and a row dimmed to say "wait"
    /// cannot be read.
    private func signingInRow(_ identifier: String) -> some View {
        HStack(spacing: 12) {
            SigningIn.mark.frame(width: 30)
            SigningIn.words(.body, design)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 13)
        .accessibilityElement(children: .combine)
        .identified(identifier, label: SigningIn.title, value: "signing in", enabled: false)
    }

    /// The selected account's own actions, under the list they continue.
    private func accountSection(_ line: ProfileLine) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            SectionHead(title: line.displayName)
            VStack(spacing: 0) {
                // Headed by what it buys rather than by what it is called.
                // A subscription is the only thing anybody pays amux for and
                // the relay is the only thing it carries, so the row that
                // reports one says which: an account with nothing bought is
                // not an account with nothing working.
                row(
                    "Pro", value: line.proSummary, id: "subscription"
                ) {
                    phone.send(.open(.pro))
                }
                if line.signOut.shown {
                    rule()
                    action("Sign Out", id: "signOut", enabled: line.signOut.ready != nil) {
                        phone.press(line.signOut)
                    }
                }
                if line.remove.shown {
                    rule()
                    action("Remove from This Phone", id: "remove", enabled: line.remove.ready != nil) {
                        phone.press(line.remove)
                    }
                }
                if line.delete.shown {
                    rule()
                    // The one destructive thing on the page, in the colour this
                    // app keeps for exactly that.
                    action("Delete Account", id: "delete", danger: true, enabled: line.delete.ready != nil) {
                        phone.press(line.delete)
                    }
                }
            }
        }
    }

    private var hasPhoneSection: Bool {
        appearance != nil || settings != nil || notifications != nil
    }

    private var phoneSection: some View {
        let lines = settings?.settings
        let deviceName = lines?.name.words.text ?? ""
        let deviceFingerprint = settings?.deviceFingerprint ?? ""
        return VStack(alignment: .leading, spacing: 8) {
            SectionHead(title: "This phone")
            VStack(spacing: 0) {
                if let appearance {
                    appearanceRow(appearance)
                }
                if let lines {
                    if appearance != nil { rule(inset: 14) }
                    shareUsageRow(lines.telemetry)
                    rule(inset: 14)
                    autoReportsRow(lines.autoReports)
                }
                if let notifications {
                    if appearance != nil || lines != nil { rule(inset: 14) }
                    notificationsRow(notifications)
                }
                if !deviceName.isEmpty {
                    rule(inset: 14)
                    FieldRow(label: String(localized: "Name"), value: deviceName, chevron: false)
                        .accessibilityElement(children: .combine)
                        .identified("you.name", label: String(localized: "Name"), value: deviceName)
                }
                if !deviceFingerprint.isEmpty {
                    rule(inset: 14)
                    fingerprint(deviceFingerprint)
                }
            }
        }
    }

    /// Appearance is the value, not a page holding it: three words, and the
    /// screen changes under your thumb.
    private func appearanceRow(_ appearance: AppearanceView) -> some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) {
                appearanceLabel
                Spacer(minLength: 8)
                appearanceChoices(appearance)
            }
            VStack(alignment: .leading, spacing: 8) {
                appearanceLabel
                appearanceChoices(appearance)
            }
            VStack(alignment: .leading, spacing: 8) {
                appearanceLabel
                VStack(alignment: .leading, spacing: 4) {
                    appearanceButton("Light", .light, in: appearance)
                    appearanceButton("Dark", .dark, in: appearance)
                    appearanceButton("System", .system, in: appearance)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
        .accessibilityElement(children: .contain)
        .identified("you.appearance", value: Self.appearanceKey(appearance.wearing))
    }

    private var appearanceLabel: some View {
        Text("Appearance")
            .designFont(.body, design)
            .foregroundStyle(design.ink.color)
            .fixedSize()
    }

    private func appearanceChoices(_ appearance: AppearanceView) -> some View {
        HStack(spacing: 0) {
            appearanceButton("Light", .light, in: appearance)
            appearanceButton("Dark", .dark, in: appearance)
            appearanceButton("System", .system, in: appearance)
        }
        .padding(2)
        .background(Capsule().fill(design.sunken.color))
    }

    private func appearanceButton(
        _ title: String, _ wanted: AmuxAppCore.Appearance, in view: AppearanceView
    ) -> some View {
        let chosen = view.wearing == wanted
        let choice = view.choices.first { $0.appearance == wanted }
        return Button {
            if let choice { phone.press(choice.choose) }
        } label: {
            Text(title)
                .designFont(.caption, design)
                .foregroundStyle(chosen ? design.ground.color : design.inkMuted.color)
                .fixedSize()
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background {
                    if chosen { Capsule().fill(design.ink.color) }
                }
                .thumbTarget(y: 9)
        }
        .buttonStyle(.amuxControl)
        .accessibilityAddTraits(chosen ? [.isSelected] : [])
        .identified(
            "you.appearance.\(Self.appearanceKey(wanted))", label: title,
            value: chosen ? "chosen" : "not chosen")
        .reclaimingThumbTarget(y: 9)
    }

    private static func appearanceKey(_ appearance: AmuxAppCore.Appearance) -> String {
        switch appearance {
        case .light: "light"
        case .dark: "dark"
        case .system: "system"
        }
    }

    /// A switch, not a page: what it sends is described on amux.sh, and the
    /// caption says what it is in a line.
    private func shareUsageRow(_ line: SwitchLine) -> some View {
        switchRow(
            String(localized: "Share Usage"),
            caption: String(localized: "Counts and choices. Never your chats, code, or file names."),
            spoken: String(localized: "Share Usage, Counts and choices. Never your chats, code, or file names."),
            isOn: phone.flip(line.on, line.flip),
            disabled: line.flip.ready == nil,
            id: "you.shareUsage")
    }

    /// Off unless somebody turns it on. A check's report carries the shape of
    /// what happened, with every word of a chat emptied out, and the caption
    /// says so in the words setting up uses on the computer.
    private func autoReportsRow(_ line: SwitchLine) -> some View {
        switchRow(
            String(localized: "Send Automatic Reports"),
            caption: String(localized: "When amux catches its own bug or quits. Never your chats, code, or file names."),
            spoken: String(localized: "Send Automatic Reports, When amux catches its own bug or quits. Never your chats, code, or file names."),
            isOn: phone.flip(line.on, line.flip),
            disabled: line.flip.ready == nil,
            id: "you.autoReports")
    }

    private func switchRow(
        _ title: String, caption: String, spoken: String, isOn: Binding<Bool>, disabled: Bool, id: String
    ) -> some View {
        Toggle(isOn: isOn) {
            VStack(alignment: .leading, spacing: 1) {
                Text(title)
                    .designFont(.body, design)
                    .foregroundStyle(design.ink.color)
                Text(caption)
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkMuted.color)
            }
        }
        .tint(design.accent.color)
        .disabled(disabled)
        .oneSwitch(spoken, isOn: isOn)
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
        .identified(id, value: isOn.wrappedValue ? "on" : "off", enabled: !disabled)
    }

    /// What iOS says, and a press that goes where it can be changed: the
    /// question itself the first time, the system's settings after.
    private func notificationsRow(_ view: NotificationsView) -> some View {
        row(
            String(localized: "Notifications"),
            value: view.notifying == .allowed ? String(localized: "On") : String(localized: "Off"),
            id: "notifications"
        ) {
            if view.turnOn.ready != nil {
                phone.press(view.turnOn)
            }
        }
    }

    private var helpSection: some View {
        let exportOffer = export?.export
        return VStack(alignment: .leading, spacing: 8) {
            SectionHead(title: "Help")
            VStack(spacing: 0) {
                glyphRow("Contact Support", glyph: .mail, id: "support") {
                    openURL(Self.supportURL)
                }
                rule(inset: 14)
                glyphRow("Report a Problem", glyph: .bug, id: "report") {
                    phone.beginReport()
                }
                rule(inset: 14)
                glyphRow(
                    "Export Diagnostics", glyph: .share, id: "dump",
                    enabled: exportOffer.map { $0.ready != nil } ?? true
                ) {
                    if let exportOffer {
                        phone.press(exportOffer)
                    } else {
                        phone.act(.reports(.export))
                    }
                }
            }
            if let failed = export?.failed {
                Text(PhoneNoticeWords.notTaken(failed))
                    .designFont(.caption, design)
                    .foregroundStyle(design.removed.color)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 14)
            }
            Text("A report includes a screenshot and this phone’s diagnostic dump.")
                .designFont(.caption, design)
                .foregroundStyle(design.inkFaint.color)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 14)
                .identified("you.help.caption")
        }
    }

    // MARK: - Rows

    private func fingerprint(_ key: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Fingerprint")
                .designFont(.body, design)
                .foregroundStyle(design.ink.color)
            Text(Fingerprint.grouped(key))
                .designFont(.monoSmall, design)
                .foregroundStyle(design.inkMuted.color)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .accessibilityElement(children: .combine)
        .identified("you.fingerprint", label: String(localized: "Fingerprint"), value: key)
    }

    private func row(
        _ title: String, value: String, id: String, mono: Bool = false,
        press: @escaping @MainActor () -> Void
    ) -> some View {
        Button(action: press) {
            FieldRow(label: title, value: value, mono: mono)
        }
        .buttonStyle(.amuxPush)
        .accessibilityElement(children: .combine)
        .identified("you.\(id)", label: title, value: value)
    }

    private func action(
        _ title: String, id: String, danger: Bool = false, enabled: Bool = true,
        press: @escaping @MainActor () -> Void
    ) -> some View {
        Button(action: press) {
            FieldRow(
                label: title,
                chevron: false,
                tint: danger ? design.removed.color : design.accent.color)
        }
        .buttonStyle(.amuxRow)
        .disabled(!enabled)
        .identified("you.\(id)", label: title, enabled: enabled)
    }

    private func glyphRow(
        _ title: String, glyph: AmuxIcon, id: String, enabled: Bool = true,
        press: @escaping @MainActor () -> Void
    ) -> some View {
        Button(action: press) {
            FieldRow(label: title, glyph: glyph)
        }
        .buttonStyle(.amuxRow)
        .disabled(!enabled)
        .accessibilityElement(children: .combine)
        .identified("you.\(id)", label: title, enabled: enabled)
    }

    private func rule(inset: CGFloat = 0) -> some View {
        Rectangle()
            .fill(design.hairline.color)
            .frame(height: design.metrics.hairline)
            .padding(.leading, inset)
    }
}
