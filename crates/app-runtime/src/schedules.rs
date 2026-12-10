//! The client model's schedules as the host hears them: walks each and, at
//! every cut, hands over what moved as a chat delta would, applies it to a
//! copy of the host's row ids, and holds that copy equal to the feed. Cuts
//! take one action at a time on even seeds and three on odd ones, so a
//! delta also covers several moves coalesced, as a busy phone's does.

use models::client::Action;
use models::{Bounds, ClientModel, Machine};
use ui_state::{InputOutcome, Key, Msg};
use ui_view::FoldState;
use wire::session_event::Of;

use crate::delta::Sent;
use crate::values::KeysMoved;

/// The schedules walked, one per seed.
const SEEDS: u64 = 12;
/// The most actions a schedule takes.
const DEPTH: usize = 40;

fn every(seed: u64) -> usize {
    if seed.is_multiple_of(2) { 1 } else { 3 }
}

/// The host's row ids after a delta moved them.
fn apply(held: &mut Vec<Key>, sequence: KeysMoved) {
    match sequence {
        KeysMoved::Reload(keys) => *held = keys,
        KeysMoved::Splices(splices) => {
            for splice in splices {
                let at = splice.after.map_or(0, |after| {
                    held.iter().position(|key| *key == after).unwrap() + 1
                });
                let end = at + splice.removed.len();
                assert_eq!(held[at..end], splice.removed[..], "removes what it names");
                held.splice(at..end, splice.inserted);
            }
        }
    }
}

fn walk(seed: u64) {
    let model = ClientModel::ci();
    let walk = models::walk(&model, Bounds::depth(DEPTH), seed);
    assert!(walk.failure.is_none(), "{walk}");
    let mut state = model.init();
    // The runtime's session, fed what the model fed its client.
    let mut session = state.client().clone();
    let fold = FoldState::default();
    let mut sent = Sent::default();
    let mut held = Vec::new();
    let mut cache = ui_view::FeedCache::default();
    let opening = sent.feed_moved(ui_view::feed(&session, &fold), true, &[]).0;
    apply(&mut held, opening.expect("an opening is a reload"));
    for actions in walk.actions.chunks(every(seed)) {
        let mut reloaded = false;
        let mut messages = Vec::new();
        for action in actions {
            state = model.next(&state, action).expect("a walked action applies");
            for msg in state.fed() {
                messages.push(describe(msg));
                reloaded |= session.update(msg.clone()).reloaded;
            }
        }
        let feed = ui_view::feed(&session, &fold);
        assert_eq!(
            ui_view::feed_with(&session, &fold, &mut cache),
            feed,
            "seed {seed}: a feed built reusing the last build's folded turns differs"
        );
        let window: Vec<Key> = feed.rows.iter().map(|row| row.id.clone()).collect();
        let (sequence, rows) = sent.feed_moved(feed, reloaded, &[]);
        let was = held.clone();
        if let Some(sequence) = sequence {
            apply(&mut held, sequence);
        }
        let actions: Vec<String> = actions.iter().map(name).collect();
        assert_eq!(
            held, window,
            "seed {seed}: the host's ids differ from the feed after {actions:?} fed \
             {messages:?}"
        );
        // A row goes with every id new to the host: it reads none as it
        // draws.
        for key in held.iter().filter(|key| !was.contains(key)) {
            assert!(
                rows.iter().any(|row| &row.id == key),
                "seed {seed}: no row for new {key} after {actions:?}"
            );
        }
    }
}

fn name(action: &Action) -> String {
    format!("{action:?}")
}

/// A message as a person reads a trace: the event and the keys, revisions
/// and markers it carries.
fn describe(msg: &Msg) -> String {
    match msg {
        Msg::Event(event) => match &event.of {
            Some(Of::Opening(opening)) => format!("Opening generation {}", opening.generation),
            Some(Of::Reset(reset)) => format!("Reset generation {}", reset.generation),
            Some(Of::Snapshot(snapshot)) => format!("Snapshot r{}", snapshot.revision),
            Some(Of::Item(item)) => format!("Item {}@r{} {:?}", item.key, item.revision, item.text),
            Some(Of::Append(append)) => format!(
                "Append {} r{}->r{} {:?}",
                append.key, append.base_revision, append.revision, append.text
            ),
            Some(Of::CaughtUp(caught_up)) => format!("CaughtUp r{}", caught_up.revision),
            Some(Of::Lagged(_)) => "Lagged".into(),
            other => format!("{other:?}"),
        },
        Msg::Entries {
            entries, exhausted, ..
        } => {
            let keys: Vec<&str> = entries
                .iter()
                .filter_map(|entry| match &entry.of {
                    Some(wire::entry::Of::Item(item)) => Some(item.key.as_str()),
                    _ => None,
                })
                .collect();
            format!("Entries {keys:?} exhausted {exhausted}")
        }
        Msg::Connection(connection) => format!("Connection {connection:?}"),
        Msg::Send(_) => "Send the prompt".into(),
        Msg::Sent(_, InputOutcome::Lost) => "Sent: lost".into(),
        Msg::Sent(_, outcome) => format!("Sent: {outcome:?}"),
        Msg::Discard(_) => "Discard the prompt".into(),
        other => format!("{other:?}"),
    }
}

#[test]
fn a_hosts_keys_follow_the_window_through_every_schedule() {
    for seed in 0..SEEDS {
        walk(seed);
    }
}
