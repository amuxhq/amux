import AVKit
import AmuxDesign
import AmuxWords
import ImageIO
import QuickLook
import SwiftUI
import UIKit
import UniformTypeIdentifiers

extension View {
    /// Shows a file over the whole screen, put away by its close button or
    /// by pulling it down.
    ///
    /// The system's preview cannot be pulled down: it draws the file in
    /// another process, which takes every drag on the file before this app
    /// sees it, and its own swipe down never fires for a picture. On a sheet,
    /// the preview took the sheet's swipe too, so the picture slid around
    /// inside it. So a picture is drawn here, zoomable, and pulled down
    /// anywhere while it is not zoomed in, and a video plays in the system's
    /// player, where the preview embedded in a page of ours stays blank; any
    /// other file keeps the system's preview under a bar of ours, which
    /// takes the pull.
    public func attachmentPreview(_ url: Binding<URL?>) -> some View {
        background(AttachmentPresenter(url: url))
    }
}

/// Presents and dismisses the viewer as `url` comes and goes, from a
/// controller of its own behind the view that holds the binding.
private struct AttachmentPresenter: UIViewControllerRepresentable {
    @Binding var url: URL?
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize

    func makeUIViewController(context: Context) -> UIViewController {
        let host = UIViewController()
        host.view.isUserInteractionEnabled = false
        return host
    }

    private static func topmostPresenter(from host: UIViewController) -> UIViewController {
        var top = host.view.window?.rootViewController ?? host
        while let presented = top.presentedViewController,
            !(presented is AttachmentViewer),
            !presented.isBeingDismissed
        {
            top = presented
        }
        return top
    }

    func updateUIViewController(_ host: UIViewController, context: Context) {
        let presenter = Self.topmostPresenter(from: host)
        let shown = presenter.presentedViewController as? AttachmentViewer
        switch (url, shown) {
        case (let url?, nil):
            guard presenter.presentedViewController == nil else {
                let binding = $url
                DispatchQueue.main.async { binding.wrappedValue = nil }
                return
            }
            let viewer = AttachmentViewer(url: url, design: design, size: dynamicTypeSize)
            viewer.closed = { [binding = $url] in binding.wrappedValue = nil }
            presenter.present(viewer, animated: true)
        case (let url?, let viewer?) where url != viewer.url:
            let next = AttachmentViewer(url: url, design: design, size: dynamicTypeSize)
            next.closed = { [binding = $url] in binding.wrappedValue = nil }
            viewer.dismiss(animated: false) {
                presenter.present(next, animated: false)
            }
        case (nil, let viewer?) where !viewer.isBeingDismissed:
            viewer.dismiss(animated: true)
        default:
            break
        }
    }

    /// The view that held the binding went, so nothing can put the viewer
    /// away any more: it goes with it.
    static func dismantleUIViewController(_ host: UIViewController, coordinator: ()) {
        if let viewer = topmostPresenter(from: host).presentedViewController as? AttachmentViewer {
            viewer.dismiss(animated: false)
        }
    }
}

/// One file over the whole screen: its name, share and close on a bar, and
/// below it the picture, the video playing, or the system's preview of
/// anything else.
private final class AttachmentViewer: UIViewController, UIGestureRecognizerDelegate, UIScrollViewDelegate,
    QLPreviewControllerDataSource
{
    let url: URL
    var closed: () -> Void = {}
    private let design: Design
    private let size: DynamicTypeSize
    private let page = UIView()
    private let picture: UIImage?
    private let zoom = PictureZoom()
    private var player: AVPlayer?
    private var pictureView: UIImageView { zoom.picture }

    init(url: URL, design: Design, size: DynamicTypeSize) {
        self.url = url
        self.design = design
        self.size = size
        picture = Self.still(at: url)
        super.init(nibName: nil, bundle: nil)
        // Over the screen rather than full screen, so the chat shows through
        // as the page is pulled away.
        modalPresentationStyle = .overFullScreen
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    /// The file as one picture, at most 4096 pixels on its longer side: sharp
    /// zoomed in, without holding a large photo at its full size. None
    /// for an animated picture, which the system's preview plays, or for a
    /// file that is not a picture.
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

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .clear
        page.backgroundColor = design.ground.uiColor
        page.frame = view.bounds
        page.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(page)

        let bar = makeBar()
        let rule = UIView()
        rule.backgroundColor = design.hairline.uiColor
        let body = UIView()
        for part in [bar, rule, body] {
            part.translatesAutoresizingMaskIntoConstraints = false
            page.addSubview(part)
        }
        NSLayoutConstraint.activate([
            bar.topAnchor.constraint(equalTo: page.safeAreaLayoutGuide.topAnchor),
            bar.leadingAnchor.constraint(equalTo: page.leadingAnchor),
            bar.trailingAnchor.constraint(equalTo: page.trailingAnchor),
            rule.topAnchor.constraint(equalTo: bar.bottomAnchor),
            rule.leadingAnchor.constraint(equalTo: page.leadingAnchor),
            rule.trailingAnchor.constraint(equalTo: page.trailingAnchor),
            rule.heightAnchor.constraint(equalToConstant: design.metrics.hairline),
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

    // The play button on the video's picture was the ask to play it.
    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if isBeingPresented { player?.play() }
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        if isBeingDismissed { player?.pause() }
    }

    private func makeBar() -> UIView {
        let title = UILabel()
        title.text = url.lastPathComponent
        title.font = design.uiFont(.bodyEmphasis, at: size)
        title.textColor = design.ink.uiColor
        title.lineBreakMode = .byTruncatingMiddle
        title.accessibilityIdentifier = "attachment.name"
        title.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let share = barButton(.share, label: String(localized: "Share"), id: "attachment.share") { [weak self] in
            self?.share($0)
        }
        let close = barButton(.x, label: String(localized: "Close"), id: "attachment.close") { [weak self] _ in
            self?.dismiss(animated: true) { self?.closed() }
        }
        let row = UIStackView(arrangedSubviews: [title, share, close])
        row.alignment = .center
        row.spacing = design.metrics.gutter / 2
        row.isLayoutMarginsRelativeArrangement = true
        row.directionalLayoutMargins = .init(top: 4, leading: design.metrics.gutter, bottom: 4, trailing: 8)
        return row
    }

    private func barButton(_ icon: AmuxIcon, label: String, id: String, action: @escaping (UIView) -> Void)
        -> UIButton
    {
        var look = UIButton.Configuration.plain()
        look.image = icon.uiImage(size: 22)
        look.baseForegroundColor = design.ink.uiColor
        let button = UIButton(configuration: look)
        button.addAction(UIAction { [weak button] _ in if let button { action(button) } }, for: .primaryActionTriggered)
        button.accessibilityLabel = label
        button.accessibilityIdentifier = id
        button.widthAnchor.constraint(equalToConstant: 44).isActive = true
        button.heightAnchor.constraint(equalToConstant: 44).isActive = true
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

    func viewForZooming(in scrollView: UIScrollView) -> UIView? { pictureView }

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

    /// The page follows the finger down and the chat shows through behind
    /// it; let go far or fast enough and it leaves, otherwise it springs back.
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

    /// A pull starts only downward, and not while the picture is zoomed in:
    /// then the drag is the picture's to pan.
    func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
        guard let pull = gesture as? UIPanGestureRecognizer else { return true }
        let velocity = pull.velocity(in: view)
        return velocity.y > abs(velocity.x) && zoom.zoomScale <= zoom.minimumZoomScale
    }

    /// The picture's own pan waits for the pull to fail, so a pull moves the
    /// page rather than the picture on it.
    func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer)
        -> Bool
    {
        other === zoom.panGestureRecognizer
    }

    // MARK: Anything else

    func numberOfPreviewItems(in controller: QLPreviewController) -> Int { 1 }

    func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> any QLPreviewItem {
        url as NSURL
    }
}

/// A picture fitted to the scroll view at rest, so zooming starts from the
/// whole picture on screen.
private final class PictureZoom: UIScrollView {
    let picture = UIImageView()

    override func layoutSubviews() {
        super.layoutSubviews()
        guard zoomScale == minimumZoomScale, picture.frame.size != bounds.size else { return }
        picture.frame = CGRect(origin: .zero, size: bounds.size)
        contentSize = bounds.size
    }
}
