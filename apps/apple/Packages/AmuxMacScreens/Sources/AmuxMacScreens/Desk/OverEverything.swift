import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// What stands over the whole window wherever the person is: a crash to
/// say what becomes of, a report being written, a sign-in that went wrong.
public struct OverEverything: ViewModifier {
    let pages: Parts<Pages>

    public init(pages: Parts<Pages>) {
        self.pages = pages
    }

    public func body(content: Content) -> some View {
        content
    }
}
