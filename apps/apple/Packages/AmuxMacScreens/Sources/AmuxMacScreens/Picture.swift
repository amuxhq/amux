import AmuxValues
import AppKit

/// An account's circular picture, or its rounded initial while there is none.
final class ProfilePictureView: MacView {
    private static let imageCache = NSCache<NSURL, NSImage>()

    private let imageView = NSImageView()
    private let initialLabel = NSTextField(labelWithString: "?")
    private var size: CGFloat
    private var loadedURL: URL?
    private var loadTask: Task<Void, Never>?

    init(url: String = "", name: String = "?", size: CGFloat = 28) {
        self.size = size
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: size, height: size)
        layer?.cornerRadius = size / 2
        layer?.masksToBounds = true
        layer?.borderWidth = 1

        initialLabel.translatesAutoresizingMaskIntoConstraints = false
        initialLabel.alignment = .center
        initialLabel.textColor = Palette.nsText
        let baseFont = NSFont.systemFont(ofSize: size * 0.42, weight: .semibold)
        if let rounded = baseFont.fontDescriptor.withDesign(.rounded) {
            initialLabel.font = NSFont(descriptor: rounded, size: size * 0.42) ?? baseFont
        } else {
            initialLabel.font = baseFont
        }
        addSubview(initialLabel)
        NSLayoutConstraint.activate([
            initialLabel.centerXAnchor.constraint(equalTo: centerXAnchor),
            initialLabel.centerYAnchor.constraint(equalTo: centerYAnchor, constant: size * 0.04),
        ])

        imageView.translatesAutoresizingMaskIntoConstraints = false
        imageView.imageScaling = .scaleProportionallyUpOrDown
        imageView.isHidden = true
        addPinnedSubview(imageView)

        applyAppearance()
        update(url: url, name: name)
    }

    convenience init(profile: ProfileView?, size: CGFloat = 28) {
        let name = profile.map(Words.profileName) ?? "?"
        let url = profile?.account.picture ?? ""
        self.init(url: url, name: name, size: size)
    }

    isolated deinit {
        loadTask?.cancel()
    }

    func update(profile: ProfileView?) {
        update(url: profile?.account.picture ?? "", name: profile.map(Words.profileName) ?? "?")
    }

    func update(url urlString: String, name: String) {
        let initial = name.isEmpty ? "?" : String(name.prefix(1)).uppercased()
        initialLabel.stringValue = initial

        let url = urlString.isEmpty ? nil : URL(string: urlString)
        guard url != loadedURL else { return }
        loadedURL = url
        loadTask?.cancel()
        loadTask = nil
        imageView.image = nil
        imageView.isHidden = true

        guard let url else { return }
        if let cached = Self.imageCache.object(forKey: url as NSURL) {
            imageView.image = cached
            imageView.isHidden = false
            return
        }
        loadTask = Task { [weak self] in
            guard let (data, _) = try? await URLSession.shared.data(from: url),
                  !Task.isCancelled,
                  let image = NSImage(data: data)
            else { return }
            Self.imageCache.setObject(image, forKey: url as NSURL)
            self?.imageView.image = image
            self?.imageView.isHidden = false
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsRaised)
        layer?.borderColor = resolvedCGColor(Palette.nsLine)
    }
}

/// How the window words its own small things.
enum Words {
    static func profileName(_ profile: ProfileView) -> String {
        if !profile.account.name.isEmpty { return profile.account.name }
        return profile.label
    }
}
