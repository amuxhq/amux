import AmuxCore
import AmuxDesign
import AmuxWords
import UIKit

/// The colours a limit takes as it runs out.
enum LimitInk {
    private static let wordsRamp = Ramp(0x9A6700, 0xF5B83D)
    private static let fillRamp = Ramp(0xE0A20B, 0xF5B83D)

    static func level(_ standing: LimitStanding, _ design: Design) -> UIColor {
        switch standing {
        case .fine: design.inkMuted.uiColor
        case .nearlyOut: fillRamp.uiColor
        case .blocked: design.removed.uiColor
        }
    }

    static func words(_ standing: LimitStanding, _ design: Design, fine: UIColor) -> UIColor {
        switch standing {
        case .fine: fine
        case .nearlyOut: wordsRamp.uiColor
        case .blocked: design.removed.uiColor
        }
    }
}

/// What is left of one window, filled from the left, with a tick where it
/// would stand had it been used evenly since it started.
final class LimitMeterView: AmuxView {
    private static let barHeight: CGFloat = 6

    private var limit: LimitView
    private let trackLayer = CALayer()
    private let fillLayer = CALayer()
    private let tickLayer = CALayer()

    init(limit: LimitView, design: Design = .app) {
        self.limit = limit
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = false
        constrainSize(height: Self.barHeight + 6)
        layer.addSublayer(trackLayer)
        layer.addSublayer(fillLayer)
        layer.addSublayer(tickLayer)
        applyAppearance()
    }

    func update(limit: LimitView) {
        guard self.limit != limit else { return }
        self.limit = limit
        applyAppearance()
        setNeedsLayout()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let width = bounds.width
        let y = (bounds.height - Self.barHeight) / 2
        trackLayer.frame = CGRect(x: 0, y: y, width: width, height: Self.barHeight)
        trackLayer.cornerRadius = Self.barHeight / 2

        if limit.leftPercent > 0, width > 0 {
            let fillWidth = max(Self.barHeight, width * CGFloat(limit.leftPercent) / 100)
            fillLayer.isHidden = false
            fillLayer.frame = CGRect(x: 0, y: y, width: min(width, fillWidth), height: Self.barHeight)
            fillLayer.cornerRadius = Self.barHeight / 2
        } else {
            fillLayer.isHidden = true
        }

        if let pace = limit.pace, width > 0 {
            let x = max(0, min(width - 2, width * CGFloat(pace.evenLeftPercent) / 100 - 1))
            tickLayer.isHidden = false
            tickLayer.frame = CGRect(x: x, y: 0, width: 2, height: bounds.height)
            tickLayer.cornerRadius = 1
        } else {
            tickLayer.isHidden = true
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        let tint = LimitInk.level(limit.standing, design).resolvedColor(with: traitCollection)
        let trackColor: UIColor = limit.standing == .blocked
            ? tint.withAlphaComponent(0.35)
            : design.ink.uiColor.resolvedColor(with: traitCollection).withAlphaComponent(0.1)
        trackLayer.backgroundColor = trackColor.cgColor
        fillLayer.backgroundColor = tint.cgColor
        tickLayer.backgroundColor = design.ink.uiColor.resolvedColor(with: traitCollection).cgColor
    }
}

/// One window: its name, what is left of it, and when it starts again or
/// runs out first.
final class LimitLineView: AmuxView {
    private let windowLabel: AmuxLabel
    private let resetsLabel: AmuxLabel
    private let leftLabel: AmuxLabel
    private let meter: LimitMeterView
    private let paceLabel: AmuxLabel
    private let topRow: HStackView
    private let stack: VStackView

    init(limit: LimitView, now: Date, design: Design = .app) {
        self.windowLabel = AmuxLabel(UsageWords.window(limit), role: .body, ink: design.ink, lines: 1, design: design)
        self.resetsLabel = AmuxLabel(UsageWords.resets(limit, now: now), role: .caption, ink: design.inkMuted, lines: 1, design: design)
        self.leftLabel = AmuxLabel(UsageWords.left(limit), role: .body, ink: design.ink, monospacedDigits: true, lines: 1, design: design)
        self.meter = LimitMeterView(limit: limit, design: design)
        self.paceLabel = AmuxLabel(UsageWords.pace(limit, now: now), role: .caption, ink: design.inkMuted, design: design)

        let trailing = HStackView(spacing: 8, alignment: .firstBaseline, arrangedSubviews: [resetsLabel, leftLabel])
        self.topRow = HStackView(
            spacing: 8,
            alignment: .firstBaseline,
            flipsAtAccessibilitySizes: true,
            accessibilityAlignment: .leading,
            accessibilitySpacing: 2,
            arrangedSubviews: [windowLabel, UIView(), trailing]
        )
        self.stack = VStackView(spacing: 6, arrangedSubviews: [topRow, meter, paceLabel])
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = true
        addPinnedSubview(stack)
        update(limit: limit, now: now)
    }

    func update(limit: LimitView, now: Date) {
        windowLabel.text = UsageWords.window(limit)
        let resets = UsageWords.resets(limit, now: now)
        resetsLabel.text = resets
        resetsLabel.isHidden = resets == nil
        leftLabel.text = UsageWords.left(limit)
        leftLabel.textColor = LimitInk.words(limit.standing, design, fine: design.ink.uiColor)
        meter.update(limit: limit)
        let pace = UsageWords.pace(limit, now: now)
        paceLabel.text = pace
        paceLabel.isHidden = pace == nil
        let parts = [UsageWords.window(limit), resets, UsageWords.left(limit), pace].compactMap { $0 }
        accessibilityLabel = parts.joined(separator: ", ")
    }
}
