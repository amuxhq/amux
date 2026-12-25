//! What a server gives a client to present once on a later connection: a
//! session ticket or an address-validation token.
//!
//! A server honours each once, so a client presents the newest it has not
//! presented yet. One a dial presented may never have reached the server,
//! which was asleep or behind an address that no longer answers, so it is
//! kept and presented again once nothing newer is left; at worst the server
//! has seen it, and the dial goes as it would with none. A connection the
//! server completed brings new ones, and only then are those presented
//! before let go.

use std::collections::VecDeque;

/// Tickets or tokens from one server.
pub(crate) struct Offers<T> {
    /// Not presented yet, oldest first.
    fresh: VecDeque<T>,
    /// Presented by a dial nothing has followed, the latest last.
    presented: VecDeque<T>,
    bound: usize,
}

impl<T> Offers<T> {
    pub(crate) fn new(bound: usize) -> Self {
        Self {
            fresh: VecDeque::new(),
            presented: VecDeque::new(),
            bound,
        }
    }

    /// Takes in one the server just gave, and returns those let go for it:
    /// every one presented before, and the oldest past the bound.
    pub(crate) fn given(&mut self, new: T) -> Vec<T> {
        let mut gone: Vec<T> = self.presented.drain(..).collect();
        self.fresh.push_back(new);
        while self.fresh.len() > self.bound {
            gone.extend(self.fresh.pop_front());
        }
        gone
    }

    /// The one the next dial presents.
    pub(crate) fn present(&mut self) -> Option<&mut T> {
        if let Some(next) = self.fresh.pop_back() {
            self.presented.push_back(next);
        }
        self.presented.back_mut()
    }

    pub(crate) fn len(&self) -> usize {
        self.fresh.len() + self.presented.len()
    }

    /// Every one kept, the next to present last: given back in this order,
    /// as a relaunched process does, those not presented yet still go first.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &T> {
        self.presented.iter().chain(&self.fresh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_not_presented_yet_goes_first() {
        let mut offers = Offers::new(4);
        offers.given('a');
        offers.given('b');
        assert_eq!(offers.present(), Some(&mut 'b'));
        assert_eq!(offers.present(), Some(&mut 'a'));
    }

    #[test]
    fn dials_nothing_answers_keep_presenting_the_last_one() {
        let mut offers = Offers::new(4);
        assert_eq!(offers.present(), None);
        offers.given('a');
        for _ in 0..10 {
            assert_eq!(offers.present(), Some(&mut 'a'));
        }
    }

    #[test]
    fn a_new_one_replaces_those_presented_and_no_other() {
        let mut offers = Offers::new(4);
        offers.given('a');
        offers.given('b');
        offers.present();
        assert_eq!(offers.given('c'), ['b']);
        assert_eq!(offers.iter().collect::<Vec<_>>(), [&'a', &'c']);
    }

    #[test]
    fn a_relaunch_presents_what_the_last_process_had_not() {
        let mut offers = Offers::new(4);
        offers.given('a');
        offers.given('b');
        offers.present();
        let mut relaunched = Offers::new(4);
        for kept in offers.iter() {
            relaunched.given(*kept);
        }
        assert_eq!(relaunched.present(), Some(&mut 'a'));
        assert_eq!(relaunched.present(), Some(&mut 'b'));
    }

    #[test]
    fn past_the_bound_the_oldest_goes() {
        let mut offers = Offers::new(2);
        offers.given('a');
        offers.given('b');
        assert_eq!(offers.given('c'), ['a']);
        assert_eq!(offers.len(), 2);
    }
}
