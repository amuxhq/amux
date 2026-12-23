import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

/// How a machine gets paired, for a screen that has no machine to offer.
///
/// Pairing is always with one particular machine, so it is never a button on
/// its own: a machine on this network is offered by name where it is found,
/// and one that is not found prints a code for the camera.
public final class PairingHintView: AmuxView {
    private let label: AmuxLabel

    public init(design: Design = .app) {
        let text = String(
            localized: "Open amux on a device on this network to pair it, or scan the code it shows with the Camera app."
        )
        self.label = AmuxLabel(text, role: .detail, ink: design.inkMuted, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(label)
        isAccessibilityElement = true
        accessibilityLabel = text
    }
}

/// A pairing invitation for a machine this phone cannot see.
///
/// An invitation carrying addresses is dialled on the network this phone is
/// already on and needs nothing else. One carrying none names a machine only
/// the relay has ever seen, and there is no relay without an account — so this
/// is not a refusal and not a failure of the invitation: it is the one missing
/// piece, said plainly, with the invitation kept where it was.
public final class PairNeedsAnAccountController: AmuxViewController {
    private var signingIn: Bool
    private let signIn: @MainActor () -> Void
    private let close: @MainActor () -> Void

    private let titleLabel: AmuxLabel
    private let detailLabel: AmuxLabel
    private let waitingLine: WaitingLineView
    private let signInButton: ActionButton
    private let cancelButton: ActionButton
    private let explainLabel: ExplainLabel

    public init(
        signingIn: Bool = false,
        signIn: @escaping @MainActor () -> Void = {},
        close: @escaping @MainActor () -> Void = {},
        design: Design = .app
    ) {
        self.signingIn = signingIn
        self.signIn = signIn
        self.close = close
        let titleText = String(localized: "That device is not on this network")
        self.titleLabel = AmuxLabel(titleText, role: .screenTitle, ink: design.ink, design: design)
        self.detailLabel = AmuxLabel(
            String(
                localized: "Only a relayed connection reaches it, and that needs your amux account. Sign in to pair."
            ),
            role: .body,
            ink: design.inkMuted,
            design: design
        )
        self.waitingLine = WaitingLineView(title: SigningIn.title, design: design)
        self.signInButton = ActionButton(
            String(localized: "Sign In"),
            kind: .primary,
            fill: true,
            identifier: "pair-needs-account.signIn",
            accessibilityLabel: String(localized: "Sign In"),
            design: design
        )
        self.cancelButton = ActionButton(
            String(localized: "Not Now"),
            kind: .outline,
            fill: true,
            identifier: "pair-needs-account.cancel",
            accessibilityLabel: String(localized: "Not Now"),
            design: design
        )
        self.explainLabel = ExplainLabel(
            String(localized: "Then the pairing goes on from here."),
            design: design
        )
        super.init(design: design)
        navigationItem.title = String(localized: "Pair a Device")
        navigationItem.largeTitleDisplayMode = .never
        navigationItem.leftBarButtonItem = makeNavIconButton(
            icon: .x,
            size: 22,
            identifier: "pair.close",
            label: String(localized: "Close"),
            design: design
        ) { [weak self] in
            self?.close()
        }
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        let ground = GroundView(design: design)
        view.addPinnedSubview(ground)
        view.isAccessibilityElement = false
        view.accessibilityIdentifier = "pair-needs-account"
        view.accessibilityValue = "not on this network"

        titleLabel.accessibilityIdentifier = "pair-needs-account.title"
        titleLabel.accessibilityValue = titleLabel.text

        waitingLine.accessibilityIdentifier = "pair-needs-account.signIn"
        waitingLine.accessibilityLabel = SigningIn.title
        waitingLine.accessibilityValue = "signing in"
        waitingLine.accessibilityTraits.insert(.notEnabled)

        signInButton.button.onTap(owner: self) { vc in
            vc.signIn()
        }
        cancelButton.button.onTap(owner: self) { vc in
            vc.close()
        }

        let headerStack = VStackView(spacing: 8, alignment: .fill, arrangedSubviews: [titleLabel, detailLabel])
        let footStack = VStackView(
            spacing: 10,
            alignment: .fill,
            arrangedSubviews: [waitingLine, signInButton, cancelButton, explainLabel]
        )

        view.addSubview(headerStack)
        view.addSubview(footStack)
        NSLayoutConstraint.activate([
            headerStack.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 16),
            headerStack.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: design.metrics.gutter),
            headerStack.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -design.metrics.gutter),
            footStack.topAnchor.constraint(greaterThanOrEqualTo: headerStack.bottomAnchor, constant: 22),
            footStack.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: design.metrics.gutter),
            footStack.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -design.metrics.gutter),
            footStack.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor, constant: -16),
        ])

        applySigningIn()
    }

    public func update(signingIn: Bool) {
        guard self.signingIn != signingIn else { return }
        self.signingIn = signingIn
        if isViewLoaded {
            applySigningIn()
        }
    }

    private func applySigningIn() {
        waitingLine.isHidden = !signingIn
        signInButton.isHidden = signingIn
    }
}

/// Pairing with one device, from pressing Pair or scanning its code until the
/// two trust each other.
///
/// Both devices show one number, and a person at each says it is the same: a
/// machine in the middle would make the two differ. A scanned code already
/// proved which device showed it, so then there is no number and nobody to
/// wait for, only the question whether to pair.
public final class PairScreenController: AmuxViewController {
    private let mirror: PhoneMirror?
    private let phone: PhoneDoing
    private let close: @MainActor () -> Void
    private var pairing: PairingView?
    private var lastRenderedPairing: PairingView?
    private var lastRenderedState: String?

    private let scrollView = UIScrollView()
    private let tileView = UIView()
    private let tileIcon: AmuxIconView
    private let titleLabel: AmuxLabel
    private let numberLabel = UILabel()
    private let numberContainer = UIView()
    private let detailLabel: AmuxLabel
    private let footStack = VStackView(spacing: 12, alignment: .fill)
    private var activeOthersView: OthersTickView?

    public init(
        mirror: PhoneMirror,
        phone: PhoneDoing,
        close: @escaping @MainActor () -> Void,
        design: Design = .app
    ) {
        self.mirror = mirror
        self.phone = phone
        self.close = close
        self.pairing = mirror.shared.pages.devices?.pairing
        self.tileIcon = AmuxIconView(.desktop, size: 30, tint: design.ink.uiColor)
        self.titleLabel = AmuxLabel("", role: .screenTitle, ink: design.ink, alignment: .center, design: design)
        self.detailLabel = AmuxLabel("", role: .body, ink: design.inkMuted, alignment: .center, design: design)
        super.init(design: design)
        configureNavigation()
    }

    public init(
        pairing: PairingView,
        phone: PhoneDoing,
        close: @escaping @MainActor () -> Void,
        design: Design = .app
    ) {
        self.mirror = nil
        self.phone = phone
        self.close = close
        self.pairing = pairing
        self.tileIcon = AmuxIconView(.desktop, size: 30, tint: design.ink.uiColor)
        self.titleLabel = AmuxLabel("", role: .screenTitle, ink: design.ink, alignment: .center, design: design)
        self.detailLabel = AmuxLabel("", role: .body, ink: design.inkMuted, alignment: .center, design: design)
        super.init(design: design)
        configureNavigation()
    }

    private func configureNavigation() {
        // The heading in the middle names the device; the bar is a way out.
        navigationItem.title = ""
        navigationItem.largeTitleDisplayMode = .never
        navigationItem.leftBarButtonItem = makeNavIconButton(
            icon: .x,
            size: 22,
            identifier: "pair.close",
            label: String(localized: "Close"),
            design: design
        ) { [weak self] in
            self?.dismiss()
        }
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        let ground = GroundView(design: design)
        view.addPinnedSubview(ground)
        view.isAccessibilityElement = false
        view.accessibilityIdentifier = "pair"

        tileView.translatesAutoresizingMaskIntoConstraints = false
        tileView.backgroundColor = design.sunken.uiColor
        tileView.layer.cornerRadius = 20
        tileView.layer.cornerCurve = .continuous
        tileView.isAccessibilityElement = false
        tileView.constrainSize(width: 68, height: 68)
        tileView.addSubview(tileIcon)
        tileIcon.center(in: tileView)

        titleLabel.accessibilityIdentifier = "pair.name"
        detailLabel.accessibilityIdentifier = "pair.detail"

        numberLabel.translatesAutoresizingMaskIntoConstraints = false
        numberLabel.font = .monospacedDigitSystemFont(ofSize: 44, weight: .semibold)
        numberLabel.numberOfLines = 1
        numberLabel.adjustsFontSizeToFitWidth = true
        numberLabel.minimumScaleFactor = 0.6
        numberLabel.textAlignment = .center
        numberLabel.textColor = design.ink.uiColor
        numberLabel.accessibilityIdentifier = "pair.number"
        numberLabel.accessibilityLabel = String(localized: "Number")

        numberContainer.translatesAutoresizingMaskIntoConstraints = false
        numberContainer.addPinnedSubview(
            numberLabel,
            insets: UIEdgeInsets(top: 4, left: 0, bottom: 4, right: 0)
        )

        let middleStack = VStackView(
            spacing: 12,
            alignment: .center,
            arrangedSubviews: [tileView, titleLabel, numberContainer, detailLabel]
        )

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.showsVerticalScrollIndicator = false
        scrollView.alwaysBounceVertical = false

        let contentView = UIView()
        contentView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.addSubview(contentView)

        let topSpacer = UILayoutGuide()
        let bottomSpacer = UILayoutGuide()
        contentView.addLayoutGuide(topSpacer)
        contentView.addLayoutGuide(bottomSpacer)
        contentView.addSubview(middleStack)

        let idealContentHeight = contentView.heightAnchor.constraint(
            equalTo: scrollView.frameLayoutGuide.heightAnchor
        )
        idealContentHeight.priority = .defaultLow

        // A 1:2 top-to-bottom spacer ratio, so the middle cluster
        // sits slightly above vertical center when space allows, while scrolling
        // cleanly at accessibility Dynamic Type sizes.
        let spacerRatio = bottomSpacer.heightAnchor.constraint(
            equalTo: topSpacer.heightAnchor,
            multiplier: 2.0
        )
        spacerRatio.priority = .defaultHigh

        view.addSubview(scrollView)
        setContentScrollView(scrollView, for: [.top, .bottom])
        view.addSubview(footStack)

        NSLayoutConstraint.activate([
            scrollView.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            scrollView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            scrollView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            scrollView.bottomAnchor.constraint(equalTo: footStack.topAnchor, constant: -12),

            contentView.topAnchor.constraint(equalTo: scrollView.contentLayoutGuide.topAnchor),
            contentView.bottomAnchor.constraint(equalTo: scrollView.contentLayoutGuide.bottomAnchor),
            contentView.leadingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.leadingAnchor),
            contentView.trailingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.trailingAnchor),
            contentView.widthAnchor.constraint(equalTo: scrollView.frameLayoutGuide.widthAnchor),
            contentView.heightAnchor.constraint(greaterThanOrEqualTo: scrollView.frameLayoutGuide.heightAnchor),
            idealContentHeight,

            topSpacer.topAnchor.constraint(equalTo: contentView.topAnchor),
            topSpacer.leadingAnchor.constraint(equalTo: contentView.leadingAnchor),
            topSpacer.trailingAnchor.constraint(equalTo: contentView.trailingAnchor),
            topSpacer.heightAnchor.constraint(greaterThanOrEqualToConstant: 16),

            middleStack.topAnchor.constraint(equalTo: topSpacer.bottomAnchor),
            middleStack.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: design.metrics.gutter),
            middleStack.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -design.metrics.gutter),
            titleLabel.widthAnchor.constraint(lessThanOrEqualTo: middleStack.widthAnchor),
            numberContainer.widthAnchor.constraint(equalTo: middleStack.widthAnchor),
            detailLabel.widthAnchor.constraint(lessThanOrEqualTo: middleStack.widthAnchor),

            bottomSpacer.topAnchor.constraint(equalTo: middleStack.bottomAnchor),
            bottomSpacer.bottomAnchor.constraint(equalTo: contentView.bottomAnchor),
            bottomSpacer.leadingAnchor.constraint(equalTo: contentView.leadingAnchor),
            bottomSpacer.trailingAnchor.constraint(equalTo: contentView.trailingAnchor),
            bottomSpacer.heightAnchor.constraint(greaterThanOrEqualToConstant: 16),
            spacerRatio,

            footStack.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: design.metrics.gutter),
            footStack.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -design.metrics.gutter),
            footStack.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor, constant: -16),
        ])

        applyPairing(animated: false)
    }

    public override func updateProperties() {
        super.updateProperties()
        _ = AmuxEnvironment.current.motionDisabled
        if let mirror, let latest = mirror.shared.pages.devices?.pairing {
            pairing = latest
        }
        applyPairing(animated: lastRenderedState != nil)
    }

    public func update(pairing: PairingView) {
        self.pairing = pairing
        if isViewLoaded {
            applyPairing(animated: lastRenderedState != nil)
        }
    }

    private func applyPairing(animated: Bool) {
        guard let pairing else { return }
        if pairing == lastRenderedPairing { return }
        let previousState = lastRenderedState
        let nextState = state(of: pairing)
        let shouldAnimate = animated && previousState != nil && previousState != nextState && !AmuxEnvironment.current.motionDisabled

        lastRenderedPairing = pairing
        lastRenderedState = nextState

        let apply = {
            self.render(pairing, state: nextState)
        }
        if shouldAnimate {
            UIView.transition(
                with: view,
                duration: 0.2,
                options: [.transitionCrossDissolve, .allowUserInteraction],
                animations: apply
            )
        } else {
            apply()
        }
    }

    private func render(_ pairing: PairingView, state: String) {
        let deviceName = name(of: pairing)
        let devicePlatform = platform(of: pairing)
        let paired: Bool = if case .paired = pairing.stage { true } else { false }

        view.accessibilityValue = state

        tileIcon.icon = paired ? .check : DeviceRowView.glyph(devicePlatform)
        tileIcon.tintColor = paired ? design.added.uiColor : design.ink.uiColor

        titleLabel.text = title(of: pairing, name: deviceName)
        titleLabel.accessibilityValue = deviceName

        if let digitsText = digits(of: pairing) {
            numberContainer.isHidden = false
            numberLabel.text = digitsText
            let rawDigits = digitsText.filter(\.isNumber)
            numberLabel.accessibilityAttributedValue = NSAttributedString(
                string: rawDigits,
                attributes: [.accessibilitySpeechSpellOut: true]
            )
        } else {
            numberContainer.isHidden = true
            numberLabel.text = nil
            numberLabel.accessibilityAttributedValue = nil
        }

        if let detailText = detail(of: pairing, name: deviceName) {
            detailLabel.isHidden = false
            detailLabel.text = detailText
            detailLabel.accessibilityValue = detailText
        } else {
            detailLabel.isHidden = true
            detailLabel.text = nil
            detailLabel.accessibilityValue = nil
        }

        rebuildFoot(for: pairing, name: deviceName)
    }

    private func rebuildFoot(for pairing: PairingView, name: String) {
        for subview in footStack.arrangedSubviews {
            footStack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
        activeOthersView = nil

        switch pairing.stage {
        case .asking:
            let waiting = WaitingLineView(
                title: String(localized: "Getting a number to compare"),
                design: design
            )
            waiting.accessibilityIdentifier = "pair.connecting"
            waiting.accessibilityLabel = String(localized: "Getting a number to compare")
            footStack.addArrangedSubview(waiting)
            footStack.addArrangedSubview(
                makeButton(String(localized: "Cancel"), kind: .outline, identifier: "pair.cancel") { [weak self] in
                    self?.dismiss()
                }
            )

        case .compare(let digits, let others, let yes, _):
            addOthersIfNeeded(others)
            let confirmTitle = digits == nil ? String(localized: "Pair") : String(localized: "They Match")
            footStack.addArrangedSubview(
                makeButton(confirmTitle, kind: .primary, identifier: "pair.match", enabled: yes.ready != nil) { [weak self] in
                    self?.phone.press(yes)
                }
            )
            if digits != nil {
                footStack.addArrangedSubview(makeNothingThereLabel(name: name))
            }

        case .asked(let ask):
            if ask.waiting {
                let waiting = WaitingLineView(
                    title: String(localized: "Waiting for \(name)"),
                    design: design
                )
                waiting.accessibilityIdentifier = "pair.waiting"
                waiting.accessibilityLabel = String(localized: "Waiting for \(name)")
                footStack.addArrangedSubview(waiting)
                footStack.addArrangedSubview(makeNothingThereLabel(name: name))
            } else {
                addOthersIfNeeded(ask.others)
                footStack.addArrangedSubview(
                    makeButton(
                        String(localized: "They Match"),
                        kind: .primary,
                        identifier: "pair.match",
                        enabled: ask.yes.ready != nil
                    ) { [weak self] in
                        self?.phone.press(ask.yes)
                    }
                )
                footStack.addArrangedSubview(
                    makeButton(
                        String(localized: "Not Now"),
                        kind: .outline,
                        identifier: "pair.cancel",
                        enabled: ask.no.ready != nil
                    ) { [weak self] in
                        guard let self else { return }
                        self.phone.press(ask.no)
                        self.close()
                    }
                )
            }

        case .waiting:
            let waiting = WaitingLineView(
                title: String(localized: "Waiting for \(name)"),
                design: design
            )
            waiting.accessibilityIdentifier = "pair.waiting"
            waiting.accessibilityLabel = String(localized: "Waiting for \(name)")
            footStack.addArrangedSubview(waiting)
            footStack.addArrangedSubview(makeNothingThereLabel(name: name))

        case .paired:
            footStack.addArrangedSubview(
                makeButton(String(localized: "Done"), kind: .primary, identifier: "pair.done") { [weak self] in
                    self?.dismiss()
                }
            )

        case .ended(_, let tryAgain, let getPro, _):
            if getPro.shown {
                footStack.addArrangedSubview(
                    makeButton(
                        String(localized: "Get Pro"),
                        kind: .primary,
                        identifier: "pair.subscribe",
                        enabled: getPro.ready != nil
                    ) { [weak self] in
                        self?.phone.press(getPro)
                    }
                )
                footStack.addArrangedSubview(
                    makeButton(String(localized: "Not Now"), kind: .outline, identifier: "pair.back") { [weak self] in
                        self?.dismiss()
                    }
                )
            } else {
                if tryAgain.shown {
                    footStack.addArrangedSubview(
                        makeButton(
                            String(localized: "Try Again"),
                            kind: .primary,
                            identifier: "pair.again",
                            enabled: tryAgain.ready != nil
                        ) { [weak self] in
                            self?.phone.press(tryAgain)
                        }
                    )
                }
                footStack.addArrangedSubview(
                    makeButton(String(localized: "Close"), kind: .outline, identifier: "pair.back") { [weak self] in
                        self?.dismiss()
                    }
                )
            }
        }
    }

    private func addOthersIfNeeded(_ others: Others) {
        guard !others.names.isEmpty else { return }
        let tick = OthersTickView(
            names: others.names,
            isOn: others.on,
            design: design
        ) { [weak self] next in
            guard let self else { return }
            self.phone.press(next ? others.turnOn : others.turnOff)
        }
        activeOthersView = tick
        footStack.addArrangedSubview(tick)
    }

    private func makeNothingThereLabel(name: String) -> AmuxLabel {
        AmuxLabel(
            String(localized: "Nothing on \(name)? Open amux there."),
            role: .detail,
            ink: design.inkFaint,
            alignment: .center,
            design: design
        )
    }

    private func makeButton(
        _ title: String,
        kind: ActionKind,
        identifier: String,
        enabled: Bool = true,
        action: @escaping @MainActor () -> Void
    ) -> ActionButton {
        let button = ActionButton(
            title,
            kind: kind,
            fill: true,
            identifier: identifier,
            accessibilityLabel: title,
            design: design,
            action: action
        )
        button.setEnabled(enabled)
        return button
    }

    private func dismiss() {
        if let pairing {
            switch pairing.stage {
            case .compare(_, _, _, let no) where no.ready != nil:
                phone.press(no)
            case .asked(let ask) where ask.no.ready != nil:
                phone.press(ask.no)
            default:
                phone.press(pairing.putAway)
            }
        }
        close()
    }

    private func name(of pairing: PairingView) -> String {
        let raw: String =
            if case .asked(let ask) = pairing.stage {
                ask.name
            } else {
                pairing.name
            }
        return raw.isEmpty ? PairingWords.someDevice : PlaceNames.host(raw)
    }

    private func platform(of pairing: PairingView) -> Platform {
        if case .asked(let ask) = pairing.stage {
            return ask.platform
        }
        return pairing.platform
    }

    private func state(of pairing: PairingView) -> String {
        switch pairing.stage {
        case .asking: "connecting"
        case .compare: "comparing"
        case .asked(let ask): ask.waiting ? "waiting" : "comparing"
        case .waiting: "waiting"
        case .paired: "paired"
        case .ended: "ended"
        }
    }

    private func digits(of pairing: PairingView) -> String? {
        switch pairing.stage {
        case .compare(let number, _, _, _), .waiting(let number): number
        case .asked(let ask): ask.number
        default: nil
        }
    }

    private func title(of pairing: PairingView, name: String) -> String {
        switch pairing.stage {
        case .paired: String(localized: "Paired with \(name)")
        case .compare(nil, _, _, _): String(localized: "Pair with \(name)?")
        case .asked: String(localized: "\(name) wants to pair")
        case .ended: String(localized: "Not paired with \(name)")
        default: String(localized: "Pairing with \(name)")
        }
    }

    private func detail(of pairing: PairingView, name: String) -> String? {
        switch pairing.stage {
        case .asking: nil
        case .compare(nil, _, _, _):
            String(localized: "You scanned its code. This phone can then run agents there as you.")
        case .compare(.some, _, _, _), .waiting(.some), .asked:
            String(localized: "Does \(name) show the same number? Confirm on both.")
        case .waiting(nil): nil
        case .paired:
            String(localized: "Its agents are on your phone now.")
                + (pairing.nameTaken ? " " + PairingWords.nameTaken(name) : "")
        case .ended(.unreachable, _, _, _):
            PairingWords.ended(.unreachable, with: name) + " "
                + String(localized: "Scan the code on \(name) instead.")
        case .ended(let why, _, _, _):
            PairingWords.ended(why, with: name)
        }
    }
}

/// "Also pair it with winvm", on or off, over the button that says yes;
/// nothing where there are no others to pair it with.
private final class OthersTickView: AmuxView {
    private let offerLabel: AmuxLabel
    private let whenLabel: AmuxLabel
    private let toggle = UISwitch()
    private let onChange: @MainActor (Bool) -> Void

    init(
        names: [String],
        isOn: Bool,
        design: Design = .app,
        onChange: @escaping @MainActor (Bool) -> Void
    ) {
        let offer = OthersWords.pair.offer(names)
        let when = OthersWords.when(names)
        self.offerLabel = AmuxLabel(offer, role: .body, ink: design.ink, design: design)
        self.whenLabel = AmuxLabel(when, role: .caption, ink: design.inkMuted, design: design)
        self.onChange = onChange
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        constrainMinSize(height: 44)

        toggle.translatesAutoresizingMaskIntoConstraints = false
        toggle.onTintColor = design.accent.uiColor
        toggle.isOn = isOn
        toggle.isAccessibilityElement = false
        toggle.setContentHuggingPriority(.required, for: .horizontal)
        toggle.setContentCompressionResistancePriority(.required, for: .horizontal)
        toggle.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            self.accessibilityValue = self.toggle.isOn ? "on" : "off"
            self.onChange(self.toggle.isOn)
        }, for: .valueChanged)

        let words = VStackView(spacing: 1, alignment: .leading, arrangedSubviews: [offerLabel, whenLabel])
        let row = HStackView(
            spacing: 12,
            alignment: .center,
            insets: UIEdgeInsets(top: 0, left: 4, bottom: 4, right: 4),
            arrangedSubviews: [words, toggle]
        )
        addPinnedSubview(row)

        isAccessibilityElement = true
        accessibilityIdentifier = "pair.others"
        accessibilityLabel = "\(offer), \(when)"
        accessibilityValue = isOn ? "on" : "off"
        accessibilityTraits = [.button]
    }

    override func accessibilityActivate() -> Bool {
        let next = !toggle.isOn
        toggle.setOn(next, animated: !AmuxEnvironment.current.motionDisabled)
        accessibilityValue = next ? "on" : "off"
        onChange(next)
        return true
    }
}
