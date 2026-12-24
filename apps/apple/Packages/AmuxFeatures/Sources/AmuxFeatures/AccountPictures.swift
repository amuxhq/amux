import AmuxAppCore
import AmuxCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

/// The disc of an account as a picture, for the system's menus.
@MainActor
enum AccountDisc {
    /// The widest image the bar still sets in its 44-point circle; past this
    /// the glass widens into a capsule.
    static let size: CGFloat = 32

    static func disc(
        initials: String, picture: UIImage?, signedIn: Bool, design: Design, traits: UITraitCollection
    ) -> UIImage {
        let side = size
        let rect = CGRect(origin: .zero, size: CGSize(width: side, height: side))
        let format = UIGraphicsImageRendererFormat()
        format.opaque = false
        let renderer = UIGraphicsImageRenderer(size: rect.size, format: format)
        return renderer.image { context in
            let cg = context.cgContext
            cg.saveGState()
            if !signedIn {
                cg.setAlpha(0.5)
            }
            UIBezierPath(ovalIn: rect).addClip()
            if let picture {
                let scale = max(side / max(picture.size.width, 1), side / max(picture.size.height, 1))
                let drawSize = CGSize(width: picture.size.width * scale, height: picture.size.height * scale)
                let drawRect = CGRect(
                    x: (side - drawSize.width) / 2,
                    y: (side - drawSize.height) / 2,
                    width: drawSize.width,
                    height: drawSize.height
                )
                picture.draw(in: drawRect)
            } else {
                design.accent.uiColor.resolvedColor(with: traits).setFill()
                cg.fill(rect)
                let attrs: [NSAttributedString.Key: Any] = [
                    .font: UIFont.systemFont(ofSize: 13, weight: .semibold),
                    .foregroundColor: design.onAccent.uiColor.resolvedColor(with: traits),
                ]
                let text = NSAttributedString(string: initials, attributes: attrs)
                let textSize = text.size()
                text.draw(at: CGPoint(
                    x: (side - textSize.width) / 2,
                    y: (side - textSize.height) / 2
                ))
            }
            cg.restoreGState()
        }.withRenderingMode(.alwaysOriginal)
    }
}

/// Account monogram / profile picture circle.
public final class InitialsDiscView: AmuxView {
    private let initialsLabel = UILabel()
    private let imageView = UIImageView()
    private var loadedURL: URL?
    private var loadTask: Task<Void, Never>?

    public init(
        name: String,
        pictureURL: URL?,
        signedIn: Bool,
        filled: Bool,
        size: CGFloat = 30,
        design: Design = .app
    ) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = false
        layer.cornerRadius = size / 2
        clipsToBounds = true
        constrainSize(width: size, height: size)

        initialsLabel.translatesAutoresizingMaskIntoConstraints = false
        initialsLabel.textAlignment = .center
        initialsLabel.font = .systemFont(ofSize: size * 0.36, weight: .semibold)
        addPinnedSubview(initialsLabel)

        imageView.translatesAutoresizingMaskIntoConstraints = false
        imageView.contentMode = .scaleAspectFill
        imageView.clipsToBounds = true
        addPinnedSubview(imageView)

        update(name: name, pictureURL: pictureURL, signedIn: signedIn, filled: filled)
    }

    public func update(name: String, pictureURL: URL?, signedIn: Bool, filled: Bool) {
        initialsLabel.text = Self.initials(of: name)
        initialsLabel.textColor = filled ? design.onAccent.uiColor : design.inkMuted.uiColor
        backgroundColor = filled ? design.accent.uiColor : design.sunken.uiColor
        alpha = signedIn ? 1 : 0.5
        if pictureURL != loadedURL {
            loadTask?.cancel()
            loadedURL = pictureURL
            if let url = pictureURL {
                if let cached = AccountPictureCache.shared.image(for: url) {
                    imageView.image = cached
                } else {
                    imageView.image = nil
                    loadTask = Task { [weak self] in
                        guard let image = await AccountPictureCache.shared.load(url), !Task.isCancelled else { return }
                        self?.imageView.image = image
                    }
                }
            } else {
                imageView.image = nil
            }
        }
    }

    public static func initials(of name: String) -> String {
        let words = name.split(separator: " ").prefix(2)
        guard let first = words.first else { return "?" }
        let letters = words.count > 1
            ? words.compactMap(\.first).map(String.init).joined()
            : String(first.prefix(2))
        return letters.uppercased()
    }
}

/// Shared in-memory cache of downloaded account profile pictures used by
/// `InitialsDiscView` and the home account menu renderer.
@MainActor
final class AccountPictureCache {
    static let shared = AccountPictureCache()

    private var images: [URL: UIImage] = [:]
    private var attempted: Set<URL> = []

    func hasAttempted(_ url: URL) -> Bool {
        attempted.contains(url)
    }

    func image(for url: URL) -> UIImage? {
        images[url]
    }

    func load(_ url: URL) async -> UIImage? {
        if let existing = images[url] { return existing }
        attempted.insert(url)
        guard let (data, _) = try? await URLSession.shared.data(from: url),
              !Task.isCancelled,
              let image = UIImage(data: data)
        else { return nil }
        images[url] = image
        return image
    }
}
