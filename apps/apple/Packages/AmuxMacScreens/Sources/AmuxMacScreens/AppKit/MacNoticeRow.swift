import AppKit

/// A mark, words that may wrap, and what can be done about them: the mark
/// and the buttons stand on the words' first line, however many there are.
final class MacNoticeRow: NSView {
    /// - Parameters:
    ///   - mark: before the words, if anything is.
    ///   - words: takes the room the others leave.
    ///   - line: the label the first line is in.
    ///   - actions: after the words. The room between them and the words is
    ///     `spacing`, held while any of them shows.
    init(
        mark: NSView? = nil, words: NSView, line: MacLabel, actions: [NSView] = [], spacing: CGFloat = 8,
        insets: NSEdgeInsets = NSEdgeInsetsZero
    ) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addSubview(words)
        let row = MacHStackView(spacing: spacing, arrangedSubviews: actions)
        row.setContentHuggingPriority(.required, for: .horizontal)
        row.setContentCompressionResistancePriority(.required, for: .horizontal)
        addSubview(row)

        // As tall as whichever reaches furthest, with the words at the top
        // unless a taller button has to stand above their first line.
        let high = words.topAnchor.constraint(equalTo: topAnchor, constant: insets.top)
        high.priority = .defaultHigh
        let short = heightAnchor.constraint(equalToConstant: 0)
        short.priority = .init(1)
        var constraints = [
            high, short,
            row.leadingAnchor.constraint(equalTo: words.trailingAnchor, constant: actions.isEmpty ? 0 : spacing),
            row.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -insets.right),
        ]
        if let mark {
            addSubview(mark)
            constraints += [
                mark.leadingAnchor.constraint(equalTo: leadingAnchor, constant: insets.left),
                words.leadingAnchor.constraint(equalTo: mark.trailingAnchor, constant: spacing),
            ]
        } else {
            constraints.append(words.leadingAnchor.constraint(equalTo: leadingAnchor, constant: insets.left))
        }
        for view in [mark, row].compactMap({ $0 }) { constraints.append(view.centre(on: line)) }
        for view in [mark, words, row].compactMap({ $0 }) {
            constraints += [
                view.topAnchor.constraint(greaterThanOrEqualTo: topAnchor, constant: insets.top),
                view.bottomAnchor.constraint(lessThanOrEqualTo: bottomAnchor, constant: -insets.bottom),
            ]
        }
        NSLayoutConstraint.activate(constraints)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }
}

extension NSView {
    /// Holds the view's middle on the middle of a label's first line.
    func centre(on line: MacLabel) -> NSLayoutConstraint {
        centerYAnchor.constraint(equalTo: line.firstBaselineAnchor, constant: -(line.font?.capHeight ?? 9) / 2)
    }
}
