import AmuxAppCore
import AmuxBridge
import AmuxFeatures
import AmuxPhone
import UIKit

/// Does what the person did on a page the core's toolkit drew.
private final class DrawnPageHost: PageHost, @unchecked Sendable {
    private weak let phone: Phone?
    private weak let screen: (any DrawnChatHost)?

    init(_ phone: Phone, _ screen: any DrawnChatHost) {
        self.phone = phone
        self.screen = screen
    }

    func does(intent: PhoneIntent) {
        MainActor.assumeIsolated { phone?.send(intent) }
    }

    func opens(url: String) {
        MainActor.assumeIsolated {
            if let url = URL(string: url) { UIApplication.shared.open(url) }
        }
    }

    func picks(photos: Bool) {
        MainActor.assumeIsolated { screen?.pick(photos: photos) }
    }

    func writesIn(fields: [DrawnField]) {}

    func finishesWriting() {
        MainActor.assumeIsolated { screen?.finishWriting() }
    }

    func leavesField() {
        MainActor.assumeIsolated { screen?.leaveField() }
    }
}

extension Phone {
    /// A chat's page drawn by the core's own toolkit.
    func drawnChat(_ chat: ChatId, _ screen: any DrawnChatHost) -> DrawnChat? {
        guard let page = app.chatPage(chat: chat, host: DrawnPageHost(self, screen)),
              let pointer = UnsafeRawPointer(bitPattern: UInt(page.view()))
        else { return nil }
        // The closures hold the page, and it holds its view.
        return DrawnChat(
            view: Unmanaged<UIScrollView>.fromOpaque(pointer).takeUnretainedValue(),
            hasField: { page.hasField(view: UInt64(UInt(bitPattern: Unmanaged.passUnretained($0).toOpaque()))) },
            fieldTall: { page.fieldTall(height: Double($0)) },
            fieldHasKeyboard: { page.fieldHasKeyboard(has: $0) })
    }
}
