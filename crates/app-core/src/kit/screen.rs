//! What every app's screen is made of.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;

use super::field::Given;
use crate::act::FieldId;

/// Something a person can do, or why they cannot. It carries what doing it
/// does, so native code neither builds an action nor decides whether a
/// button is enabled. `W` is why not, which each client puts in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Offer<A, W = ()> {
    Hidden,
    Disabled(W),
    Ready(A),
}

/// Nothing to do, until something is offered.
impl<A, W> Default for Offer<A, W> {
    fn default() -> Self {
        Offer::Hidden
    }
}

impl<A, W> Offer<A, W> {
    pub fn ready(&self) -> Option<&A> {
        match self {
            Offer::Ready(act) => Some(act),
            Offer::Hidden | Offer::Disabled(_) => None,
        }
    }

    pub fn map<B>(self, f: impl FnOnce(A) -> B) -> Offer<B, W> {
        match self {
            Offer::Hidden => Offer::Hidden,
            Offer::Disabled(why) => Offer::Disabled(why),
            Offer::Ready(act) => Offer::Ready(f(act)),
        }
    }
}

/// An offer with a name of its own, which is also its accessibility
/// identifier: the same thing on screen keeps it from one screen to the
/// next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Control<A, W = ()> {
    pub id: String,
    pub offer: Offer<A, W>,
}

/// A screen of which native code holds a copy of what it reads itself, kept
/// level by what changed.
pub trait Handed: Clone + PartialEq {
    type Change;
    type Copy: PartialEq + std::fmt::Debug;
    /// What takes a copy of `was` to this, or a copy that holds nothing.
    fn since(&self, was: Option<&Self>) -> Vec<Self::Change>;
    /// Brings a copy level.
    fn apply(copy: Option<Self::Copy>, changes: Vec<Self::Change>) -> Option<Self::Copy>;

    /// The text fields on it.
    fn fields(&self) -> Vec<(FieldId, Given)> {
        Vec::new()
    }

    /// What it asks to take the keyboard.
    fn keys(&self) -> Option<super::KeysWanted> {
        None
    }

    /// How much a handover carries, as a native app pays for it.
    fn tally(changes: &[Self::Change]) -> Tally {
        Tally {
            changes: changes.len(),
            ..Tally::default()
        }
    }
}

/// How much crossed to a native app: changes handed over, the rows whose
/// body came with them (put in a list or changed in place), and the rows a
/// list put in or took out, which move what is drawn around them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub changes: usize,
    pub row_bodies: usize,
    pub rows_placed: usize,
}

impl std::ops::AddAssign for Tally {
    fn add_assign(&mut self, other: Self) {
        self.changes += other.changes;
        self.row_bodies += other.row_bodies;
        self.rows_placed += other.rows_placed;
    }
}

impl<T> RowsMoved<T> {
    /// What these rows' move adds to a tally, beside the change it is.
    pub fn tally(&self) -> Tally {
        Tally {
            changes: 0,
            row_bodies: self.inserted.len() + self.changed.len(),
            rows_placed: self.inserted.len() + self.removed.len(),
        }
    }
}

/// Values shown together and handed over one at a time, each when it is
/// another than it was. Made by [`parts!`](crate::parts).
pub trait Parts {
    type Part;
    /// The parts that differ from `was`.
    fn moved(&self, was: &Self) -> Vec<Self::Part>;
    fn set(&mut self, part: Self::Part);
}

/// Writes a set of parts and the enum that carries one of them. What else
/// either derives stands before its name. Of a set with an `and` only the
/// parts before it are handed to a native app, which has a struct of those.
#[macro_export]
macro_rules! parts {
    ($(#[$meta:meta])* $whole:ident,
     $(#[$native_meta:meta])* $native:ident by $(#[$part_meta:meta])* $part:ident {
        $($(#[$about:meta])* $field:ident: $Variant:ident($ty:ty),)*
    } and {
        $($(#[$own_about:meta])* $own:ident: $own_ty:ty,)*
    }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $whole {
            $($(#[$about])* pub $field: $ty,)*
            $($(#[$own_about])* pub $own: $own_ty,)*
        }

        impl $whole {
            /// What a native app reads of it.
            pub fn native(&self) -> $native {
                $native {
                    $($field: self.$field.clone(),)*
                }
            }

            /// What differs from `was` for a native app.
            pub fn moved(&self, was: &Self) -> Vec<$part> {
                let mut moved = Vec::new();
                $(if was.$field != self.$field {
                    moved.push($part::$Variant(self.$field.clone()));
                })*
                moved
            }
        }

        $(#[$native_meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $native {
            $($(#[$about])* pub $field: $ty,)*
        }

        impl $native {
            pub fn set(&mut self, part: $part) {
                match part {
                    $($part::$Variant(value) => self.$field = value,)*
                }
            }
        }

        #[allow(clippy::large_enum_variant, reason = "made, carried and drawn once")]
        $(#[$part_meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub enum $part {
            $($Variant($ty),)*
        }
    };
    ($(#[$meta:meta])* $whole:ident by $(#[$part_meta:meta])* $part:ident {
        $($(#[$about:meta])* $field:ident: $Variant:ident($ty:ty),)*
    }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $whole {
            $($(#[$about])* pub $field: $ty,)*
        }

        #[allow(clippy::large_enum_variant, reason = "made, carried and drawn once")]
        $(#[$part_meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub enum $part {
            $($Variant($ty),)*
        }

        impl $crate::kit::Parts for $whole {
            type Part = $part;

            fn moved(&self, was: &Self) -> Vec<$part> {
                let mut moved = Vec::new();
                $(if was.$field != self.$field {
                    moved.push($part::$Variant(self.$field.clone()));
                })*
                moved
            }

            fn set(&mut self, part: $part) {
                match part {
                    $($part::$Variant(value) => self.$field = value,)*
                }
            }
        }
    };
}

/// Something built once and shown many times. Two that are the same one are
/// equal without looking inside.
#[derive(Debug)]
pub struct Shared<T>(Arc<T>);

impl<T> Shared<T> {
    pub fn new(value: T) -> Self {
        Self(Arc::new(value))
    }

    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> From<Shared<T>> for Arc<T> {
    fn from(value: Shared<T>) -> Self {
        value.0
    }
}

impl<T> From<Arc<T>> for Shared<T> {
    fn from(value: Arc<T>) -> Self {
        Self(value)
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: Default> Default for Shared<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T> std::borrow::Borrow<T> for Shared<T> {
    fn borrow(&self) -> &T {
        &self.0
    }
}

impl<T> std::ops::Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: PartialEq> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        self.is(other) || self.0 == other.0
    }
}

impl<T: Eq> Eq for Shared<T> {}

/// A part of a screen that costs something to build, kept with what it was
/// built from. `K` must name everything the part reads: a test builds every
/// screen a second time without memos and compares.
#[derive(Debug)]
pub struct Memo<K, T>(RefCell<Option<(K, Shared<T>)>>);

impl<K, T> Default for Memo<K, T> {
    fn default() -> Self {
        Self(RefCell::new(None))
    }
}

thread_local! {
    static NO_MEMOS: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` with every memo built anew.
pub fn without_memos<R>(f: impl FnOnce() -> R) -> R {
    NO_MEMOS.set(true);
    let result = f();
    NO_MEMOS.set(false);
    result
}

/// Whether a test is building everything anew.
pub fn memos_off() -> bool {
    NO_MEMOS.get()
}

impl<K: PartialEq, T> Memo<K, T> {
    pub fn get(&self, key: K, build: impl FnOnce() -> T) -> Shared<T> {
        if NO_MEMOS.get() {
            return Shared::new(build());
        }
        if let Some((built_from, part)) = &*self.0.borrow()
            && *built_from == key
        {
            return part.clone();
        }
        let part = Shared::new(build());
        *self.0.borrow_mut() = Some((key, part.clone()));
        part
    }
}

/// A row of a long list, told from the others by an id that never moves.
pub trait Keyed {
    type Id: Clone + Eq + Hash;
    fn id(&self) -> Self::Id;
}

/// How a long list moved. Applied in order: rows that went, rows that came,
/// each place counted as the list stands at that moment; then rows whose
/// content changed where they are.
#[derive(Clone, Debug, PartialEq)]
pub struct RowsMoved<T> {
    pub removed: Vec<usize>,
    pub inserted: Vec<(usize, Shared<T>)>,
    pub changed: Vec<(usize, Shared<T>)>,
}

impl<T> RowsMoved<T> {
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.inserted.is_empty() && self.changed.is_empty()
    }
}

/// What takes `was` to `now`. A row that moved past another is taken out
/// and put back, so a row's place never changes under a reader who did not
/// see it go.
pub fn rows_moved<T: Keyed + PartialEq>(was: &[Shared<T>], now: &[Shared<T>]) -> RowsMoved<T> {
    // Most changes to a long list are to a row or two at its end, and the
    // rest need not be looked up.
    let pairs = was.iter().zip(now);
    let above = pairs.take_while(|(was, now)| was == now).count();
    let (was, now) = (&was[above..], &now[above..]);
    let pairs = was.iter().rev().zip(now.iter().rev());
    let below = pairs.take_while(|(was, now)| was == now).count();
    let (was, now) = (&was[..was.len() - below], &now[..now.len() - below]);
    let places: HashMap<T::Id, usize> = now
        .iter()
        .enumerate()
        .map(|(at, row)| (row.id(), at))
        .collect();
    // The rows that stay: those still there, in an order both lists have.
    let mut stays = vec![false; was.len()];
    let mut past = None;
    for (at, row) in was.iter().enumerate() {
        if let Some(&place) = places.get(&row.id())
            && past.is_none_or(|past| place > past)
        {
            past = Some(place);
            stays[at] = true;
        }
    }
    let mut removed = Vec::new();
    let mut held: HashMap<T::Id, &Shared<T>> = HashMap::new();
    for (at, row) in was.iter().enumerate().rev() {
        match stays[at] {
            true => {
                held.insert(row.id(), row);
            }
            false => removed.push(above + at),
        }
    }
    let mut inserted = Vec::new();
    let mut changed = Vec::new();
    for (at, row) in now.iter().enumerate() {
        match held.get(&row.id()) {
            None => inserted.push((above + at, row.clone())),
            Some(was) if *was != row => changed.push((above + at, row.clone())),
            Some(_) => {}
        }
    }
    RowsMoved {
        removed,
        inserted,
        changed,
    }
}

/// Brings a copy of a list level.
pub fn move_rows<T>(rows: &mut Vec<Shared<T>>, moved: RowsMoved<T>) {
    for at in moved.removed {
        rows.remove(at);
    }
    for (at, row) in moved.inserted {
        rows.insert(at, row);
    }
    for (at, row) in moved.changed {
        rows[at] = row;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    struct Row(u32, &'static str);

    impl Keyed for Row {
        type Id = u32;
        fn id(&self) -> u32 {
            self.0
        }
    }

    fn list(rows: &[(u32, &'static str)]) -> Vec<Shared<Row>> {
        rows.iter()
            .map(|(id, says)| Shared::new(Row(*id, says)))
            .collect()
    }

    fn level(was: &[(u32, &'static str)], now: &[(u32, &'static str)]) -> RowsMoved<Row> {
        let (mut copy, now) = (list(was), list(now));
        let moved = rows_moved(&copy, &now);
        move_rows(&mut copy, moved.clone());
        assert_eq!(copy, now);
        moved
    }

    #[test]
    fn a_copy_of_a_list_is_brought_level_by_what_moved() {
        level(&[], &[(1, "a"), (2, "b")]);
        level(&[(1, "a"), (2, "b")], &[]);
        let grown = level(&[(1, "a"), (2, "b")], &[(1, "a"), (2, "more"), (3, "c")]);
        assert_eq!((grown.inserted.len(), grown.changed.len()), (1, 1));
        let paged = level(&[(5, "e")], &[(3, "c"), (4, "d"), (5, "e")]);
        assert!(paged.changed.is_empty() && paged.removed.is_empty());
    }

    #[test]
    fn what_moves_between_rows_that_stay_is_placed_in_the_whole_list() {
        let moved = level(
            &[(1, "a"), (2, "b"), (3, "c"), (4, "d"), (5, "e")],
            &[(1, "a"), (6, "f"), (3, "more"), (4, "d"), (5, "e")],
        );
        assert_eq!(moved.removed, [1]);
        assert_eq!(moved.inserted, [(1, Shared::new(Row(6, "f")))]);
        assert_eq!(moved.changed, [(2, Shared::new(Row(3, "more")))]);
    }

    #[test]
    fn a_row_that_jumps_the_others_is_taken_out_and_put_back() {
        let moved = level(
            &[(1, "a"), (2, "b"), (3, "c")],
            &[(3, "c"), (1, "a"), (2, "b")],
        );
        assert!(moved.changed.is_empty());
        assert!(!moved.removed.is_empty());
    }

    #[test]
    fn a_memo_is_built_again_only_for_another_key() {
        let memo = Memo::default();
        let first = memo.get(1, || "one");
        assert!(memo.get(1, || "never built").is(&first));
        assert_eq!(*memo.get(2, || "two"), "two");
        assert_eq!(*without_memos(|| memo.get(2, || "anew")), "anew");
    }
}
