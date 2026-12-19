import AmuxAppCore
import AmuxDesign
import AmuxWords
import UIKit

/// An account offered across a pairing, either way round, with the account's
/// address in front of the person deciding.
public final class SignInOfferController: AmuxViewController {
    private var offer: AmuxAppCore.SignInOfferView
    private let phone: PhoneDoing

    private let titleLabel: AmuxLabel
    private let detailLabel: ExplainLabel
    private let failureLabel: ExplainLabel
    private let waitingLine: WaitingLineView
    private let acceptButton: ActionButton
    private let declineButton: ActionButton

    public init(
        offer: AmuxAppCore.SignInOfferView,
        phone: PhoneDoing,
        design: Design = .app
    ) {
        self.offer = offer
        self.phone = phone
        self.titleLabel = AmuxLabel("", role: .screenTitle, ink: design.ink, design: design)
        self.detailLabel = ExplainLabel("", design: design)
        self.failureLabel = ExplainLabel("", design: design)
        self.waitingLine = WaitingLineView(title: SigningIn.title, design: design)
        self.acceptButton = ActionButton(
            String(localized: "Sign In"),
            kind: .primary,
            fill: true,
            identifier: "sign-in-offer.accept",
            accessibilityLabel: String(localized: "Sign In"),
            design: design
        )
        self.declineButton = ActionButton(
            String(localized: "Not Now"),
            kind: .outline,
            fill: true,
            identifier: "sign-in-offer.decline",
            accessibilityLabel: String(localized: "Not Now"),
            design: design
        )
        super.init(design: design)
        navigationItem.title = String(localized: "Sign In")
        navigationItem.largeTitleDisplayMode = .never
        isModalInPresentation = true
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        let ground = GroundView(design: design)
        view.addPinnedSubview(ground)

        titleLabel.accessibilityIdentifier = "sign-in-offer.title"
        failureLabel.isAccessibilityElement = true
        failureLabel.accessibilityIdentifier = "sign-in-offer.failure"
        waitingLine.accessibilityIdentifier = "sign-in-offer.accept"
        waitingLine.accessibilityValue = "signing in"

        acceptButton.button.onTap(owner: self) { vc in
            vc.phone.press(vc.acceptOffer)
        }
        declineButton.button.onTap(owner: self) { vc in
            vc.phone.press(vc.declineOffer)
        }

        let stack = VStackView(
            spacing: 12,
            arrangedSubviews: [titleLabel, detailLabel, failureLabel, waitingLine, acceptButton, declineButton]
        )
        stack.setCustomSpacing(16, after: detailLabel)
        view.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: Space.l),
            stack.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: design.metrics.gutter),
            stack.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -design.metrics.gutter),
        ])
        applyOffer()
    }

    public func update(offer: AmuxAppCore.SignInOfferView) {
        self.offer = offer
        applyOffer()
    }

    private func applyOffer() {
        view.accessibilityIdentifier = "sign-in-offer"
        view.accessibilityValue = isReceived ? "offered" : "offering"
        titleLabel.text = offerTitle
        titleLabel.accessibilityValue = offerTitle
        detailLabel.text = offerDetail
        if let failure = failureMessage {
            failureLabel.isHidden = false
            failureLabel.text = failure
            failureLabel.accessibilityValue = failure
        } else {
            failureLabel.isHidden = true
        }
        waitingLine.isHidden = !working
        acceptButton.isHidden = working
        acceptButton.setEnabled(acceptOffer.ready != nil)
        declineButton.setEnabled(!working && declineOffer.ready != nil)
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

    private var offerTitle: String {
        switch offer {
        case .received(_, _, let email, _, _, _, _):
            String(localized: "Sign in as \(email)?")
        case .mayMake(_, let deviceName, let email, _, _):
            String(localized: "Sign in \(PlaceNames.host(deviceName)) as \(email) too?")
        }
    }

    private var offerDetail: String {
        switch offer {
        case .received(_, let deviceName, _, _, _, _, _):
            String(localized: "\(PlaceNames.host(deviceName)) offers its account, so with Pro this phone can reach it through the relay.")
        case .mayMake(_, let deviceName, _, _, _):
            String(localized: "Then with Pro this phone can reach \(PlaceNames.host(deviceName)) through the relay.")
        }
    }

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
