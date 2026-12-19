import AVKit
import AmuxDesign
import AmuxWords
import ImageIO
import QuickLook
import UIKit
import UniformTypeIdentifiers

/// Presents and dismisses `AttachmentViewer` over the topmost view controller
/// whenever a preview URL is active.
@MainActor
public final class AttachmentPreviewCoordinator {
    private weak var viewer: AttachmentViewer?
    private var currentURL: URL?

    public init() {}

    public func reconcile(
        url: URL?,
        from root: UIViewController?,
        design: Design = .app,
        onDismiss: @escaping @MainActor () -> Void
    ) {
        guard url != currentURL else { return }
        currentURL = url
        guard let root else { return }
        var presenter = root
        while let presented = presenter.presentedViewController,
              !(presented is AttachmentViewer),
              !presented.isBeingDismissed {
            presenter = presented
        }
        switch (url, viewer) {
        case (let url?, nil):
            let next = AttachmentViewer(url: url, design: design)
            next.closed = { [weak self] in
                self?.viewer = nil
                self?.currentURL = nil
                onDismiss()
            }
            viewer = next
            presenter.present(next, animated: !AmuxEnvironment.current.motionDisabled)
        case (let url?, let existing?):
            let next = AttachmentViewer(url: url, design: design)
            next.closed = { [weak self] in
                self?.viewer = nil
                self?.currentURL = nil
                onDismiss()
            }
            viewer = next
            existing.dismiss(animated: false) {
                presenter.present(next, animated: false)
            }
        case (nil, let existing?) where !existing.isBeingDismissed:
            viewer = nil
            existing.dismiss(animated: !AmuxEnvironment.current.motionDisabled)
        default:
            break
        }
    }
}

/// One file over the whole screen: its name, share and close on a bar, and
/// below it the picture, the video playing, or the system's preview of
/// anything else.
public final class AttachmentViewer: UIViewController, UIGestureRecognizerDelegate, UIScrollViewDelegate,
    QLPreviewControllerDataSource
{
    public let url: URL
    public var closed: @MainActor () -> Void = {}
    private let design: Design
    private let page = UIView()
    private let picture: UIImage?
    private let zoom = PictureZoom()
    private var player: AVPlayer?
    private var pictureView: UIImageView { zoom.picture }

    public init(url: URL, design: Design = .app) {
        self.url = url
        self.design = design
        self.picture = Self.still(at: url)
        super.init(nibName: nil, bundle: nil)
        modalPresentationStyle = .overFullScreen
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) { fatalError() }

    private static func still(at url: URL) -> UIImage? {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
            CGImageSourceGetCount(source) == 1
        else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: 4096,
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary).map(UIImage.init(cgImage:))
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .clear
        page.backgroundColor = design.ground.uiColor
        page.frame = view.bounds
        page.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(page)

        let bar = makeBar()
        let rule = HairlineView(axis: .horizontal, design: design)
        let body = UIView()
        bar.translatesAutoresizingMaskIntoConstraints = false
        body.translatesAutoresizingMaskIntoConstraints = false
        page.addSubview(bar)
        page.addSubview(rule)
        page.addSubview(body)
        NSLayoutConstraint.activate([
            bar.topAnchor.constraint(equalTo: page.safeAreaLayoutGuide.topAnchor),
            bar.leadingAnchor.constraint(equalTo: page.leadingAnchor),
            bar.trailingAnchor.constraint(equalTo: page.trailingAnchor),
            rule.topAnchor.constraint(equalTo: bar.bottomAnchor),
            rule.leadingAnchor.constraint(equalTo: page.leadingAnchor),
            rule.trailingAnchor.constraint(equalTo: page.trailingAnchor),
            body.topAnchor.constraint(equalTo: rule.bottomAnchor),
            body.leadingAnchor.constraint(equalTo: page.leadingAnchor),
            body.trailingAnchor.constraint(equalTo: page.trailingAnchor),
            body.bottomAnchor.constraint(equalTo: page.bottomAnchor),
        ])

        if let picture {
            showPicture(picture, in: body)
        } else if UTType(filenameExtension: url.pathExtension)?.conforms(to: .movie) == true {
            let player = AVPlayer(url: url)
            let screen = AVPlayerViewController()
            screen.player = player
            show(screen, in: body)
            self.player = player
        } else {
            let preview = QLPreviewController()
            preview.dataSource = self
            show(preview, in: body)
        }

        let pull = UIPanGestureRecognizer(target: self, action: #selector(pulled))
        pull.delegate = self
        page.addGestureRecognizer(pull)
    }

    private func show(_ child: UIViewController, in body: UIView) {
        addChild(child)
        child.view.frame = body.bounds
        child.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        body.addSubview(child.view)
        child.didMove(toParent: self)
    }

    public override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if isBeingPresented { player?.play() }
    }

    public override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        if isBeingDismissed { player?.pause() }
    }

    private func makeBar() -> UIView {
        let title = AmuxLabel(url.lastPathComponent, role: .bodyEmphasis, ink: design.ink, lines: 1, design: design)
        title.lineBreakMode = .byTruncatingMiddle
        title.accessibilityIdentifier = "attachment.name"
        title.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let share = barButton(.share, label: String(localized: "Share"), id: "attachment.share") { [weak self] in
            self?.share($0)
        }
        let close = barButton(.x, label: String(localized: "Close"), id: "attachment.close") { [weak self] _ in
            self?.dismiss(animated: !AmuxEnvironment.current.motionDisabled) { self?.closed() }
        }
        let row = HStackView(
            spacing: design.metrics.gutter / 2,
            alignment: .center,
            insets: UIEdgeInsets(top: 4, left: design.metrics.gutter, bottom: 4, right: 8),
            arrangedSubviews: [title, share, close]
        )
        return row
    }

    private func barButton(
        _ icon: AmuxIcon, label: String, id: String, action: @escaping @MainActor (UIView) -> Void
    ) -> UIButton {
        var look = UIButton.Configuration.plain()
        look.image = icon.uiImage(size: 22)
        look.baseForegroundColor = design.ink.uiColor
        let button = UIButton(configuration: look)
        button.addAction(UIAction { [weak button] _ in if let button { action(button) } }, for: .primaryActionTriggered)
        button.accessibilityLabel = label
        button.accessibilityIdentifier = id
        button.constrainSize(width: 44, height: 44)
        return button
    }

    private func share(_ from: UIView) {
        let sheet = UIActivityViewController(activityItems: [url], applicationActivities: nil)
        sheet.popoverPresentationController?.sourceView = from
        present(sheet, animated: true)
    }

    // MARK: The picture

    private func showPicture(_ picture: UIImage, in body: UIView) {
        zoom.frame = body.bounds
        zoom.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        zoom.delegate = self
        zoom.minimumZoomScale = 1
        zoom.maximumZoomScale = 4
        zoom.showsVerticalScrollIndicator = false
        zoom.showsHorizontalScrollIndicator = false
        zoom.contentInsetAdjustmentBehavior = .never
        pictureView.image = picture
        pictureView.contentMode = .scaleAspectFit
        pictureView.isAccessibilityElement = true
        pictureView.accessibilityLabel = url.lastPathComponent
        pictureView.accessibilityIdentifier = "attachment.picture"
        zoom.addSubview(pictureView)
        body.addSubview(zoom)
        let twice = UITapGestureRecognizer(target: self, action: #selector(doubleTapped))
        twice.numberOfTapsRequired = 2
        zoom.addGestureRecognizer(twice)
    }

    public func viewForZooming(in scrollView: UIScrollView) -> UIView? { pictureView }

    @objc private func doubleTapped(_ tap: UITapGestureRecognizer) {
        if zoom.zoomScale > 1 {
            zoom.setZoomScale(1, animated: true)
        } else {
            let at = tap.location(in: pictureView)
            let side = CGSize(width: zoom.bounds.width / 2.5, height: zoom.bounds.height / 2.5)
            zoom.zoom(to: CGRect(x: at.x - side.width / 2, y: at.y - side.height / 2,
                                 width: side.width, height: side.height), animated: true)
        }
    }

    // MARK: Pulling the page away

    @objc private func pulled(_ pull: UIPanGestureRecognizer) {
        let down = max(0, pull.translation(in: view).y)
        switch pull.state {
        case .changed:
            page.transform = CGAffineTransform(translationX: 0, y: down)
            page.alpha = 1 - min(0.5, down / (view.bounds.height * 1.5))
        case .ended where down > 120 || pull.velocity(in: view).y > 900:
            UIView.animate(withDuration: 0.2, delay: 0, options: .curveEaseIn) {
                self.page.transform = CGAffineTransform(translationX: 0, y: self.view.bounds.height)
            } completion: { _ in
                self.dismiss(animated: false) { self.closed() }
            }
        default:
            UIView.animate(withDuration: 0.3, delay: 0, usingSpringWithDamping: 0.85, initialSpringVelocity: 0) {
                self.page.transform = .identity
                self.page.alpha = 1
            }
        }
    }

    public func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
        guard let pull = gesture as? UIPanGestureRecognizer else { return true }
        let velocity = pull.velocity(in: view)
        return velocity.y > abs(velocity.x) && zoom.zoomScale <= zoom.minimumZoomScale
    }

    public func gestureRecognizer(
        _ gesture: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer
    ) -> Bool {
        other === zoom.panGestureRecognizer
    }

    // MARK: QLPreviewControllerDataSource

    public func numberOfPreviewItems(in controller: QLPreviewController) -> Int { 1 }

    public func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> any QLPreviewItem {
        url as NSURL
    }
}

private final class PictureZoom: UIScrollView {
    let picture = UIImageView()

    override func layoutSubviews() {
        super.layoutSubviews()
        guard zoomScale == minimumZoomScale, picture.frame.size != bounds.size else { return }
        picture.frame = CGRect(origin: .zero, size: bounds.size)
        contentSize = bounds.size
    }
}
