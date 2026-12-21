import AmuxDesign
import UIKit

/// A page that stands over the tab bar, and is found as it was left when the
/// pages pushed over it go.
@MainActor
public class TabPageController: AmuxViewController {
    private var room: (width: CGFloat, bottom: CGFloat) = (0, 0)
    private var hasAppeared = false
    /// Where a list at its top stood, held while the page comes back.
    private var restingTop: CGFloat?

    /// Keeps the tab bar's room at the foot while the bar is away. Without it,
    /// a list scrolled to its end drops by the bar's height as a page is
    /// pushed over it, and climbs back after the pop.
    public override func viewSafeAreaInsetsDidChange() {
        super.viewSafeAreaInsetsDidChange()
        let given = view.safeAreaInsets.bottom - additionalSafeAreaInsets.bottom
        if room.width != view.bounds.width { room = (view.bounds.width, 0) }
        room.bottom = max(room.bottom, given)
        let held = room.bottom - given
        if additionalSafeAreaInsets.bottom != held { additionalSafeAreaInsets.bottom = held }
    }

    public override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        guard hasAppeared, let list = contentScrollView(for: .top),
              abs(list.contentOffset.y + list.adjustedContentInset.top) < 1
        else { return }
        restingTop = list.contentOffset.y
    }

    public override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        holdTop()
    }

    public override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        hasAppeared = true
        guard restingTop != nil else { return }
        holdTop()
        // The bar settles in the layout after this.
        DispatchQueue.main.async { [weak self] in
            self?.holdTop()
            self?.restingTop = nil
        }
    }

    public override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        restingTop = nil
    }

    /// After a swipe back is let go early, UIKit lays the next one out
    /// without the large title's subtitle, takes the list for scrolled by
    /// that much, and folds the large title away.
    private func holdTop() {
        guard let restingTop, let list = contentScrollView(for: .top), !list.isTracking,
              abs(list.contentOffset.y - restingTop) > 0.5
        else { return }
        list.contentOffset.y = restingTop
    }
}
