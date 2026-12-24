import AmuxAppCore
import AmuxBridge
import AmuxFeatures
import AmuxPhone
import UIKit

/// Does what the person did on a page the core's toolkit drew.
private final class DrawnPageAround: PageHost, @unchecked Sendable {
    private weak let phone: Phone?
    private weak let screen: (any DrawnPageHost)?

    init(_ phone: Phone, _ screen: any DrawnPageHost) {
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

    func picks(photos: Bool, field: FieldId) {
        MainActor.assumeIsolated { screen?.pick(photos: photos) }
    }

    func writesIn(fields: [DrawnField]) {
        MainActor.assumeIsolated {
            screen?.writes(in: fields.map {
                DrawnPageField(
                    number: $0.number, field: $0.field, given: $0.given, hint: $0.hint,
                    secret: $0.secret, numeric: $0.numberWanted)
            })
        }
    }

    func clears(field: FieldId) {
        MainActor.assumeIsolated { screen?.clear(field) }
    }

    func searchEnded() {
        MainActor.assumeIsolated { screen?.endSearch() }
    }

    func finishesWriting() {
        MainActor.assumeIsolated { screen?.finishWriting() }
    }

    func leavesField() {
        MainActor.assumeIsolated { screen?.leaveField() }
    }
}

extension Phone {
    /// A page drawn by the core's own toolkit, where it draws that one.
    func drawnPage(_ place: DrawnPagePlace, _ screen: any DrawnPageHost) -> AmuxFeatures.DrawnPage? {
        let place: DrawnPlace = switch place {
        case .tab(let tab): .tab(tab)
        case .page(let page): .page(page)
        case .sheet: .sheet
        }
        guard let page = app.page(place: place, host: DrawnPageAround(self, screen)),
              let pointer = UnsafeRawPointer(bitPattern: UInt(page.view()))
        else { return nil }
        // The closures hold the page, and it holds its view.
        return AmuxFeatures.DrawnPage(
            view: Unmanaged<UIScrollView>.fromOpaque(pointer).takeUnretainedValue(),
            searches: { page.searches(on: $0) },
            hasField: { number, view in
                let view = UInt64(UInt(bitPattern: Unmanaged.passUnretained(view).toOpaque()))
                page.hasField(number: number, view: view)
            },
            fieldGone: { page.fieldGone(number: $0) },
            fieldTall: { page.fieldTall(number: $0, height: Double($1)) },
            fieldHasKeyboard: { page.fieldHasKeyboard(number: $0, has: $1) })
    }
}
