import AmuxAppCore
import AmuxDesign
import AmuxValues
import SwiftUI

/// Giving up an account, with what that actually does spelled out.
///
/// It states what happens rather than asking whether you are sure, because
/// "are you sure" asks a question nobody can answer without knowing what is at
/// stake. Here what is at stake is unusually reassuring and goes first: an
/// amux account is a credential for reaching machines, so deleting one stops
/// no agent and reverts no edit — it stops this phone reaching them.
///
/// The address is typed because the button is one press away from something
/// nothing can undo, and a person who cannot say which account they are in is
/// a person about to delete the wrong one.
private struct DeleteAccountCard: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let question: LeavingQuestion
    @State private var text = ""
    @State private var rev: UInt64?

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Delete this account?")
                .designFont(.screenTitle, design)
                .foregroundStyle(design.ink.color)
                .fixedSize(horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: 9) {
                Consequence(.check, kept: true,
                            "Your agents and files stay on your devices.")
                Consequence(.x, kept: false, "This phone can no longer reach them.")
            }
            trouble
            // Blocked, the address and Delete would only be refused again;
            // what there is to do is stop the renewal, and the question comes
            // back, address kept, on the way out to do that.
            if case .delete(_, let email, let typed, _, let delete, _) = question {
                confirmation(email: email, typed: typed, delete: delete)
            }
            buttons
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .frosted(
            RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous),
            wash: 0.9)
        .accessibilityElement(children: .contain)
        .identified("delete", value: state)
    }

    private var state: String {
        switch question {
        case .remove: "remove"
        case .delete(_, _, _, let failed, let delete, _):
            delete.working ? "deleting" : (failed != nil ? "failed" : "asking")
        case .renews(_, _, let seller, _, _):
            "blocked by \(PhoneNoticeWords.sellerName(seller))"
        }
    }

    /// Why the last press did not delete anything.
    ///
    /// A blocked deletion is not a failure and does not read as one: the
    /// account service will not delete an account while its subscription is
    /// still set to renew, and the one place that can be stopped is where it
    /// was bought. So this says where to go and offers to go there, as the
    /// one thing on the card to press.
    @ViewBuilder
    private var trouble: some View {
        switch question {
        case .renews(_, _, let seller, _, _):
            let place = PhoneNoticeWords.seller(seller)
            VStack(alignment: .leading, spacing: 8) {
                Text("Cancel renewal first")
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                Explain("Cancel renewal through \(place), then return to delete this account.")
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .contain)
            .identified("delete.blocked", value: PhoneNoticeWords.sellerName(seller))
        case .delete(_, _, _, let failed?, _, _):
            let reason = PhoneNoticeWords.deletion(failed)
            VStack(alignment: .leading, spacing: 4) {
                Text("Nothing was deleted")
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                // The account service's own words. This app does not know what
                // went wrong on amux.sh, and a friendlier sentence would be a
                // guess about somebody else's system.
                Explain(reason)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .combine)
            .identified("delete.failed", value: reason)
        case .delete(_, _, _, nil, _, _), .remove:
            EmptyView()
        }
    }

    /// The address, typed. The field says whose it must be rather than making
    /// somebody go back and look, and it holds the account's own address as
    /// its placeholder — not as its contents, which would be the app typing
    /// the confirmation for you.
    private func confirmation(email: String, typed: Given, delete: AmuxAppCore.Offer) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Type your email to confirm")
                .designFont(.caption, design)
                .foregroundStyle(design.inkFaint.color)
                .fixedSize(horizontal: false, vertical: true)
            TextField(email, text: $text)
                .textFieldStyle(.plain)
                .designFont(.mono, design)
                .foregroundStyle(design.ink.color)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .keyboardType(.emailAddress)
                .submitLabel(.done)
                .disabled(delete.working)
                .onSubmit { phone.press(delete) }
                .onChange(of: typed.rev, initial: true) { _, now in
                    guard now != rev else { return }
                    rev = now
                    text = typed.words.text
                }
                .onChange(of: text) { _, now in
                    guard let rev, now != typed.words.text else { return }
                    phone.act(fieldTyped(field: .accountEmail, words: AmuxAppCore.Words(text: now, files: []), rev: rev))
                }
                .padding(.horizontal, 14)
                .frame(height: 52)
                .background {
                    RoundedRectangle(
                        cornerRadius: design.metrics.controlRadius, style: .continuous)
                        .fill(design.sunken.color)
                }
                .identified("delete.email", label: "Your email", value: text)
        }
    }

    @ViewBuilder
    private var buttons: some View {
        ButtonPair {
            switch question {
            case .renews(_, _, let seller, let stop, let cancel):
                // "Not Now" beside a renewal to cancel, so the two buttons do not
                // both start with the same word for different things.
                choiceButton(String(localized: "Not Now"), kind: .outline, id: "delete.cancel") {
                    phone.press(cancel)
                }
                choiceButton(
                    String(localized: "Cancel Renewal in \(PhoneNoticeWords.seller(seller))"),
                    kind: .primary, id: "delete.manage", enabled: stop.ready != nil
                ) { phone.press(stop) }
            case .delete(_, _, _, _, let delete, let cancel):
                choiceButton(
                    String(localized: "Cancel"), kind: .outline, id: "delete.cancel",
                    enabled: cancel.ready != nil
                ) { phone.press(cancel) }
                // Until the address is this account's, the one press that cannot
                // be undone is not available at all — greyed rather than hidden,
                // so what the field is for is obvious from the button it unlocks.
                choiceButton(
                    delete.working ? String(localized: "Deleting…") : String(localized: "Delete"),
                    kind: .destructive, id: "delete.confirm", enabled: delete.ready != nil
                ) { phone.press(delete) }
            case .remove:
                EmptyView()
            }
        }
        .padding(.top, 2)
    }
}

/// Removing an account from this phone only: what stays is said first, then
/// what goes.
private struct RemoveAccountCard: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let email: String
    let remove: AmuxAppCore.Offer
    let cancel: AmuxAppCore.Offer

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(String(localized: "Remove \(email) from this phone?"))
                .designFont(.screenTitle, design)
                .foregroundStyle(design.ink.color)
                .fixedSize(horizontal: false, vertical: true)
            Explain("Your amux.sh account, its subscription, and your agents and files on your devices stay as they are. This phone signs out and forgets the devices it paired for this account.")
            ButtonPair {
                choiceButton(String(localized: "Cancel"), kind: .outline, id: "remove.cancel") {
                    phone.press(cancel)
                }
                choiceButton(
                    String(localized: "Remove"), kind: .destructive, id: "remove.confirm",
                    enabled: remove.ready != nil
                ) { phone.press(remove) }
            }
            .padding(.top, 2)
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .frosted(
            RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous),
            wash: 0.9)
        .accessibilityElement(children: .contain)
        .identified("remove", value: email)
    }
}

/// The question asked before an account leaves this phone or is deleted for
/// good, drawn over a dimmed scrim above whatever screen is underneath.
///
/// The scrim covers the safe areas too, so nothing under the card stays bright
/// enough to look pressable.
public struct DeleteAccountOverlay: View {
    @Environment(\.phone) private var phone
    private let question: LeavingQuestion?

    public init(question: LeavingQuestion?) {
        self.question = question
    }

    public var body: some View {
        ZStack {
            if let question {
                Color.black.opacity(Glass.scrim)
                    .ignoresSafeArea()
                    .onTapGesture { dismiss(question) }
                    .accessibilityHidden(true)
                Group {
                    switch question {
                    case .remove(_, let email, let remove, let cancel):
                        RemoveAccountCard(email: email, remove: remove, cancel: cancel)
                    case .delete, .renews:
                        DeleteAccountCard(question: question)
                    }
                }
                .padding(.horizontal, 12)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
                .padding(.bottom, 10)
            }
        }
        .moving(value: question != nil)
    }

    private func dismiss(_ question: LeavingQuestion) {
        switch question {
        case .remove(_, _, _, let cancel),
             .delete(_, _, _, _, _, let cancel),
             .renews(_, _, _, _, let cancel):
            phone.press(cancel)
        }
    }
}
