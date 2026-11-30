//! What the interpreter-driven view tests share.

use std::collections::HashSet;

use ui_state::{Key, SessionState};
use ui_view::{FoldState, Row, feed};
use wire::{Kind, Phase};

/// The window's cap: more rows than any case here delivers.
pub const CAP: usize = 200;
/// Items as a page of outline entries, each entry an item.
pub fn item_entries(items: Vec<wire::Item>) -> Vec<wire::Entry> {
    items
        .into_iter()
        .map(|item| wire::Entry {
            of: Some(wire::entry::Of::Item(item)),
        })
        .collect()
}

/// The agent a session under test is with.
pub fn agent(kind: Kind, phase: Phase) -> wire::Agent {
    wire::Agent {
        agent_id: b"agent".to_vec(),
        host_id: b"host".to_vec(),
        kind: kind as i32,
        provider: match kind {
            Kind::ClaudePty | Kind::ClaudeSdk => wire::agents::CLAUDE,
            Kind::Codex => wire::agents::CODEX,
            _ => "opencode",
        }
        .into(),
        name: "worker".into(),
        lifecycle: wire::Lifecycle::Live as i32,
        status: wire::AgentStatus::in_phase(phase),
        incarnation: 1,
        ..wire::Agent::default()
    }
}

/// The rows the feed draws with every finished turn the window holds
/// opened (the running turn as it arrived), and the runs and groups of subagent calls `open` holds a member
/// of: each item's row in place, oldest first.
pub fn rows_with(state: &SessionState, open: &HashSet<Key>) -> Vec<Row> {
    let fold = FoldState {
        turns: state
            .transcript()
            .turns()
            .filter(|turn| turn.record.ended_at_ms.is_some())
            .map(|turn| turn.id())
            .collect(),
        runs: open.clone(),
        groups: open.clone(),
        expanded: HashSet::new(),
    };
    feed(state, &fold).rows
}

/// Every row the feed draws with everything opened: each item's row as it
/// reads open, oldest first.
pub fn all_rows(state: &SessionState) -> Vec<Row> {
    let every: HashSet<Key> = state
        .transcript()
        .iter()
        .map(|held| held.item.key.clone())
        .collect();
    rows_with(state, &every)
}

/// What an agent of `kind` can do, as its interpreter says in every
/// snapshot (an ACP agent here is one that said nothing at `initialize`).
pub fn capabilities(kind: Kind) -> wire::AgentCapabilities {
    match kind {
        Kind::ClaudePty => wire::AgentCapabilities::claude_pty(),
        Kind::ClaudeSdk => wire::AgentCapabilities::claude_sdk(),
        Kind::Codex => wire::AgentCapabilities::codex(wire::Platform::here()),
        _ => wire::AgentCapabilities::acp(false, false, false),
    }
}

/// Commits interpreter steps as the owning daemon does, records included:
/// the interpreter's committer files items, appends and the snapshot, then
/// each turn record the step carries goes out with the revision it is
/// given, the orders of the first and newest item filed under it, and, once
/// it has ended, the items a folded turn draws, in full. What a reader
/// following an outline stream live receives.
#[derive(Default)]
pub struct TurnCommitter {
    pub committer: interpret::Committer,
    /// Every key's newest whole item, appends applied.
    items: std::collections::HashMap<String, wire::Item>,
    /// Each turn's first and newest order.
    spans: std::collections::BTreeMap<u64, (u64, u64)>,
    /// Every record as last sent, by id.
    pub turns: std::collections::BTreeMap<u64, wire::Turn>,
    /// The newest snapshot.
    pub snapshot: Option<wire::Snapshot>,
}

impl TurnCommitter {
    pub fn commit(&mut self, step: &wire::Step) -> Vec<wire::SessionEvent> {
        let events = self.committer.commit(step);
        self.file(events, &step.turns)
    }

    pub fn commit_agent(&mut self, part: &wire::AgentStep) -> Vec<wire::SessionEvent> {
        let events = self.committer.commit_agent(part);
        self.file(events, &part.turns)
    }

    fn file(
        &mut self,
        mut events: Vec<wire::SessionEvent>,
        turns: &[wire::Turn],
    ) -> Vec<wire::SessionEvent> {
        use wire::session_event::Of;
        for event in &events {
            match &event.of {
                Some(Of::Item(item)) => {
                    if item.turn != 0 {
                        let span = self
                            .spans
                            .entry(item.turn)
                            .or_insert((item.order, item.order));
                        span.1 = span.1.max(item.order);
                    }
                    self.items.insert(item.key.clone(), item.clone());
                }
                Some(Of::Append(append)) => {
                    if let Some(item) = self.items.get_mut(&append.key) {
                        item.text.push_str(&append.text);
                        item.revision = append.revision;
                    }
                }
                Some(Of::Snapshot(snapshot)) => self.snapshot = Some(snapshot.clone()),
                _ => {}
            }
        }
        for turn in turns {
            self.committer.revision += 1;
            let mut record = turn.clone();
            record.revision = self.committer.revision;
            if let Some(&(first, last)) = self.spans.get(&record.id) {
                record.first_order = first;
                record.last_order = last;
            }
            self.turns.insert(record.id, record.clone());
            events.push(wire::SessionEvent {
                of: Some(Of::Turn(wire::TurnEntry {
                    shown: self.shown(&record),
                    turn: Some(record),
                })),
            });
        }
        events
    }

    /// What a folded finished turn draws, in full; nothing for one that
    /// runs.
    fn shown(&self, record: &wire::Turn) -> Vec<wire::Item> {
        if record.ended_at_ms.is_none() {
            return Vec::new();
        }
        record
            .opened_by
            .iter()
            .chain(&record.steers)
            .chain(&record.answer)
            .filter_map(|key| self.items.get(key).cloned())
            .collect()
    }

    /// The outline opening a reader who opens the chat now receives: the
    /// newest snapshot, then every entry oldest first (each finished turn
    /// with what it draws, the running turn's record before its first
    /// item, every other item as itself), then CaughtUp.
    pub fn opening(&self) -> Vec<wire::SessionEvent> {
        use wire::session_event::Of;
        let event = |of| wire::SessionEvent { of: Some(of) };
        let mut events: Vec<wire::SessionEvent> = self
            .snapshot
            .iter()
            .map(|snapshot| event(Of::Snapshot(snapshot.clone())))
            .collect();
        let mut by_order: Vec<&wire::Item> = self.items.values().collect();
        by_order.sort_by_key(|item| item.order);
        let finished_at: std::collections::BTreeMap<u64, &wire::Turn> = self
            .turns
            .values()
            .filter(|turn| turn.ended_at_ms.is_some() && turn.first_order > 0)
            .map(|turn| (turn.first_order, turn))
            .collect();
        let mut through = 0;
        let mut running_sent = false;
        for item in by_order {
            if item.order <= through {
                continue;
            }
            if let Some(turn) = finished_at.get(&item.order) {
                through = turn.last_order;
                events.push(event(Of::Turn(wire::TurnEntry {
                    turn: Some((*turn).clone()),
                    shown: self.shown(turn),
                })));
                continue;
            }
            if let Some(turn) = self.turns.get(&item.turn)
                && turn.ended_at_ms.is_none()
                && !running_sent
            {
                running_sent = true;
                events.push(event(Of::Turn(wire::TurnEntry {
                    turn: Some(turn.clone()),
                    shown: Vec::new(),
                })));
            }
            events.push(event(Of::Item(item.clone())));
        }
        events.push(event(Of::CaughtUp(wire::CaughtUp {
            revision: self.committer.revision,
        })));
        events
    }
}
