import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The New Agent page in the middle of the window.
public struct NewAgentPart: View {
    let mirror: DeskMirror
    let active: Bool
    @State private var kept: NewAgentView?

    public init(mirror: DeskMirror, active: Bool = true) {
        self.mirror = mirror
        self.active = active
    }

    public var body: some View {
        let pages = mirror.shared.pages
        let live = active ? pages.newAgent : nil
        let page = live ?? kept
        Group {
            if let page {
                NewAgentPage(page: page, pages: pages, active: active)
            } else {
                Color.clear
            }
        }
        .onChange(of: live, initial: true) { _, now in
            if let now { kept = now }
        }
    }
}
