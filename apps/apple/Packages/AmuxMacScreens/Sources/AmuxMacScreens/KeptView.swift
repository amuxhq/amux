import AppKit
import SwiftUI

/// An AppKit view that outlives the pane it shows in: the tool window draws
/// one tab of one chat at a time, and a tab come back to shows the same
/// view, laid out and scrolled as it was left.
struct KeptView<Kept: NSView>: NSViewRepresentable {
    let view: Kept
    /// Brings the view up to date with what it draws.
    let update: @MainActor (Kept) -> Void

    func makeNSView(context: Context) -> KeptStage { KeptStage() }

    func updateNSView(_ stage: KeptStage, context: Context) {
        update(view)
        stage.kept = view
        guard view.superview !== stage else { return }
        for other in stage.subviews { other.removeFromSuperview() }
        stage.addSubview(view)
        stage.needsLayout = true
    }
}

final class KeptStage: NSView {
    fileprivate var kept: NSView?

    override func layout() {
        super.layout()
        // Never laid out at no size, which would lose its place.
        guard let kept, kept.superview === self, !bounds.isEmpty, kept.frame != bounds else { return }
        kept.frame = bounds
    }
}
