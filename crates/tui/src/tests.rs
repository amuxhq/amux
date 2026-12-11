//! The terminal client over sessions built from authored records and the
//! interpreter's recorded fixtures: layout from the anchor and paging,
//! runs keyed by item keys, every ask body, the composer's gates and
//! controls, Detached and Reset, the hosts overlay and the fleet.

use std::collections::{HashMap, HashSet};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use prost::Message as _;
use ui_state::{AgentKey, FleetMsg, FleetState, InputOutcome, Msg, SessionState};
use ui_view::{AskBody, CardState, ask_card, queue_rows};
use wire::{Item, Kind, Phase, SessionEvent, ToolClass, ToolState, session_event};

use crate::chat::layout::Anchor;
use crate::chat::{ChatEffect, ChatView};
use crate::clipboard::ClipboardContent;
use crate::fixtures::{self, caught_up, draw, text};
use crate::home::FleetEffect;
use crate::theme::Theme;

const W: u16 = 100;
const H: u16 = 30;

mod acp;
mod asks;
mod commands;
mod composer;
mod feed;
mod feed_turns;
mod files;
mod home;
mod layout;
mod narrow;
mod onboarding;
mod overlays;
mod review_page;
mod round2;
mod selection;
mod subagents;
mod text_layout;
mod usage;

use composer::{Reads, agent_row, fleet_screen, host, inventory, studio_host};
use feed::{Turned, click, turned_chat};
use feed_turns::{chat_in_git, keys_of, prompt_item};
use home::{
    choice_words, claude_offer, home_agent, home_fleet, home_screen, home_screen_with, new_home,
    now, row_of,
};
use layout::{offering, sent};
use overlays::{multi_question, screen_of};
use review_page::{call_row, open_review, put_words, working_tree_changes};

pub(crate) use crate::sessions::{offered, offered_providers};

/// Items as a page of outline entries, each entry an item.
fn item_entries(items: Vec<Item>) -> Vec<wire::Entry> {
    items
        .into_iter()
        .map(|item| wire::Entry {
            of: Some(wire::entry::Of::Item(item)),
        })
        .collect()
}

fn theme() -> Theme {
    Theme::default()
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

fn event(of: session_event::Of) -> Msg {
    Msg::Event(SessionEvent { of: Some(of) })
}

fn typed(view: &mut ChatView, state: &SessionState, words: &str) {
    for c in words.chars() {
        view.key(state, key(KeyCode::Char(c)), theme());
    }
}

/// A Claude item: a reply, or an exploration Read of `path`.
fn item(order: u64, read: Option<&str>) -> Item {
    use wire::claude_item::Kind as K;
    let body = match read {
        Some(path) => wire::ClaudeItem {
            kind: Some(K::Tool(wire::ClaudeToolCall {
                name: "Read".into(),
                state: ToolState::Succeeded as i32,
                class: ToolClass::Read as i32,
                input: Some(interpret::tool_input(
                    "Read",
                    "",
                    &serde_json::json!({ "file_path": path }),
                    "",
                )),
                ..Default::default()
            })),
        },
        None => wire::ClaudeItem {
            kind: Some(K::Message(wire::Text { complete: true })),
        },
    };
    Item {
        key: format!("k{order}"),
        order,
        revision: order,
        text: if read.is_none() {
            format!("reply number {order}")
        } else {
            String::new()
        },
        kind: Kind::Claude as i32,
        body: body.encode_to_vec(),
        at_ms: order as i64 * 1_000,
        ..Item::default()
    }
}

fn snapshot(phase: Phase, body: Vec<u8>, queue: Vec<wire::QueuedInput>) -> Msg {
    event(session_event::Of::Snapshot(wire::Snapshot {
        kind: Kind::Claude as i32,
        body,
        status: wire::AgentStatus::in_phase(phase),
        queue,
        capabilities: Some(Box::new(wire::AgentCapabilities::claude())),
        ..wire::Snapshot::default()
    }))
}

/// A Claude snapshot in `phase` whose agent runs `jobs`.
fn jobs_snapshot(phase: Phase, body: Vec<u8>, jobs: wire::BackgroundJobs) -> Msg {
    let Msg::Event(mut event) = snapshot(phase, body, vec![]) else {
        unreachable!()
    };
    if let Some(session_event::Of::Snapshot(snapshot)) = &mut event.of {
        snapshot.jobs = Some(jobs);
    }
    Msg::Event(event)
}

/// A live Claude chat holding `items`, caught up.
fn chat(items: Vec<Item>) -> SessionState {
    let mut state = SessionState::new(
        fixtures::agent(Kind::Claude),
        crate::chat::layout::CAP as usize,
    );
    state.update(Msg::Connection(ui_state::Connection::Live));
    state.update(snapshot(Phase::Idle, vec![], vec![]));
    for item in items {
        state.update(event(session_event::Of::Item(item)));
    }
    state.update(caught_up(0));
    state
}

/// Tells the session what the view says about following, as the app does
/// after every key and frame.
fn tell(view: &mut ChatView, state: &mut SessionState) -> Option<bool> {
    let moved = view.following_moved();
    if let Some(following) = moved {
        state.update(Msg::Following(following));
    }
    moved
}

/// Replies at orders `from..=to`: a window with older history when `from`
/// is above one.
fn replies(from: u64, to: u64) -> Vec<Item> {
    (from..=to).map(|order| item(order, None)).collect()
}

fn feed(view: &mut ChatView, state: &SessionState) -> (String, bool) {
    let (buffer, page) = draw(view, state, 0, W, H, theme());
    (text(&buffer), page)
}
