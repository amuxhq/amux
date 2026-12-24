import AmuxAppCore
import AmuxMirror
import AmuxWords
import UIKit

/// The system's search in the bar over the list of agents, with what narrows
/// the list under its field.
@MainActor
final class AgentSearch: NSObject {
    private let item: UINavigationItem
    private let phone: PhoneDoing
    /// The bar it stands in has another height now.
    private let changed: () -> Void
    private var list: AgentListView?
    private var held: Given?
    /// What is put in the field here is not somebody writing.
    private var telling = false

    enum State { case aside, opening, open, closing }

    /// Where the field is: aside under the title or in the title's place. UIKit
    /// leaves the bar half as it was if its search is changed on the way.
    private(set) var state = State.aside

    private lazy var controller: UISearchController = {
        let made = UISearchController(searchResultsController: nil)
        made.obscuresBackgroundDuringPresentation = false
        made.automaticallyShowsScopeBar = true
        made.searchResultsUpdater = self
        made.delegate = self
        made.searchBar.delegate = self
        made.searchBar.placeholder = String(localized: "Search")
        return made
    }()

    init(_ item: UINavigationItem, phone: PhoneDoing, changed: @escaping () -> Void) {
        self.item = item
        self.phone = phone
        self.changed = changed
    }

    /// How much taller the bar is once the field has been pulled into it, while
    /// it is out of sight.
    var pullsIn: CGFloat {
        guard item.searchController === controller, item.hidesSearchBarWhenScrolling else { return 0 }
        return controller.searchBar.sizeThatFits(controller.searchBar.bounds.size).height
    }

    private var narrowed: Bool {
        guard let list else { return false }
        return list.showAll.shown || !list.search.words.text.trimmingCharacters(in: .whitespaces).isEmpty
    }

    func show(_ list: AgentListView?) {
        self.list = list
        guard state == .aside || state == .open else { return }
        guard let list else {
            if !controller.isActive, item.searchController != nil {
                item.searchController = nil
                changed()
            }
            return
        }
        // It stays while something is looked for, also on the way back from a
        // chat that was found.
        let hides = !controller.isActive && !narrowed
        if item.searchController !== controller || item.hidesSearchBarWhenScrolling != hides {
            item.hidesSearchBarWhenScrolling = hides
            item.searchController = controller
            changed()
        }
        telling = true
        defer { telling = false }
        let bar = controller.searchBar
        if bar.searchTextField.markedTextRange == nil, list.search.rev != held?.rev {
            held = list.search
            if bar.text ?? "" != list.search.words.text { bar.text = list.search.words.text }
        }
        let names = list.scopes.map { Self.name($0, needYou: list.needYou) }
        if bar.scopeButtonTitles ?? [] != names { bar.scopeButtonTitles = names.isEmpty ? nil : names }
        if let on = list.scopes.firstIndex(where: \.on), bar.selectedScopeButtonIndex != on {
            bar.selectedScopeButtonIndex = on
        }
    }

    private static func name(_ scope: AgentScope, needYou: UInt32) -> String {
        switch scope.only {
        case nil: String(localized: "All")
        case .needsYou?: needYou > 0 ? String(localized: "Needs you \(needYou)") : String(localized: "Needs you")
        case .working?: String(localized: "Working")
        case .host(let host)?: PlaceNames.host(scope.device ?? KeyText.host(host))
        }
    }
}

extension AgentSearch: UISearchResultsUpdating, UISearchBarDelegate, UISearchControllerDelegate {
    func updateSearchResults(for controller: UISearchController) {
        guard !telling, let list else { return }
        let words = controller.searchBar.text ?? ""
        if let act = held?.typed(words, in: .agentSearch(list.profile)) { phone.act(act) }
    }

    func searchBar(_ bar: UISearchBar, selectedScopeButtonIndexDidChange index: Int) {
        guard !telling, let list, list.scopes.indices.contains(index) else { return }
        phone.press(list.scopes[index].pick)
    }

    func searchBarCancelButtonClicked(_ bar: UISearchBar) {
        if let all = list?.showAll, all.shown { phone.press(all) }
    }

    func willPresentSearchController(_ controller: UISearchController) { turns(.opening) }
    func didPresentSearchController(_ controller: UISearchController) { turned(.open) }
    func willDismissSearchController(_ controller: UISearchController) { turns(.closing) }
    func didDismissSearchController(_ controller: UISearchController) { turned(.aside) }

    private func turns(_ to: State) {
        state = to
        changed()
    }

    private func turned(_ to: State) {
        // The bar is not done with it yet as it says so.
        DispatchQueue.main.async { [self] in
            state = to
            show(list)
            changed()
        }
    }
}
