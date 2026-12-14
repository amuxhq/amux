import Foundation

/// The size code is set at, one for everything in the monospaced face: a
/// file, a review and a terminal. It fits the person's eyes and screen, not
/// what is shown, so it is kept once for the device.
public enum CodeSize {
    public enum Step: Sendable { case larger, smaller, reset }

    public static let key = "codeTextSize"

    #if os(macOS)
        /// Read as the chat beside it is, so its lowercase stands just under
        /// the prose's.
        public static let usual: Double = 14
    #else
        public static let usual: Double = 13
    #endif

    public static let range: ClosedRange<Double> = 8...28

    public static func stepped(_ size: Double, _ step: Step) -> Double {
        switch step {
        case .larger: clamped((size + 1).rounded(.down))
        case .smaller: clamped((size - 1).rounded(.up))
        case .reset: usual
        }
    }

    public static func clamped(_ size: Double) -> Double {
        min(range.upperBound, max(range.lowerBound, size))
    }

    /// The size now, for what is drawn outside SwiftUI.
    public static var current: Double {
        let kept = UserDefaults.standard.double(forKey: key)
        return kept == 0 ? usual : clamped(kept)
    }
}
