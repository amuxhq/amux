import Foundation
import Observation
import UIKit

/// App-wide visual and accessibility environment observed natively by UIKit
/// views and controllers inside `updateProperties()`.
///
/// Holds `design`, `photographed`, `photographedAt`, `reducesMotion` and
/// `reducesTransparency`, so overrides
/// (from the driving door or unit tests) and system accessibility changes
/// invalidate mounted UIKit views automatically.
@MainActor
@Observable
public final class AmuxEnvironment {
    public static let current = AmuxEnvironment()

    public var design: Design = .app
    public var photographed: Bool = false
    public var photographedAt: Date? = nil
    public var reducesMotionOverride: Bool? = nil
    public var reducesTransparencyOverride: Bool? = nil
    public var codeSize: Double = UserDefaults.standard.double(forKey: "codeTextSize")

    private var systemReducesMotion: Bool
    private var systemReducesTransparency: Bool

    @ObservationIgnored private var observers: [NSObjectProtocol] = []

    public init() {
        self.systemReducesMotion = UIAccessibility.isReduceMotionEnabled
        self.systemReducesTransparency = UIAccessibility.isReduceTransparencyEnabled
        let center = NotificationCenter.default
        observers.append(
            center.addObserver(
                forName: UIAccessibility.reduceMotionStatusDidChangeNotification,
                object: nil,
                queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.systemReducesMotion = UIAccessibility.isReduceMotionEnabled
                }
            }
        )
        observers.append(
            center.addObserver(
                forName: UIAccessibility.reduceTransparencyStatusDidChangeNotification,
                object: nil,
                queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.systemReducesTransparency = UIAccessibility.isReduceTransparencyEnabled
                }
            }
        )
    }

    public var reducesMotion: Bool {
        reducesMotionOverride ?? systemReducesMotion
    }

    public var reducesTransparency: Bool {
        reducesTransparencyOverride ?? systemReducesTransparency
    }

    /// True when animations should complete immediately (either Reduce Motion
    /// is enabled or the screen is frozen for a deterministic photograph).
    public var motionDisabled: Bool {
        photographed || reducesMotion
    }
}

public extension Motion {
    static let standardDuration: TimeInterval = 0.28
    static let quickDuration: TimeInterval = 0.18

    /// Animates a state transition with the house spring curve, or applies it
    /// immediately when `AmuxEnvironment.current.motionDisabled` is true.
    @MainActor
    static func animateStandard(
        _ animations: @escaping () -> Void,
        completion: ((Bool) -> Void)? = nil
    ) {
        if AmuxEnvironment.current.motionDisabled {
            animations()
            completion?(true)
            return
        }
        UIView.animate(
            withDuration: standardDuration,
            delay: 0,
            usingSpringWithDamping: 0.92,
            initialSpringVelocity: 0,
            options: [.allowUserInteraction, .beginFromCurrentState],
            animations: animations,
            completion: completion
        )
    }

    /// Animates a quick follow-up movement (such as scrolling to a row), or
    /// applies it immediately when motion is disabled.
    @MainActor
    static func animateQuick(
        _ animations: @escaping () -> Void,
        completion: ((Bool) -> Void)? = nil
    ) {
        if AmuxEnvironment.current.motionDisabled {
            animations()
            completion?(true)
            return
        }
        UIView.animate(
            withDuration: quickDuration,
            delay: 0,
            options: [.curveEaseOut, .allowUserInteraction, .beginFromCurrentState],
            animations: animations,
            completion: completion
        )
    }
}
