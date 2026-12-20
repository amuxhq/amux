import ObjectiveC
import UIKit

/// Non-VoiceOver screen/status marker attached to a `UIView` so `VisibleTree`
/// and journey goldens can read container state (such as `"chat"`, `"browser"`,
/// `"folder"`, `"review"`) without setting `isAccessibilityElement = true` on
/// container views.
public struct AmuxReport: Equatable, Sendable {
    public let identifier: String
    public let label: String?
    public let value: String?
    public let enabled: Bool

    public init(
        identifier: String,
        label: String? = nil,
        value: String? = nil,
        enabled: Bool = true
    ) {
        self.identifier = identifier
        self.label = label
        self.value = value
        self.enabled = enabled
    }
}

private nonisolated(unsafe) var amuxReportKey: UInt8 = 0

private final class AmuxReportBox: NSObject {
    private let resolve: @MainActor () -> AmuxReport

    init(_ report: AmuxReport) {
        self.resolve = { report }
    }

    init(lazy resolve: @escaping @MainActor () -> AmuxReport) {
        self.resolve = resolve
    }

    @MainActor
    var report: AmuxReport { resolve() }
}

public extension UIView {
    var amuxReport: AmuxReport? {
        get {
            (objc_getAssociatedObject(self, &amuxReportKey) as? AmuxReportBox)?.report
        }
        set {
            if let newValue {
                objc_setAssociatedObject(
                    self, &amuxReportKey, AmuxReportBox(newValue), .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
            } else {
                objc_setAssociatedObject(self, &amuxReportKey, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
            }
        }
    }

    func setAmuxReport(
        _ identifier: String,
        label: String? = nil,
        value: String? = nil,
        enabled: Bool = true
    ) {
        amuxReport = AmuxReport(
            identifier: identifier, label: label, value: value, enabled: enabled)
    }

    /// Defers formatting `label` until `amuxReport` is actually read (for
    /// example by `VisibleTree` in UI tests), avoiding string allocations on
    /// hot streaming paths.
    func setLazyAmuxReport(
        _ identifier: String,
        value: String? = nil,
        enabled: Bool = true,
        label: @escaping @MainActor () -> String?
    ) {
        let box = AmuxReportBox {
            AmuxReport(identifier: identifier, label: label(), value: value, enabled: enabled)
        }
        objc_setAssociatedObject(self, &amuxReportKey, box, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
}

public extension Appearance {
    var uiInterfaceStyle: UIUserInterfaceStyle {
        switch self {
        case .light: .light
        case .dark: .dark
        }
    }
}
