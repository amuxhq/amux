import Foundation
import XCTest

/// What a wait that ran out throws: `throw NeverSaw("the chat")`.
///
/// Recorded as it is made, as well as thrown, so the failure says what it
/// waited for even when XCTest reports another error in its place.
struct NeverSaw: LocalizedError {
    let what: String
    var errorDescription: String? { "never saw \(what)" }

    init(_ what: String, file: StaticString = #filePath, line: UInt = #line) {
        self.what = what
        XCTFail("never saw \(what)", file: file, line: line)
    }
}
