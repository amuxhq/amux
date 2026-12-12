import SwiftUI
import UIKit

/// The tabs, and the pages pushed over them.
///
/// The tabs are the bottom page of the stack rather than a frame around it.
/// A page covers the tab bar, New Agent and the list's title bar as it covers
/// the list, and a swipe back uncovers all of them together, following the
/// finger.
///
/// The stack is UIKit's because SwiftUI has no way to say this. A tab bar
/// hidden under a page with `.toolbar(.hidden, for: .tabBar)` comes back only
/// once the swipe has ended, and a tab's own `NavigationStack` loses its title
/// bar inside another one.
struct PageStack<Place: Equatable, Page: Hashable, Root: View, Content: View>: UIViewControllerRepresentable {
    /// Whose pages these are. Pages that change with it change at once: the
    /// person went somewhere else, rather than a page deeper or back.
    let place: Place
    /// What the back button calls the root, aloud and in its menu.
    let title: String
    /// The pages over the root, the top one last. Going back writes here.
    @Binding var path: [Page]
    let root: Root
    let content: (Page) -> Content

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIViewController(context: Context) -> UINavigationController {
        let stack = UINavigationController()
        // As a `NavigationStack` has it: a page's title is large unless the
        // page says otherwise.
        stack.navigationBar.prefersLargeTitles = true
        stack.delegate = context.coordinator
        context.coordinator.start(stack)
        return stack
    }

    func updateUIViewController(_ stack: UINavigationController, context: Context) {
        context.coordinator.update(to: self, in: stack)
    }

    final class PageController: UIHostingController<Content> {
        let page: Page

        init(_ page: Page, _ content: Content) {
            self.page = page
            super.init(rootView: content)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("pages are not read from a nib") }
    }

    @MainActor
    final class Coordinator: NSObject, UINavigationControllerDelegate {
        private var wanted: PageStack
        private let root: UIHostingController<Root>
        /// The pages the stack was last settled on. The stack's own list
        /// drops a page as soon as a swipe starts, which the person may yet
        /// change their mind about.
        private var settled: [PageController] = []
        private var place: Place

        init(_ wanted: PageStack) {
            self.wanted = wanted
            place = wanted.place
            root = UIHostingController(rootView: wanted.root)
        }

        func start(_ stack: UINavigationController) {
            root.navigationItem.title = wanted.title
            settled = wanted.path.map { PageController($0, wanted.content($0)) }
            stack.setViewControllers([root] + settled, animated: false)
            stack.setNavigationBarHidden(settled.isEmpty, animated: false)
        }

        func update(to wanted: PageStack, in stack: UINavigationController) {
            self.wanted = wanted
            root.rootView = wanted.root
            root.navigationItem.title = wanted.title
            for controller in settled { controller.rootView = wanted.content(controller.page) }
            follow(in: stack)
        }

        /// Takes the stack to the pages wanted, keeping the ones it has.
        private func follow(in stack: UINavigationController) {
            let path = wanted.path
            guard path != settled.map(\.page) else {
                place = wanted.place
                return
            }
            // A page on its way in or out lands first. The transition's own end
            // is the moment to wait for: `didShow` comes while it still runs,
            // and not at all for a swipe the person gave up on. One turn later,
            // `didShow` has had its say.
            if let transition = stack.transitionCoordinator {
                transition.animate(alongsideTransition: nil) { [weak self, weak stack] _ in
                    DispatchQueue.main.async {
                        guard let self, let stack else { return }
                        self.follow(in: stack)
                    }
                }
                return
            }
            let kept = zip(settled, path).prefix { $0.page == $1 }.map(\.0)
            let next = kept + path.dropFirst(kept.count).map { PageController($0, wanted.content($0)) }
            // A page shown in place of another is a move sideways, with
            // nothing to slide over.
            let slides = place == wanted.place && next.count != settled.count && stack.view.window != nil
            place = wanted.place
            settled = next
            stack.setViewControllers([root] + next, animated: slides)
        }

        func navigationController(
            _ stack: UINavigationController, willShow controller: UIViewController, animated: Bool
        ) {
            stack.setNavigationBarHidden(controller === root, animated: animated)
        }

        func navigationController(
            _ stack: UINavigationController, didShow controller: UIViewController, animated: Bool
        ) {
            let showing = stack.viewControllers.compactMap { $0 as? PageController }
            guard showing != settled else { return }
            // The person went back. Pages asked for meanwhile win, and `follow`
            // is already waiting to take the stack to them.
            let undisturbed = wanted.path == settled.map(\.page)
            settled = showing
            if undisturbed { wanted.path = showing.map(\.page) }
        }
    }
}
