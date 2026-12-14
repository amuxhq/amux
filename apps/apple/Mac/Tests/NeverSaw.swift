import Foundation
import XCTest

/// What a wait that ran out throws: `throw NeverSaw("the chat")`.
///
/// Recorded as it is made, as well as thrown: XCTest reports what SwiftUI
/// throws as the stage closes ("InvalidTransition") in place of a test's own
/// error, and the failure would not say what it waited for.
struct NeverSaw: LocalizedError {
    let what: String
    var errorDescription: String? { "never saw \(what)" }

    init(_ what: String, file: StaticString = #filePath, line: UInt = #line) {
        self.what = what
        XCTFail("never saw \(what)", file: file, line: line)
    }
}
