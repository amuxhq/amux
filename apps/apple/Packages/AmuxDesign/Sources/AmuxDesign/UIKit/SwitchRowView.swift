import UIKit

/// A row of words with a switch at its end, where the whole row is the
/// switch: VoiceOver reads it as one switch with the row's name, and a tap
/// anywhere on it flips it. The system switch alone is 28 pt tall, short of
/// the 44 pt a thumb needs, and its name would be read apart from the words
/// that say what it does.
public final class SwitchRowView: UIView, UIGestureRecognizerDelegate {
    public let toggle: UISwitch

    /// `content` holds the words and `toggle`, laid out as the row should
    /// look; `label` is what VoiceOver reads for the whole row.
    public init(content: UIView, toggle: UISwitch, identifier: String, label: String) {
        self.toggle = toggle
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        _ = addPinnedSubview(content)
        toggle.isAccessibilityElement = false
        isAccessibilityElement = true
        accessibilityIdentifier = identifier
        accessibilityLabel = label
        toggle.addAction(UIAction { [weak self] _ in self?.refresh() }, for: .valueChanged)
        let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
        tap.delegate = self
        addGestureRecognizer(tap)
        refresh()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    /// Says on or off, and whether it can be flipped, as the switch does now.
    public func refresh() {
        // The switch's own traits carry what makes VoiceOver say "switch".
        accessibilityTraits = toggle.accessibilityTraits.union(toggle.isEnabled ? [] : .notEnabled)
        accessibilityValue = toggle.isOn ? "on" : "off"
    }

    public override func accessibilityActivate() -> Bool {
        flip()
        return true
    }

    /// A touch on the switch itself is the switch's own.
    public func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        !toggle.bounds.contains(touch.location(in: toggle))
    }

    @objc private func tapped() {
        flip()
    }

    private func flip() {
        guard toggle.isEnabled else { return }
        toggle.setOn(!toggle.isOn, animated: !AmuxEnvironment.current.motionDisabled)
        toggle.sendActions(for: .valueChanged)
    }
}
