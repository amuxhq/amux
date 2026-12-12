import AmuxCore
import AmuxDesign
import SwiftUI
import XCTest
@testable import AmuxFeatures

/// The composer's model chip, which shortens its words only for want of
/// room.
@MainActor
final class ModelPillTests: XCTestCase {
    private struct Row: View {
        let name: String
        /// Drawn at its full width whatever the row offers it.
        let whole: Bool

        var body: some View {
            HStack(spacing: 10) {
                if whole { pill.fixedSize() } else { pill.layoutPriority(1) }
                Spacer(minLength: 0)
            }
            .frame(width: 300)
        }

        private var pill: some View {
            Button {} label: {
                ModelPill(
                    provider: ProviderLabel(provider: "codex", name: "Codex"), name: name, detail: "Medium",
                    unusual: [], warns: false)
            }
            .buttonStyle(.amuxControl)
        }
    }

    private func picture(_ name: String, whole: Bool) throws -> Data {
        let renderer = ImageRenderer(content: Row(name: name, whole: whole))
        renderer.scale = 3
        return try XCTUnwrap(renderer.uiImage?.pngData())
    }

    /// Text comes in thirds of a point, and a name whose width the row's
    /// sums round down must not read as one there is no room for.
    func testTheEffortIsDrawnWhereverThereIsRoomForIt() throws {
        for name in ["gpt-5.5", "gpt-fake", "gpt-5.5-codex", "Opus 5.5", "Sonnet 5.5", "Haiku", "a", "ab", "abc"] {
            XCTAssertEqual(
                try picture(name, whole: false), try picture(name, whole: true), "\(name) lost its effort")
        }
    }
}
