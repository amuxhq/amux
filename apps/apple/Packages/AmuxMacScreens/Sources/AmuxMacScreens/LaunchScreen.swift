import AppKit

/// The window before amux answers.
public enum LaunchState: Equatable, Sendable {
    case installing
    case attaching
    case failed(String)
}

/// amux installing, attaching, or not to be reached: the app's icon over a
/// line saying which, and when it cannot be reached, why and Try Again.
public final class LaunchScreenView: MacWindowGroundView {
    private var state: LaunchState
    private var updateReady: Bool
    private let retry: @MainActor () -> Void
    private let restartToUpdate: @MainActor () -> Void

    private let iconImageView = NSImageView()
    private let waitingRow = MacHStackView(spacing: 8, alignment: .centerY)
    private let workingDot = MacWorkingDot(slotSize: 12, dotSize: 6)
    private let waitingLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 1)

    private let failedStack = MacVStackView(spacing: 8, alignment: .centerX)
    private let failedHeading = MacLabel("amux isn’t running", size: .proseHeading, weight: .semibold, color: Palette.nsText, lines: 1)
    private let failedReason = NSTextField(wrappingLabelWithString: "")
    private let buttonRow = MacHStackView(spacing: 8, alignment: .centerY)
    private let restartButton: MacPillButton
    private let retryButton: MacPillButton

    private var windowChrome: MacWindowChrome?

    public init(
        state: LaunchState,
        updateReady: Bool = false,
        retry: @escaping @MainActor () -> Void = {},
        restartToUpdate: @escaping @MainActor () -> Void = {}
    ) {
        self.state = state
        self.updateReady = updateReady
        self.retry = retry
        self.restartToUpdate = restartToUpdate
        self.restartButton = MacPillButton("Restart to Finish Updating", style: .quiet)
        self.retryButton = MacPillButton("Try Again", style: .prominent)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        iconImageView.translatesAutoresizingMaskIntoConstraints = false
        iconImageView.image = Bundle.main.image(forResource: "AppIcon") ?? NSApplication.shared.applicationIconImage
        iconImageView.imageScaling = .scaleProportionallyUpOrDown
        iconImageView.setAccessibilityElement(false)
        iconImageView.constrainSize(width: 64, height: 64)

        waitingRow.addArrangedSubview(workingDot)
        waitingRow.addArrangedSubview(waitingLabel)

        failedReason.translatesAutoresizingMaskIntoConstraints = false
        failedReason.isEditable = false
        failedReason.isSelectable = true
        failedReason.isBordered = false
        failedReason.drawsBackground = false
        failedReason.alignment = .center
        failedReason.textColor = Palette.nsTextSecondary
        failedReason.font = Faces.ui(.body)
        failedReason.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        restartButton.onClick = restartToUpdate
        retryButton.onClick = retry
        buttonRow.addArrangedSubview(restartButton)
        buttonRow.addArrangedSubview(retryButton)

        failedStack.addArrangedSubview(failedHeading)
        failedStack.addArrangedSubview(failedReason)
        failedStack.addArrangedSubview(buttonRow)
        failedStack.setCustomSpacing(20, after: failedReason)

        let centreStack = MacVStackView(
            spacing: 14,
            alignment: .centerX,
            arrangedSubviews: [iconImageView, waitingRow, failedStack]
        )
        addSubview(centreStack)
        self.centreStack = centreStack
        let middle = centreStack.centerYAnchor.constraint(equalTo: centerYAnchor, constant: -24)
        self.middle = middle
        NSLayoutConstraint.activate([
            centreStack.centerXAnchor.constraint(equalTo: centerXAnchor),
            middle,
            centreStack.widthAnchor.constraint(lessThanOrEqualToConstant: 440),
            centreStack.leadingAnchor.constraint(greaterThanOrEqualTo: leadingAnchor, constant: Metrics.gutter),
            centreStack.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -Metrics.gutter),
        ])

        applyState()
        applyAppearance()
    }

    public func update(state: LaunchState, updateReady: Bool = false) {
        self.state = state
        self.updateReady = updateReady
        applyState()
    }

    private weak var centreStack: NSView?
    private var middle: NSLayoutConstraint?

    /// A little above the middle of what is under the title bar, where the
    /// eye expects it.
    private func placeMiddle() {
        guard let centreStack, let guide = window?.contentLayoutGuide as? NSLayoutGuide else { return }
        middle?.isActive = false
        middle = centreStack.centerYAnchor.constraint(equalTo: guide.centerYAnchor, constant: -24)
        middle?.isActive = true
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let window {
            windowChrome = MacWindowChrome(window: window)
        } else {
            windowChrome = nil
        }
        placeMiddle()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsContent)
    }

    public override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if case .failed = state, event.charactersIgnoringModifiers == "\r" {
            retry()
            return true
        }
        return super.performKeyEquivalent(with: event)
    }

    private func applyState() {
        switch state {
        case .installing:
            waitingRow.isHidden = false
            failedStack.isHidden = true
            waitingLabel.stringValue = "Setting up amux…"
        case .attaching:
            waitingRow.isHidden = false
            failedStack.isHidden = true
            waitingLabel.stringValue = "Connecting…"
        case .failed(let reason):
            waitingRow.isHidden = true
            failedStack.isHidden = false
            failedReason.attributedStringValue = Self.marked(reason)
            restartButton.isHidden = !updateReady
        }
    }

    /// The reason with any path in it (a socket, a folder) set in the
    /// monospaced face, so it reads as something to look for on disk.
    static func marked(_ reason: String) -> NSAttributedString {
        let baseFont = Faces.ui(.body)
        let monoFont = Faces.mono(.callout)
        let paragraph = NSMutableParagraphStyle()
        paragraph.alignment = .center
        let baseAttrs: [NSAttributedString.Key: Any] = [
            .font: baseFont,
            .foregroundColor: Palette.nsTextSecondary,
            .paragraphStyle: paragraph,
        ]
        let monoAttrs: [NSAttributedString.Key: Any] = [
            .font: monoFont,
            .foregroundColor: Palette.nsTextSecondary,
            .paragraphStyle: paragraph,
        ]
        let result = NSMutableAttributedString()
        for (index, word) in reason.split(separator: " ", omittingEmptySubsequences: false).enumerated() {
            if index > 0 { result.append(NSAttributedString(string: " ", attributes: baseAttrs)) }
            let path = word.trimmingCharacters(in: CharacterSet(charactersIn: ".,;:)"))
            guard path.hasPrefix("/") || path.hasPrefix("~/"), let range = word.range(of: path) else {
                result.append(NSAttributedString(string: String(word), attributes: baseAttrs))
                continue
            }
            result.append(NSAttributedString(string: String(word[..<range.lowerBound]), attributes: baseAttrs))
            result.append(NSAttributedString(string: path, attributes: monoAttrs))
            result.append(NSAttributedString(string: String(word[range.upperBound...]), attributes: baseAttrs))
        }
        return result
    }
}
