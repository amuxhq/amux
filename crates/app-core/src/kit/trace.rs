//! What a follower was told, in the order it was told it, with its state as
//! it stood when the trace began: what a report carries, so a replay goes
//! through the same changes rather than only showing where they ended.
//! Bounded, and only in memory.

use super::app::Ms;

/// Events a trace keeps: between half this and this many.
const EVENTS: usize = 400;

#[derive(Clone, Debug, PartialEq)]
pub enum Traced<M> {
    /// A message applied to the state.
    Msg(M),
    /// Something the kit did, in words that name no person's content.
    Note(String),
}

struct Segment<S, M> {
    start: S,
    events: Vec<(u64, Ms, Traced<M>)>,
}

/// Two segments of half the bound each: when the newer fills it becomes the
/// older and a new one starts from the state as it stands, so the trace
/// always holds at least half the bound of recent history.
pub struct Trace<S, M> {
    last: u64,
    older: Option<Segment<S, M>>,
    newer: Segment<S, M>,
}

impl<S: Clone, M: Clone> Trace<S, M> {
    pub fn new(start: S) -> Self {
        Self {
            last: 0,
            older: None,
            newer: Segment {
                start,
                events: Vec::new(),
            },
        }
    }

    /// Records an event before it is applied to `now`, the state as it
    /// stands.
    pub fn record(&mut self, now: &S, at: Ms, event: Traced<M>) {
        if self.newer.events.len() >= EVENTS / 2 {
            let fresh = Segment {
                start: now.clone(),
                events: Vec::with_capacity(EVENTS / 2),
            };
            self.older = Some(std::mem::replace(&mut self.newer, fresh));
        }
        self.newer.events.push((self.last, at, event));
        self.last += 1;
    }

    /// Where the trace began, and everything since, numbered and timed.
    pub fn whole(&self) -> (S, Vec<(u64, Ms, Traced<M>)>) {
        let (start, mut events) = match &self.older {
            Some(older) => (older.start.clone(), older.events.clone()),
            None => (self.newer.start.clone(), Vec::new()),
        };
        events.extend(self.newer.events.iter().cloned());
        (start, events)
    }
}
