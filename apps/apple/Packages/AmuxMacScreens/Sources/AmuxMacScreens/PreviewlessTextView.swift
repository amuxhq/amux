import AppKit
import Quartz

/// A text view that leaves the Quick Look panel to the views around it.
///
/// `NSTextView` asks to drive the panel itself, to preview its own text
/// attachments, and the panel takes its items from the first responder that
/// asks. Ours hold no attachments, so while one has focus (the composer,
/// nearly always) opening an attachment from the chat shows a panel with
/// "No items selected" instead of the file.
@MainActor
class PreviewlessTextView: NSTextView {
    override func acceptsPreviewPanelControl(_ panel: QLPreviewPanel!) -> Bool { false }
}
