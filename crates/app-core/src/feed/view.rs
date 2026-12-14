use std::collections::HashMap;

use ui_state::Key;
use ui_view::{FeedCache, Row};

use super::Feed;
use crate::kit::{ChatId, Keyed, Older, Shared, Told, memos_off};

/// A chat's rows, and what stands around them.
#[derive(Clone, Debug, PartialEq)]
pub struct FeedView {
    /// In order, oldest first.
    pub rows: Shared<Vec<Shared<Row>>>,
    pub older: Older,
    /// Nothing to show yet, for long enough to say so.
    pub loading: bool,
    /// The reader is kept at the newest row as rows arrive.
    pub following: bool,
    /// Rows came that a reader in the chat's history has not seen.
    pub new_activity: bool,
    /// The list goes to its newest row each time this moves.
    pub to_newest: u64,
}

impl Keyed for Row {
    type Id = Key;
    fn id(&self) -> Key {
        self.id.clone()
    }
}

/// The rows as last built. Building them again costs only what changed.
#[derive(Debug, Default)]
pub(super) struct Built {
    from: Option<(u64, u64)>,
    cache: FeedCache,
    rows: Shared<Vec<Shared<Row>>>,
}

impl Built {
    fn level(&mut self, feed: &Feed, state: &ui_state::SessionState) {
        let from = (state.revision(), feed.folded);
        if self.from == Some(from) {
            return;
        }
        let now = ui_view::feed_with(state, &feed.fold, &mut self.cache).rows;
        let mut held: HashMap<&Key, &Shared<Row>> =
            self.rows.iter().map(|row| (&row.id, row)).collect();
        // A row that reads the same is the same one, so a list that is
        // brought level need not look inside it.
        let rows = now
            .into_iter()
            .map(|row| match held.remove(&row.id) {
                Some(was) if **was == row => was.clone(),
                _ => Shared::new(row),
            })
            .collect();
        self.rows = Shared::new(rows);
        self.from = Some(from);
    }
}

impl Feed {
    pub fn view(&self, chat: &ChatId, told: &Told) -> Option<FeedView> {
        let session = told.session(chat)?;
        let state = session.state();
        let rows = if memos_off() {
            let mut anew = Built::default();
            anew.level(self, state);
            anew.rows
        } else {
            let mut built = self.built.borrow_mut();
            built.level(self, state);
            built.rows.clone()
        };
        Some(FeedView {
            rows,
            older: session.older(),
            loading: self.slow,
            following: state.following(),
            new_activity: state.arrivals_held(),
            to_newest: self.to_newest,
        })
    }
}
