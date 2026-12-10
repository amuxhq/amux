import AmuxWords
import QuickLook
import SwiftUI
import UIKit

extension View {
    /// Shows a file in the system's preview, on a sheet a swipe down puts
    /// away.
    ///
    /// SwiftUI's own Quick Look modifier covers the screen and only goes
    /// away by its Done button: the system lets a preview be swiped down
    /// only when it knows the view it grew from, which that modifier never
    /// says. On a sheet the swipe is the sheet's, and the preview keeps
    /// everything else of its own: zoom, share and markup.
    func attachmentPreview(_ url: Binding<URL?>) -> some View {
        sheet(isPresented: Binding(
            get: { url.wrappedValue != nil },
            set: { if !$0 { url.wrappedValue = nil } }
        )) {
            if let shown = url.wrappedValue {
                QuickLookSheet(url: shown, close: { url.wrappedValue = nil })
                    .ignoresSafeArea()
                    .presentationDragIndicator(.visible)
            }
        }
    }
}

/// The system's preview of one file, in a navigation bar of its own so it
/// keeps its title and its share button.
private struct QuickLookSheet: UIViewControllerRepresentable {
    let url: URL
    let close: () -> Void

    func makeCoordinator() -> Source { Source(url: url) }

    func makeUIViewController(context: Context) -> UINavigationController {
        let preview = QLPreviewController()
        preview.dataSource = context.coordinator
        let closing = UIBarButtonItem(
            image: AmuxIcon.x.uiImage(size: 22), primaryAction: UIAction { _ in close() })
        closing.accessibilityLabel = String(localized: "Close")
        preview.navigationItem.leftBarButtonItem = closing
        return UINavigationController(rootViewController: preview)
    }

    func updateUIViewController(_ navigation: UINavigationController, context: Context) {
        guard context.coordinator.url != url else { return }
        context.coordinator.url = url
        (navigation.viewControllers.first as? QLPreviewController)?.reloadData()
    }

    final class Source: NSObject, QLPreviewControllerDataSource {
        var url: URL

        init(url: URL) { self.url = url }

        func numberOfPreviewItems(in controller: QLPreviewController) -> Int { 1 }

        func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> any QLPreviewItem {
            url as NSURL
        }
    }
}
