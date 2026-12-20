import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import UIKit

/// Copy and URLs for the Pro subscription screen, kept free of view code so
/// wording tests can assert on them directly.
public enum Paywall {
    /// Apple's standard licence agreement: amux has no terms of its own, and
    /// this is the one that governs an app that ships none.
    public static let termsOfUse = URL(
        string: "https://www.apple.com/legal/internet-services/itunes/dev/stdeula/")!
    public static let privacyPolicy = URL(string: "https://amux.sh/privacy-policy/")!
    public static let manageSubscriptions = URL(
        string: "https://apps.apple.com/account/subscriptions")!

    /// What happens on everything that is not this phone. The relay is asked
    /// again here as soon as a purchase lands, so this device is live at once;
    /// the others ask on their own schedule.
    public static let elsewhere = "Your other devices follow within a few minutes."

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
}

/// Subscribing.
///
/// One sentence about what the subscription is, then the plans. There is no
/// list of perks, because a list of perks implies a version without them and
/// there is not one: the subscription is what connects this phone to any host
/// at all. Nothing here is dressed up — no badges, no countdown, no "most
/// popular" — because the decision is whether the app works, and a screen that
/// pushed would be pushing on the only door.
public final class PaywallController: AmuxViewController {
    private let mirror: PhoneMirror
    private let phone: PhoneDoing
    private let close: @MainActor () -> Void

    private let scrollView = UIScrollView()
    private let contentStack = VStackView(spacing: 0)
    private let bodyContainer = VStackView(spacing: 0)
    private let bottomAction: BottomActionView
    private let placeholder: PagePlaceholderView
    private var lastPro: ProView?

    public init(
        mirror: PhoneMirror,
        phone: PhoneDoing,
        close: @escaping @MainActor () -> Void = {},
        design: Design = .app
    ) {
        self.mirror = mirror
        self.phone = phone
        self.close = close
        self.bottomAction = BottomActionView(design: design)
        self.placeholder = PagePlaceholderView(
            .waiting(String(localized: "Loading Pro")),
            identifier: "paywall",
            design: design
        )
        super.init(design: design)
        navigationItem.largeTitleDisplayMode = .never
        navigationItem.backButtonDisplayMode = .minimal
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        let ground = GroundView(design: design)
        view.addPinnedSubview(ground)

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.showsVerticalScrollIndicator = false
        scrollView.alwaysBounceVertical = true
        view.addPinnedSubview(scrollView)
        setContentScrollView(scrollView, for: [.top, .bottom])

        contentStack.addArrangedSubview(makeHeading())
        contentStack.addArrangedSubview(bodyContainer)
        scrollView.addSubview(contentStack)
        NSLayoutConstraint.activate([
            contentStack.topAnchor.constraint(equalTo: scrollView.contentLayoutGuide.topAnchor, constant: 8),
            contentStack.bottomAnchor.constraint(equalTo: scrollView.contentLayoutGuide.bottomAnchor, constant: -22),
            contentStack.leadingAnchor.constraint(
                equalTo: scrollView.contentLayoutGuide.leadingAnchor, constant: design.metrics.gutter),
            contentStack.trailingAnchor.constraint(
                equalTo: scrollView.contentLayoutGuide.trailingAnchor, constant: -design.metrics.gutter),
            contentStack.widthAnchor.constraint(
                equalTo: scrollView.frameLayoutGuide.widthAnchor, constant: -(design.metrics.gutter * 2)),
        ])

        view.addSubview(bottomAction)
        NSLayoutConstraint.activate([
            bottomAction.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            bottomAction.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            bottomAction.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor),
        ])

        view.addPinnedSubview(placeholder)
        view.isAccessibilityElement = false
        setNeedsUpdateProperties()
    }

    public override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let footHeight = bottomAction.isHidden ? 0 : bottomAction.bounds.height
        let inset = footHeight > 0 ? footHeight + Space.m : 0
        if scrollView.contentInset.bottom != inset {
            scrollView.contentInset.bottom = inset
            scrollView.verticalScrollIndicatorInsets.bottom = inset
        }
    }

    public override func updateProperties() {
        super.updateProperties()
        let pro = mirror.shared.pages.pro
        guard let pro else {
            lastPro = nil
            placeholder.isHidden = false
            scrollView.isHidden = true
            bottomAction.isHidden = true
            view.accessibilityIdentifier = "paywall"
            view.accessibilityValue = "loading"
            view.setAmuxReport("paywall", value: "loading")
            return
        }
        placeholder.isHidden = true
        scrollView.isHidden = false
        bottomAction.isHidden = false
        guard pro != lastPro else { return }
        lastPro = pro
        render(pro)
    }

    // MARK: - Rendering

    private func render(_ pro: ProView) {
        let stateValue = Self.state(of: pro)
        view.accessibilityIdentifier = "paywall"
        view.accessibilityValue = stateValue
        view.setAmuxReport("paywall", value: stateValue)

        clearStack(bodyContainer)
        clearStack(bottomAction.stack)

        let entitled = pro.stage == .pro
        let working = pro.stage == .buying || pro.stage == .confirming
        let waiting = pro.stage == .awaitingApproval
        let unconfirmed: Bool = if case .unconfirmed = pro.stage { true } else { false }
        let settling = pro.stage == .confirming || unconfirmed

        if entitled {
            bodyContainer.addArrangedSubview(makeSubscribedView())
        } else if !settling {
            if let listed = pro.plans {
                bodyContainer.addArrangedSubview(makePlansView(listed, working: working))
            }
            bodyContainer.addArrangedSubview(makeTermsView())
        }

        if entitled {
            let manageButton = ActionButton(
                String(localized: "Manage Subscription"),
                kind: .outline,
                fill: true,
                identifier: "paywall.manage",
                accessibilityLabel: String(localized: "Manage Subscription"),
                design: design
            ) {
                UIApplication.shared.open(Paywall.manageSubscriptions)
            }
            bottomAction.stack.addArrangedSubview(manageButton)
        } else {
            bottomAction.stack.spacing = 10
            if let troubleView = makeTroubleView(pro.stage) {
                bottomAction.stack.addArrangedSubview(troubleView)
            }
            let primaryTitle = Self.primaryTitle(for: pro)
            let primaryOffer = unconfirmed ? pro.retry : pro.buy
            if working || waiting {
                let waitingView = WaitingLineView(title: primaryTitle, design: design)
                waitingView.accessibilityIdentifier = "paywall.buy"
                waitingView.accessibilityLabel = primaryTitle
                waitingView.accessibilityValue = stateValue
                waitingView.accessibilityTraits.insert(.notEnabled)
                bottomAction.stack.addArrangedSubview(waitingView)
            } else if primaryOffer.shown {
                let buyButton = ActionButton(
                    primaryTitle,
                    kind: .primary,
                    fill: true,
                    identifier: "paywall.buy",
                    accessibilityLabel: primaryTitle,
                    design: design
                ) { [weak self] in
                    self?.phone.press(primaryOffer)
                }
                buyButton.setEnabled(primaryOffer.ready != nil)
                buyButton.button.accessibilityValue = stateValue
                bottomAction.stack.addArrangedSubview(buyButton)
            }
            if pro.restore.shown {
                let restoreLabel = AmuxLabel(
                    String(localized: "Restore Purchases"),
                    role: .body,
                    ink: design.accent,
                    alignment: .center,
                    design: design
                )
                let restoreButton = AmuxButton(
                    identifier: "paywall.restore",
                    label: String(localized: "Restore Purchases"),
                    style: .control,
                    design: design,
                    content: restoreLabel
                )
                restoreButton.constrainMinSize(height: 44)
                restoreButton.isEnabled = pro.restore.ready != nil
                restoreButton.onTap(owner: self) { vc in
                    vc.phone.press(pro.restore)
                }
                bottomAction.stack.addArrangedSubview(restoreButton)
            }
        }
        view.setNeedsLayout()
    }

    private func makeHeading() -> UIView {
        let titleLabel = AmuxLabel(
            String(localized: "Reach your agents\nanywhere"),
            role: .screenTitle,
            ink: design.ink,
            design: design
        )
        titleLabel.accessibilityIdentifier = "paywall.title"
        titleLabel.accessibilityValue = "Reach your agents anywhere"

        let explanation = String(
            localized:
                "Pro relays connections when your phone and device aren’t on the same network. Devices on the same network connect without it."
        )
        let explanationLabel = AmuxLabel(
            explanation,
            role: .body,
            ink: design.inkMuted,
            design: design
        )
        explanationLabel.accessibilityIdentifier = "paywall.explanation"
        explanationLabel.accessibilityValue = explanation

        return VStackView(
            spacing: 6,
            insets: UIEdgeInsets(top: 0, left: 0, bottom: 22, right: 0),
            arrangedSubviews: [titleLabel, explanationLabel]
        )
    }

    private func makePlansView(_ listed: [PlanLine], working: Bool) -> UIView {
        let stack = VStackView(spacing: 0)
        for (index, line) in listed.enumerated() {
            stack.addArrangedSubview(makePlanRow(line, working: working))
            if index < listed.count - 1 {
                let ruleWrap = UIView()
                ruleWrap.translatesAutoresizingMaskIntoConstraints = false
                let hairline = HairlineView(axis: .horizontal, design: design)
                ruleWrap.addSubview(hairline)
                NSLayoutConstraint.activate([
                    hairline.leadingAnchor.constraint(equalTo: ruleWrap.leadingAnchor, constant: 40),
                    hairline.trailingAnchor.constraint(equalTo: ruleWrap.trailingAnchor),
                    hairline.topAnchor.constraint(equalTo: ruleWrap.topAnchor),
                    hairline.bottomAnchor.constraint(equalTo: ruleWrap.bottomAnchor),
                ])
                stack.addArrangedSubview(ruleWrap)
            }
        }
        return stack
    }

    private func makePlanRow(_ line: PlanLine, working: Bool) -> UIView {
        let plan = line.plan
        let chosen = line.chosen
        let periodKey = plan.yearly ? "yearly" : "monthly"
        let periodTitle = plan.yearly ? String(localized: "Yearly") : String(localized: "Monthly")
        let enabled = line.choose.ready != nil && !working

        let radioSlot = UIView()
        radioSlot.translatesAutoresizingMaskIntoConstraints = false
        radioSlot.constrainSize(width: 26, height: 26)
        let radio = RadioView(chosen: chosen, design: design)
        radioSlot.addSubview(radio)
        radio.center(in: radioSlot)

        let periodLabel = AmuxLabel(periodTitle, role: .body, ink: design.ink, design: design)
        periodLabel.setContentCompressionResistancePriority(.required, for: .horizontal)

        let priceLabel = AmuxLabel(plan.price, role: .bodyEmphasis, ink: design.ink, design: design)
        var trailingViews: [UIView] = [priceLabel]
        if let saving = plan.saving {
            trailingViews.append(AmuxLabel(saving, role: .detail, ink: design.accent, design: design))
        }
        let priceStack = VStackView(spacing: 2, alignment: .trailing, arrangedSubviews: trailingViews)

        let spacer = UIView()
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let rowContent = HStackView(
            spacing: 14,
            alignment: .center,
            insets: UIEdgeInsets(top: 14, left: 0, bottom: 14, right: 0),
            arrangedSubviews: [radioSlot, periodLabel, spacer, priceStack]
        )
        rowContent.constrainMinSize(height: 44)

        let button = AmuxButton(
            identifier: "paywall.\(periodKey)",
            label: "\(periodTitle) \(plan.price)",
            style: .row(),
            design: design,
            content: rowContent
        )
        button.isEnabled = enabled
        button.accessibilityValue = chosen ? "chosen" : "not chosen"
        if chosen {
            button.accessibilityTraits.insert(.selected)
        }
        button.onTap(owner: self) { vc in
            vc.phone.press(line.choose)
        }
        return button
    }

    private func makeTermsView() -> UIView {
        let copy = AmuxLabel(
            String(
                localized:
                    "Cancel any time in the App Store. A subscription bought on the web carries over."
            ),
            role: .detail,
            ink: design.inkFaint,
            design: design
        )
        copy.accessibilityIdentifier = "paywall.terms"

        let termsBtn = makeLegalButton(
            title: String(localized: "Terms of Use"),
            url: Paywall.termsOfUse,
            identifier: "paywall.terms-of-use"
        )
        let privacyBtn = makeLegalButton(
            title: String(localized: "Privacy Policy"),
            url: Paywall.privacyPolicy,
            identifier: "paywall.privacy-policy"
        )
        let linksRow = HStackView(
            spacing: 18,
            alignment: .leading,
            flipsAtAccessibilitySizes: true,
            accessibilityAlignment: .leading,
            accessibilitySpacing: 4,
            arrangedSubviews: [termsBtn, privacyBtn, UIView()]
        )
        return VStackView(
            spacing: 10,
            insets: UIEdgeInsets(top: 14, left: 0, bottom: 0, right: 0),
            arrangedSubviews: [copy, linksRow]
        )
    }

    private func makeLegalButton(title: String, url: URL, identifier: String) -> UIView {
        let label = AmuxLabel(title, role: .detail, ink: design.accent, design: design)
        let button = AmuxButton(
            identifier: identifier,
            label: title,
            style: .control,
            design: design,
            content: label
        )
        button.constrainMinSize(height: 44)
        button.accessibilityValue = url.absoluteString
        button.accessibilityTraits = [.link]
        button.onTap = {
            UIApplication.shared.open(url)
        }
        return button
    }

    private func makeSubscribedView() -> UIView {
        let headline = AmuxLabel(
            String(localized: "Pro is on for this account"),
            role: .bodyEmphasis,
            ink: design.ink,
            design: design
        )
        let carry = ExplainLabel(
            String(
                localized:
                    "A subscription bought in the App Store or on amux.sh carries over across your devices."
            ),
            design: design
        )
        let elsewhere = ExplainLabel(Paywall.elsewhere, design: design)
        let stack = VStackView(
            spacing: 4,
            insets: UIEdgeInsets(top: 14, left: 0, bottom: 14, right: 0),
            arrangedSubviews: [headline, carry, elsewhere]
        )
        stack.setCustomSpacing(10, after: carry)
        stack.isAccessibilityElement = true
        stack.accessibilityIdentifier = "paywall.subscribed"
        stack.accessibilityLabel = [
            String(localized: "Pro is on for this account"),
            String(
                localized:
                    "A subscription bought in the App Store or on amux.sh carries over across your devices."
            ),
            Paywall.elsewhere,
        ].joined(separator: ", ")
        stack.accessibilityValue = "pro"
        return stack
    }

    private func makeTroubleView(_ stage: BuyingStage) -> UIView? {
        switch stage {
        case .failed(let reason):
            return makeNote(
                String(localized: "That did not go through"),
                reason,
                id: "failed",
                value: reason
            )
        case .nothingToRestore:
            let detail = String(
                localized: "No active App Store subscription was found for this Apple Account.")
            return makeNote(
                String(localized: "Nothing to restore"),
                detail,
                id: "failed",
                value: detail
            )
        case .awaitingApproval:
            return makeNote(
                String(localized: "Waiting for approval"),
                String(localized: "Your subscription starts when the App Store approves your purchase."),
                id: "pending",
                value: "pending"
            )
        case .unconfirmed(let why):
            return makeNote(
                Paywall.trouble(why),
                Paywall.unconfirmed(why),
                id: "unconfirmed",
                value: Paywall.unconfirmedName(why)
            )
        case .ready, .buying, .confirming, .pro:
            return nil
        }
    }

    private func makeNote(_ headline: String, _ detail: String, id: String, value: String) -> UIView {
        let headLabel = AmuxLabel(headline, role: .bodyEmphasis, ink: design.ink, design: design)
        let explain = ExplainLabel(detail, design: design)
        let stack = VStackView(spacing: 4, arrangedSubviews: [headLabel, explain])
        stack.isAccessibilityElement = true
        stack.accessibilityIdentifier = "paywall.\(id)"
        stack.accessibilityLabel = detail
        stack.accessibilityValue = value
        return stack
    }

    // MARK: - State helpers

    private static func chosenLine(in pro: ProView) -> PlanLine? {
        pro.plans?.first(where: \.chosen) ?? pro.plans?.first
    }

    private static func state(of pro: ProView) -> String {
        switch pro.stage {
        case .ready:
            chosenLine(in: pro).map { $0.plan.yearly ? "yearly" : "monthly" } ?? "ready"
        case .buying: "buying"
        case .awaitingApproval: "awaiting approval"
        case .confirming: "confirming"
        case .unconfirmed(let why): "unconfirmed \(Paywall.unconfirmedName(why))"
        case .nothingToRestore, .failed: "failed"
        case .pro: "entitled"
        }
    }

    private static func primaryTitle(for pro: ProView) -> String {
        switch pro.stage {
        case .buying: return String(localized: "Waiting for the App Store…")
        case .awaitingApproval: return String(localized: "Waiting for approval")
        case .confirming: return String(localized: "Confirming with amux.sh…")
        case .unconfirmed: return String(localized: "Retry")
        default: break
        }
        guard let plan = chosenLine(in: pro)?.plan else { return String(localized: "Subscribe") }
        let period = plan.yearly ? String(localized: "a year") : String(localized: "a month")
        return String(localized: "Subscribe · \(plan.price) \(period)")
    }

    private func clearStack(_ stack: UIStackView) {
        for subview in stack.arrangedSubviews {
            stack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
    }
}
