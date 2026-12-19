import Foundation
import UIKit
import XCTest
@testable import AmuxDesign

/// The whole design, rendered as text and pinned.
final class TokenTableTests: XCTestCase {
    private static let knownTextStyles: [UIFont.TextStyle] = [
        .largeTitle, .title1, .title2, .title3, .headline, .subheadline,
        .body, .callout, .footnote, .caption1, .caption2,
    ]

    func testTheResolvedTokenTableIsUnchanged() throws {
        let expected = try XCTUnwrap(
            Bundle.module.url(forResource: "TokenTable", withExtension: "txt"),
            "TokenTable.txt is missing from the test bundle")
        let table = Self.table(Design.app)
        if table != (try String(contentsOf: expected, encoding: .utf8)) {
            if Self.updateRequested {
                Self.write(table)
                XCTFail(
                    "The design's token table changed and \(Self.variable) rewrote the "
                    + "baseline. Review the diff and commit it. The new table:\n\n\(table)")
            } else {
                XCTFail(
                    "The design's token table changed. If that was the point, look at the "
                    + "new table below and re-run with \(Self.variable)=1 to write it into "
                    + "TokenTable.txt. The new table:\n\n\(table)")
            }
        }
    }

    func testEveryTypeRoleScalesWithTheReadersContentSize() {
        for role in Design.Role.allCases {
            let spec = Design.app.spec(role)
            XCTAssertFalse(spec.family.isEmpty, "\(role) has no face")
            XCTAssertGreaterThan(spec.size, 0, "\(role) has no size")
            XCTAssertTrue(Self.knownTextStyles.contains(spec.relativeTo))
        }
    }

    func testBothAppearancesResolveEveryColourToken() {
        for (name, ramp) in Design.app.colours {
            XCTAssertEqual(ramp.hex(.light), ramp.light, "\(name) light")
            XCTAssertEqual(ramp.hex(.dark), ramp.dark, "\(name) dark")
        }
    }

    // MARK: - The table

    static func table(_ design: Design) -> String {
        var lines = [
            "design \(design.name)",
            "separation \(design.surfaces.separation.rawValue) graduated \(design.surfaces.graduated)",
            "",
            "colour           light    dark",
        ]
        for (name, ramp) in design.colours {
            lines.append("\(pad(name, 16))#\(hex(ramp.light))  #\(hex(ramp.dark))")
        }
        let metrics = design.metrics
        lines += [
            "",
            "metric           value",
            "\(pad("cardRadius", 16))\(number(metrics.cardRadius))",
            "\(pad("controlRadius", 16))\(number(metrics.controlRadius))",
            "\(pad("floatRadius", 16))\(number(metrics.floatRadius))",
            "\(pad("rowPadding", 16))\(number(metrics.rowPadding))",
            "\(pad("gutter", 16))\(number(metrics.gutter))",
            "\(pad("feedGap", 16))\(number(metrics.feedGap))",
            "\(pad("hairline", 16))\(number(metrics.hairline))",
            "\(pad("glassWash", 16))\(number(Glass.wash))",
            "",
            "role             face                size  weight    scales with",
        ]
        for role in Design.Role.allCases {
            let spec = design.spec(role)
            lines.append(
                pad(role.rawValue, 16)
                + pad(spec.family, 20)
                + pad(number(spec.size), 6)
                + pad(weight(spec.weight), 10)
                + textStyleName(spec.relativeTo)
                + (spec.tracking == 0 ? "" : "  tracking \(number(spec.tracking))"))
        }
        return lines.joined(separator: "\n") + "\n"
    }

    private static func pad(_ text: String, _ width: Int) -> String {
        text.count >= width ? text + " " : text + String(repeating: " ", count: width - text.count)
    }

    private static func hex(_ value: UInt32) -> String {
        String(format: "%06X", value)
    }

    private static func number(_ value: some BinaryFloatingPoint) -> String {
        let double = Double(value)
        return double == double.rounded()
            ? String(Int(double))
            : String(format: "%g", double)
    }

    private static func weight(_ weight: UIFont.Weight) -> String {
        switch weight {
        case .ultraLight: "ultraLight"
        case .thin: "thin"
        case .light: "light"
        case .regular: "regular"
        case .medium: "medium"
        case .semibold: "semibold"
        case .bold: "bold"
        case .heavy: "heavy"
        case .black: "black"
        default: "unknown"
        }
    }

    private static func textStyleName(_ style: UIFont.TextStyle) -> String {
        switch style {
        case .largeTitle: "largeTitle"
        case .title1: "title"
        case .title2: "title2"
        case .title3: "title3"
        case .headline: "headline"
        case .subheadline: "subheadline"
        case .body: "body"
        case .callout: "callout"
        case .footnote: "footnote"
        case .caption1: "caption"
        case .caption2: "caption2"
        default: style.rawValue
        }
    }

    static let variable = "AMUX_UPDATE_TOKEN_TABLE"

    private static var updateRequested: Bool {
        ProcessInfo.processInfo.environment[variable] == "1"
    }

    private static func write(_ table: String) {
        let destination = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .appendingPathComponent("TokenTable.txt")
        try? table.write(to: destination, atomically: true, encoding: .utf8)
    }
}
