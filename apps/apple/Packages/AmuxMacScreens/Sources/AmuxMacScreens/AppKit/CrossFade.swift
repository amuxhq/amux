import AppKit
import QuartzCore

extension NSView {
    /// Fades what the view shows now into what it is about to show, which
    /// the caller then sets at once. Nothing fades off screen or with
    /// Reduce Motion on.
    func crossFade(_ duration: TimeInterval = 0.25) {
        guard window != nil, !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else { return }
        wantsLayer = true
        let fade = CATransition()
        fade.type = .fade
        fade.duration = duration
        fade.timingFunction = CAMediaTimingFunction(name: .easeOut)
        layer?.add(fade, forKey: "amux.crossFade")
    }
}
