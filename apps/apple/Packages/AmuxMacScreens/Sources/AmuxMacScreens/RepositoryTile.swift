import AmuxValues
import AmuxWords
import AppKit

/// A repository's tile: the first and last letter of its name in white on its
/// tint, or a folder/agent icon outside a repository.
final class RepositoryTileView: MacView {
    private let label = NSTextField(labelWithString: "")
    private let iconView: MacIconView
    private let tileSize: CGFloat
    private var currentRepository: Repository?
    private var currentNative: Bool
    private var currentQuiet: Bool

    init(repository: Repository?, size: CGFloat = 28, native: Bool = false, quiet: Bool = false) {
        self.tileSize = size
        self.currentRepository = repository
        self.currentNative = native
        self.currentQuiet = quiet
        self.iconView = MacIconView(
            native ? .agent : .folder, size: size * 0.5, tint: Palette.nsTextSecondary, optical: false)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: size, height: size)
        layer?.cornerRadius = size * 0.25
        layer?.cornerCurve = .continuous
        layer?.masksToBounds = true
        setAccessibilityElement(false)

        label.translatesAutoresizingMaskIntoConstraints = false
        label.alignment = .center
        label.textColor = .white
        let fontSize = max(7, size * 0.5)
        let baseFont = NSFont.systemFont(ofSize: fontSize, weight: .bold)
        if let rounded = baseFont.fontDescriptor.withDesign(.rounded) {
            label.font = NSFont(descriptor: rounded, size: fontSize) ?? baseFont
        } else {
            label.font = baseFont
        }
        addSubview(label)
        NSLayoutConstraint.activate([
            label.centerXAnchor.constraint(equalTo: centerXAnchor),
            label.centerYAnchor.constraint(equalTo: centerYAnchor, constant: size <= 14 ? 0.5 : 0),
        ])

        addSubview(iconView)
        iconView.center(in: self)

        update(repository: repository, native: native, quiet: quiet)
    }

    /// A tile the size of an icon beside words is set a little low, as icons
    /// are.
    override var alignmentRectInsets: NSEdgeInsets {
        let drop: CGFloat = tileSize <= 16 ? 1 : 0
        return NSEdgeInsets(top: -drop, left: 0, bottom: drop, right: 0)
    }

    func update(repository: Repository?, native: Bool = false, quiet: Bool = false) {
        currentRepository = repository
        currentNative = native
        currentQuiet = quiet
        alphaValue = quiet ? 0.7 : 1.0
        if let repository {
            label.isHidden = false
            iconView.isHidden = true
            label.attributedStringValue = NSAttributedString(
                string: repository.mark.uppercased(),
                attributes: [
                    .font: label.font as Any,
                    .foregroundColor: NSColor.white,
                    .kern: -0.2,
                ]
            )
        } else {
            label.isHidden = true
            iconView.isHidden = false
            iconView.glyph = .icon(native ? .agent : .folder)
        }
        applyAppearance()
    }

    override func applyAppearance() {
        super.applyAppearance()
        if let repository = currentRepository {
            layer?.backgroundColor = resolvedCGColor(Palette.nsTint(repository))
        } else {
            layer?.backgroundColor = resolvedCGColor(Palette.nsWell)
        }
    }
}
