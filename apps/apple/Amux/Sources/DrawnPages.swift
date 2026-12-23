import AmuxAppCore
import AmuxBridge
import AmuxFeatures
import AmuxPhone
import UIKit

/// Does what the person did on a page the core's toolkit drew.
private final class DrawnPageHost: PageHost, @unchecked Sendable {
    private weak let phone: Phone?

    init(_ phone: Phone) { self.phone = phone }

    func does(intent: PhoneIntent) {
        MainActor.assumeIsolated { phone?.send(intent) }
    }
}

extension Phone {
    /// A chat's page drawn by the core's own toolkit.
    func drawnChat(_ chat: ChatId) -> DrawnChat? {
        guard let page = app.chatPage(chat: chat, host: DrawnPageHost(self)),
              let pointer = UnsafeRawPointer(bitPattern: UInt(page.view()))
        else { return nil }
        // The closures hold the page, and it holds its view.
        return DrawnChat(
            view: Unmanaged<UIView>.fromOpaque(pointer).takeUnretainedValue(),
            standAtFoot: { page.standAtFoot(view: UInt64(UInt(bitPattern: Unmanaged.passUnretained($0).toOpaque()))) },
            footTall: { page.footTall(height: Double($0)) })
    }
}
