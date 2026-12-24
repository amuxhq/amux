//! Gives every page the newest screen, and none an older one after it.

use std::cell::{Cell, RefCell};

/// A page given a screen can answer it at once, as when it says which rows it
/// shows, and the core then has a newer screen before the other pages were
/// given this one. That waits here until the page is done, and goes to all.
pub struct Newest<T> {
    waiting: RefCell<Option<T>>,
    giving: Cell<bool>,
}

impl<T> Default for Newest<T> {
    fn default() -> Self {
        Self {
            waiting: RefCell::default(),
            giving: Cell::default(),
        }
    }
}

impl<T> Newest<T> {
    /// Says whether every page has it: not where one is just being given
    /// another, for then they all have it soon.
    pub fn give<P>(&self, screen: T, pages: impl Fn() -> Vec<P>, to: impl Fn(&P, &T)) -> bool {
        self.waiting.replace(Some(screen));
        if self.giving.replace(true) {
            return false;
        }
        loop {
            let next = self.waiting.take();
            let Some(screen) = next else { break };
            for page in pages() {
                to(&page, &screen);
                if self.waiting.borrow().is_some() {
                    break;
                }
            }
        }
        self.giving.set(false);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_answers_a_screen_with_a_newer_one_leaves_no_page_with_the_older() {
        let newest = Newest::default();
        let given = RefCell::new([Vec::new(), Vec::new(), Vec::new()]);
        let answered = Cell::new(false);
        let pages = || vec![0, 1, 2];
        fn to(
            newest: &Newest<u32>,
            given: &RefCell<[Vec<u32>; 3]>,
            answered: &Cell<bool>,
            page: usize,
            screen: u32,
        ) {
            given.borrow_mut()[page].push(screen);
            if page == 1 && !answered.replace(true) {
                let all = newest.give(
                    screen + 1,
                    || vec![0, 1, 2],
                    |page, screen| to(newest, given, answered, *page, *screen),
                );
                assert!(!all, "it is on its way");
            }
        }
        assert!(newest.give(1, pages, |page, screen| to(
            &newest, &given, &answered, *page, *screen
        )));
        assert_eq!(given.take(), [vec![1, 2], vec![1, 2], vec![2]]);
    }
}
