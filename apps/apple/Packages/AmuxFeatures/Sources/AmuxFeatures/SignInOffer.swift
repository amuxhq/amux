import AmuxAppCore
import AmuxDesign
import AmuxWords
import SwiftUI

/// An account offered across a pairing, either way round, with the
/// account's address in front of the person deciding.
///
/// Pairing already decided which machines this phone trusts; an account
/// only adds the relay as a route between them. So the question is short
/// and names whose account it is: a machine paired for some narrower reason
/// that offers the wrong account is turned down here.
public struct SignInOfferPanel: View {
    @Environment(\.phone) private var phone
    private let offer: AmuxAppCore.SignInOfferView

    public init(offer: AmuxAppCore.SignInOfferView) {
        self.offer = offer
    }

    public var body: some View {
        PairingPanel(title: title, detail: detail, identifier: "sign-in-offer.title") {
            if let failureMessage {
                Explain(failureMessage)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .identified("sign-in-offer.failure", value: failureMessage)
            }
            if working {
                WaitingLine(title: SigningIn.title)
                    .identified(
                        "sign-in-offer.accept", label: SigningIn.title, value: "signing in",
                        enabled: false)
            } else {
                Button { phone.press(acceptOffer) } label: {
                    ActionLabel("Sign In", kind: .primary, fill: true)
                }
                .buttonStyle(.amuxControl)
                .disabled(acceptOffer.ready == nil)
                .identified("sign-in-offer.accept", label: "Sign In", enabled: acceptOffer.ready != nil)
            }
            Button { phone.press(declineOffer) } label: {
                ActionLabel("Not Now", kind: .outline, fill: true)
            }
            .buttonStyle(.amuxControl)
            .disabled(working || declineOffer.ready == nil)
            .identified("sign-in-offer.decline", label: "Not Now", enabled: !working && declineOffer.ready != nil)
        }
        .navigationTitle(String(localized: "Sign In"))
        .toolbarTitleDisplayMode(.inline)
        .accessibilityElement(children: .contain)
        .identified("sign-in-offer", value: isReceived ? "offered" : "offering")
    }

    private var isReceived: Bool {
        if case .received = offer { true } else { false }
    }

    private var acceptOffer: AmuxAppCore.Offer {
        switch offer {
        case .received(_, _, _, _, _, let accept, _): accept
        case .mayMake(_, _, _, let make, _): make
        }
    }

    private var declineOffer: AmuxAppCore.Offer {
        switch offer {
        case .received(_, _, _, _, _, _, let decline): decline
        case .mayMake(_, _, _, _, let notNow): notNow
        }
    }

    private var working: Bool { acceptOffer.working }

    private var title: String {
        switch offer {
        case .received(_, _, let email, _, _, _, _):
            String(localized: "Sign in as \(email)?")
        case .mayMake(_, let deviceName, let email, _, _):
            String(localized: "Sign in \(PlaceNames.host(deviceName)) as \(email) too?")
        }
    }

    private var detail: String {
        switch offer {
        case .received(_, let deviceName, _, _, _, _, _):
            String(localized: "\(PlaceNames.host(deviceName)) offers its account, so with Pro this phone can reach it through the relay.")
        case .mayMake(_, let deviceName, _, _, _):
            String(localized: "Then with Pro this phone can reach \(PlaceNames.host(deviceName)) through the relay.")
        }
    }

    /// What went wrong, as what to do next.
    private var failureMessage: String? {
        guard case .received(_, let deviceName, _, _, let failure?, _, _) = offer else { return nil }
        let name = deviceName.isEmpty ? "" : PlaceNames.host(deviceName)
        switch failure {
        case .outOfReach where !name.isEmpty:
            return String(localized: "\(name) is offline. Open amux on \(name), then try again.")
        case .outOfReach:
            return String(localized: "That device is offline. Open amux on it, then try again.")
        case .other(let why):
            let words = PhoneNoticeWords.notTaken(why)
            return words.isEmpty
                ? String(localized: "Signing in didn’t work. Sign in from Settings instead.")
                : words
        }
    }
}
