import AmuxAppCore
import AmuxBridge
import AmuxFeatures
import AmuxPhone
import AmuxWords
import UIKit

/// How large two fingers last left code.
private let codeSizeKey = "codeTextSize"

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
        MainActor.assumeIsolated { screen?.pick(photos: photos, for: field) }
    }

    func attaches(field: FieldId) {
        MainActor.assumeIsolated { screen?.attach(to: field) }
    }

    func bar(bar: AmuxBridge.DrawnBar) {
        MainActor.assumeIsolated { screen?.show(.init(bar)) }
    }

    func writesIn(fields: [DrawnField]) {
        MainActor.assumeIsolated {
            screen?.writes(in: fields.map {
                DrawnPageField(
                    number: $0.number, field: $0.field, given: $0.given, hint: $0.hint, called: $0.called,
                    secret: $0.secret, hidesKeys: $0.hidesKeys, numeric: $0.numberWanted)
            })
        }
    }

    func clears(field: FieldId) {
        MainActor.assumeIsolated { screen?.clear(field) }
    }

    func finishesWriting() {
        MainActor.assumeIsolated { screen?.finishWriting() }
    }

    func reports() {
        MainActor.assumeIsolated { screen?.beginReport() }
    }

    func leavesField() {
        MainActor.assumeIsolated { screen?.leaveField() }
    }

    func turnsWeb(forward: Bool) {
        MainActor.assumeIsolated { screen?.turnWeb(forward: forward) }
    }

    func pastes() {
        MainActor.assumeIsolated { screen?.paste() }
    }

    func hears(news: HostNews) {
        MainActor.assumeIsolated { phone?.host(news) }
    }
}

extension Phone {
    /// A page drawn by the core's own toolkit.
    func drawnPage(_ place: PhonePlace, _ screen: any DrawnPageHost) -> AmuxFeatures.DrawnPage? {
        guard let page = app.page(place: place, host: DrawnPageAround(self, screen)),
              let pointer = UnsafeRawPointer(bitPattern: UInt(page.view()))
        else { return nil }
        if let size = UserDefaults.standard.object(forKey: codeSizeKey) as? Double { page.codeIs(size: Float(size)) }
        // The closures hold the page, and it holds its view.
        return AmuxFeatures.DrawnPage(
            view: Unmanaged<UIScrollView>.fromOpaque(pointer).takeUnretainedValue(),
            froze: { page.froze(picture: $0) },
            onScreen: { page.onScreen(on: $0) },
            fieldPlace: { number in
                UnsafeRawPointer(bitPattern: UInt(page.fieldPlace(number: number)))
                    .map { Unmanaged<UIView>.fromOpaque($0).takeUnretainedValue() }
            },
            fieldGone: { page.fieldGone(number: $0) },
            overviewPlace: {
                UnsafeRawPointer(bitPattern: UInt(page.overviewPlace()))
                    .map { Unmanaged<UIView>.fromOpaque($0).takeUnretainedValue() }
            },
            messageBox: {
                page.messageBox().map { CGRect(x: $0.x, y: $0.y, width: $0.width, height: $0.height) }
            },
            attachClosed: { page.attachClosed() },
            barTried: { page.barTried(offset: $0.map(Double.init)) },
            underBar: { bar in
                page.underBar(bar: bar.map {
                    AmuxBridge.FoldingBar(foot: Double($0.foot), title: Double($0.title), above: Double($0.above))
                })
            },
            hosts: {
                switch page.hosts() {
                case .keys(let number, let chat, let view)?: .keys(number: number, chat: chat, view: view)
                case .web(let number, let chat, let id)?: .web(number: number, chat: chat, page: id)
                case nil: nil
                }
            },
            webStands: {
                page.webStands(now: .init(
                    title: $0.title, back: $0.back, forward: $0.forward, loading: $0.loading.map(Float.init)))
            },
            attached: { page.attached(on: $0) },
            pinched: page.takesPinch() ? { scale, lifted in
                let size = page.pinched(scale: Float(scale), lifted: lifted)
                if lifted { UserDefaults.standard.set(Double(size), forKey: codeSizeKey) }
            } : nil,
            fieldTall: { page.fieldTall(number: $0, height: Double($1)) },
            fieldHasKeyboard: { page.fieldHasKeyboard(number: $0, has: $1) })
    }

    /// The sheet the core's toolkit has something to be in, if there is one.
    func drawnSheet() -> DrawnSheetNow? {
        app.sheet().map { DrawnSheetNow(id: $0.id, shuts: $0.shuts, tall: $0.tall) }
    }
}

private extension AmuxFeatures.DrawnBar {
    init(_ bar: AmuxBridge.DrawnBar) {
        self.init(
            title: bar.title, under: bar.under, path: bar.path, changed: bar.changed.map(DrawnChange.init), large: bar.large,
            searches: bar.searches,
            pulls: bar.pulls.map { pull in .init(act: { pull.act.act() }, going: pull.going) },
            opens: bar.opens.map { act in { act.act() } },
            start: bar.start.map(DrawnBarButton.init), end: bar.end.map(DrawnBarButton.init),
            parent: bar.parent.map { it in .init(said: it.said, waits: it.waits, act: it.act.map { act in { act.act() } }) })
    }
}

private extension DrawnChange {
    init(_ of: BarChanged) { self.init(added: of.added, removed: of.removed) }
}

private extension DrawnBarButton {
    init(_ button: BarButton) {
        self.init(
            shows: .init(button.shows), name: button.name, act: button.act.map { act in { act.act() } },
            choices: button.choices.map { $0.map(DrawnBarChoice.init) })
    }
}

private extension DrawnBarChoice {
    init(_ choice: BarChoice) {
        self.init(
            shows: .init(choice.shows), name: choice.name, more: choice.more, ticked: choice.ticked,
            warns: choice.warns, pastes: choice.pastes, act: choice.act.map { act in { act.act() } })
    }
}

private extension DrawnBarShows {
    init(_ shows: BarShows) {
        self = switch shows {
        // Both sides are made from the same names.
        case .icon(let name): .icon(AmuxIcon(rawValue: name) ?? .circleHelp)
        case .account(let name, let picture, let signedIn):
            .account(name: name, picture: URL(string: picture), signedIn: signedIn)
        case .changed(let of): .changed(DrawnChange(of))
        }
    }
}
