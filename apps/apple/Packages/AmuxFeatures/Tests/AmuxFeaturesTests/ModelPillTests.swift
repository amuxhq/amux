import AmuxCore
import AmuxDesign
import UIKit
import XCTest
@testable import AmuxFeatures

/// The composer's model chip, which shortens its words only for want of room.
@MainActor
final class ModelPillTests: XCTestCase {
    private func render(_ name: String, width: CGFloat) throws -> Data {
        let container = UIView(frame: CGRect(x: 0, y: 0, width: width, height: 44))
        container.backgroundColor = .white
        let pill = ModelPillView(
            provider: ProviderLabel(provider: "codex", name: "Codex"),
            name: name,
            detail: "Medium",
            unusual: [],
            warns: false
        )
        container.addSubview(pill)
        NSLayoutConstraint.activate([
            pill.leadingAnchor.constraint(equalTo: container.leadingAnchor),
            pill.centerYAnchor.constraint(equalTo: container.centerYAnchor),
            pill.trailingAnchor.constraint(lessThanOrEqualTo: container.trailingAnchor),
        ])
        container.setNeedsLayout()
        container.layoutIfNeeded()
        let format = UIGraphicsImageRendererFormat()
        format.scale = 3
        let image = UIGraphicsImageRenderer(bounds: container.bounds, format: format).image { _ in
            container.drawHierarchy(in: container.bounds, afterScreenUpdates: true)
        }
        return try XCTUnwrap(image.pngData())
    }

    /// Text comes in thirds of a point, and a name whose width fits in 300 pt
    /// must keep its effort detail rather than dropping it.
    func testTheEffortIsDrawnWhereverThereIsRoomForIt() throws {
        for name in ["gpt-5.5", "gpt-fake", "gpt-5.5-codex", "Opus 5.5", "Sonnet 5.5", "Haiku", "a", "ab", "abc"] {
            let pill = ModelPillView(
                provider: ProviderLabel(provider: "codex", name: "Codex"),
                name: name,
                detail: "Medium",
                unusual: [],
                warns: false
            )
            let host = UIView(frame: CGRect(x: 0, y: 0, width: 300, height: 44))
            host.addSubview(pill)
            NSLayoutConstraint.activate([
                pill.leadingAnchor.constraint(equalTo: host.leadingAnchor),
                pill.centerYAnchor.constraint(equalTo: host.centerYAnchor),
                pill.trailingAnchor.constraint(lessThanOrEqualTo: host.trailingAnchor),
            ])
            host.layoutIfNeeded()
            let labels = Self.labels(in: pill)
            let combined = labels.compactMap(\.text).joined(separator: " ")
            XCTAssertTrue(combined.contains("Medium"), "\(name) lost its effort: \(combined)")
            XCTAssertFalse(try render(name, width: 300).isEmpty)
        }
    }

    private static func labels(in view: UIView) -> [UILabel] {
        var found: [UILabel] = []
        if let label = view as? UILabel, !label.isHidden { found.append(label) }
        for child in view.subviews { found.append(contentsOf: labels(in: child)) }
        return found
    }
}
