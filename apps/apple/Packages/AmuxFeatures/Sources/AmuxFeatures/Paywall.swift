import AmuxAppCore
import AmuxDesign
import AmuxValues
import SwiftUI

/// Subscribing.
///
/// One sentence about what the subscription is, then the plans. There is no
/// list of perks, because a list of perks implies a version without them and
/// there is not one: the subscription is what connects this phone to any host
/// at all. Nothing here is dressed up — no badges, no countdown, no "most
/// popular" — because the decision is whether the app works, and a screen that
/// pushed would be pushing on the only door.
public struct Paywall: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    @Environment(\.openURL) private var openURL
    private let pro: ProView
    private let close: @MainActor () -> Void

    public init(pro: ProView, close: @escaping @MainActor () -> Void = {}) {
        self.pro = pro
        self.close = close
    }

    public var body: some View {
        ZStack {
            Ground()
            VStack(alignment: .leading, spacing: 0) {
                heading
                if entitled {
                    subscribed
                } else if settling {
                    // A purchase already exists. Leaving two plans on screen
                    // to be picked would be offering to buy a second one, and
                    // the button underneath does not buy — it sends the one
                    // that was bought to amux.sh again.
                    EmptyView()
                } else {
                    plans
                    terms
                }
                Spacer(minLength: 22)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .padding(.horizontal, design.metrics.gutter)
            foot
        }
        .backBar()
        // A screen is a container of the things on it, not a name for all of
        // them: without this the system spreads this identifier over the
        // title, the rows and the buttons underneath.
        .accessibilityElement(children: .contain)
        .identified("paywall", value: state)
    }

    private var entitled: Bool { pro.stage == .pro }

    private var working: Bool {
        pro.stage == .buying || pro.stage == .confirming
    }

    private var chosenLine: PlanLine? {
        pro.plans?.first(where: \.chosen) ?? pro.plans?.first
    }

    private var state: String {
        switch pro.stage {
        case .ready:
            chosenLine.map { $0.plan.yearly ? "yearly" : "monthly" } ?? "ready"
        case .buying: "buying"
        case .awaitingApproval: "awaiting approval"
        case .confirming: "confirming"
        case .unconfirmed(let why): "unconfirmed \(Self.unconfirmedName(why))"
        case .nothingToRestore, .failed: "failed"
        case .pro: "entitled"
        }
    }

    private var heading: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Reach your agents\nanywhere")
                .designFont(.screenTitle, design)
                .foregroundStyle(design.ink.color)
                .fixedSize(horizontal: false, vertical: true)
                .identified("paywall.title", value: "Reach your agents anywhere")
            Text(explanation)
                .designFont(.body, design)
                .foregroundStyle(design.inkMuted.color)
                .fixedSize(horizontal: false, vertical: true)
                .identified("paywall.explanation", value: explanation)
        }
        .padding(.top, 8)
        .padding(.bottom, 22)
    }

    private var explanation: String {
        "Pro relays connections when your phone and device aren’t on the same network. Devices on the same network connect without it."
    }

    @ViewBuilder
    private var plans: some View {
        if let listed = pro.plans {
            VStack(spacing: 0) {
                ForEach(Array(listed.enumerated()), id: \.element.plan.product) { index, line in
                    row(line)
                    if index < listed.count - 1 {
                        Rectangle()
                            .fill(design.hairline.color)
                            .frame(height: design.metrics.hairline)
                            .padding(.leading, 40)
                    }
                }
            }
        }
    }

    private func row(_ line: PlanLine) -> some View {
        let plan = line.plan
        let chosen = line.chosen
        let periodKey = plan.yearly ? "yearly" : "monthly"
        let periodTitle = plan.yearly ? String(localized: "Yearly") : String(localized: "Monthly")
        let enabled = line.choose.ready != nil && !working
        return Button { phone.press(line.choose) } label: {
            HStack(spacing: 14) {
                // The mark is a radio rather than a check:
                // these two are alternatives, and a check would read as two
                // things that could both be on.
                Radio(chosen: chosen)
                    .frame(width: 26)
                Text(periodTitle)
                    .designFont(.body, design)
                    .foregroundStyle(design.ink.color)
                Spacer(minLength: 8)
                VStack(alignment: .trailing, spacing: 2) {
                    Text(plan.price)
                        .designFont(.bodyEmphasis, design)
                        .foregroundStyle(design.ink.color)
                    if let saving = plan.saving {
                        Text(saving)
                            .designFont(.detail, design)
                            .foregroundStyle(design.accent.color)
                    }
                }
            }
            .padding(.vertical, 14)
            .contentShape(Rectangle())
        }
        .buttonStyle(.amuxRow)
        .disabled(!enabled)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(chosen ? [.isSelected] : [])
        .identified(
            "paywall.\(periodKey)",
            label: "\(periodTitle) \(plan.price)",
            value: chosen ? "chosen" : "not chosen", enabled: enabled)
    }

    /// What is true about every subscription, whichever is chosen. Where it is
    /// cancelled, that a subscription bought anywhere else already counts, and
    /// the terms and privacy policy it is sold under — which the App Store
    /// requires beside any auto-renewing subscription.
    private var terms: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Cancel any time in the App Store. A subscription bought on the web carries over.")
                .designFont(.detail, design)
                .foregroundStyle(design.inkFaint.color)
                .fixedSize(horizontal: false, vertical: true)
                .identified("paywall.terms")
            HStack(spacing: 18) {
                legal("Terms of Use", Self.termsOfUse)
                    .identified("paywall.terms-of-use", value: Self.termsOfUse.absoluteString)
                    .reclaimingThumbTarget(y: 14)
                legal("Privacy Policy", Self.privacyPolicy)
                    .identified("paywall.privacy-policy", value: Self.privacyPolicy.absoluteString)
                    .reclaimingThumbTarget(y: 14)
            }
        }
        .padding(.top, 14)
    }

    /// Apple's standard licence agreement: amux has no terms of its own, and
    /// this is the one that governs an app that ships none.
    static let termsOfUse = URL(string: "https://www.apple.com/legal/internet-services/itunes/dev/stdeula/")!
    static let privacyPolicy = URL(string: "https://amux.sh/privacy-policy/")!
    static let manageSubscriptions = URL(string: "https://apps.apple.com/account/subscriptions")!

    private func legal(_ title: LocalizedStringKey, _ url: URL) -> some View {
        Link(destination: url) {
            Text(title)
                .designFont(.detail, design)
                .foregroundStyle(design.accent.color)
                .thumbTarget(y: 14)
        }
        .buttonStyle(.amuxControl)
    }

    /// Somebody who already has it. The screen says so, rather than offering
    /// to sell a second subscription for the same thing.
    private var subscribed: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Pro is on for this account")
                .designFont(.bodyEmphasis, design)
                .foregroundStyle(design.ink.color)
            Explain("A subscription bought in the App Store or on amux.sh carries over across your devices.")
            // Said because it is the one thing that looks broken
            // otherwise. This phone goes live the moment it re-reads its
            // own standing; every other device finds out at its next
            // re-check, and somebody staring at a laptop that still says
            // "away" needs to know that is the wait rather than a fault.
            Explain(Self.elsewhere)
                .padding(.top, 6)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, 14)
        .accessibilityElement(children: .combine)
        .identified("paywall.subscribed", value: "pro")
    }

    /// What happens on everything that is not this phone. The relay is asked
    /// again here as soon as a purchase lands, so this device is live at once;
    /// the others ask on their own schedule.
    static let elsewhere = "Your other devices follow within a few minutes."

    /// The one thing pressed, and everything said about pressing it.
    @ViewBuilder
    private var foot: some View {
        if entitled {
            VStack {
                Spacer(minLength: 0)
                BottomAction {
                    Button { openURL(Self.manageSubscriptions) } label: {
                        ActionLabel("Manage Subscription", kind: .outline, fill: true)
                    }
                    .buttonStyle(.amuxControl)
                    .identified("paywall.manage", label: "Manage Subscription")
                }
            }
        } else {
            purchase
        }
    }

    private var purchase: some View {
        VStack {
            Spacer(minLength: 0)
            BottomAction {
                VStack(spacing: 10) {
                    trouble
                    // A wait is said in ink beside the breathing mark rather
                    // than on a greyed button nobody can read.
                    if working || waiting {
                        WaitingLine(title: title)
                            .identified("paywall.buy", label: title, value: state, enabled: false)
                    } else if primaryOffer.shown {
                        Button { phone.press(primaryOffer) } label: {
                            ActionLabel(title, kind: .primary, fill: true)
                        }
                        .buttonStyle(.amuxControl)
                        .disabled(primaryOffer.ready == nil)
                        .identified("paywall.buy", label: title, value: state, enabled: primaryOffer.ready != nil)
                    }
                    if pro.restore.shown {
                        Button { phone.press(pro.restore) } label: {
                            Text("Restore Purchases")
                                .designFont(.body, design)
                                .foregroundStyle(design.accent.color)
                                .thumbTarget(y: 14)
                        }
                        .buttonStyle(.amuxControl)
                        .disabled(pro.restore.ready == nil)
                        .identified(
                            "paywall.restore", label: "Restore Purchases",
                            enabled: pro.restore.ready != nil)
                        .reclaimingThumbTarget(y: 14)
                    }
                }
            }
        }
    }

    /// Whether a purchase has been made and is on its way to amux.sh — posted
    /// and waiting, or waiting to be sent again.
    private var settling: Bool {
        pro.stage == .confirming || unconfirmed
    }

    /// A purchase the store has taken and cannot finish. Buying again would be
    /// a second charge for the same month, so the button stops offering it.
    private var waiting: Bool { pro.stage == .awaitingApproval }

    /// Whether this purchase is bought and still not this account's. The
    /// button offers it to amux.sh again rather than offering to buy a second
    /// one, which is the one thing that must not happen here.
    private var unconfirmed: Bool {
        if case .unconfirmed = pro.stage { return true }
        return false
    }

    /// What pressing the one button does: Retry when unconfirmed, else Buy.
    private var primaryOffer: AmuxAppCore.Offer {
        unconfirmed ? pro.retry : pro.buy
    }

    private var title: String {
        switch pro.stage {
        case .buying: return String(localized: "Waiting for the App Store…")
        case .awaitingApproval: return String(localized: "Waiting for approval")
        case .confirming: return String(localized: "Confirming with amux.sh…")
        case .unconfirmed: return String(localized: "Retry")
        default: break
        }
        guard let plan = chosenLine?.plan else { return String(localized: "Subscribe") }
        let period = plan.yearly ? String(localized: "a year") : String(localized: "a month")
        return String(localized: "Subscribe · \(plan.price) \(period)")
    }

    /// What came back, when it was not a subscription.
    @ViewBuilder
    private var trouble: some View {
        switch pro.stage {
        case .failed(let reason):
            note("That did not go through", reason, id: "failed", value: reason)
        case .nothingToRestore:
            let detail = String(localized: "No active App Store subscription was found for this Apple Account.")
            note("Nothing to restore", detail, id: "failed", value: detail)
        case .awaitingApproval:
            // Ask to Buy, or a bank asking for a second factor. Nothing is
            // owed and nothing is bought, and the person has to be told that
            // rather than left looking at a button that stopped working.
            note(
                "Waiting for approval",
                "Your subscription starts when the App Store approves your purchase.",
                id: "pending", value: "pending")
        // Paid for, and amux.sh has not said so yet. The purchase is kept
        // either way: the App Store still holds it, so pressing Retry — or
        // just opening the app again — offers it once more.
        case .unconfirmed(let why):
            note(
                Self.trouble(why), Self.unconfirmed(why), id: "unconfirmed", value: Self.unconfirmedName(why))
        case .ready, .buying, .confirming, .pro:
            EmptyView()
        }
    }

    static func unconfirmedName(_ why: Unconfirmed) -> String {
        switch why {
        case .unreachable: "unreachable"
        case .refused: "refused"
        case .switchingOn: "switching-on"
        }
    }

    /// What a purchase that went through and is not access yet is called. A
    /// purchase amux.sh has taken is confirmed — saying it is not would be
    /// telling somebody their money went nowhere — so that one is headed by
    /// what is actually still happening.
    static func trouble(_ why: Unconfirmed) -> String {
        switch why {
        case .unreachable, .refused: "Your purchase is not confirmed yet"
        case .switchingOn: "Your subscription is still switching on"
        }
    }

    /// Why a purchase that went through is not this account's yet, and what
    /// happens next. A phone that could not get through will try again on its
    /// own; amux.sh saying no will not change by waiting, so that one says
    /// where to go instead; and one amux.sh has taken is only waiting, so it
    /// says what to do while it waits.
    static func unconfirmed(_ why: Unconfirmed) -> String {
        switch why {
        case .unreachable:
            "Your purchase is saved, and the app retries confirmation with amux.sh when it next opens."
        case .refused(let said):
            // Ended for us, because the reason is the account service's
            // sentence and nothing makes it finish one.
            "Your purchase is saved, but amux.sh could not confirm it: \(ended(said))"
        case .switchingOn:
            "amux.sh has your purchase and is still turning your subscription on. Tap Retry in a moment to check again."
        }
    }

    /// Somebody else's words, finished. A reason that already ends in a stop
    /// keeps it; one that does not is given one, so it does not run into the
    /// sentence after it.
    static func ended(_ said: String) -> String {
        let trimmed = said.trimmingCharacters(in: .whitespaces)
        guard let last = trimmed.last, !".!?".contains(last) else { return trimmed }
        return trimmed + "."
    }

    private func note(_ headline: String, _ detail: String, id: String, value: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(headline)
                .designFont(.bodyEmphasis, design)
                .foregroundStyle(design.ink.color)
            Explain(detail)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
        // The words as well as the state, because two states can be the same
        // state and still have to say different things — a purchase amux.sh
        // could not be told about and one it refused are both unconfirmed.
        .identified("paywall.\(id)", label: detail, value: value)
    }
}
