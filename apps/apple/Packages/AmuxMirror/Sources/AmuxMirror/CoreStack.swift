#if os(iOS)
import SwiftUI
import UIKit

/// An iPhone's tabs, and the pages pushed over them.
///
/// The pages are whoever holds the path's to say: the stack goes where the
/// path is. The person's finger is the one thing that moves it first, and the
/// path hears of that only once a page has gone. A swipe given up on half way
/// is nothing that happened.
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
///
/// Each page carries its own title bar (`PageController`), and the stack's is
/// kept out of sight. A bar shared by the stack would have to slide away as
/// the tabs come back, and UIKit drops a bar's side margins the moment it
/// slides: the back button and the title would jump to the page's edge.
public struct CoreStack<Place: Equatable, Page: Hashable, Root: View, Content: View>: UIViewControllerRepresentable {
    /// Whose pages these are. Pages that change with it change at once: the
    /// person went somewhere else, rather than a page deeper or back.
    let place: Place
    /// What the back button calls the root, aloud.
    let title: String
    /// The pages over the root, the top one last. Going back writes here.
    @Binding var path: [Page]
    let root: Root
    let content: (Page) -> Content

    public init(
        place: Place, title: String, path: Binding<[Page]>, root: Root, content: @escaping (Page) -> Content
    ) {
        self.place = place
        self.title = title
        _path = path
        self.root = root
        self.content = content
    }

    public func makeCoordinator() -> Coordinator { Coordinator(self) }

    public func makeUIViewController(context: Context) -> UINavigationController {
        let stack = UINavigationController()
        // Out of sight rather than hidden by the stack, which would turn the
        // swipe back off with it.
        stack.navigationBar.isHidden = true
        stack.delegate = context.coordinator
        context.coordinator.start(stack)
        return stack
    }

    public func updateUIViewController(_ stack: UINavigationController, context: Context) {
        context.coordinator.update(to: self, in: stack)
    }

    @MainActor
    public final class Coordinator: NSObject, UINavigationControllerDelegate {
        private var wanted: CoreStack
        private let root: UIHostingController<Root>
        /// The pages the stack was last settled on. The stack's own list
        /// drops a page as soon as a swipe starts, which the person may yet
        /// change their mind about.
        private var settled: [PageController<Page, Content>] = []
        private var place: Place

        init(_ wanted: CoreStack) {
            self.wanted = wanted
            place = wanted.place
            root = UIHostingController(rootView: wanted.root)
        }

        func start(_ stack: UINavigationController) {
            settled = wanted.path.map { PageController($0, wanted.content($0)) }
            stack.setViewControllers([root] + settled, animated: false)
            nameWhatIsBeneath()
        }

        func update(to wanted: CoreStack, in stack: UINavigationController) {
            let previousRoot = self.wanted.root
            self.wanted = wanted
            if !same(previousRoot, wanted.root) {
                root.rootView = wanted.root
            }
            for controller in settled {
                let next = wanted.content(controller.page)
                if !same(controller.content, next) {
                    controller.content = next
                    controller.hosting.rootView = next
                }
            }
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
            nameWhatIsBeneath()
        }

        /// Tells each page's back button where it leads, which it says aloud.
        private func nameWhatIsBeneath() {
            var beneath: String? = wanted.title
            for controller in settled {
                controller.beneath = beneath
                beneath = controller.hosting.navigationItem.title
            }
        }

        public func navigationController(
            _ stack: UINavigationController, didShow controller: UIViewController, animated: Bool
        ) {
            let showing = stack.viewControllers.compactMap { $0 as? PageController<Page, Content> }
            guard showing != settled else { return }
            // The person went back. Pages asked for meanwhile win, and `follow`
            // is already waiting to take the stack to them.
            let undisturbed = wanted.path == settled.map(\.page)
            settled = showing
            if undisturbed { wanted.path = showing.map(\.page) }
        }
    }
}

/// One page, with a title bar of its own that moves as part of it.
final class PageController<Page: Hashable, Content: View>: UIViewController {
    let page: Page
    var content: Content
    let hosting: UIHostingController<Content>
    private let blank = UIViewController()

    /// What the back button calls the page beneath this one.
    var beneath: String? {
        get { blank.navigationItem.title }
        set { blank.navigationItem.title = newValue }
    }

    init(_ page: Page, _ content: Content) {
        self.page = page
        self.content = content
        hosting = UIHostingController(rootView: content)
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("pages are not read from a nib") }

    override func viewDidLoad() {
        super.viewDidLoad()
        let bar = PageBar()
        // Over a blank page nobody reaches, so that the bar has the system's
        // back button.
        bar.viewControllers = [blank, hosting]
        // As a `NavigationStack` has it: a page's title is large unless the
        // page says otherwise.
        bar.navigationBar.prefersLargeTitles = true
        addChild(bar)
        bar.view.frame = view.bounds
        bar.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(bar.view)
        bar.didMove(toParent: self)
    }
}

/// A page's title bar. Going back from it is going back from the page.
private final class PageBar: UINavigationController {
    override func viewDidLoad() {
        super.viewDidLoad()
        interactivePopGestureRecognizer?.isEnabled = false
        interactiveContentPopGestureRecognizer?.isEnabled = false
    }

    override func popViewController(animated: Bool) -> UIViewController? {
        parent?.navigationController?.popViewController(animated: animated)
        return nil
    }

    override func popToViewController(_ controller: UIViewController, animated: Bool) -> [UIViewController]? {
        _ = popViewController(animated: animated)
        return nil
    }

    override func popToRootViewController(animated: Bool) -> [UIViewController]? {
        _ = popViewController(animated: animated)
        return nil
    }
}

private func same<T>(_ lhs: T, _ rhs: T) -> Bool {
    func equals<E: Equatable>(_ a: E, _ b: Any) -> Bool {
        (b as? E).map { a == $0 } ?? false
    }
    guard let eq = lhs as? any Equatable else { return false }
    return equals(eq, rhs)
}
#endif
