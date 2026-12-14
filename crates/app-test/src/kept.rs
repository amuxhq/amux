//! Values read out of something shared, kept for as long as their reader may
//! be looking at them.

use std::cell::OnceCell;
use std::rc::Rc;

/// What was read so far, each thing once: a list that only grows, so a
/// reference to one value holds while more are added.
pub struct Kept<T>(OnceCell<Box<(Rc<T>, Kept<T>)>>);

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self(OnceCell::new())
    }
}

impl<T> Kept<T> {
    pub fn keep(&self, value: &Rc<T>) -> &T {
        let mut at = self;
        loop {
            let (kept, next) = &**at
                .0
                .get_or_init(|| Box::new((value.clone(), Self::default())));
            if Rc::ptr_eq(kept, value) {
                return kept;
            }
            at = next;
        }
    }
}
