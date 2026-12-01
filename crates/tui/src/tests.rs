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
mod commands;
mod narrow;
mod onboarding;
mod round2;
mod selection;
mod subagents;
mod text_layout;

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

/// A Claude SDK item: a reply, or an exploration Read of `path`.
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
        kind: Kind::ClaudeSdk as i32,
        body: body.encode_to_vec(),
        at_ms: order as i64 * 1_000,
        ..Item::default()
    }
}

fn snapshot(phase: Phase, body: Vec<u8>, queue: Vec<wire::QueuedInput>) -> Msg {
    event(session_event::Of::Snapshot(wire::Snapshot {
        kind: Kind::ClaudeSdk as i32,
        body,
        status: wire::AgentStatus::in_phase(phase),
        queue,
        capabilities: Some(Box::new(wire::AgentCapabilities::claude_sdk())),
        ..wire::Snapshot::default()
    }))
}

/// A Claude SDK snapshot in `phase` whose agent runs `jobs`.
fn jobs_snapshot(phase: Phase, body: Vec<u8>, jobs: wire::BackgroundJobs) -> Msg {
    let Msg::Event(mut event) = snapshot(phase, body, vec![]) else {
        unreachable!()
    };
    if let Some(session_event::Of::Snapshot(snapshot)) = &mut event.of {
        snapshot.jobs = Some(jobs);
    }
    Msg::Event(event)
}

/// A live Claude SDK chat holding `items`, caught up.
fn chat(items: Vec<Item>) -> SessionState {
    let mut state = SessionState::new(
        fixtures::agent(Kind::ClaudeSdk),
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

// --- layout from the anchor ------------------------------------------------

#[test]
fn the_feed_follows_the_newest_row() {
    let state = chat(replies(1, 60));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (screen, page) = feed(&mut view, &state);
    assert!(screen.contains("reply number 60"), "{screen}");
    assert!(!screen.contains("reply number 1\n"), "{screen}");
    assert!(!page, "order one is held: nothing older to fetch");
}

#[test]
fn fewer_than_a_page_of_held_rows_above_the_screen_asks_for_an_older_page() {
    // Orders 51..=70 held, older history exists.
    let state = chat(replies(51, 70));
    assert!(state.transcript().has_older());
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (_, page) = feed(&mut view, &state);
    assert!(page);
    // Once asked, it waits for the window to grow before asking again.
    view.page_sent(&state);
    let (_, page) = feed(&mut view, &state);
    assert!(!page);

    // A page's worth above the screen: no fetch.
    let state = chat(replies(51, 200));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (_, page) = feed(&mut view, &state);
    assert!(!page);
}

#[test]
fn a_scrolled_reader_keeps_its_place_as_rows_arrive() {
    let mut state = chat(replies(1, 60));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    feed(&mut view, &state);
    view.key(&state, key(KeyCode::PageUp), theme());
    assert!(matches!(view.anchor, Anchor::Top { .. }));
    assert_eq!(tell(&mut view, &mut state), Some(false));
    let (before, _) = feed(&mut view, &state);
    assert!(before.contains("↓ Jump to Bottom"), "{before}");
    for order in 61..=65 {
        state.update(event(session_event::Of::Item(item(order, None))));
    }
    assert_eq!(
        state.transcript().head(),
        Some(60),
        "arrivals are held apart"
    );
    let (after, _) = feed(&mut view, &state);
    let top = |screen: &str| {
        screen
            .lines()
            .skip(2)
            .take(10)
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(top(&before), top(&after));
    assert!(after.contains("↓ 5 new"), "{after}");
    view.key(
        &state,
        KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL),
        theme(),
    );
    assert_eq!(view.anchor, Anchor::Bottom);
    assert_eq!(tell(&mut view, &mut state), Some(true));
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("reply number 65"), "{screen}");
}

#[test]
fn the_view_tells_the_session_once_when_the_reader_leaves_and_once_when_it_returns() {
    let mut state = chat(replies(1, 60));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    feed(&mut view, &state);
    assert_eq!(tell(&mut view, &mut state), None, "a chat opens following");
    view.key(&state, key(KeyCode::PageUp), theme());
    assert_eq!(tell(&mut view, &mut state), Some(false));
    view.key(&state, key(KeyCode::PageUp), theme());
    assert_eq!(tell(&mut view, &mut state), None);
    assert!(!state.following());
    // Sending a prompt is a return to the newest row.
    typed(&mut view, &state, "go on");
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    assert!(matches!(effects.as_slice(), [ChatEffect::Prompt { .. }]));
    assert_eq!(tell(&mut view, &mut state), Some(true));
    assert!(state.following());
}

#[test]
fn a_following_chat_under_live_rows_issues_no_page() {
    // A long chat opened on its 40-row tail pages ahead once, then holds.
    let mut state = chat(replies(961, 1000));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (_, page) = feed(&mut view, &state);
    assert!(page);
    view.page_sent(&state);
    let epoch = state.epoch();
    state.update(Msg::Entries {
        entries: item_entries(replies(921, 960)),
        exhausted: false,
        epoch,
    });
    // Replies and runs of reads flood in; the window trims at its cap and
    // the view never asks for a page it would trim again.
    for order in 1001..=1600 {
        // Long runs collapse to a row each, so a full window can draw fewer
        // rows than a page above the screen.
        let read = order % 160 >= 10;
        let row = item(order, read.then_some("src/lib.rs"));
        state.update(event(session_event::Of::Item(row)));
        let (_, page) = feed(&mut view, &state);
        assert!(!page, "a page asked while following at {order}");
        assert!(state.transcript().len() <= crate::chat::layout::CAP as usize);
    }
    assert_eq!(state.transcript().head(), Some(1600));
}

#[test]
fn scrolling_down_past_the_newest_row_follows_again() {
    let state = chat(replies(1, 60));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    feed(&mut view, &state);
    view.key(&state, key(KeyCode::PageUp), theme());
    feed(&mut view, &state);
    for _ in 0..3 {
        view.key(&state, key(KeyCode::PageDown), theme());
        feed(&mut view, &state);
    }
    assert_eq!(view.anchor, Anchor::Bottom);
}

// --- permissions and modes ------------------------------------------------

/// A fixture's last frame where the agent's catalogue is held and its
/// snapshot names `permission`, with a fresh view drawn over it.
fn offering(kind: Kind, name: &str, pred: impl Fn(&SessionState) -> bool) -> SessionState {
    fixtures::frame_where(kind, name, |state| {
        !state.agent_state().permissions.is_empty() && pred(state)
    })
    .0
}

/// The same chat with its Codex snapshot replaced: the body and the
/// permission and mode given, the model and catalogue kept.
fn codex_settings(
    mut state: SessionState,
    body: wire::CodexSnapshot,
    permission: &str,
    mode: &str,
) -> SessionState {
    let agent = state.agent_state();
    state.update(event(session_event::Of::Snapshot(wire::Snapshot {
        kind: Kind::Codex as i32,
        body: body.encode_to_vec(),
        status: Some(Box::new(wire::AgentStatus {
            phase: Phase::Idle as i32,
            settings: Some(wire::AgentSettings {
                model: agent.model.clone(),
                permission: Some(permission.into()),
                mode: Some(mode.into()),
                ..wire::AgentSettings::default()
            }),
            ..wire::AgentStatus::default()
        })),
        model_name: agent.model_name.clone(),
        revision: agent.revision + 1,
        catalogue: agent.catalogue.clone(),
        capabilities: Some(Box::new(wire::AgentCapabilities::codex(
            wire::Platform::here(),
        ))),
        ..wire::Snapshot::default()
    })));
    state
}

/// The settings input a key sent, if it sent one.
fn sent(effects: &[ChatEffect]) -> Option<wire::KindInput> {
    match effects {
        [ChatEffect::Answer(input)] => input.decode_body(),
        _ => None,
    }
}

/// Headless Claude holds plan and its permission in one setting, so
/// Shift+Tab steps one cycle through both, as Claude's own does: from
/// accept edits it moves into plan, a mode, and the composer names the key
/// as the permission's. The edge names a permission other than its normal
/// one.
#[test]
fn shift_tab_moves_claude_to_the_next_permission_that_still_asks() {
    let state = offering(Kind::ClaudeSdk, "recorded_controls", |state| {
        state.agent_state().permission.as_deref() == Some("acceptEdits")
    });
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("shift+tab permission"), "{screen}");
    assert!(screen.contains(" accept edits ─╯"), "{screen}");
    let effects = view.key(&state, key(KeyCode::BackTab), theme());
    let Some(wire::KindInput::ClaudeSdk(wire::ClaudeSdkInput {
        of: Some(wire::claude_sdk_input::Of::Mode(mode)),
    })) = sent(&effects)
    else {
        panic!("{effects:?}");
    };
    assert_eq!(mode.value, "plan", "the one after accept edits");
}

/// Codex offers modes, so Shift+Tab moves through them; its permission
/// changes from the settings key, Ctrl+S then p.
#[test]
fn codex_moves_mode_with_shift_tab_and_permission_from_the_settings_key() {
    let state = offering(Kind::Codex, "offered", |_| true);
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("shift+tab mode"), "{screen}");
    let effects = view.key(&state, key(KeyCode::BackTab), theme());
    let Some(wire::KindInput::Codex(wire::CodexInput {
        of: Some(wire::codex_input::Of::Mode(mode)),
    })) = sent(&effects)
    else {
        panic!("{effects:?}");
    };
    assert_eq!(
        mode.value, "plan",
        "from the normal mode, unsaid until Codex says"
    );

    view.key(&state, ctrl('s'), theme());
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("p permission"), "{screen}");
    view.key(&state, key(KeyCode::Char('p')), theme());
    let (screen, _) = feed(&mut view, &state);
    for words in [
        "read only",
        "ask",
        "auto",
        "full access",
        "acts without asking",
    ] {
        assert!(screen.contains(words), "{words}: {screen}");
    }
    view.key(&state, key(KeyCode::Up), theme());
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    let Some(wire::KindInput::Codex(wire::CodexInput {
        of: Some(wire::codex_input::Of::Permission(permission)),
    })) = sent(&effects)
    else {
        panic!("{effects:?}");
    };
    assert_eq!(permission.value, "read-only");

    let planning = codex_settings(
        state.clone(),
        wire::CodexSnapshot {
            approval_policy: Some("never".into()),
            ..Default::default()
        },
        "full-access",
        "plan",
    );
    let (screen, _) = feed(&mut ChatView::new(b"agent".to_vec(), 0, false), &planning);
    assert!(screen.contains("· full access · plan"), "{screen}");
}

/// Headless Claude's permission and whether it plans are two settings,
/// and Ctrl+S then p opens one picker with a section for each, its
/// current values marked: the key line names the permission, a pick in the mode
/// section sends the mode, and one in the permission section the
/// permission, though both sections hold a `default`.
#[test]
fn claudes_permission_key_opens_its_permission_and_mode() {
    let state = offering(Kind::ClaudeSdk, "recorded_controls", |state| {
        state.agent_state().permission.as_deref() == Some("acceptEdits")
    });
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    feed(&mut view, &state);
    view.key(&state, ctrl('s'), theme());
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("p permission"), "{screen}");
    view.key(&state, key(KeyCode::Char('p')), theme());
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("╭─ Permission and mode"), "{screen}");
    assert!(screen.contains("accept edits ✓"), "{screen}");
    assert!(screen.contains("normal ✓"), "{screen}");
    let plan = crate::tests::acp::number_of(&screen, "plan");
    let effects = view.key(&state, key(KeyCode::Char(plan)), theme());
    let Some(wire::KindInput::ClaudeSdk(wire::ClaudeSdkInput {
        of: Some(wire::claude_sdk_input::Of::Mode(mode)),
    })) = sent(&effects)
    else {
        panic!("{effects:?}");
    };
    assert_eq!(mode.value, "plan");

    view.key(&state, ctrl('s'), theme());
    view.key(&state, key(KeyCode::Char('p')), theme());
    let (screen, _) = feed(&mut view, &state);
    let ask = crate::tests::acp::number_of(&screen, "ask");
    let effects = view.key(&state, key(KeyCode::Char(ask)), theme());
    let Some(wire::KindInput::ClaudeSdk(wire::ClaudeSdkInput {
        of: Some(wire::claude_sdk_input::Of::Permission(permission)),
    })) = sent(&effects)
    else {
        panic!("{effects:?}");
    };
    assert_eq!(permission.value, "default");
}

/// New Agent's p opens the same picker for Claude: a mode picked there is
/// the new agent's mode, and a permission picked while it is to plan
/// starts it not planning, as choosing one leaves plan in a chat.
#[test]
fn a_new_claudes_permission_key_opens_its_permission_and_mode() {
    let fleet = home_fleet();
    let mut home = new_home();
    home.key(&fleet, key(KeyCode::Char('n')));
    home_screen(&mut home, &fleet, theme());
    home.open_setup()
        .unwrap()
        .offer(b"a", "claude", &[1; 32], &claude_offer());
    home.key(&fleet, ctrl('s'));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(screen.contains("p permission"), "{screen}");
    home.key(&fleet, key(KeyCode::Char('p')));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(screen.contains("╭─ Permission and mode"), "{screen}");
    home.key(
        &fleet,
        key(KeyCode::Char(crate::tests::acp::number_of(&screen, "plan"))),
    );
    let setup = home.open_setup().unwrap();
    assert_eq!(setup.mode.as_deref(), Some("plan"));
    home.key(&fleet, ctrl('s'));
    home.key(&fleet, key(KeyCode::Char('p')));
    let screen = home_screen(&mut home, &fleet, theme());
    home.key(
        &fleet,
        key(KeyCode::Char(crate::tests::acp::number_of(
            &screen,
            "accept edits",
        ))),
    );
    let setup = home.open_setup().unwrap();
    assert_eq!(
        (setup.permission.as_deref(), setup.mode.as_deref()),
        (Some("acceptEdits"), None)
    );
}

/// Terminal Claude's permissions are reached only by its own cycle key:
/// Shift+Tab presses it, and Ctrl+S then p says so.
#[test]
fn terminal_claude_keeps_its_cycle_key() {
    let state = offering(Kind::ClaudePty, "recorded_mode_cycle", |state| {
        state.agent_state().permission.is_some()
    });
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("shift+tab permission"), "{screen}");
    let effects = view.key(&state, key(KeyCode::BackTab), theme());
    let Some(wire::KindInput::ClaudePty(wire::ClaudePtyInput {
        of: Some(wire::claude_pty_input::Of::CyclePermissionMode(_)),
    })) = sent(&effects)
    else {
        panic!("{effects:?}");
    };
    view.key(&state, ctrl('s'), theme());
    let effects = view.key(&state, key(KeyCode::Char('p')), theme());
    assert!(
        matches!(effects.as_slice(), [ChatEffect::Notice(words)] if words.contains("cycling")),
        "{effects:?}"
    );
}

// --- asks ------------------------------------------------------------------

fn body_name(body: &AskBody) -> &'static str {
    match body {
        AskBody::Command { .. } => "command",
        AskBody::Edit { .. } => "edit",
        AskBody::Tool { .. } => "tool",
        AskBody::Question(_) => "question",
        AskBody::Plan { .. } => "plan",
        AskBody::Form { .. } => "form",
        AskBody::Link { .. } => "link",
        AskBody::Access { .. } => "access",
        AskBody::Unanswerable { .. } => "unanswerable",
    }
}

/// A Claude SDK chat asking something this build cannot read.
fn unanswerable() -> SessionState {
    let body = wire::ClaudeSnapshot {
        asks: vec![wire::ClaudeAsk {
            key: "menu-1".into(),
            body: Some(wire::claude_ask::Body::Unanswerable(
                wire::UnanswerableAsk {
                    reason: String::new(),
                },
            )),
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut state = chat(replies(1, 3));
    state.update(snapshot(Phase::NeedsYou, body.encode_to_vec(), vec![]));
    state
}

/// Every kind of ask takes the composer's box, and the keys under it say
/// how to stop the turn when one is running (not under a Codex plan,
/// proposed as its turn ended).
#[test]
fn every_ask_body_draws_in_the_box_with_the_way_to_stop() {
    let mut seen = HashSet::new();
    let mut check = |state: &SessionState, at: i64, label: &str| {
        let Some(card) = ask_card(state) else {
            return;
        };
        if card.state != CardState::Open {
            return;
        }
        seen.insert(body_name(&card.body));
        let mut view = ChatView::new(b"agent".to_vec(), at, false);
        let (buffer, _) = draw(&mut view, state, at, 120, 60, theme());
        let screen = text(&buffer);
        assert!(screen.contains("╭"), "{label}: {screen}");
        assert_eq!(
            screen.contains("ctrl+x interrupt"),
            card.stops_turn,
            "{label}: {screen}"
        );
    };
    for (kind, dir) in [
        (Kind::ClaudePty, "claude_pty"),
        (Kind::ClaudeSdk, "claude_sdk"),
        (Kind::Codex, "codex"),
    ] {
        let fixtures = source_tree::crate_dir!()
            .join("../interpret/fixtures")
            .join(dir);
        let mut names: Vec<String> = std::fs::read_dir(&fixtures)
            .unwrap()
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                (path.extension()? == "json")
                    .then(|| path.file_stem().unwrap().to_string_lossy().into_owned())
            })
            .collect();
        names.sort();
        for name in names {
            if name.starts_with("inject_") {
                continue;
            }
            for (label, state, at) in fixtures::frames(kind, &name) {
                check(&state, at, &format!("{dir}/{name} {label}"));
            }
        }
    }
    check(&unanswerable(), 0, "authored unanswerable");
    let mut seen: Vec<_> = seen.into_iter().collect();
    seen.sort_unstable();
    assert_eq!(
        seen,
        [
            "access",
            "command",
            "edit",
            "form",
            "link",
            "plan",
            "question",
            "tool",
            "unanswerable"
        ]
    );
}

#[test]
fn ctrl_x_stops_the_turn_while_an_ask_waits() {
    let (state, at) = fixtures::Named::CodexApproval.state();
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    draw(&mut view, &state, at, W, H, theme());
    assert_eq!(
        view.key(&state, ctrl('x'), theme()),
        vec![ChatEffect::Interrupt]
    );
}

#[test]
fn the_likely_choice_answers_in_the_kinds_own_arm() {
    let (state, at) = fixtures::Named::CodexApproval.state();
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    match effects.as_slice() {
        [ChatEffect::Answer(input)] => {
            assert!(
                matches!(input.decode_body(), Some(wire::KindInput::Codex(_))),
                "{input:?}"
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_unanswerable_ask_offers_the_terminal_and_stop() {
    let state = unanswerable();
    let mut view = ChatView::new(b"agent".to_vec(), 0, true);
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(screen.contains("Can't answer this here"), "{screen}");
    assert!(screen.contains("Open Claude's terminal"), "{screen}");
    assert!(screen.contains("ctrl+x interrupt"), "{screen}");
    assert_eq!(
        view.key(&state, key(KeyCode::Enter), theme()),
        vec![ChatEffect::RawAttach]
    );
    assert_eq!(
        view.key(&state, ctrl('x'), theme()),
        vec![ChatEffect::Interrupt]
    );
}

#[test]
fn a_denial_takes_a_note_that_goes_back_to_the_agent() {
    let (state, at) = fixtures::Named::ClaudePermissionAsk.state();
    let card = ask_card(&state).unwrap();
    assert!(
        card.choices.iter().any(|choice| choice.takes_note),
        "Claude's deny takes a note"
    );
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    // Esc reaches the way out; Tab opens its note.
    assert!(view.key(&state, key(KeyCode::Esc), theme()).is_empty());
    assert!(view.key(&state, key(KeyCode::Tab), theme()).is_empty());
    typed(&mut view, &state, "use cargo clean");
    let (buffer, _) = draw(&mut view, &state, at, W, H, theme());
    assert!(
        text(&buffer).contains("No: use cargo clean"),
        "{}",
        text(&buffer)
    );
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    let [ChatEffect::Answer(input)] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    let Some(wire::KindInput::ClaudeSdk(wire::ClaudeSdkInput {
        of: Some(wire::claude_sdk_input::Of::Answer(answer)),
    })) = input.decode_body()
    else {
        panic!("{input:?}");
    };
    let decoded = answer;
    let Some(wire::claude_answer::Of::Permission(wire::PermissionAnswer {
        of: Some(wire::permission_answer::Of::Deny(deny)),
    })) = decoded.of
    else {
        panic!("{decoded:?}");
    };
    assert_eq!(deny.note, "use cargo clean");
}

/// An ask Claude says must not be approved by a stray key opens on its
/// refusal and takes no digit: a 1 answers nothing, and Enter refuses.
#[test]
fn an_ask_that_defaults_to_no_opens_on_deny_and_takes_no_digit() {
    let (state, at) = fixtures::frame_where(Kind::ClaudeSdk, "flagged_ask", |state| {
        ask_card(state).is_some()
    });
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    assert!(
        view.key(&state, key(KeyCode::Char('1')), theme())
            .is_empty(),
        "a digit answers nothing"
    );
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    let [ChatEffect::Answer(input)] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    let Some(wire::KindInput::ClaudeSdk(wire::ClaudeSdkInput {
        of: Some(wire::claude_sdk_input::Of::Answer(answer)),
    })) = input.decode_body()
    else {
        panic!("{input:?}");
    };
    assert!(
        matches!(
            answer.of,
            Some(wire::claude_answer::Of::Permission(
                wire::PermissionAnswer {
                    of: Some(wire::permission_answer::Of::Deny(_)),
                }
            ))
        ),
        "{answer:?}"
    );
}

/// docs/TERMINAL.md: when the agent waits on you "the ask takes over the
/// composer's box ... the draft waits behind it and comes back after".
#[test]
fn a_draft_typed_before_an_ask_waits_behind_it_and_comes_back_after() {
    let idle = chat(vec![]);
    let (asking, at) = fixtures::Named::ClaudePermissionAsk.state();
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    typed(&mut view, &idle, "I have ");
    // The ask opens; its first choice is answered by number.
    let effects = view.key(&asking, key(KeyCode::Char('1')), theme());
    assert!(
        matches!(effects.as_slice(), [ChatEffect::Answer(_)]),
        "{effects:?}"
    );
    assert_eq!(
        view.editor.text(),
        "I have ",
        "the draft waited behind the ask"
    );
}

#[test]
fn questions_answer_through_steps_and_a_review() {
    let (state, at) = fixtures::frame_where(
        Kind::ClaudeSdk,
        "recorded_question_every_shape",
        |state| matches!(ask_card(state).map(|card| card.body), Some(AskBody::Question(questions)) if questions.len() > 1),
    );
    let Some(AskBody::Question(questions)) = ask_card(&state).map(|card| card.body) else {
        unreachable!()
    };
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    let mut sent = None;
    for question in &questions {
        if question.multi_select {
            view.key(&state, key(KeyCode::Char(' ')), theme());
        }
        let effects = view.key(&state, key(KeyCode::Enter), theme());
        assert!(effects.is_empty(), "{effects:?}");
    }
    let (buffer, _) = draw(&mut view, &state, at, 120, 60, theme());
    assert!(text(&buffer).contains("Send answers"), "{}", text(&buffer));
    for effect in view.key(&state, key(KeyCode::Enter), theme()) {
        if let ChatEffect::Answer(input) = effect {
            sent = Some(input);
        }
    }
    let input = sent.expect("the review sends the answers");
    let Some(wire::KindInput::ClaudeSdk(wire::ClaudeSdkInput {
        of: Some(wire::claude_sdk_input::Of::Answer(answer)),
    })) = input.decode_body()
    else {
        panic!("{input:?}");
    };
    let decoded = answer;
    let Some(wire::claude_answer::Of::Question(answers)) = decoded.of else {
        panic!("{decoded:?}");
    };
    assert_eq!(answers.answers.len(), questions.len());
}

#[test]
fn a_form_submits_what_was_typed() {
    let (state, at) =
        fixtures::frame_where(Kind::ClaudeSdk, "recorded_elicitation_accepted", |state| {
            matches!(
                ask_card(state).map(|card| card.body),
                Some(AskBody::Form { .. })
            )
        });
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    // The one field takes the typing; Enter submits it.
    typed(&mut view, &state, "ada/amux");
    let (buffer, _) = draw(&mut view, &state, at, 120, 60, theme());
    assert!(text(&buffer).contains("› ada/amux"), "{}", text(&buffer));
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    let [ChatEffect::Answer(input)] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    let Some(wire::KindInput::ClaudeSdk(wire::ClaudeSdkInput {
        of: Some(wire::claude_sdk_input::Of::Answer(answer)),
    })) = input.decode_body()
    else {
        panic!("{input:?}");
    };
    let decoded = answer;
    let Some(wire::claude_answer::Of::Form(form)) = decoded.of else {
        panic!("{decoded:?}");
    };
    let content: serde_json::Value = serde_json::from_slice(&form.content_json).unwrap();
    assert!(content.to_string().contains("ada/amux"), "{content}");
}

#[test]
fn an_unconfirmed_answer_offers_resend_and_discard() {
    let (mut state, at) = fixtures::Named::CodexApproval.state();
    let card = ask_card(&state).unwrap();
    let mut input = ui_view::answer_input(&card, &card.choices[0].answer, "").unwrap();
    input.input_id = b"answer-1".to_vec();
    state.update(Msg::Send(input));
    state.update(Msg::Sent(b"answer-1".to_vec(), InputOutcome::Lost));
    assert_eq!(ask_card(&state).unwrap().state, CardState::NotConfirmed);
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    let (buffer, _) = draw(&mut view, &state, at, W, H, theme());
    assert!(text(&buffer).contains("r resend · d discard"));
    assert_eq!(
        view.key(&state, key(KeyCode::Char('r')), theme()),
        vec![ChatEffect::Resend {
            id: b"answer-1".to_vec()
        }]
    );
    assert_eq!(
        view.key(&state, key(KeyCode::Char('d')), theme()),
        vec![ChatEffect::Discard {
            id: b"answer-1".to_vec()
        }]
    );
}

/// An answer its host could not be reached for never left: the card is
/// open again to answer, and says it was not sent because the host is
/// away. Nothing holds it or sends it later.
#[test]
fn an_answer_refused_because_its_host_is_away_opens_the_card_again() {
    let (mut state, at) = fixtures::Named::CodexApproval.state();
    let card = ask_card(&state).unwrap();
    let mut input = ui_view::answer_input(&card, &card.choices[0].answer, "").unwrap();
    input.input_id = b"answer-1".to_vec();
    state.update(Msg::Send(input));
    state.update(Msg::Sent(
        b"answer-1".to_vec(),
        InputOutcome::NotSent { detail: None },
    ));
    assert_eq!(
        ask_card(&state).unwrap().state,
        CardState::Rejected(ui_state::Refusal::of(
            ui_state::RefusalReason::HostUnreachable
        ))
    );
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    let (buffer, _) = draw(&mut view, &state, at, 80, 24, theme());
    let screen = text(&buffer);
    assert!(
        screen.contains("Not sent: its device is away"),
        "the card does not say why its answer did not go:\n{screen}"
    );
}

// --- the composer ----------------------------------------------------------

/// A draft is taken at any time, but Enter sends it only once the chat is
/// current: before then nothing goes, the words stay in the composer and
/// its top edge says why. Caught up, the same Enter sends it.
#[test]
fn a_draft_is_taken_any_time_and_sent_only_once_the_chat_is_current() {
    let mut state = SessionState::new(
        fixtures::agent(Kind::ClaudeSdk),
        crate::chat::layout::CAP as usize,
    );
    state.update(Msg::Connection(ui_state::Connection::Live));
    state.update(snapshot(Phase::Idle, vec![], vec![]));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    typed(&mut view, &state, "hello");
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    assert!(text(&buffer).contains("catching up"), "{}", text(&buffer));
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    assert_eq!(effects, vec![], "Enter sent while catching up");
    assert_eq!(view.editor.text(), "hello", "the draft left the composer");
    state.update(caught_up(0));
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    assert_eq!(
        effects,
        vec![ChatEffect::Prompt {
            text: "hello".into(),
            attachments: vec![]
        }]
    );
    assert!(view.editor.is_empty());
}

/// An agent whose account needs signing in says how above a composer that
/// still sends: someone who signed in elsewhere tries again by sending, and
/// the provider's next good answer clears the notice.
#[test]
fn a_signed_out_agent_says_how_to_sign_in_and_still_sends() {
    let (_, state, at) = fixtures::frames(Kind::ClaudeSdk, "recorded_sign_in_problem")
        .pop()
        .expect("the recording has frames");
    assert!(
        ui_view::sign_in(&state).is_some(),
        "the recording ends needing a sign-in"
    );
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    typed(&mut view, &state, "check the links");
    let (buffer, _) = draw(&mut view, &state, at, W, H, theme());
    let screen = text(&buffer);
    assert!(screen.contains("Claude needs you to sign in"), "{screen}");
    assert!(screen.contains("/login"), "{screen}");
    assert!(
        screen.contains("Signed in elsewhere? Send a message to try again."),
        "{screen}"
    );
    assert!(
        screen.contains("check the links"),
        "the draft is not shown: {screen}"
    );
    assert_eq!(
        view.key(&state, key(KeyCode::Enter), theme()),
        vec![ChatEffect::Prompt {
            text: "check the links".into(),
            attachments: vec![]
        }]
    );
}

#[test]
fn an_exited_entry_offers_resume_with_the_draft() {
    let mut state = chat(replies(1, 3));
    let mut exited = fixtures::agent(Kind::ClaudeSdk);
    exited.lifecycle = wire::Lifecycle::Exited as i32;
    exited.exit = Some(wire::IncarnationEnd {
        cause: wire::ExitCause::Finished as i32,
        detail: None,
    });
    state.update(Msg::Entry(exited));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(screen.contains("Enter resumes"), "{screen}");
    // A one-shot agent that ended after its turn finished.
    assert!(screen.contains("finished"), "{screen}");
    assert!(!screen.contains("exited · finished"), "{screen}");
    typed(&mut view, &state, "carry on");
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    assert!(text(&buffer).contains("enter resume"));
    assert_eq!(
        view.key(&state, key(KeyCode::Enter), theme()),
        vec![ChatEffect::Resume {
            text: "carry on".into(),
            attachments: vec![]
        }]
    );
}

fn prompt(id: &[u8], words: &str) -> wire::Input {
    let mut input = ui_runtime::inputs::prompt(Kind::ClaudeSdk, words, vec![]).unwrap();
    input.input_id = id.to_vec();
    input
}

#[test]
fn an_unconfirmed_prompt_offers_resend_and_discard() {
    let mut state = chat(replies(1, 3));
    state.update(Msg::Send(prompt(b"p1", "did this land")));
    state.update(Msg::Sent(b"p1".to_vec(), InputOutcome::Lost));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(screen.contains("did this land"), "{screen}");
    assert!(screen.contains("may not have arrived"), "{screen}");
    view.key(&state, key(KeyCode::Up), theme());
    assert_eq!(view.tray, Some(0));
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(screen.contains("[Resend] [Discard]"), "{screen}");
    assert!(
        screen.contains("enter resend   backspace discard"),
        "{screen}"
    );
    assert_eq!(
        view.key(&state, key(KeyCode::Enter), theme()),
        vec![ChatEffect::Resend { id: b"p1".to_vec() }]
    );
    view.key(&state, key(KeyCode::Up), theme());
    assert_eq!(
        view.key(&state, key(KeyCode::Backspace), theme()),
        vec![ChatEffect::Discard { id: b"p1".to_vec() }]
    );
}

#[test]
fn a_queued_prompt_can_be_withdrawn_or_sent_now() {
    let queued = wire::QueuedInput {
        input_id: b"q1".to_vec(),
        text: "and then the docs".into(),
        ..Default::default()
    };
    let mut state = chat(replies(1, 3));
    state.update(snapshot(Phase::Working, vec![], vec![queued]));
    assert_eq!(queue_rows(&state).len(), 1);
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(
        screen.contains("and then the docs") && screen.contains("queued"),
        "{screen}"
    );
    view.key(&state, key(KeyCode::Up), theme());
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(screen.contains("[Send Now] [Withdraw]"), "{screen}");
    assert!(
        screen.contains("enter send now   backspace withdraw"),
        "{screen}"
    );
    assert_eq!(
        view.key(&state, key(KeyCode::Enter), theme()),
        vec![ChatEffect::SendNow { id: b"q1".to_vec() }]
    );
    view.tray = Some(0);
    assert_eq!(
        view.key(&state, key(KeyCode::Backspace), theme()),
        vec![ChatEffect::Withdraw {
            id: b"q1".to_vec(),
            text: "and then the docs".into(),
            attachments: vec![]
        }]
    );
}

/// A queued prompt that carried a review, withdrawn, comes back to the
/// composer without the review, as a refused one does: its comments are
/// still drafts on the agent's host, so the chip is back and the next send
/// carries one review read afresh, never the old one beside a new one.
#[test]
fn a_withdrawn_prompt_comes_back_without_the_review_it_carried() {
    let mut state = chat(replies(1, 3));
    let mut agent = state.agent().clone();
    wire::experimental::REVIEW_ROW.put(
        &mut agent.experimental,
        &wire::experimental::ReviewRowEntry {
            drafts: 1,
            counter: 4,
            moved: false,
            review_id: b"review".to_vec(),
        },
    );
    state.update(Msg::Entry(agent));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let chip = |view: &mut ChatView, state: &SessionState| {
        let (buffer, _) = draw(view, state, 0, W, H, theme());
        text(&buffer).contains("[review · 1 comment ✕]")
    };
    assert!(chip(&mut view, &state));
    typed(&mut view, &state, "have a look");
    assert!(matches!(
        view.key(&state, key(KeyCode::Enter), theme()).as_slice(),
        [ChatEffect::PromptWithReview { .. }]
    ));
    assert!(!chip(&mut view, &state), "the send took the chip");

    // The prompt waits in the queue, with the review and a note it carried.
    let summary = wire::experimental::ReviewSummary {
        id: b"review".to_vec(),
        snapshot: "5".repeat(40),
        ..Default::default()
    };
    let draft = wire::experimental::ReviewerComment {
        id: b"d1".to_vec(),
        text: "say why".into(),
        revision: 1,
        ..Default::default()
    };
    let review = ui_view::sent_review::attachment(&summary, &[draft]);
    let note = wire::Attachment {
        of: Some(wire::attachment::Of::Text(wire::InlineText {
            name: "note".into(),
            text: "kept".into(),
        })),
        ..Default::default()
    };
    let queued = wire::QueuedInput {
        input_id: b"q1".to_vec(),
        text: format!("have a look {}", attachments::PLACEHOLDER),
        attachments: vec![note.clone(), review],
        ..Default::default()
    };
    state.update(snapshot(Phase::Working, vec![], vec![queued]));
    view.tray = Some(0);
    let effects = view.key(&state, key(KeyCode::Backspace), theme());
    let [
        ChatEffect::Withdraw {
            text: words,
            attachments,
            ..
        },
    ] = effects.as_slice()
    else {
        panic!("a withdrawal: {effects:?}");
    };
    // The host took it back: the app hands the prompt to the composer.
    view.take_back(words, attachments.clone());
    assert_eq!(view.editor.attachments(), [note], "the review stays behind");
    assert!(view.editor.text().starts_with("have a look"));
    assert!(
        chip(&mut view, &state),
        "the chip is back for the next send"
    );
}

#[test]
fn a_steered_prompt_reads_sending_into_this_turn_until_its_reflection() {
    let queued = wire::QueuedInput {
        input_id: b"q1".to_vec(),
        text: "use the other file".into(),
        steer: true,
        ..Default::default()
    };
    let mut state = chat(replies(1, 3));
    state.update(snapshot(Phase::Working, vec![], vec![queued]));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(
        screen.contains("use the other file") && screen.contains("sending into this turn"),
        "{screen}"
    );
}

/// A pasted file is an image only if its bytes are one both providers read
/// natively, typed by the bytes: a PNG with no extension is a PNG, and a
/// file named `.png` that is not one is a file.
#[test]
fn a_pasted_file_is_an_image_by_its_bytes() {
    let state = chat(replies(1, 3));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let dir = tempfile::tempdir().unwrap();
    let mut pasted = |name: &str, bytes: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        match view.paste(&state, ClipboardContent::Path(path)).unwrap() {
            Some(ChatEffect::Attach { mime, .. }) => mime,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(pasted("screenshot", b"\x89PNG\r\n\x1a\n"), "image/png");
    assert!(!pasted("fake.png", b"not a picture").starts_with("image/"));
    let _ = state;
}

#[test]
fn ctrl_v_attaches_a_file_through_put_blob() {
    let state = chat(replies(1, 3));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    assert_eq!(
        view.key(&state, ctrl('v'), theme()),
        vec![ChatEffect::Paste]
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    std::fs::write(&path, b"\x89PNG\r\n\x1a\n").unwrap();
    let effect = view.paste(&state, ClipboardContent::Path(path)).unwrap();
    assert_eq!(
        effect,
        Some(ChatEffect::Attach {
            name: "shot.png".into(),
            mime: "image/png".into(),
            bytes: b"\x89PNG\r\n\x1a\n".to_vec()
        })
    );
    typed(&mut view, &state, "see ");
    view.attach_blob(
        &state,
        wire::BlobRef {
            hash: vec![7; 32],
            name: "shot.png".into(),
            mime: "image/png".into(),
            size: 9,
        },
    );
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    assert!(
        text(&buffer).contains("see [shot.png · 9 B]"),
        "{}",
        text(&buffer)
    );
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    let [ChatEffect::Prompt { text, attachments }] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    assert_eq!(text, &format!("see {}", attachments::PLACEHOLDER));
    assert!(matches!(
        attachments[0].of,
        Some(wire::attachment::Of::Image(_))
    ));
}

// --- Detached and Reset ----------------------------------------------------

/// A chat whose host is away keeps its rows and says the host is away and
/// the chat not current, and keeps what is being typed.
#[test]
fn detached_keeps_the_rows_and_the_draft() {
    let mut state = chat(replies(1, 5));
    state.update(Msg::Host(wire::HostEntry {
        host: Some(wire::Host {
            host_id: b"host".to_vec(),
            name: "studio".into(),
            ..Default::default()
        }),
        ..Default::default()
    }));
    state.update(event(session_event::Of::Detached(wire::Detached {})));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    typed(&mut view, &state, "still typing");
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(screen.contains("studio away · not current"), "{screen}");
    assert!(screen.contains("studio is away"), "{screen}");
    assert!(screen.contains("reply number 5"), "{screen}");
    // What Enter does here is decided elsewhere: nothing is sent and the
    // words stay (round2::a_prompt_sent_while_the_host_is_away_…).
    assert_eq!(view.editor.text(), "still typing");
}

/// Signed out, this machine names itself as the reason a host is out of reach:
/// the header, the placeholder, the keys under the composer and both rows
/// of the hosts overlay, never a claim about the host.
#[test]
fn a_host_out_of_reach_while_this_machine_is_signed_out_names_this_machines_sign_out() {
    let mut fleet = FleetState::new();
    let mut laptop = host(b"laptop", "laptop", Reads::Online);
    if let wire::inventory_event::Of::Host(entry) = &mut laptop {
        entry.host.get_or_insert_default().account_signed_in = Some(false);
    }
    inventory(&mut fleet, laptop);
    let mut desk = host(b"host", "desk", Reads::Offline);
    if let wire::inventory_event::Of::Host(entry) = &mut desk {
        entry.host.get_or_insert_default().account_signed_in = Some(true);
    }
    inventory(&mut fleet, desk);

    let mut state = chat(replies(1, 5));
    state.update(Msg::Host(fleet.host(b"host").unwrap().clone()));
    state.update(event(session_event::Of::Detached(wire::Detached {})));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    view.reach = ui_view::reach(&fleet, b"laptop", b"host");
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(
        screen.contains("desk away · this device is signed out"),
        "{screen}"
    );
    assert!(
        screen.contains("desk is away · this device is signed out"),
        "{screen}"
    );
    typed(&mut view, &state, "still there?");
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(
        screen.contains("can't send until this device signs in"),
        "{screen}"
    );

    let screen: Vec<String> = crate::hosts::modal_rows(&fleet, b"laptop", theme())
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect()
        })
        .collect();
    let screen = screen.join("\n");
    assert!(
        screen.contains("offline · this device is signed out"),
        "{screen}"
    );
    assert!(!screen.contains("not signed in"), "{screen}");
    // Home's top line says how to sign in again.
    let mut fleet_view = crate::home::Home::new(crate::home::Place {
        local_host: b"laptop".to_vec(),
        ..Default::default()
    });
    let screen = fleet_screen(&mut fleet_view, &fleet);
    assert!(screen.contains("signed out · amux login"), "{screen}");

    // Signed in again, the words are what they always were.
    let mut signed_in = host(b"laptop", "laptop", Reads::Online);
    if let wire::inventory_event::Of::Host(entry) = &mut signed_in {
        entry.host.get_or_insert_default().account_signed_in = Some(true);
    }
    inventory(&mut fleet, signed_in);
    view.reach = ui_view::reach(&fleet, b"laptop", b"host");
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(screen.contains("desk away · not current"), "{screen}");
    assert!(!screen.contains("signed out"), "{screen}");
}

/// A host the relay refused while the account is on the free plan is
/// away because the free plan relays nothing between hosts, and every
/// place that says it is away says so: the hosts overlay put a stale
/// direct-dial error in its place, and the chat said only "away".
#[test]
fn a_host_away_on_the_free_plan_names_the_plan() {
    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"laptop", "laptop", Reads::Online));
    let mut desk = host(b"host", "desk", Reads::Away);
    if let wire::inventory_event::Of::Host(entry) = &mut desk {
        entry.host.get_or_insert_default().account_signed_in = Some(true);
    }
    inventory(&mut fleet, desk);

    let mut state = chat(replies(1, 5));
    state.update(Msg::Host(fleet.host(b"host").unwrap().clone()));
    state.update(event(session_event::Of::Detached(wire::Detached {})));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    view.reach = ui_view::reach(&fleet, b"laptop", b"host");
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(
        screen.contains("desk away · relayed connections need Pro"),
        "{screen}"
    );
    assert!(
        screen.contains("desk is away · relayed connections need Pro"),
        "{screen}"
    );

    let rows: Vec<String> = crate::hosts::modal_rows(&fleet, b"laptop", theme())
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect()
        })
        .collect();
    let rows = rows.join("\n");
    assert!(
        rows.contains("away · relayed connections need Pro"),
        "{rows}"
    );
}

/// An empty chat caught up from its host has nothing yet, even while the
/// fleet, on its own stream, still has the host away; once its source
/// is lost the chat says the host is away.
#[test]
fn an_empty_caught_up_chat_is_not_away_by_a_lagging_fleet() {
    let mut state = chat(vec![]);
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    view.reach = ui_view::Reach::Offline(ui_view::Offline::Plain);
    let screen = text(&draw(&mut view, &state, 0, W, H, theme()).0);
    assert!(
        screen.contains("Nothing here yet. Write to the agent below to start."),
        "{screen}"
    );
    assert!(!screen.contains("device is away"), "{screen}");

    state.update(event(session_event::Of::Detached(wire::Detached {})));
    let screen = text(&draw(&mut view, &state, 0, W, H, theme()).0);
    assert!(
        screen.contains("Its device is away, and nothing of this chat is held here yet."),
        "{screen}"
    );
}

/// A host that closed its link saying it no longer trusts this machine is
/// captioned and headed with that, never with its own old sign-in.
#[test]
fn a_host_that_revoked_trust_says_so_instead_of_not_signed_in() {
    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"laptop", "laptop", Reads::Online));
    let mut desk = host(b"host", "desk", Reads::Offline);
    if let wire::inventory_event::Of::Host(entry) = &mut desk {
        entry.host.get_or_insert_default().account_signed_in = Some(false);
        entry.standing = Some(wire::host_entry::Standing::Trusted(wire::Trusted {
            reach: Some(wire::trusted::Reach::Offline(wire::Offline {
                revoked: true,
                ..Default::default()
            })),
            current: false,
        }));
    }
    inventory(&mut fleet, desk);

    let screen: Vec<String> = crate::hosts::modal_rows(&fleet, b"laptop", theme())
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect()
        })
        .collect();
    let screen = screen.join("\n");
    assert!(
        screen.contains("offline · unpaired this device"),
        "{screen}"
    );
    assert!(!screen.contains("not signed in"), "{screen}");

    let mut state = chat(replies(1, 5));
    state.update(Msg::Host(fleet.host(b"host").unwrap().clone()));
    state.update(event(session_event::Of::Detached(wire::Detached {})));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    view.reach = ui_view::reach(&fleet, b"laptop", b"host");
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(screen.contains("desk unpaired this device"), "{screen}");
    assert!(
        screen.contains("can't send until you pair again"),
        "{screen}"
    );

    // Home's top line says how to pair again, and does not count it away.
    let mut fleet_view = crate::home::Home::new(crate::home::Place {
        local_host: b"laptop".to_vec(),
        ..Default::default()
    });
    let screen = fleet_screen(&mut fleet_view, &fleet);
    assert!(
        screen.contains("desk unpaired this device · amux pair desk"),
        "{screen}"
    );
    assert!(!screen.contains("away"), "{screen}");
}

#[test]
fn a_reset_keeps_the_rows_until_caught_up_then_shows_the_newest() {
    let mut state = chat(replies(1, 60));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    feed(&mut view, &state);
    view.key(&state, key(KeyCode::PageUp), theme());
    let (before, _) = feed(&mut view, &state);

    state.update(event(session_event::Of::Reset(wire::Reset {
        generation: 1,
    })));
    state.update(snapshot(Phase::Idle, vec![], vec![]));
    for order in 200..=210 {
        let mut fresh = item(order, None);
        fresh.key = format!("fresh{order}");
        state.update(event(session_event::Of::Item(fresh)));
    }
    let (during, _) = feed(&mut view, &state);
    assert_eq!(
        before.lines().nth(5),
        during.lines().nth(5),
        "rows stay on screen"
    );
    assert!(
        during.contains("refreshing") || during.contains("catching up"),
        "{during}"
    );

    state.update(caught_up(0));
    let (after, _) = feed(&mut view, &state);
    assert_eq!(view.anchor, Anchor::Bottom);
    assert!(after.contains("reply number 210"), "{after}");
}

// --- hosts and the fleet ---------------------------------------------------

fn inventory(fleet: &mut FleetState, of: wire::inventory_event::Of) {
    fleet.update(FleetMsg::Event(Box::new(wire::InventoryEvent {
        of: Some(of),
    })));
}

/// How a test host reads.
#[derive(Clone, Copy)]
enum Reads {
    Online,
    Away,
    Offline,
    Candidate,
}

pub(crate) use crate::sessions::{offered, offered_providers};

fn host(id: &[u8], name: &str, reads: Reads) -> wire::inventory_event::Of {
    use wire::trusted::Reach;
    let trusted = |reach| wire::HostEntry {
        providers: offered_providers(),
        ..wire::HostEntry::trusted_host(id, name, reach)
    };
    wire::inventory_event::Of::Host(match reads {
        Reads::Candidate => {
            wire::HostEntry::candidate_host(id, name, vec!["192.168.1.9:4000".into()])
        }
        Reads::Online => trusted(Reach::Online(wire::Online::via(wire::RouteKind::Direct))),
        Reads::Away => trusted(Reach::Away(wire::Away {})),
        Reads::Offline => trusted(Reach::Offline(wire::Offline::default())),
    })
}

/// A host nobody paired that the named neighbors announce, each with
/// whether this machine admitted it as the cloud relay.
fn announced(id: &[u8], name: &str, by: &[(&str, bool)]) -> wire::inventory_event::Of {
    let by = by
        .iter()
        .map(|(name, relay)| wire::Host {
            host_id: name.as_bytes().to_vec(),
            name: (*name).to_owned(),
            capabilities: Some(wire::HostCapabilities {
                cloud_relay: *relay,
            }),
            ..wire::Host::default()
        })
        .collect();
    wire::inventory_event::Of::Host(wire::HostEntry {
        standing: Some(wire::host_entry::Standing::Candidate(wire::Candidate {
            announced_by: by,
            ..wire::Candidate::default()
        })),
        ..wire::HostEntry::candidate_host(id, name, Vec::new())
    })
}

#[test]
fn the_hosts_overlay_draws_trusted_hosts_and_candidates() {
    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"a", "studio", Reads::Online));
    inventory(&mut fleet, host(b"b", "laptop", Reads::Offline));
    inventory(&mut fleet, host(b"c", "den mac", Reads::Candidate));
    inventory(&mut fleet, announced(b"d", "nova", &[("s1.amux.sh", true)]));
    inventory(
        &mut fleet,
        announced(b"e", "nas", &[("studio", false), ("s1.amux.sh", true)]),
    );
    let lines = crate::hosts::modal_rows(&fleet, b"a", theme());
    let screen: Vec<String> = lines
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect()
        })
        .collect();
    let screen = screen.join("\n");
    let row = |name: &str| {
        screen
            .lines()
            .find(|line| line.trim_start().starts_with(name))
            .unwrap_or_else(|| panic!("{name}\n{screen}"))
            .to_owned()
    };
    assert!(row("laptop").ends_with("offline"), "{screen}");
    assert!(row("studio").ends_with("this device"), "{screen}");
    assert!(
        row("den mac").ends_with("found nearby · amux pair 'den mac'"),
        "{screen}"
    );
    assert!(
        row("nova").ends_with("on your account · relayed connections need Pro · amux pair nova"),
        "{screen}"
    );
    assert!(
        row("nas").ends_with("through studio · amux pair nas"),
        "a paired host pairs it on any plan: {screen}"
    );
    let studio = screen.find("studio").unwrap();
    let candidate = screen.find("den mac").unwrap();
    assert!(studio < candidate, "trusted hosts come first");
}

fn agent_row(
    id: &[u8],
    name: &str,
    phase: Phase,
    parent: Option<&[u8]>,
) -> wire::inventory_event::Of {
    wire::inventory_event::Of::Agent(wire::Agent {
        agent_id: id.to_vec(),
        host_id: b"a".to_vec(),
        kind: Kind::ClaudePty as i32,
        provider: wire::agents::CLAUDE.into(),
        name: name.into(),
        lifecycle: wire::Lifecycle::Live as i32,
        status: wire::AgentStatus::in_phase(phase),
        parent: parent.map(|parent| wire::AgentRef {
            host_id: b"a".to_vec(),
            agent_id: parent.to_vec(),
        }),
        ..Default::default()
    })
}

fn fleet_screen(view: &mut crate::home::Home, fleet: &FleetState) -> String {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(W, H)).unwrap();
    terminal
        .draw(|frame| {
            let area = frame.area();
            view.draw(frame, area, fleet, &HashMap::new(), None, 0, theme());
        })
        .unwrap();
    text(terminal.backend().buffer())
}

#[test]
fn the_fleet_says_restart_to_update_when_the_daemon_runs_another_build() {
    let mut fleet = FleetState::new();
    let mut studio = host(b"a", "studio", Reads::Online);
    if let wire::inventory_event::Of::Host(entry) = &mut studio {
        entry.host.get_or_insert_default().version = "0.8.0".into();
    }
    inventory(&mut fleet, studio);
    inventory(
        &mut fleet,
        wire::inventory_event::Of::CaughtUp(wire::CaughtUp { revision: 0 }),
    );
    let mut view = crate::home::Home::new(crate::home::Place {
        version: "0.8.0".into(),
        local_host: b"a".to_vec(),
        ..Default::default()
    });
    let screen = fleet_screen(&mut view, &fleet);
    assert!(!screen.contains("restart to update"), "{screen}");
    view.place.version = "0.7.0".into();
    let screen = fleet_screen(&mut view, &fleet);
    assert!(
        screen.contains("amux 0.8.0 running · restart to update"),
        "{screen}"
    );
}

/// This machine, `a`, starting Claude in its own terminal, as the agents
/// `agent_row` lists were started, and Codex.
fn terminal_host() -> wire::inventory_event::Of {
    wire::inventory_event::Of::Host(wire::HostEntry {
        providers: vec![
            crate::sessions::offered("claude", "Claude", Kind::ClaudePty),
            crate::sessions::offered("codex", "Codex", Kind::Codex),
        ],
        ..wire::HostEntry::trusted_host(
            b"a",
            "studio",
            wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Direct)),
        )
    })
}

fn terminal_fleet() -> FleetState {
    let mut fleet = FleetState::new();
    inventory(&mut fleet, terminal_host());
    fleet
}

#[test]
fn raw_attach_is_only_for_terminals_on_this_machine() {
    let config = crate::TuiConfig {
        working_dir: ".".into(),
        leader: 'a',
        theme: theme(),
        initial_chat: None,
        version: "0.7.0".into(),
        local_host: b"a".to_vec(),
        layout: None,
        chat_in: settings::ChatInSetting::Amux,
        system_clipboard: false,
    };
    let agent = |host: &[u8], kind: Kind| wire::Agent {
        host_id: host.to_vec(),
        kind: kind as i32,
        provider: match kind {
            Kind::Codex => wire::agents::CODEX,
            _ => wire::agents::CLAUDE,
        }
        .into(),
        ..Default::default()
    };
    let fleet = terminal_fleet();
    let refusal = |agent: &wire::Agent| crate::app::terminal_refusal(&fleet, agent, &config);
    assert_eq!(refusal(&agent(b"a", Kind::ClaudePty)), None);
    // Codex runs over a pipe on Windows, with no terminal to attach to.
    assert_eq!(
        refusal(&agent(b"a", Kind::Codex)),
        cfg!(windows).then(|| "Codex has no terminal here".to_owned())
    );
    assert!(refusal(&agent(b"a", Kind::ClaudeSdk)).is_some_and(|why| why.contains("no terminal")));
    // Every agent on another host is refused with the same reason: raw
    // attach reads the agent's directory on this machine. Home adds that
    // Enter opens its chat; a chat does not, since Enter there sends.
    for kind in [Kind::ClaudePty, Kind::Codex, Kind::ClaudeSdk] {
        assert_eq!(
            refusal(&agent(b"b", kind)),
            Some("its terminal is on another device".to_owned()),
        );
    }
}

#[test]
fn an_answered_question_row_reads_the_question_and_what_was_picked() {
    for (kind, name, row) in [
        (
            Kind::ClaudePty,
            "recorded_question_asked",
            "Which color do you prefer?\n  │   → Blue",
        ),
        (
            Kind::ClaudeSdk,
            "recorded_question_every_shape",
            "Answered 4 questions",
        ),
    ] {
        let (_, state, at) = fixtures::frames(kind, name).pop().unwrap();
        let mut view = ChatView::new(b"agent".to_vec(), at, false);
        let (buffer, _) = draw(&mut view, &state, at, W, H, theme());
        let screen = text(&buffer);
        assert!(screen.contains(row), "{name}:\n{screen}");
        if kind == Kind::ClaudeSdk {
            assert!(screen.contains("→ Hammer, Drill"), "{screen}");
            assert!(screen.contains("→ Whatever is fresh"), "{screen}");
        } else {
            assert!(screen.contains("Answered a question"), "{screen}");
        }
    }
}

// --- the agent's review page -----------------------------------------------

mod review_page {
    use ui_view::{ReviewCommentAt, ReviewRowOf, ReviewView};
    use wire::experimental::{REVIEW_ROW, ReviewRowEntry, review_edit};

    use super::*;
    use crate::chat::review::{Page, ReviewAction};

    fn press(page: &mut Page, code: KeyCode) -> ReviewAction {
        page.key(key(code))
    }

    fn type_words(page: &mut Page, words: &str) {
        for c in words.chars() {
            assert_eq!(press(page, KeyCode::Char(c)), ReviewAction::None);
        }
    }

    fn row_key(page: &Page) -> String {
        page.page().rows[page.cursor()].key.clone()
    }

    /// Steps down until the cursor is on the row `wanted` names.
    fn down_to(page: &mut Page, wanted: &str) {
        for _ in 0..200 {
            if row_key(page) == wanted {
                return;
            }
            press(page, KeyCode::Char('j'));
        }
        panic!("no row {wanted}: the cursor stopped on {}", row_key(page));
    }

    fn rows(page: &Page) -> Vec<&str> {
        page.page()
            .rows
            .iter()
            .map(|row| row.key.as_str())
            .collect()
    }

    fn screen(page: &mut Page) -> String {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(W, H)).unwrap();
        terminal
            .draw(|frame| page.draw(frame, frame.area(), None, theme()))
            .unwrap();
        text(terminal.backend().buffer())
    }

    fn put(action: &ReviewAction) -> &wire::experimental::ReviewPutComment {
        let ReviewAction::Edit { edits, .. } = action else {
            panic!("not an edit: {action:?}");
        };
        let [edit] = edits.as_slice() else {
            panic!("one edit: {edits:?}");
        };
        match &edit.of {
            Some(review_edit::Of::Put(put)) => put,
            other => panic!("not a put: {other:?}"),
        }
    }

    /// A range selected with `v` and the cursor becomes one comment on the
    /// snapshot's lines it covers; the editor closes once the host has it.
    #[test]
    fn a_range_of_lines_is_commented_as_one() {
        let mut page = crate::vocabulary::review_drafts_stale();
        down_to(&mut page, "l/src/store.rs/0/41");
        press(&mut page, KeyCode::Char('v'));
        press(&mut page, KeyCode::Char('j'));
        // The draft under line 41 is passed over on the way to line 42.
        down_to(&mut page, "l/src/store.rs/0/42");
        assert_eq!(press(&mut page, KeyCode::Char('c')), ReviewAction::None);
        type_words(&mut page, "log after the open, not before");
        let saved = press(&mut page, KeyCode::Enter);
        let put = put(&saved);
        let anchor = put.anchor.as_ref().expect("anchored");
        assert_eq!(anchor.commit, "9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b3a2f1e0d");
        assert_eq!(anchor.path, "src/store.rs");
        let lines = anchor.lines.expect("lines");
        assert_eq!((lines.start, lines.end), (41, 42));
        assert_eq!(put.text, "log after the open, not before");
        assert_eq!(put.id.len(), 16, "a fresh id for a new comment");
        // While the host has it the words wait; once it does they close.
        assert!(screen(&mut page).contains("saving…"));
        page.edited(Ok(()));
        assert!(!screen(&mut page).contains("log after the open"));
    }

    /// A comment that did not land keeps its words open, with why.
    #[test]
    fn a_comment_that_did_not_save_stays_open() {
        let mut page = crate::vocabulary::review_drafts_stale();
        down_to(&mut page, "l/src/store.rs/0/42");
        press(&mut page, KeyCode::Char('c'));
        type_words(&mut page, "why log here");
        press(&mut page, KeyCode::Enter);
        page.edited(Err("the agent's device can't be reached".into()));
        let shown = screen(&mut page);
        assert!(shown.contains("why log here"), "{shown}");
        assert!(shown.contains("not saved: the agent's device"), "{shown}");
        // Enter tries again.
        assert!(matches!(
            press(&mut page, KeyCode::Enter),
            ReviewAction::Edit { .. }
        ));
    }

    /// A file's head alone is the whole file; Enter on a draft edits it by
    /// its id, and emptied it deletes it; a sent comment is not edited.
    #[test]
    fn whole_files_drafts_and_sent_comments() {
        let mut page = crate::vocabulary::review_drafts_stale();
        page.show_file("src/store.rs");
        press(&mut page, KeyCode::Char('c'));
        type_words(&mut page, "split this file");
        let action = press(&mut page, KeyCode::Enter);
        let lines = put(&action).anchor.as_ref().unwrap().lines.unwrap();
        assert_eq!((lines.start, lines.end), (0, 0));
        page.edited(Ok(()));

        down_to(&mut page, "c/64726166742d6f70656e");
        press(&mut page, KeyCode::Enter);
        for _ in 0.."open_with_flags creates the file.".len() {
            press(&mut page, KeyCode::Backspace);
        }
        type_words(&mut page, "it creates the file.");
        let action = press(&mut page, KeyCode::Enter);
        assert_eq!(put(&action).id, b"draft-open");
        assert!(put(&action).text.ends_with("it creates the file."));
        page.edited(Ok(()));

        press(&mut page, KeyCode::Enter);
        for _ in 0..200 {
            press(&mut page, KeyCode::Backspace);
        }
        let ReviewAction::Edit { edits, .. } = press(&mut page, KeyCode::Enter) else {
            panic!("an emptied draft is deleted");
        };
        assert_eq!(
            edits[0].of,
            Some(review_edit::Of::Delete(b"draft-open".to_vec()))
        );

        let mut page = crate::vocabulary::review_since_last();
        down_to(&mut page, "c/73656e742d6f70656e");
        assert!(matches!(
            press(&mut page, KeyCode::Enter),
            ReviewAction::Notice(_)
        ));
        let ReviewAction::Edit { edits, .. } = press(&mut page, KeyCode::Char('d')) else {
            panic!("d deletes a sent comment");
        };
        assert_eq!(
            edits[0].of,
            Some(review_edit::Of::Delete(b"sent-open".to_vec()))
        );
    }

    /// The next look opens on since your last review; Tab switches to all
    /// changes, which lists every file, and back.
    #[test]
    fn tab_switches_between_the_views() {
        let mut page = crate::vocabulary::review_since_last();
        assert_eq!(page.view(), ReviewView::SinceLast);
        let shown = screen(&mut page);
        assert!(
            shown.contains("All changes 3   Since your last review 1"),
            "{shown}"
        );
        assert!(!rows(&page).contains(&"f/src/flags.rs"));
        press(&mut page, KeyCode::Tab);
        assert_eq!(page.view(), ReviewView::All);
        assert!(rows(&page).contains(&"f/src/flags.rs"));
        assert!(screen(&mut page).contains("review · since main"));
        press(&mut page, KeyCode::Tab);
        assert_eq!(page.view(), ReviewView::SinceLast);

        // A first look has one view to show.
        let mut first = crate::vocabulary::review_drafts_stale();
        assert!(matches!(
            press(&mut first, KeyCode::Tab),
            ReviewAction::Notice(_)
        ));
    }

    /// A lock file starts folded; Enter on a head folds or opens it, and
    /// `f` folds the file the cursor is in from any of its lines.
    #[test]
    fn files_fold_and_open() {
        let mut page = crate::vocabulary::review_drafts_stale();
        let folded = |page: &Page, path: &str| {
            page.page().rows.iter().any(|row| {
                matches!(&row.of, ReviewRowOf::File(head) if head.path == path && head.folded)
            })
        };
        assert!(folded(&page, "Cargo.lock"));
        page.show_file("Cargo.lock");
        press(&mut page, KeyCode::Enter);
        assert!(!folded(&page, "Cargo.lock"));
        assert!(
            page.to_fetch().contains(&"Cargo.lock".to_owned()),
            "an opened file is fetched"
        );

        down_to(&mut page, "l/src/store.rs/0/42");
        press(&mut page, KeyCode::Char('f'));
        assert!(folded(&page, "src/store.rs"));
        assert_eq!(
            row_key(&page),
            "f/src/store.rs",
            "the cursor goes to its head"
        );
        assert!(
            !rows(&page)
                .iter()
                .any(|key| key.starts_with("l/src/store.rs"))
        );
        press(&mut page, KeyCode::Char('f'));
        assert!(!folded(&page, "src/store.rs"));
    }

    /// Enter on a gap asks for the lines up to the definition below it; the
    /// gap says it is loading, and the answer draws the lines.
    #[test]
    fn more_context_loads_into_the_gap() {
        let mut page = crate::vocabulary::review_drafts_stale();
        down_to(&mut page, "g/src/store.rs/0");
        let ReviewAction::Context(ask) = press(&mut page, KeyCode::Enter) else {
            panic!("a gap asks for more lines");
        };
        assert_eq!((ask.start, ask.end), (38, 38));
        assert_eq!(ask.definition.as_deref(), Some("fn open"));
        assert_eq!(page.asks(), std::slice::from_ref(&ask));
        assert!(screen(&mut page).contains("loading…"));

        let answer = wire::experimental::ReviewLine {
            kind: wire::experimental::ReviewLineKind::Context as i32,
            old_line: 38,
            new_line: 38,
            text: "    /// Opens the store under `path`.".into(),
            runs: Vec::new(),
        };
        let mut fetched = page.fetched().clone();
        fetched.context = vec![(ask, vec![answer])];
        page.update(fetched);
        let shown = screen(&mut page);
        assert!(
            shown.contains("38       /// Opens the store under `path`."),
            "{shown}"
        );
        assert!(shown.contains("37 lines"), "{shown}");

        // `e` on the gap after the first hunk reads downward.
        down_to(&mut page, "g/src/store.rs/44");
        let ReviewAction::Context(down) = press(&mut page, KeyCode::Char('e')) else {
            panic!("e asks downward");
        };
        assert_eq!(down.start, 45);
    }

    /// Discarding drafts and starting over each ask first; going ahead is
    /// one edit, and starting over opens the review again after it.
    #[test]
    fn discard_drafts_and_start_over_ask_first() {
        let mut page = crate::vocabulary::review_drafts_stale();
        assert_eq!(press(&mut page, KeyCode::Char('D')), ReviewAction::None);
        assert!(screen(&mut page).contains("Discard your draft comment?"));
        assert_eq!(press(&mut page, KeyCode::Esc), ReviewAction::None);
        assert!(!screen(&mut page).contains("Discard your draft comment?"));
        press(&mut page, KeyCode::Char('D'));
        assert_eq!(
            press(&mut page, KeyCode::Enter),
            ReviewAction::Edit {
                edits: vec![wire::experimental::ReviewEdit {
                    of: Some(review_edit::Of::DiscardDrafts(wire::Empty {})),
                }],
                reopen: false,
            }
        );

        press(&mut page, KeyCode::Char('S'));
        assert!(screen(&mut page).contains("Start the review over?"));
        // Cancel is a key away, and Enter presses it there.
        press(&mut page, KeyCode::Right);
        assert_eq!(press(&mut page, KeyCode::Enter), ReviewAction::None);
        press(&mut page, KeyCode::Char('S'));
        assert_eq!(
            press(&mut page, KeyCode::Enter),
            ReviewAction::Edit {
                edits: vec![wire::experimental::ReviewEdit {
                    of: Some(review_edit::Of::StartOver(wire::Empty {})),
                }],
                reopen: true,
            }
        );

        let mut empty = crate::vocabulary::review_empty();
        assert!(matches!(
            press(&mut empty, KeyCode::Char('D')),
            ReviewAction::Notice(_)
        ));
    }

    /// The page says the tree moved, and `r` refreshes; an outdated comment
    /// opens and folds with Enter.
    #[test]
    fn refresh_and_outdated_comments() {
        let mut page = crate::vocabulary::review_drafts_stale();
        assert!(screen(&mut page).contains("Changed since you started"));
        assert_eq!(
            press(&mut page, KeyCode::Char('r')),
            ReviewAction::Open { refresh: true }
        );

        let mut page = crate::vocabulary::review_since_last();
        let outdated = |page: &Page| {
            page.page().rows.iter().find_map(|row| match &row.of {
                ReviewRowOf::Comment(comment) if comment.at == ReviewCommentAt::Outdated => {
                    Some(comment.folded)
                }
                _ => None,
            })
        };
        assert_eq!(outdated(&page), Some(true));
        down_to(&mut page, "c/73656e742d636c6f7365");
        press(&mut page, KeyCode::Enter);
        assert_eq!(outdated(&page), Some(false));
        assert!(screen(&mut page).contains("sync_all can fail"));
    }

    /// The composer's chip comes from the agent's row alone, saying how many
    /// drafts it would send; Enter sends them with the words, even with
    /// none; its ✕ asks before discarding them.
    #[test]
    fn the_chip_follows_the_row() {
        let mut state = chat(replies(1, 3));
        let mut view = ChatView::new(b"agent".to_vec(), 0, false);
        let (shown, _) = review_screen(&mut view, &state);
        assert!(!shown.contains("[review"), "{shown}");
        assert_eq!(view.key(&state, key(KeyCode::Enter), theme()), vec![]);

        let mut agent = state.agent().clone();
        REVIEW_ROW.put(
            &mut agent.experimental,
            &ReviewRowEntry {
                drafts: 3,
                counter: 4,
                moved: false,
                review_id: b"review".to_vec(),
            },
        );
        state.update(Msg::Entry(agent.clone()));
        let (shown, _) = review_screen(&mut view, &state);
        assert!(shown.contains("[review · 3 comments ✕]"), "{shown}");
        assert!(!shown.contains("written on older code"), "{shown}");
        assert_eq!(
            view.key(&state, key(KeyCode::Enter), theme()),
            vec![ChatEffect::PromptWithReview {
                text: String::new(),
                attachments: Vec::new(),
            }]
        );

        // Sent, the chip waits for the row to move, so the same drafts do
        // not go twice while the host marks them.
        let (shown, _) = review_screen(&mut view, &state);
        assert!(!shown.contains("[review"), "{shown}");
        assert_eq!(view.key(&state, key(KeyCode::Enter), theme()), vec![]);
        REVIEW_ROW.put(
            &mut agent.experimental,
            &ReviewRowEntry {
                drafts: 3,
                counter: 5,
                moved: true,
                review_id: b"review".to_vec(),
            },
        );
        state.update(Msg::Entry(agent.clone()));

        // The ✕ asks first.
        let (shown, _) = review_screen(&mut view, &state);
        assert!(
            shown.contains("[review · 3 comments ✕] written on older code"),
            "{shown}"
        );
        let row = shown.lines().position(|line| line.contains("✕]")).unwrap();
        let line = shown.lines().nth(row).unwrap();
        let column = crate::text::str_width(&line[..line.find('✕').unwrap()]);
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
        let effects = view.mouse(
            &state,
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: column as u16,
                row: row as u16,
                modifiers: KeyModifiers::NONE,
            },
            theme(),
        );
        assert!(effects.is_empty());
        let (shown, _) = review_screen(&mut view, &state);
        assert!(shown.contains("Discard your 3 draft comments?"), "{shown}");
        assert_eq!(
            view.key(&state, key(KeyCode::Enter), theme()),
            vec![ChatEffect::ReviewEdit {
                edits: vec![wire::experimental::ReviewEdit {
                    of: Some(review_edit::Of::DiscardDrafts(wire::Empty {})),
                }],
                reopen: false,
            }]
        );

        // The row's drafts gone, the chip goes with them.
        REVIEW_ROW.put(
            &mut agent.experimental,
            &ReviewRowEntry {
                drafts: 0,
                counter: 6,
                moved: false,
                review_id: b"review".to_vec(),
            },
        );
        state.update(Msg::Entry(agent));
        let (shown, _) = review_screen(&mut view, &state);
        assert!(!shown.contains("[review"), "{shown}");
    }

    /// Open in the chat, the page has the keys: its own back to the chat,
    /// and its asks turned into the chat's effects.
    #[test]
    fn the_page_takes_the_chats_keys_until_it_closes() {
        let state = chat(replies(1, 3));
        let mut view = ChatView::new(b"agent".to_vec(), 0, false);
        let page = view.open_review_page(Some("src/store.rs"));
        page.update(crate::vocabulary::review_drafts_stale().fetched().clone());
        page.show_file("src/store.rs");
        assert_eq!(
            view.key(&state, key(KeyCode::Char('r')), theme()),
            vec![ChatEffect::ReviewOpen { refresh: true }]
        );
        let (shown, _) = review_screen(&mut view, &state);
        assert!(shown.contains("review · since main"), "{shown}");
        assert!(!view.opens_help(&state, key(KeyCode::Char('?'))));
        view.key(&state, key(KeyCode::Char('q')), theme());
        assert!(!view.review_page_open);
        let (shown, _) = review_screen(&mut view, &state);
        assert!(!shown.contains("review · since main"), "{shown}");
    }
}

// --- the review page -------------------------------------------------------

/// Two changed files as the agent's host lists them for an overview.
fn working_tree_changes() -> wire::GetChangesResponse {
    use wire::{ChangedFile, FileStatus};
    wire::GetChangesResponse {
        base_commit: "3f2a1c9e0000".into(),
        files: vec![
            ChangedFile {
                path: "src/lib.rs".into(),
                added: 2,
                removed: 1,
                status: FileStatus::Changed as i32,
                language: "rust".into(),
                ..Default::default()
            },
            ChangedFile {
                path: "notes.md".into(),
                added: 1,
                status: FileStatus::Created as i32,
                language: "markdown".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

fn review_screen(view: &mut ChatView, state: &SessionState) -> (String, ratatui::buffer::Buffer) {
    let (buffer, _) = draw(view, state, 0, W, H, theme());
    (text(&buffer), buffer)
}

/// The chat's review page open at `src/store.rs`, over the files of a
/// review whose drafts were written before the agent last changed code.
fn open_review(view: &mut ChatView) {
    let page = view.open_review_page(Some("src/store.rs"));
    page.update(crate::vocabulary::review_drafts_stale().fetched().clone());
    page.show_file("src/store.rs");
}

/// The words of the one comment `effects` puts on the review.
fn put_words(effects: &[ChatEffect]) -> &str {
    use wire::experimental::review_edit;
    let [ChatEffect::ReviewEdit { edits, .. }] = effects else {
        panic!("not one review edit: {effects:?}");
    };
    match edits.as_slice() {
        [
            wire::experimental::ReviewEdit {
                of: Some(review_edit::Of::Put(put)),
            },
        ] => &put.text,
        other => panic!("not one put: {other:?}"),
    }
}

#[test]
fn a_question_mark_types_into_a_review_comment() {
    let state = chat(replies(1, 3));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let question = key(KeyCode::Char('?'));
    assert!(
        view.opens_help(&state, question),
        "the empty composer's key"
    );
    open_review(&mut view);
    view.key(&state, key(KeyCode::Char('c')), theme());
    assert!(!view.opens_help(&state, question), "the comment's key");
    typed(&mut view, &state, "why?");
    typed(&mut view, &state, " ok");
    let saved = view.key(&state, key(KeyCode::Enter), theme());
    assert_eq!(put_words(&saved), "why? ok");
}

/// A step as the feed draws it outside any run, opened or not.
fn row_text(row: &ui_view::Row, open: bool) -> String {
    crate::chat::feed::row_lines(
        row,
        &crate::chat::feed::Placement::Plain,
        open,
        &Default::default(),
        100,
        theme(),
    )
    .map(|drawn| drawn.lines)
    .unwrap_or_default()
    .iter()
    .map(|line| {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect::<String>()
    })
    .collect::<Vec<_>>()
    .join("\n")
}

fn call_row(kind: ui_view::RowKind) -> ui_view::Row {
    ui_view::Row {
        id: "k".into(),
        order: 1,
        at_ms: 0,
        kind,
        run: None,
        placement: ui_view::Placement::Own,
        decision: None,
        attention: false,
        opens: None,
        group: None,
    }
}

/// A long command whose output lost its start says so above what is left,
/// so the first lines shown are not taken for the command's first.
#[test]
fn a_trimmed_commands_output_says_its_start_was_dropped() {
    use ui_view::{CallPhase, RowKind};
    let command = |output_trimmed| {
        call_row(RowKind::Command {
            command: "cargo test".into(),
            description: String::new(),
            state: CallPhase::Running,
            exit_code: None,
            output_head: vec!["test b ... ok".into()],
            more_lines: 0,
            output_trimmed,
            output_tail: vec!["test b ... ok".into()],
            output_lines: 0,
            duration_ms: None,
        })
    };
    let screen = row_text(&command(true), true);
    let notice = screen.find("earlier output trimmed").expect(&screen);
    assert!(notice < screen.find("test b ... ok").unwrap(), "{screen}");
    assert!(!row_text(&command(false), true).contains("trimmed"));
}

#[test]
fn a_call_row_leads_with_what_happened_to_it() {
    use ui_view::{CallPhase, Decision, DecisionView, RowKind};
    let command = |state| {
        call_row(RowKind::Command {
            command: "rm -rf target".into(),
            description: String::new(),
            state,
            exit_code: None,
            output_head: vec![],
            more_lines: 0,
            output_trimmed: false,
            output_tail: vec![],
            output_lines: 0,
            duration_ms: None,
        })
    };
    let denied = |mut row: ui_view::Row| {
        row.decision = Some(Decision {
            outcome: DecisionView::Denied,
            granted: None,
            note: Some("Use cargo clean instead".into()),
            elsewhere: false,
        });
        row
    };

    let mut asking = command(CallPhase::Asking);
    asking.attention = true;
    let screen = row_text(&asking, false);
    assert!(screen.contains("Wants to run rm -rf target"), "{screen}");
    assert!(!screen.contains("running"), "{screen}");

    // Announced and not started, it asks nobody: it reads as under way.
    for phase in [CallPhase::Pending, CallPhase::Running] {
        let screen = row_text(&command(phase), false);
        assert!(screen.contains("Running rm -rf target"), "{screen}");
        assert!(
            !screen.contains("running") && !screen.contains("Wants"),
            "{screen}"
        );
    }

    let screen = row_text(&denied(command(CallPhase::Denied)), false);
    assert!(screen.contains("Denied rm -rf target"), "{screen}");
    assert!(screen.contains("Use cargo clean instead"), "{screen}");
    assert!(
        !screen.contains("Ran") && !screen.contains("denied"),
        "{screen}"
    );

    let screen = row_text(
        &denied(call_row(RowKind::ToolCall {
            server: "linear".into(),
            tool: "delete_issue".into(),
            fact: "FOX-12".into(),
            state: CallPhase::Denied,
            result: String::new(),
        })),
        false,
    );
    assert!(screen.contains("Denied linear delete_issue"), "{screen}");
    assert!(
        !screen.contains("Used") && !screen.contains("denied"),
        "{screen}"
    );

    let screen = row_text(&command(CallPhase::Succeeded), false);
    assert!(screen.contains("Ran rm -rf target"), "{screen}");
}

#[test]
fn an_exited_agent_on_an_away_host_names_why_it_is_away() {
    let mut state = chat(replies(1, 3));
    let mut exited = fixtures::agent(Kind::ClaudeSdk);
    exited.lifecycle = wire::Lifecycle::Exited as i32;
    exited.exit = Some(wire::IncarnationEnd {
        cause: wire::ExitCause::Stopped as i32,
        detail: None,
    });
    state.update(Msg::Entry(exited));
    state.update(Msg::Host(wire::HostEntry::trusted_host(
        b"host".to_vec(),
        "desk",
        wire::trusted::Reach::Offline(wire::Offline {
            ..Default::default()
        }),
    )));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    view.reach = ui_view::Reach::Offline(ui_view::Offline::SignedOut);
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(
        screen.contains("stopped · desk away · this device is signed out"),
        "{screen}"
    );
    assert!(screen.contains("Enter resumes"), "{screen}");

    // Back online, the header says how it ended.
    state.update(Msg::Host(wire::HostEntry::trusted_host(
        b"host".to_vec(),
        "desk",
        wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Unspecified)),
    )));
    view.reach = ui_view::Reach::Online(wire::RouteKind::Direct);
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    // Stopped is an ordinary end: the header says stopped, and no more.
    let screen = text(&buffer);
    assert!(screen.contains("stopped"), "{screen}");
    assert!(!screen.contains("stopped · "), "{screen}");
}

#[test]
fn an_agent_that_exited_while_the_daemon_was_away_says_exited_once() {
    let mut state = chat(replies(1, 3));
    let mut exited = fixtures::agent(Kind::ClaudeSdk);
    exited.lifecycle = wire::Lifecycle::Exited as i32;
    // The daemon's cause for an agent it found gone when it came back.
    exited.exit = Some(wire::IncarnationEnd {
        cause: wire::ExitCause::EndedWhileAway as i32,
        detail: None,
    });
    state.update(Msg::Entry(exited.clone()));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(screen.contains("ended while amux was stopped"), "{screen}");
    assert!(!screen.contains("stopped · "), "{screen}");

    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"host", "desk", Reads::Online));
    inventory(&mut fleet, wire::inventory_event::Of::Agent(exited));
    // Home lists it under Exited, which starts folded.
    let mut fleet_view = crate::home::Home::default();
    fleet_view.key(&fleet, key(KeyCode::Char('G')));
    fleet_view.key(&fleet, key(KeyCode::Enter));
    let screen = fleet_screen(&mut fleet_view, &fleet);
    let row = screen
        .lines()
        .position(|line| line.contains("worker"))
        .expect(&screen);
    let rows = screen
        .lines()
        .skip(row)
        .take(2)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(rows.contains("ended while amux was stopped"), "{screen}");
    assert!(!rows.contains("stopped · "), "{screen}");
}

/// A settled agent's chat says settled, which is what the person did; one
/// that failed still says why.
#[test]
fn a_settled_agents_chat_says_settled_unless_it_failed() {
    let mut state = chat(replies(1, 3));
    let mut settled = fixtures::agent(Kind::ClaudeSdk);
    settled.lifecycle = wire::Lifecycle::Exited as i32;
    settled.exit = Some(wire::IncarnationEnd {
        cause: wire::ExitCause::Stopped as i32,
        detail: None,
    });
    settled.filing = wire::Filing::Closed as i32;
    state.update(Msg::Entry(settled.clone()));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(screen.contains("settled"), "{screen}");
    assert!(!screen.contains("stopped"), "{screen}");

    settled.exit = Some(wire::IncarnationEnd {
        cause: wire::ExitCause::CouldNotStart as i32,

        detail: None,
    });
    state.update(Msg::Entry(settled));
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    // Nobody stopped it: it could not start.
    assert!(screen.contains("could not start"), "{screen}");
    assert!(!screen.contains("stopped"), "{screen}");
}

/// Thinking is never drawn, with or without a measured time.
#[test]
fn thinking_is_never_drawn() {
    use wire::claude_item::Kind as K;
    let thinking = |order: u64, at_ms: i64| Item {
        key: format!("t{order}"),
        order,
        revision: order,
        text: "weighing it".into(),
        kind: Kind::ClaudeSdk as i32,
        body: wire::ClaudeItem {
            kind: Some(K::Thinking(wire::Thinking { complete: true })),
        }
        .encode_to_vec(),
        at_ms,
        ..Item::default()
    };
    let state = chat(vec![item(1, None), thinking(2, 1_000), thinking(3, 4_000)]);
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("reply number 1"), "{screen}");
    assert!(!screen.contains("Thought"), "{screen}");
    assert!(!screen.contains("weighing it"), "{screen}");
}

/// "Something else" opens its field on Enter (letters move the list, as
/// j and k do), and what is typed then is the answer.
#[test]
fn enter_on_something_else_opens_its_answer() {
    let (state, at) = fixtures::frame_where(
        Kind::ClaudeSdk,
        "recorded_question_every_shape",
        |state| matches!(ask_card(state).map(|card| card.body), Some(AskBody::Question(questions)) if questions.len() > 1),
    );
    let Some(AskBody::Question(questions)) = ask_card(&state).map(|card| card.body) else {
        unreachable!()
    };
    assert!(questions[0].allow_other);
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    for _ in 0..questions[0].options.len() {
        view.key(&state, key(KeyCode::Down), theme());
    }
    let (buffer, _) = draw(&mut view, &state, at, 120, 60, theme());
    assert!(text(&buffer).contains("Something else · enter to type"));
    view.key(&state, key(KeyCode::Enter), theme());
    typed(&mut view, &state, "fish");
    let (buffer, _) = draw(&mut view, &state, at, 120, 60, theme());
    let screen = text(&buffer);
    assert!(screen.contains("Something else: fish"), "{screen}");
}

// --- keys and pastes go to the field or overlay that is open -----------------

fn screen_of(view: &mut ChatView, state: &SessionState, at: i64) -> String {
    let (buffer, _) = draw(view, state, at, 120, 60, theme());
    text(&buffer)
}

/// Esc reaches the box's way out; Tab opens the note it carries.
fn deny_with_note(view: &mut ChatView, state: &SessionState) {
    view.key(state, key(KeyCode::Esc), theme());
    view.key(state, key(KeyCode::Tab), theme());
}

fn multi_question() -> (SessionState, i64) {
    fixtures::frame_where(
        Kind::ClaudeSdk,
        "recorded_question_every_shape",
        |state| matches!(ask_card(state).map(|card| card.body), Some(AskBody::Question(questions)) if questions.len() > 1),
    )
}

fn form() -> (SessionState, i64) {
    fixtures::frame_where(Kind::ClaudeSdk, "recorded_elicitation_accepted", |state| {
        matches!(
            ask_card(state).map(|card| card.body),
            Some(AskBody::Form { .. })
        )
    })
}

#[test]
fn a_note_answered_does_not_keep_ctrl_c_from_the_composer() {
    for note in ["use cargo clean", ""] {
        let (asking, at) = fixtures::Named::ClaudePermissionAsk.state();
        let mut view = ChatView::new(b"agent".to_vec(), at, false);
        deny_with_note(&mut view, &asking);
        typed(&mut view, &asking, note);
        let effects = view.key(&asking, key(KeyCode::Enter), theme());
        let [ChatEffect::Answer(input)] = effects.as_slice() else {
            panic!("{effects:?}");
        };
        // While the answer goes out the card has no field.
        let mut sending = asking.clone();
        sending.update(Msg::Send(input.clone()));
        assert_eq!(ask_card(&sending).unwrap().state, CardState::Sending);
        assert!(!view.field_text(&sending), "note {note:?}: sending");
        // The ask is answered and gone: Ctrl+C is the composer's again.
        let answered = chat(replies(1, 3));
        assert!(
            !view.field_text(&answered),
            "note {note:?}: nothing to clear"
        );
        typed(&mut view, &answered, "draft");
        assert!(view.field_text(&answered));
        assert!(view.kill_field(&answered));
        assert!(view.editor.is_empty());
        assert!(!view.field_text(&answered));
    }
}

#[test]
fn ctrl_c_in_an_ask_field_clears_that_field_and_never_the_draft() {
    let draft = |view: &mut ChatView| view.editor.set("hidden draft", vec![]);
    let kept = |view: &ChatView| assert_eq!(view.editor.text(), "hidden draft");

    // A denial's note.
    let (state, at) = fixtures::Named::ClaudePermissionAsk.state();
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    draft(&mut view);
    deny_with_note(&mut view, &state);
    assert!(
        !view.field_text(&state),
        "an empty note has nothing to clear"
    );
    assert!(!view.kill_field(&state));
    kept(&view);
    typed(&mut view, &state, "no");
    assert!(view.field_text(&state));
    assert!(view.kill_field(&state));
    kept(&view);
    let screen = screen_of(&mut view, &state, at);
    assert!(
        screen.contains("› 5. No") && !screen.contains("No: no"),
        "{screen}"
    );

    // "Something else…".
    let (state, at) = multi_question();
    let Some(AskBody::Question(questions)) = ask_card(&state).map(|card| card.body) else {
        unreachable!()
    };
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    draft(&mut view);
    for _ in 0..questions[0].options.len() {
        view.key(&state, key(KeyCode::Down), theme());
    }
    view.key(&state, key(KeyCode::Enter), theme());
    typed(&mut view, &state, "fish");
    assert!(view.field_text(&state));
    assert!(view.kill_field(&state));
    kept(&view);
    assert!(!view.kill_field(&state));
    kept(&view);

    // A form field.
    let (state, at) = form();
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    draft(&mut view);
    typed(&mut view, &state, "ada/amux");
    assert!(view.field_text(&state));
    assert!(view.kill_field(&state));
    kept(&view);
    assert!(!view.field_text(&state));
    assert!(!view.kill_field(&state));
    kept(&view);
}

#[test]
fn a_paste_goes_to_the_field_with_the_keys() {
    // The composer, when it has them.
    let idle = chat(replies(1, 3));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    view.paste_text(&idle, "hello");
    assert_eq!(view.editor.text(), "hello");

    // A review comment.
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    open_review(&mut view);
    view.key(&idle, key(KeyCode::Char('c')), theme());
    view.paste_text(&idle, "why this?");
    let saved = view.key(&idle, key(KeyCode::Enter), theme());
    assert_eq!(put_words(&saved), "why this?");
    assert!(view.editor.is_empty(), "the composer is left alone");

    // A denial's note; on the menu there is nothing to paste into.
    let (state, at) = fixtures::Named::ClaudePermissionAsk.state();
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    view.paste_text(&state, "ignored");
    deny_with_note(&mut view, &state);
    view.paste_text(&state, "because");
    assert!(view.editor.is_empty());
    let screen = screen_of(&mut view, &state, at);
    assert!(screen.contains("No: because"), "{screen}");

    // "Something else", once Enter has opened it.
    let (state, at) = multi_question();
    let Some(AskBody::Question(questions)) = ask_card(&state).map(|card| card.body) else {
        unreachable!()
    };
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    for _ in 0..questions[0].options.len() {
        view.key(&state, key(KeyCode::Down), theme());
    }
    view.key(&state, key(KeyCode::Enter), theme());
    view.paste_text(&state, "fish");
    view.paste_text(&state, " soup");
    assert!(view.editor.is_empty());
    let screen = screen_of(&mut view, &state, at);
    assert!(screen.contains("Something else: fish soup"), "{screen}");

    // A form field.
    let (state, at) = form();
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    view.paste_text(&state, "ada/amux");
    assert!(view.editor.is_empty());
    let screen = screen_of(&mut view, &state, at);
    assert!(screen.contains("› ada/amux"), "{screen}");
}

#[test]
fn a_paste_into_a_secret_answer_shows_as_bullets() {
    let token = ui_view::QuestionView {
        header_runs: Vec::new(),
        question_runs: Vec::new(),
        header: "Token".into(),
        question: "Paste the deploy token".into(),
        multi_select: false,
        options: vec![],
        allow_other: true,
        secret: true,
    };
    let card = ui_view::AskCard {
        kind: Kind::ClaudeSdk,
        key: "ask".into(),
        item_key: "k".into(),
        position: 1,
        count: 1,
        body: AskBody::Question(vec![token]),
        choices: vec![],
        question_note: true,
        question_skip: true,
        question_reply: true,
        reply_instead: false,
        stops_turn: true,
        default_to_no: false,
        state: CardState::Open,
    };
    let mut ask = crate::chat::ask::AskUi::default();
    ask.sync(&card);
    ask.paste_box_note(&card, "s3cret");
    let lines = ask.box_lines(&card, 100, theme());
    let screen: Vec<String> = lines
        .lines
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect()
        })
        .collect();
    let screen = screen.join("\n");
    assert!(screen.contains("› ••••••"), "{screen}");
    assert!(!screen.contains("s3cret"), "{screen}");
}

#[test]
fn a_paste_in_the_fleet_types_into_the_rename_field() {
    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"a", "studio", Reads::Online));
    inventory(&mut fleet, agent_row(b"p", "planner", Phase::Idle, None));
    let mut view = crate::home::Home::default();
    view.paste("ignored");
    view.key(&fleet, key(KeyCode::Char('r')));
    view.key(&fleet, ctrl('u'));
    view.paste("lead\r");
    view.paste("er");
    let effects = view.key(&fleet, key(KeyCode::Enter));
    assert!(
        matches!(effects.as_slice(), [FleetEffect::Rename { name, .. }] if name == "leader"),
        "{effects:?}"
    );
}

#[test]
fn q_and_question_mark_reach_an_open_fleet_overlay_first() {
    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"a", "studio", Reads::Online));
    // Working, so `x` asks before settling it.
    inventory(&mut fleet, agent_row(b"p", "planner", Phase::Working, None));
    let mut view = crate::home::Home::default();
    let q = key(KeyCode::Char('q'));
    let help = key(KeyCode::Char('?'));
    assert_eq!(view.key(&fleet, help), vec![FleetEffect::Help]);

    // The hosts overlay: q closes it, and the next q quits.
    view.key(&fleet, key(KeyCode::Char('h')));
    assert!(fleet_screen(&mut view, &fleet).contains("studio"));
    assert_eq!(view.key(&fleet, q), vec![]);
    assert_eq!(view.key(&fleet, q), vec![FleetEffect::Quit]);

    // New and confirm keep their overlay.
    for opens in ['n', 'x'] {
        view.key(&fleet, key(KeyCode::Char(opens)));
        assert_eq!(view.key(&fleet, q), vec![], "{opens}");
        assert_eq!(view.key(&fleet, help), vec![], "{opens}");
        view.key(&fleet, key(KeyCode::Esc));
    }

    // Rename types both, even into an empty field. "q?" is no name, so
    // Enter keeps the field and says why; without the "?" it saves.
    view.key(&fleet, key(KeyCode::Char('r')));
    view.key(&fleet, ctrl('u'));
    assert_eq!(view.key(&fleet, q), vec![]);
    assert_eq!(view.key(&fleet, help), vec![]);
    assert_eq!(view.key(&fleet, key(KeyCode::Enter)), vec![]);
    assert!(fleet_screen(&mut view, &fleet).contains("a-z, 0-9 and hyphens"));
    view.key(&fleet, key(KeyCode::Backspace));
    let effects = view.key(&fleet, key(KeyCode::Enter));
    assert!(
        matches!(effects.as_slice(), [FleetEffect::Rename { name, .. }] if name == "q"),
        "{effects:?}"
    );
}

#[test]
fn left_on_a_later_question_and_the_review_goes_back() {
    let (state, at) = multi_question();
    let Some(AskBody::Question(questions)) = ask_card(&state).map(|card| card.body) else {
        unreachable!()
    };
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    let asks = |view: &mut ChatView, question: &str| {
        let screen = screen_of(view, &state, at);
        assert!(screen.contains(question), "{question}\n{screen}");
    };
    if questions[0].multi_select {
        view.key(&state, key(KeyCode::Char(' ')), theme());
    }
    view.key(&state, key(KeyCode::Enter), theme());
    asks(&mut view, &questions[1].question);
    view.key(&state, key(KeyCode::Left), theme());
    asks(&mut view, &questions[0].question);

    for question in &questions {
        if question.multi_select {
            view.key(&state, key(KeyCode::Char(' ')), theme());
        }
        view.key(&state, key(KeyCode::Enter), theme());
    }
    asks(&mut view, "Send answers");
    view.key(&state, key(KeyCode::Left), theme());
    let screen = screen_of(&mut view, &state, at);
    assert!(!screen.contains("Send answers"), "{screen}");
    asks(&mut view, &questions[questions.len() - 1].question);
}

// --- home ------------------------------------------------------------------

fn home_agent(
    id: &[u8],
    name: &str,
    phase: Phase,
    parent: Option<&[u8]>,
    activity_ms: i64,
) -> wire::inventory_event::Of {
    let mut row = agent_row(id, name, phase, parent);
    if let wire::inventory_event::Of::Agent(agent) = &mut row {
        agent.status_mut().phase_since_ms = activity_ms;
        agent.cwd = "/work/amux".into();
    }
    row
}

fn now() -> i64 {
    use client::Clock as _;
    client::SystemClock.now_ms()
}

/// A fleet on host `a`: a family whose child needs you, two working
/// agents, and one settled two days ago.
fn home_fleet() -> FleetState {
    let now = now();
    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"a", "studio", Reads::Online));
    inventory(
        &mut fleet,
        home_agent(b"p", "planner", Phase::Idle, None, now - 60_000),
    );
    inventory(
        &mut fleet,
        home_agent(b"c", "worker", Phase::NeedsYou, Some(b"p"), now - 30_000),
    );
    inventory(
        &mut fleet,
        home_agent(b"w1", "alpha", Phase::Working, None, now - 5_000),
    );
    inventory(
        &mut fleet,
        home_agent(b"w2", "beta", Phase::Working, None, now - 9_000),
    );
    let mut archive = home_agent(b"old", "archive", Phase::Idle, None, now - 2 * 86_400_000);
    if let wire::inventory_event::Of::Agent(agent) = &mut archive {
        agent.lifecycle = wire::Lifecycle::Exited as i32;
        agent.exit = Some(wire::IncarnationEnd {
            cause: wire::ExitCause::Stopped as i32,
            detail: None,
        });
        agent.filing = wire::Filing::Closed as i32;
    }
    inventory(&mut fleet, archive);
    inventory(
        &mut fleet,
        wire::inventory_event::Of::CaughtUp(wire::CaughtUp { revision: 0 }),
    );
    fleet
}

/// Home's place in these tests: host `a`, a folder under `~/work`.
fn home_place() -> crate::home::Place {
    crate::home::Place {
        local_host: b"a".to_vec(),
        version: String::new(),
        working_dir: "~/work/amux".into(),
        chat_in: settings::ChatInSetting::Amux,
    }
}

fn new_home() -> crate::home::Home {
    crate::home::Home::new(home_place())
}

fn home_screen(home: &mut crate::home::Home, fleet: &FleetState, theme: Theme) -> String {
    home_screen_with(home, fleet, &HashMap::new(), theme)
}

/// Home with what each agent's session says for its second line.
fn home_screen_with(
    home: &mut crate::home::Home,
    fleet: &FleetState,
    lines: &HashMap<AgentKey, ui_view::SessionLine>,
    theme: Theme,
) -> String {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(W, H)).unwrap();
    terminal
        .draw(|frame| {
            let area = frame.area();
            home.draw(frame, area, fleet, lines, None, now(), theme);
        })
        .unwrap();
    text(terminal.backend().buffer())
}

fn row_of(screen: &str, words: &str) -> u16 {
    screen
        .lines()
        .position(|line| line.contains(words))
        .unwrap_or_else(|| panic!("{words} is not on\n{screen}")) as u16
}

#[test]
fn home_leads_with_what_needs_you_and_folds_the_settled() {
    let fleet = home_fleet();
    let mut home = new_home();
    let screen = home_screen(&mut home, &fleet, theme());
    // The family whose child needs you is under the heading, its child
    // named on its second line; the running follow newest first; the
    // settled are folded away under their own heading.
    let heading = row_of(&screen, "Needs you 1");
    let planner = row_of(&screen, "planner");
    assert!(heading < planner, "{screen}");
    assert!(screen.contains("↳ worker"), "{screen}");
    assert!(
        row_of(&screen, "alpha") < row_of(&screen, "beta"),
        "{screen}"
    );
    assert!(
        row_of(&screen, "Needs you 1") < row_of(&screen, "Live 2"),
        "{screen}"
    );
    assert!(screen.contains("Settled 1"), "{screen}");
    assert!(!screen.contains("archive"), "{screen}");
    assert!(!screen.contains('┌'), "home has no frame: {screen}");
}

/// Home orders agents by when each last changed state: work streaming in
/// changes only a row's second line, and a turn ending moves its agent up.
#[test]
fn home_keeps_its_order_while_agents_stream_and_moves_one_whose_turn_ended() {
    let mut fleet = home_fleet();
    let mut home = new_home();
    let beta = AgentKey {
        host: b"a".to_vec(),
        agent: b"w2".to_vec(),
    };
    let step = |subject: &str| ui_view::SessionLine {
        step: Some(ui_view::ActivityLine {
            activity: ui_state::Activity {
                kind: ui_state::ActivityKind::Running { key: "call".into() },
                since_ms: 0,
                elapsed_ms: 0,
                turn_elapsed_ms: 0,
            },
            step: Some(subject.to_owned()),
            subagents: None,
        }),
        ..Default::default()
    };
    // beta streams: each step it takes shows on its second line, and it
    // stays below alpha, which changed state more recently.
    for subject in ["cargo build", "cargo test -p relay"] {
        let lines = HashMap::from([(beta.clone(), step(subject))]);
        let screen = home_screen_with(&mut home, &fleet, &lines, theme());
        assert!(
            row_of(&screen, "alpha") < row_of(&screen, "beta"),
            "{screen}"
        );
        assert_eq!(row_of(&screen, subject), row_of(&screen, "beta") + 1);
    }
    // beta's turn ends: its state changed last, so it leads.
    inventory(
        &mut fleet,
        home_agent(b"w2", "beta", Phase::Idle, None, now()),
    );
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        row_of(&screen, "beta") < row_of(&screen, "alpha"),
        "{screen}"
    );
}

#[test]
fn hovering_highlights_a_row_and_its_close_mark_asks_first() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let fleet = home_fleet();
    let mut home = new_home();
    let screen = home_screen(&mut home, &fleet, theme());
    let beta = row_of(&screen, "beta");
    let mouse = |kind, column, row| MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    };
    home.mouse(&fleet, mouse(MouseEventKind::Moved, 10, beta));
    // Without a known ground the highlight is a mark and weight.
    let screen = home_screen(&mut home, &fleet, theme());
    let line = screen.lines().nth(usize::from(beta)).unwrap();
    assert!(
        line.contains('›') && line.trim_end().ends_with("[x]"),
        "{screen}"
    );
    // A key takes over from where the mouse left the highlight.
    home.key(&fleet, key(KeyCode::Char('j')));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        !screen.lines().nth(usize::from(beta)).unwrap().contains('›'),
        "{screen}"
    );
    home.key(&fleet, key(KeyCode::Char('k')));
    home_screen(&mut home, &fleet, theme());
    // The × settles, after asking; beta is working, so the window says the
    // settle cuts its turn, and Enter on the focused [Settle] confirms.
    let effects = home.mouse(
        &fleet,
        mouse(MouseEventKind::Down(MouseButton::Left), W - 5, beta),
    );
    assert!(effects.is_empty());
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("beta is working. Settling stops it now."),
        "{screen}"
    );
    let effects = home.key(&fleet, key(KeyCode::Enter));
    assert!(matches!(effects.as_slice(), [FleetEffect::Close(agent)] if agent.agent == b"w2"));
}

/// Settling an agent whose program cannot reopen its conversation ends it
/// for good, so it is asked first even with nothing under way, and says
/// so; one whose program reopens it settles at once, as a message resumes
/// it.
#[test]
fn settling_an_agent_nothing_can_resume_asks_and_says_it_ends_for_good() {
    let now = now();
    let mut fleet = FleetState::new();
    let mut providers = crate::sessions::offered_providers();
    for (id, name, resumable) in [("oneshot", "One Shot", false), ("again", "Again", true)] {
        let mut offer = crate::sessions::offered(id, name, Kind::Acp);
        offer.kinds[0].capabilities = Some(wire::AgentCapabilities::acp(resumable, false, false));
        providers.push(offer);
    }
    inventory(
        &mut fleet,
        wire::inventory_event::Of::Host(wire::HostEntry {
            providers,
            ..wire::HostEntry::trusted_host(
                b"a",
                "studio",
                wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Direct)),
            )
        }),
    );
    for (id, name, provider) in [(&b"o1"[..], "once", "oneshot"), (b"r1", "twice", "again")] {
        let mut row = home_agent(id, name, Phase::Idle, None, now - 1_000);
        if let wire::inventory_event::Of::Agent(agent) = &mut row {
            agent.kind = Kind::Acp as i32;
            agent.provider = provider.into();
        }
        inventory(&mut fleet, row);
    }
    inventory(
        &mut fleet,
        wire::inventory_event::Of::CaughtUp(wire::CaughtUp { revision: 0 }),
    );
    let key_of = |id: &[u8]| AgentKey {
        host: b"a".to_vec(),
        agent: id.to_vec(),
    };
    let mut home = new_home();
    home_screen(&mut home, &fleet, theme());
    let effects = home.settle_from_chat(&fleet, key_of(b"r1"));
    assert!(
        matches!(effects.as_slice(), [FleetEffect::Close(agent)] if agent.agent == b"r1"),
        "{effects:?}"
    );
    let effects = home.settle_from_chat(&fleet, key_of(b"o1"));
    assert!(effects.is_empty(), "{effects:?}");
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("Settle once? It can't be resumed, so settling"),
        "{screen}"
    );
    assert!(
        screen.contains("ends its conversation for good."),
        "{screen}"
    );
    let effects = home.key(&fleet, key(KeyCode::Enter));
    assert!(
        matches!(effects.as_slice(), [FleetEffect::Close(agent)] if agent.agent == b"o1"),
        "{effects:?}"
    );
}

/// `<leader> x` settles the chat's agent from home, and the highlight
/// lands on the top of the list, not on the row that took the settled
/// one's place as `x` on home leaves it.
#[test]
fn settling_from_a_chat_highlights_the_top_of_home() {
    let now = now();
    let mut fleet = FleetState::new();
    inventory(&mut fleet, terminal_host());
    for (id, name, ago) in [
        (&b"a1"[..], "alpha", 1_000),
        (b"b1", "beta", 2_000),
        (b"g1", "gamma", 3_000),
    ] {
        inventory(
            &mut fleet,
            home_agent(id, name, Phase::Idle, None, now - ago),
        );
    }
    inventory(
        &mut fleet,
        wire::inventory_event::Of::CaughtUp(wire::CaughtUp { revision: 0 }),
    );
    let mut home = new_home();
    let screen = home_screen(&mut home, &fleet, theme());
    let mut order = ["alpha", "beta", "gamma"];
    order.sort_by_key(|name| row_of(&screen, name));
    let [top, middle, _] = order;
    let key_of = |name: &str| {
        let id: &[u8] = match name {
            "alpha" => b"a1",
            "beta" => b"b1",
            _ => b"g1",
        };
        AgentKey {
            host: b"a".to_vec(),
            agent: id.to_vec(),
        }
    };
    let settled = key_of(middle);
    // The chat had the middle agent open; closing it highlights its row.
    home.select(settled.clone());
    // Idle, so nothing is cut short: it settles without asking.
    let effects = home.settle_from_chat(&fleet, settled.clone());
    assert!(
        matches!(effects.as_slice(), [FleetEffect::Close(agent)] if *agent == settled),
        "{effects:?}"
    );
    let mut row = home_agent(&settled.agent, middle, Phase::Idle, None, now);
    if let wire::inventory_event::Of::Agent(agent) = &mut row {
        agent.filing = wire::Filing::Closed as i32;
    }
    inventory(&mut fleet, row);
    let screen = home_screen(&mut home, &fleet, theme());
    let highlighted: Vec<&str> = screen.lines().filter(|line| line.contains('›')).collect();
    assert!(
        matches!(highlighted.as_slice(), [line] if line.contains(top)),
        "{screen}"
    );
}

#[test]
fn a_known_ground_tints_the_highlight_instead_of_marking_it() {
    let fleet = home_fleet();
    let mut home = new_home();
    let colors = crate::theme::TerminalColors {
        background: (21, 21, 21),
        foreground: (208, 208, 208),
        ansi: [(128, 128, 128); 16],
    };
    let tinted = Theme::from_terminal(colors, crate::theme::ColorMode::TrueColor);
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(W, H)).unwrap();
    terminal
        .draw(|frame| {
            let area = frame.area();
            home.draw(frame, area, &fleet, &HashMap::new(), None, now(), tinted);
        })
        .unwrap();
    let buffer = terminal.backend().buffer().clone();
    let screen = text(&buffer);
    assert!(!screen.contains('›'), "{screen}");
    let planner = row_of(&screen, "planner");
    let cell = &buffer[(W / 2, planner)];
    assert!(
        matches!(cell.bg, ratatui::style::Color::Rgb(..)),
        "the highlighted row is tinted: {:?}",
        cell.bg
    );
    // Only the highlighted row: the margins and other rows keep the
    // terminal's own ground.
    assert_eq!(buffer[(0, planner)].bg, ratatui::style::Color::Reset);
    assert_eq!(buffer[(W / 2, 0)].bg, ratatui::style::Color::Reset);
}

/// "+ New Agent" is the list's first row, so the blank line above it is the
/// one under the top line: highlighted, its tint still gets half a line on
/// both sides, as every other highlighted row does.
#[test]
fn a_highlighted_first_row_is_tinted_above_as_below() {
    let fleet = home_fleet();
    let mut home = new_home();
    let colors = crate::theme::TerminalColors {
        background: (21, 21, 21),
        foreground: (208, 208, 208),
        ansi: [(128, 128, 128); 16],
    };
    let tinted = Theme::from_terminal(colors, crate::theme::ColorMode::TrueColor);
    let draw = |home: &mut crate::home::Home| {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(W, H)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                home.draw(frame, area, &fleet, &HashMap::new(), None, now(), tinted);
            })
            .unwrap();
        text(terminal.backend().buffer())
    };
    draw(&mut home);
    home.key(&fleet, key(KeyCode::Home));
    let screen = draw(&mut home);
    let new_agent = row_of(&screen, "New Agent") as usize;
    let lines: Vec<&str> = screen.lines().collect();
    assert!(
        lines[new_agent - 1].trim().starts_with('▄')
            && lines[new_agent + 1].trim().starts_with('▀'),
        "the highlight has an edge on both sides:\n{screen}"
    );
    home.key(&fleet, key(KeyCode::Down));
    let screen = draw(&mut home);
    let lines: Vec<&str> = screen.lines().collect();
    assert!(
        !lines[new_agent - 1].contains('▄'),
        "the edge goes with the highlight:\n{screen}"
    );
}

/// A new Claude agent runs the kind its host publishes, whatever this
/// terminal chats in, so every client starts the same Claude there.
#[test]
fn a_new_claude_runs_the_kind_its_host_publishes() {
    let mut fleet = home_fleet();
    let mut studio = wire::HostEntry::trusted_host(
        b"a",
        "studio",
        wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Direct)),
    );
    studio.providers = vec![wire::ProviderOnHost {
        provider: "claude".into(),
        descriptor: Some(wire::ProviderDescriptor {
            name: "Claude".into(),
            kind: Kind::ClaudePty as i32,
            ..Default::default()
        }),
        ..Default::default()
    }];
    inventory(&mut fleet, wire::inventory_event::Of::Host(studio));
    let mut home = new_home();
    home.key(&fleet, key(KeyCode::Char('n')));
    home_screen(&mut home, &fleet, theme());
    for c in "fix it".chars() {
        home.key(&fleet, key(KeyCode::Char(c)));
    }
    let effects = home.key(&fleet, KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL));
    let [FleetEffect::Start { setup, .. }] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    assert_eq!(setup.host_kind, Kind::ClaudePty);
    let request = setup.request(b"id".to_vec(), None);
    assert_eq!(
        (request.provider.as_str(), request.kind()),
        ("claude", Kind::ClaudePty)
    );
}

#[test]
fn a_new_agent_starts_from_a_draft_with_its_first_prompt() {
    let fleet = home_fleet();
    let mut home = new_home();
    home.key(&fleet, key(KeyCode::Char('n')));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("What should the new agent work on?"),
        "{screen}"
    );
    // Until the host says what Claude would start with, nothing is named.
    assert!(screen.contains("Claude · … · … │ ~/work/amux"), "{screen}");
    home.open_setup()
        .unwrap()
        .offer(b"a", "claude", &[1; 32], &claude_offer());
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("Claude · Opus (high) · ask │ ~/work/amux"),
        "{screen}"
    );
    // Enter on an empty draft does nothing.
    assert!(home.key(&fleet, key(KeyCode::Enter)).is_empty());
    for c in "fix it".chars() {
        home.key(&fleet, key(KeyCode::Char(c)));
    }
    let effects = home.key(&fleet, KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL));
    assert!(
        matches!(effects.as_slice(), [FleetEffect::Start { setup, text, open: false, .. }] if text == "fix it" && setup.host_kind == Kind::ClaudeSdk),
        "{effects:?}"
    );
    // While it starts, keys do not edit the draft.
    home.key(&fleet, key(KeyCode::Char('x')));
    assert_eq!(home.draft.editor.text(), "fix it");
    home.started();
    assert!(home.draft.editor.is_empty());
}

/// docs/TERMINAL.md: "A new agent always shows the values it will start
/// with" on the composer's bottom edge. At 80 columns in a deep folder the
/// edge dropped the model and the permission (even one that never asks)
/// and kept the folder, so the picks were invisible until the agent ran.
/// The folder is what can be shortened; the model and permission are what
/// the person is about to start.
#[test]
fn a_new_agents_edge_keeps_its_model_and_permission_in_a_deep_folder_at_80_columns() {
    let fleet = home_fleet();
    let mut home = crate::home::Home::new(crate::home::Place {
        working_dir: "~/.local/state/amux-qa/20261011-171536/t6/.testnet/net/desk/work".into(),
        ..home_place()
    });
    home.key(&fleet, key(KeyCode::Char('n')));
    let setup = home.open_setup().unwrap();
    setup.offer(b"a", "claude", &[1; 32], &claude_offer());
    setup.pick(crate::setup::Item::Permission, "bypassPermissions");
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, H)).unwrap();
    terminal
        .draw(|frame| {
            let area = frame.area();
            home.draw(frame, area, &fleet, &HashMap::new(), None, now(), theme());
        })
        .unwrap();
    let screen = text(terminal.backend().buffer());
    let edge = screen
        .lines()
        .find(|line| line.contains("╰") && line.contains("Claude"))
        .unwrap_or_else(|| panic!("no edge on\n{screen}"));
    assert!(
        edge.contains("Opus (high)") && edge.contains("never ask"),
        "the edge names the model and the permission it will start with: {edge}"
    );
}

/// What Shift+Tab steps shows on a new agent's edge however narrow the
/// edge is: at 80 columns in a deep folder, Codex's plan mode went on with
/// nothing on the edge saying so, and the agent started planning.
#[test]
fn a_new_codex_edge_shows_the_plan_mode_shift_tab_turned_on_at_80_columns() {
    let fleet = home_fleet();
    let mut home = crate::home::Home::new(crate::home::Place {
        working_dir: "~/.local/state/amux-qa/20261013-043305/t8/.testnet/net/desk/work".into(),
        ..home_place()
    });
    home.key(&fleet, key(KeyCode::Char('n')));
    let setup = home.open_setup().unwrap();
    setup.pick(crate::setup::Item::Kind, "codex");
    setup.offer(b"a", "codex", &[2; 32], &codex_offer());
    setup.pick(crate::setup::Item::Permission, "read-only");
    let edge_of = |home: &mut crate::home::Home| {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, H)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                home.draw(frame, area, &fleet, &HashMap::new(), None, now(), theme());
            })
            .unwrap();
        let screen = text(terminal.backend().buffer());
        screen
            .lines()
            .find(|line| line.contains("╰") && line.contains("Codex"))
            .unwrap_or_else(|| panic!("no edge on\n{screen}"))
            .to_owned()
    };
    assert!(
        !edge_of(&mut home).contains("plan"),
        "{}",
        edge_of(&mut home)
    );
    home.key(&fleet, key(KeyCode::BackTab));
    let edge = edge_of(&mut home);
    assert!(
        edge.contains("plan") && edge.contains("read only"),
        "the edge does not show the plan mode Shift+Tab turned on: {edge}"
    );
    home.key(&fleet, key(KeyCode::BackTab));
    assert!(
        !edge_of(&mut home).contains("plan"),
        "{}",
        edge_of(&mut home)
    );
}

/// What a host offers for Claude, as headless Claude says.
fn claude_offer() -> wire::Catalogue {
    let permission = |value: &str, display_name: &str| wire::OfferedPermission {
        value: value.into(),
        display_name: display_name.into(),
        settable: true,
        ..Default::default()
    };
    let mode = |value: &str, display_name: &str| wire::OfferedMode {
        value: value.into(),
        display_name: display_name.into(),
        normal: value == "default",
        settable: true,
    };
    wire::Catalogue {
        new_agent: Some(wire::AgentSettings {
            model: Some("opus".into()),
            effort: Some("high".into()),
            permission: Some("default".into()),
            ..wire::AgentSettings::default()
        }),
        models: vec![wire::OfferedModel {
            value: "opus".into(),
            display_name: "Opus".into(),
            efforts: vec!["low".into(), "medium".into(), "high".into()],
            ..Default::default()
        }],
        permissions: vec![
            wire::OfferedPermission {
                normal: true,
                ..permission("default", "Ask")
            },
            permission("acceptEdits", "Accept edits"),
            wire::OfferedPermission {
                never_asks: true,
                ..permission("bypassPermissions", "Never ask")
            },
        ],
        modes: vec![mode("default", "Normal"), mode("plan", "Plan")],
        ..Default::default()
    }
}

/// What a host offers for Codex, as its app server says.
fn codex_offer() -> wire::Catalogue {
    let permission = |value: &str, display_name: &str| wire::OfferedPermission {
        value: value.into(),
        display_name: display_name.into(),
        settable: true,
        ..Default::default()
    };
    let mode = |value: &str, display_name: &str| wire::OfferedMode {
        value: value.into(),
        display_name: display_name.into(),
        normal: value == "default",
        settable: true,
    };
    wire::Catalogue {
        new_agent: Some(wire::AgentSettings {
            model: Some("gpt-6.1-sol".into()),
            effort: Some("medium".into()),
            permission: Some("default".into()),
            ..wire::AgentSettings::default()
        }),
        models: vec![
            wire::OfferedModel {
                value: "gpt-6.1-sol".into(),
                display_name: "GPT-6.1 Sol".into(),
                efforts: vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()],
                default_effort: Some("medium".into()),
                ..Default::default()
            },
            wire::OfferedModel {
                value: "gpt-6-mini".into(),
                display_name: "GPT-6 mini".into(),
                efforts: vec!["low".into(), "high".into()],
                default_effort: Some("low".into()),
                ..Default::default()
            },
        ],
        permissions: vec![
            permission("read-only", "Read only"),
            wire::OfferedPermission {
                normal: true,
                ..permission("default", "Ask")
            },
            permission("auto", "Auto"),
            wire::OfferedPermission {
                never_asks: true,
                ..permission("full-access", "Full access")
            },
        ],
        modes: vec![mode("default", "Normal"), mode("plan", "Plan")],
        ..Default::default()
    }
}

/// The labels of a setting's choices, "label · detail ✓" for the current.
fn choice_words(
    home: &mut crate::home::Home,
    fleet: &FleetState,
    item: crate::setup::Item,
) -> Vec<String> {
    let setup = home.open_setup().unwrap();
    setup
        .choices(item, fleet)
        .into_iter()
        .map(|choice| {
            let mut words = choice.label;
            if !choice.detail.is_empty() {
                words.push_str(&format!(" · {}", choice.detail));
            }
            if choice.current {
                words.push_str(" ✓");
            }
            words
        })
        .collect()
}

/// A new Codex agent offers the models, efforts, permissions and modes its
/// host's catalogue lists, and Shift+Tab steps its mode.
#[test]
fn a_new_agent_offers_what_its_host_offers() {
    use crate::setup::Item;
    let fleet = home_fleet();
    let mut home = new_home();
    home.key(&fleet, key(KeyCode::Char('n')));
    home_screen(&mut home, &fleet, theme());
    home.open_setup().unwrap().pick(Item::Kind, "codex");
    // Before the host says, a model can only be named.
    assert!(home.open_setup().unwrap().takes_typed(Item::Model));
    assert!(choice_words(&mut home, &fleet, Item::Effort).is_empty());
    // What another host offers is not this one's.
    home.open_setup()
        .unwrap()
        .offer(b"b", "codex", &[2; 32], &codex_offer());
    assert!(home.open_setup().unwrap().offered.is_none());
    home.open_setup()
        .unwrap()
        .offer(b"a", "codex", &[2; 32], &codex_offer());
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("Codex · GPT-6.1 Sol (medium) · ask │ ~/work/amux"),
        "{screen}"
    );
    assert!(screen.contains("shift+tab mode"), "{screen}");
    assert!(!home.open_setup().unwrap().takes_typed(Item::Model));
    assert_eq!(
        choice_words(&mut home, &fleet, Item::Model),
        ["GPT-6.1 Sol ✓", "GPT-6 mini"]
    );
    assert_eq!(
        choice_words(&mut home, &fleet, Item::Effort),
        ["low", "medium ✓", "high", "xhigh"]
    );
    assert_eq!(
        choice_words(&mut home, &fleet, Item::Permission),
        [
            "read only",
            "ask ✓",
            "auto",
            "full access · acts without asking"
        ]
    );
    assert_eq!(
        choice_words(&mut home, &fleet, Item::Mode),
        ["normal ✓", "plan"]
    );

    // Another model starts at its own default effort.
    home.open_setup().unwrap().pick(Item::Model, "gpt-6-mini");
    assert_eq!(
        choice_words(&mut home, &fleet, Item::Effort),
        ["low ✓", "high"]
    );
    // Shift+Tab steps the mode, which the edge names once it is not the
    // normal one.
    home.key(&fleet, key(KeyCode::BackTab));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("Codex · GPT-6 mini (low) · ask · plan │"),
        "{screen}"
    );
    let request = home.open_setup().unwrap().request(b"id".to_vec(), None);
    assert_eq!(request.provider, "codex", "a Codex agent: {request:?}");
    let config = request.settings();
    // Only what the person picked is sent; the rest is the host's to decide.
    assert_eq!(
        (config.model.as_deref(), config.effort.as_deref()),
        (Some("gpt-6-mini"), None)
    );
    assert_eq!(
        (config.permission.as_deref(), config.mode.as_deref()),
        (None, Some("plan"))
    );
    assert!(request.remember_model && !request.remember_effort);
    // Another agent is another provider's catalogue, asked afresh.
    home.open_setup().unwrap().pick(Item::Kind, "claude");
    assert!(home.open_setup().unwrap().offered.is_none());
}

/// What a sibling copies from its chat is no pick of the person's; what
/// they then change is.
#[test]
fn a_siblings_copied_settings_are_not_remembered() {
    use crate::setup::{Item, Setup};
    let mut setup = Setup::defaults(settings::ChatInSetting::Amux, "~/work", b"a");
    setup.model = Some("opus".into());
    setup.effort = Some("high".into());
    let mut setup = setup.sibling("claude", settings::ChatInSetting::Amux);
    let request = setup.request(b"id".to_vec(), None);
    assert!(!request.remember_model && !request.remember_effort);
    setup.pick(Item::Effort, "low");
    let request = setup.request(b"id".to_vec(), None);
    assert!(!request.remember_model && request.remember_effort);
}

/// Claude's Shift+Tab steps the permissions that still ask and plan in
/// one cycle, as in a chat: plan keeps the permission to go back to, and
/// stepping off it starts the agent not planning.
#[test]
fn a_new_claude_steps_the_permissions_that_still_ask() {
    let fleet = home_fleet();
    let mut home = new_home();
    home.key(&fleet, key(KeyCode::Char('n')));
    home_screen(&mut home, &fleet, theme());
    home.open_setup()
        .unwrap()
        .offer(b"a", "claude", &[1; 32], &claude_offer());
    let mut seen = Vec::new();
    for _ in 0..4 {
        home.key(&fleet, key(KeyCode::BackTab));
        let setup = home.open_setup().unwrap();
        seen.push((setup.permission.clone(), setup.mode.clone()));
    }
    let at = |permission: &str, mode: Option<&str>| {
        (Some(permission.to_owned()), mode.map(str::to_owned))
    };
    assert_eq!(
        seen,
        [
            at("acceptEdits", None),
            at("acceptEdits", Some("plan")),
            at("default", None),
            at("acceptEdits", None),
        ]
    );
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("Claude · Opus (high) · accept edits │"),
        "{screen}"
    );
    assert!(screen.contains("shift+tab permission"), "{screen}");
}

/// A provider its host says is signed out is named so where it is chosen,
/// with its host's words for signing in.
#[test]
fn a_new_agent_says_when_its_provider_is_not_signed_in() {
    use crate::setup::Item;
    let mut fleet = home_fleet();
    let mut studio = host(b"a", "studio", Reads::Online);
    if let wire::inventory_event::Of::Host(entry) = &mut studio {
        entry.providers = vec![
            offered("claude", "Claude", Kind::ClaudeSdk),
            wire::ProviderOnHost {
                signed_in: false,
                ..crate::sessions::hinted(
                    offered("codex", "Codex", Kind::Codex),
                    "Run codex login.",
                )
            },
        ];
    }
    inventory(&mut fleet, studio);
    let mut home = new_home();
    home.key(&fleet, key(KeyCode::Char('n')));
    home_screen(&mut home, &fleet, theme());
    assert_eq!(
        choice_words(&mut home, &fleet, Item::Kind),
        ["Claude ✓", "Codex · not signed in · Run codex login."]
    );
    home.open_setup().unwrap().pick(Item::Kind, "codex");
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(screen.contains("Codex (not signed in) · …"), "{screen}");

    // The form for an agent used in its own terminal says it on the chip.
    let mut home = crate::home::Home::new(crate::home::Place {
        chat_in: settings::ChatInSetting::Native,
        ..home_place()
    });
    home.key(&fleet, key(KeyCode::Char('n')));
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(W, H)).unwrap();
    terminal
        .draw(|frame| {
            let area = frame.area();
            home.draw(frame, area, &fleet, &HashMap::new(), None, now(), theme());
        })
        .unwrap();
    let screen = text(terminal.backend().buffer());
    assert!(
        screen.contains(" Claude   Codex · not signed in "),
        "{screen}"
    );
}

/// A new agent can start in a new worktree, from the composer's settings
/// or the own-terminal form's checkbox, and the request asks for one; a
/// start the host refuses says why in the form and keeps what was typed.
#[test]
fn a_new_agent_asks_for_a_new_worktree_and_shows_why_a_start_failed() {
    let fleet = home_fleet();
    let ctrl_s = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
    let refused = "starting in a new worktree: the repository already has a branch named fix-it";
    let mut home = new_home();
    home.key(&fleet, key(KeyCode::Char('n')));
    home_screen(&mut home, &fleet, theme());
    home.key(&fleet, ctrl_s);
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(screen.contains("w worktree"), "{screen}");
    home.key(&fleet, key(KeyCode::Char('w')));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("│ ~/work/amux · new worktree │"),
        "{screen}"
    );
    for c in "fix it".chars() {
        home.key(&fleet, key(KeyCode::Char(c)));
    }
    let effects = home.key(&fleet, key(KeyCode::Enter));
    let [FleetEffect::Start { setup, .. }] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    assert!(setup.request(b"id".to_vec(), None).new_workspace);
    assert!(home.start_failed(refused.to_owned()));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("Could not start the agent: starting in a new worktree:"),
        "{screen}"
    );
    assert!(screen.contains("fix it"), "{screen}");
    // Started again, the old reason goes; off again, the request asks for
    // none.
    home.key(&fleet, ctrl_s);
    home.key(&fleet, key(KeyCode::Char('w')));
    let effects = home.key(&fleet, key(KeyCode::Enter));
    let [FleetEffect::Start { setup, .. }] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    assert!(!setup.request(b"id".to_vec(), None).new_workspace);
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(!screen.contains("Could not start"), "{screen}");
    // Left meanwhile, the form has nowhere to say it.
    home.key(&fleet, key(KeyCode::Esc));
    assert!(!home.start_failed(refused.to_owned()));

    // The form for an agent used in its own terminal: a checkbox.
    let mut home = crate::home::Home::new(crate::home::Place {
        chat_in: settings::ChatInSetting::Native,
        ..home_place()
    });
    home.key(&fleet, key(KeyCode::Char('n')));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(screen.contains("Worktree  [ ] new worktree"), "{screen}");
    // Out of the name, down to the last row, and Space ticks it.
    home.key(&fleet, key(KeyCode::Esc));
    for _ in 0..4 {
        home.key(&fleet, key(KeyCode::Down));
    }
    home.key(&fleet, key(KeyCode::Char(' ')));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(screen.contains("Worktree  [✓] new worktree"), "{screen}");
    let effects = home.key(&fleet, key(KeyCode::Enter));
    let [FleetEffect::Start { setup, .. }] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    assert!(setup.request(b"id".to_vec(), None).new_workspace);
    assert!(home.start_failed(refused.to_owned()));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("Could not start the agent: starting in a new worktree:"),
        "{screen}"
    );
    assert!(screen.contains("[Start]"), "{screen}");
}

#[test]
fn the_filter_lives_in_the_top_line_and_narrows_the_list() {
    let fleet = home_fleet();
    let mut home = new_home();
    home.key(&fleet, key(KeyCode::Char('/')));
    for c in "arch".chars() {
        home.key(&fleet, key(KeyCode::Char(c)));
    }
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        // The top line sits under one blank line.
        screen.lines().nth(1).unwrap().contains("/ arch"),
        "{screen}"
    );
    // The filter looks through folded sections too.
    assert!(screen.contains("archive"), "{screen}");
    assert!(!screen.contains("alpha"), "{screen}");
    home.key(&fleet, key(KeyCode::Enter));
    home.key(&fleet, key(KeyCode::Esc));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("alpha") && !screen.contains("archive"),
        "{screen}"
    );
}

// --- the feed -------------------------------------------------------------

fn click(view: &mut ChatView, state: &SessionState, screen: &str, words: &str) -> Vec<ChatEffect> {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let row = screen
        .lines()
        .position(|line| line.contains(words))
        .unwrap_or_else(|| panic!("{words} is not on\n{screen}"));
    let press = |kind| MouseEvent {
        kind,
        column: 6,
        row: row as u16,
        modifiers: KeyModifiers::NONE,
    };
    view.mouse(
        state,
        press(MouseEventKind::Down(MouseButton::Left)),
        theme(),
    );
    view.mouse(state, press(MouseEventKind::Up(MouseButton::Left)), theme())
}

/// Tool steps between two replies fold to one line of counts, which opens
/// to the steps; a step opens in turn.
#[test]
fn a_run_folds_to_its_counts_and_opens_to_its_steps() {
    let mut items = replies(1, 1);
    items.extend((2..=4).map(|order| item(order, Some(&format!("src/file{order}.rs")))));
    items.extend(replies(5, 5));
    let state = chat(items);
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("▸ Read 3 files"), "{screen}");
    assert!(!screen.contains("src/file2.rs"), "{screen}");

    // Opened, every step has its own line under the line that folds it:
    // no merged line, which would only repeat that one.
    assert!(click(&mut view, &state, &screen, "Read 3 files").is_empty());
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("▾ Read 3 files"), "{screen}");
    assert_eq!(screen.matches("Read 3 files").count(), 1, "{screen}");
    for order in 2..=4 {
        assert!(screen.contains(&format!("src/file{order}.rs")), "{screen}");
    }

    // And the run folds again from its line.
    click(&mut view, &state, &screen, "Read 3 files");
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("▸ Read 3 files"), "{screen}");
}

/// An opened run longer than the window stays open as the reader scrolls
/// into it and its older steps page in below.
#[test]
fn an_opened_run_stays_open_as_its_older_steps_page_in() {
    let mut items: Vec<Item> = (41..=60)
        .map(|order| item(order, Some(&format!("src/file{order}.rs"))))
        .collect();
    items.extend(replies(61, 61));
    let mut state = chat(items);
    assert!(state.transcript().has_older());
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (screen, _) = feed(&mut view, &state);
    click(&mut view, &state, &screen, "Read 20+ files");
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("src/file59.rs"), "{screen}");

    let epoch = state.epoch();
    state.update(Msg::Entries {
        entries: item_entries(
            (21..=40)
                .map(|order| item(order, Some(&format!("src/file{order}.rs"))))
                .collect(),
        ),
        exhausted: false,
        epoch,
    });
    let (screen, _) = feed(&mut view, &state);
    assert!(!screen.contains("▸"), "the run folded:\n{screen}");
    assert!(screen.contains("src/file59.rs"), "{screen}");
    // Scrolled up, the paged steps draw on their own lines under the
    // run's line.
    let mut screen = screen;
    for _ in 0..10 {
        if screen.contains("Read 40+ files") {
            break;
        }
        view.key(&state, key(KeyCode::PageUp), theme());
        screen = feed(&mut view, &state).0;
    }
    assert!(screen.contains("▾ Read 40+ files"), "{screen}");
    for order in 21..=25 {
        assert!(screen.contains(&format!("src/file{order}.rs")), "{screen}");
    }
}

/// A failed command its turn left unresolved stays in view where it ran
/// when its run folds; one the agent redid folds with the rest.
#[test]
fn a_folded_run_keeps_a_failure_its_turn_left_unresolved() {
    use wire::claude_item::Kind as K;
    let command = |order: u64, line: &str, exit: i32| {
        let mut item = item(order, Some("unused"));
        item.body = wire::ClaudeItem {
            kind: Some(K::Tool(wire::ClaudeToolCall {
                name: "Bash".into(),
                state: ToolState::Succeeded as i32,
                class: ToolClass::Consequential as i32,
                input: Some(interpret::tool_input(
                    "Bash",
                    "",
                    &serde_json::json!({ "command": line }),
                    "",
                )),
                exit_code: Some(exit),
                ..Default::default()
            })),
        }
        .encode_to_vec();
        item
    };
    let mut items = replies(1, 1);
    items.push(command(2, "just lint", 1));
    items.push(command(3, "just lint", 0));
    items.push(command(4, "just docs-check", 1));
    items.push(item(5, Some("docs/a.md")));
    items.extend(replies(6, 6));
    let state = chat(items.clone());
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("▸ Read 1 file, ran 3 commands"), "{screen}");
    assert!(
        !screen.contains("just docs-check"),
        "until the turn ends the agent may fix it\n{screen}"
    );

    // The turn ended there: opened, its folded run keeps the failure.
    let state = turned_chat(vec![Turned::new(1, items, wire::TurnOutcome::Completed)]);
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (screen, _) = feed(&mut view, &state);
    click(&mut view, &state, &screen, "Worked for");
    // The line holds its place; at the bottom the whole turn shows.
    view.key(
        &state,
        KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL),
        theme(),
    );
    let (screen, _) = feed(&mut view, &state);
    assert!(
        screen.contains("✗ Ran just docs-check · exit 1"),
        "{screen}"
    );
    assert!(!screen.contains("just lint"), "{screen}");
    let failure = row_of(&screen, "just docs-check");
    assert!(failure < row_of(&screen, "3 commands"), "{screen}");
}

/// Items filed under turn `turn`, and the turn's record as the daemon
/// commits it when it ends: `opened_by`, `steers` and `answer` name items
/// by order.
struct Turned {
    turn: u64,
    items: Vec<Item>,
    outcome: wire::TurnOutcome,
    detail: &'static str,
    ran_ms: i64,
    opened_by: Vec<u64>,
    steers: Vec<u64>,
    answer: Vec<u64>,
    /// Its work came live and is held; otherwise only what its fold
    /// shows is, as when the chat opened after it ended.
    held: bool,
}

impl Turned {
    fn new(turn: u64, items: Vec<Item>, outcome: wire::TurnOutcome) -> Turned {
        let first = items.first().map_or(0, |item| item.order);
        let last = items.last().map_or(0, |item| item.order);
        Turned {
            turn,
            items,
            outcome,
            detail: "",
            ran_ms: 91_000,
            opened_by: vec![first],
            steers: Vec::new(),
            answer: vec![last],
            held: true,
        }
    }
}

/// A live chat of finished turns, each committed as the daemon commits it:
/// its items, then its record with the items its fold draws.
fn turned_chat(turns: Vec<Turned>) -> SessionState {
    let mut state = chat(Vec::new());
    for turned in turns {
        let first = turned.items.first().map_or(0, |item| item.order);
        let last = turned.items.last().map_or(0, |item| item.order);
        let started = first as i64 * 1_000;
        if turned.held {
            state.update(event(session_event::Of::Turn(wire::TurnEntry {
                turn: Some(wire::Turn {
                    id: turned.turn,
                    revision: 1,
                    started_at_ms: started,
                    ..wire::Turn::default()
                }),
                shown: Vec::new(),
            })));
            for mut item in turned.items.clone() {
                item.turn = turned.turn;
                state.update(event(session_event::Of::Item(item)));
            }
        }
        let keys = |orders: &[u64]| orders.iter().map(|order| format!("k{order}")).collect();
        let record = wire::Turn {
            id: turned.turn,
            revision: 2,
            first_order: first,
            last_order: last,
            started_at_ms: started,
            ended_at_ms: Some(started + turned.ran_ms),
            outcome: turned.outcome as i32,
            opened_by: keys(&turned.opened_by),
            steers: keys(&turned.steers),
            answer: keys(&turned.answer),
            body: if turned.detail.is_empty() {
                Vec::new()
            } else {
                wire::TurnBody {
                    detail: turned.detail.into(),
                    duration_ms: None,
                }
                .encode_to_vec()
            },
        };
        let shown = turned
            .items
            .iter()
            .filter(|item| {
                let order = &item.order;
                turned.opened_by.contains(order)
                    || turned.steers.contains(order)
                    || turned.answer.contains(order)
            })
            .map(|item| Item {
                turn: turned.turn,
                ..item.clone()
            })
            .collect();
        state.update(event(session_event::Of::Turn(wire::TurnEntry {
            turn: Some(record),
            shown,
        })));
    }
    state
}

/// The opened line stays on its screen row: its work goes in between it
/// and its answer as each page lands, and closing collapses the work into
/// it. Following the newest row with the screen full, and in a chat too
/// short to fill it.
#[test]
fn an_opened_turns_line_holds_its_row_through_every_page_and_the_close() {
    for earlier in [5, 0] {
        let mut turns: Vec<Turned> = (0..earlier)
            .map(|at| {
                let from = at * 4 + 1;
                let mut items = vec![prompt_item(from, &format!("prompt {at}"))];
                items.extend(replies(from + 1, from + 3));
                Turned::new(at + 1, items, wire::TurnOutcome::Completed)
            })
            .collect();
        let from = earlier * 4 + 1;
        let mut work = vec![prompt_item(from, "the last prompt")];
        work.extend(replies(from + 1, from + 2));
        work.push(item(from + 3, Some("src/journal.rs")));
        work.push(item(from + 4, Some("src/writer.rs")));
        work.extend(replies(from + 5, from + 8));
        let opened = earlier + 1;
        turns.push(Turned {
            ran_ms: 5_000,
            held: false,
            ..Turned::new(opened, work.clone(), wire::TurnOutcome::Completed)
        });
        let mut state = turned_chat(turns);
        let mut view = ChatView::new(b"agent".to_vec(), 0, false);
        let (screen, _) = feed(&mut view, &state);
        let first_work = format!("reply number {}", from + 1);
        assert!(!screen.contains(&first_work), "{screen}");
        let row = row_of(&screen, "Worked for 5s ›");
        let held = |screen: &str, what: &str| {
            assert_eq!(
                row_of(screen, "Worked for 5s ⌄"),
                row,
                "{what}, with {earlier} turns before:\n{screen}"
            );
        };

        let effects = click(&mut view, &state, &screen, "Worked for 5s");
        assert_eq!(effects, vec![ChatEffect::OpenTurn(opened)]);
        let (screen, _) = feed(&mut view, &state);
        held(&screen, "opened");
        assert!(screen.contains("loading"), "{screen}");

        let page = |state: &mut SessionState, items: &[Item], done: bool| {
            let epoch = state.epoch();
            state.update(Msg::TurnItems {
                turn: opened,
                items: items
                    .iter()
                    .map(|item| Item {
                        turn: opened,
                        ..item.clone()
                    })
                    .collect(),
                done,
                epoch,
            });
        };
        page(&mut state, &work[..3], false);
        let (screen, _) = feed(&mut view, &state);
        held(&screen, "its first page landed");
        assert!(row < row_of(&screen, &first_work), "{screen}");
        page(&mut state, &work[3..], true);
        let (screen, _) = feed(&mut view, &state);
        held(&screen, "its last page landed");
        assert!(!screen.contains("loading"), "{screen}");

        let effects = click(&mut view, &state, &screen, "Worked for 5s");
        assert_eq!(effects, vec![ChatEffect::CloseTurn(opened)]);
        let (screen, _) = feed(&mut view, &state);
        assert_eq!(
            row_of(&screen, "Worked for 5s ›"),
            row,
            "closed, with {earlier} turns before:\n{screen}"
        );
    }
}

/// A chat opened mid-way through a running turn draws the turn's prompt,
/// one "Earlier work" row and its newest items. Opened by a click, Enter or
/// the leader's o, the row holds its screen row while the earlier work
/// lands under it a page at a time, above the newest items, and closing
/// collapses the work back into it. With the screen full, and in a chat
/// too short to fill it.
#[test]
fn the_earlier_work_row_holds_its_row_through_every_page_and_the_close() {
    const TALL: u16 = 64;
    for earlier in [5, 0] {
        let turns: Vec<Turned> = (0..earlier)
            .map(|at| {
                let from = at * 4 + 1;
                let mut items = vec![prompt_item(from, &format!("prompt {at}"))];
                items.extend(replies(from + 1, from + 3));
                Turned::new(at + 1, items, wire::TurnOutcome::Completed)
            })
            .collect();
        let mut state = turned_chat(turns);
        // The running turn: its prompt, then work the opening left out,
        // then its newest items.
        let from = earlier * 4 + 1;
        let running = earlier + 1;
        let mut work = replies(from + 1, from + 2);
        work.push(item(from + 3, Some("src/journal.rs")));
        work.push(item(from + 4, Some("src/writer.rs")));
        work.extend(replies(from + 5, from + 6));
        // As an opening sends it: the newest items, a tail's worth.
        let last = from + 6 + u64::from(wire::RUNNING_TURN_TAIL);
        let newest = replies(from + 7, last);
        let prompt = Item {
            turn: running,
            ..prompt_item(from, "the running prompt")
        };
        state.update(event(session_event::Of::Turn(wire::TurnEntry {
            turn: Some(wire::Turn {
                id: running,
                revision: last,
                first_order: from,
                last_order: last,
                started_at_ms: from as i64 * 1_000,
                opened_by: vec![prompt.key.clone()],
                ..wire::Turn::default()
            }),
            shown: vec![prompt],
        })));
        for item in &newest {
            state.update(event(session_event::Of::Item(Item {
                turn: running,
                ..item.clone()
            })));
        }
        let mut view = ChatView::new(b"agent".to_vec(), 0, false);
        // Tall enough for the row to show above a tail of newest items.
        let feed = |view: &mut ChatView, state: &SessionState| {
            text(&draw(view, state, 0, W, TALL, theme()).0)
        };
        let screen = feed(&mut view, &state);
        let first_work = format!("reply number {}", from + 1);
        let newest_work = format!("reply number {}", from + 7);
        let shows = |screen: &str, words: &str| screen.lines().any(|line| line.trim() == words);
        assert!(!shows(&screen, &first_work), "{screen}");
        assert!(
            row_of(&screen, "the running prompt") < row_of(&screen, "Earlier work ›")
                && row_of(&screen, "Earlier work ›") < row_of(&screen, &newest_work),
            "{screen}"
        );
        let row = row_of(&screen, "Earlier work ›");
        let held = |screen: &str, what: &str| {
            assert_eq!(
                row_of(screen, "Earlier work ⌄"),
                row,
                "{what}, with {earlier} turns before:\n{screen}"
            );
        };

        // Enter on the focused row and the leader's o open it as a click
        // does.
        let id = ui_view::earlier_work_id(running);
        view.focus = Some(id.clone());
        let effects = view.key(&state, key(KeyCode::Enter), theme());
        assert_eq!(effects, vec![ChatEffect::OpenTurn(running)]);
        let effects = view.toggle_expanded(&state);
        assert_eq!(effects, vec![ChatEffect::CloseTurn(running)]);
        state.update(Msg::TurnClosed { turn: running });
        view.focus = None;
        let screen = feed(&mut view, &state);
        assert_eq!(row_of(&screen, "Earlier work ›"), row, "{screen}");

        let effects = click(&mut view, &state, &screen, "Earlier work");
        assert_eq!(effects, vec![ChatEffect::OpenTurn(running)]);
        let screen = feed(&mut view, &state);
        held(&screen, "opened");
        assert!(screen.contains("loading"), "{screen}");

        let page = |state: &mut SessionState, items: &[Item], done: bool| {
            let epoch = state.epoch();
            state.update(Msg::TurnItems {
                turn: running,
                items: items
                    .iter()
                    .map(|item| Item {
                        turn: running,
                        ..item.clone()
                    })
                    .collect(),
                done,
                epoch,
            });
        };
        page(&mut state, &work[..3], false);
        let screen = feed(&mut view, &state);
        held(&screen, "its first page landed");
        assert!(row < row_of(&screen, &first_work), "{screen}");
        page(&mut state, &work[3..], true);
        let screen = feed(&mut view, &state);
        held(&screen, "its last page landed");
        assert!(!screen.contains("loading"), "{screen}");

        let effects = click(&mut view, &state, &screen, "Earlier work");
        assert_eq!(effects, vec![ChatEffect::CloseTurn(running)]);
        state.update(Msg::TurnClosed { turn: running });
        let screen = feed(&mut view, &state);
        assert_eq!(
            row_of(&screen, "Earlier work ›"),
            row,
            "closed, with {earlier} turns before:\n{screen}"
        );
    }
}

/// The running turn's earlier work, opened and read whole, then dropped by
/// a reconnect whose re-tail does not meet it (no Reset, so the chat's
/// epoch stays): the next frame asks for it to be read again, rather than
/// leaving the row on "loading" until the reader closes and opens it.
#[test]
fn an_open_earlier_work_dropped_by_a_reconnect_is_read_again() {
    let mut state = turned_chat(Vec::new());
    let running = 1;
    let tail = u64::from(wire::RUNNING_TURN_TAIL);
    let record = |revision: u64, last: u64| {
        event(session_event::Of::Turn(wire::TurnEntry {
            turn: Some(wire::Turn {
                id: running,
                revision,
                first_order: 1,
                last_order: last,
                started_at_ms: 1_000,
                opened_by: vec!["k1".into()],
                ..wire::Turn::default()
            }),
            shown: vec![Item {
                turn: running,
                ..prompt_item(1, "the running prompt")
            }],
        }))
    };
    let newest = |state: &mut SessionState, from: u64| {
        for item in replies(from, from + tail - 1) {
            state.update(event(session_event::Of::Item(Item {
                turn: running,
                ..item
            })));
        }
    };
    // Opened on the turn past its first six items of work.
    state.update(record(1, 7 + tail - 1));
    newest(&mut state, 8);
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    // Tall enough for the row to show above a tail of newest items.
    let feed =
        |view: &mut ChatView, state: &SessionState| text(&draw(view, state, 0, W, 64, theme()).0);
    let screen = feed(&mut view, &state);
    let effects = click(&mut view, &state, &screen, "Earlier work");
    assert_eq!(effects, vec![ChatEffect::OpenTurn(running)]);
    let epoch = state.epoch();
    state.update(Msg::TurnItems {
        turn: running,
        items: replies(2, 7)
            .into_iter()
            .map(|item| Item {
                turn: running,
                ..item
            })
            .collect(),
        done: true,
        epoch,
    });
    feed(&mut view, &state);
    assert_eq!(view.owed_reads(), Vec::<u64>::new());

    // The stream drops and comes back far past what the window holds.
    state.update(Msg::Connection(ui_state::Connection::Reconnecting));
    state.update(record(2, 100 + tail - 1));
    newest(&mut state, 100);
    state.update(event(session_event::Of::CaughtUp(wire::CaughtUp {
        revision: 2,
    })));
    assert_eq!(state.epoch(), epoch, "no Reset swapped the transcript");
    let screen = feed(&mut view, &state);
    assert!(screen.contains("loading"), "{screen}");
    assert_eq!(view.owed_reads(), vec![running]);
}

/// A finished turn folds to its prompt, its line and its answer; Enter on
/// its focused line opens it, its work drawn between the line and the
/// answer with its reads folded to a run's line, and closes it again; a
/// click on the line does the same.
#[test]
fn a_finished_turn_folds_and_opens_on_enter() {
    let mut work = vec![prompt_item(1, "How does the journal rotate?")];
    work.extend(replies(2, 2));
    work.push(item(3, Some("src/journal.rs")));
    work.push(item(4, Some("src/writer.rs")));
    work.extend(replies(5, 5));
    let state = turned_chat(vec![Turned::new(1, work, wire::TurnOutcome::Completed)]);
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("How does the journal rotate?"), "{screen}");
    assert!(screen.contains("Worked for 1m 31s ›"), "{screen}");
    assert!(screen.contains("reply number 5"), "{screen}");
    assert!(!screen.contains("reply number 2"), "{screen}");
    assert!(!screen.contains("Read 2 files"), "{screen}");
    assert!(
        row_of(&screen, "How does the journal") < row_of(&screen, "Worked for")
            && row_of(&screen, "Worked for") < row_of(&screen, "reply number 5"),
        "{screen}"
    );

    view.focus = Some("turn-line:1".into());
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    assert_eq!(effects, vec![ChatEffect::OpenTurn(1)]);
    // The line holds its place, the answer pushed below the screen; at the
    // bottom the whole turn shows.
    let (screen, _) = feed(&mut view, &state);
    assert!(!screen.contains("reply number 5"), "{screen}");
    view.key(
        &state,
        KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL),
        theme(),
    );
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("Worked for 1m 31s ⌄"), "{screen}");
    assert!(screen.contains("▸ Read 2 files"), "{screen}");
    assert!(
        row_of(&screen, "Worked for") < row_of(&screen, "reply number 2")
            && row_of(&screen, "reply number 2") < row_of(&screen, "Read 2 files")
            && row_of(&screen, "Read 2 files") < row_of(&screen, "reply number 5"),
        "{screen}"
    );
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    assert_eq!(effects, vec![ChatEffect::CloseTurn(1)]);
    let (screen, _) = feed(&mut view, &state);
    assert!(!screen.contains("reply number 2"), "{screen}");

    view.focus = None;
    let (screen, _) = feed(&mut view, &state);
    let effects = click(&mut view, &state, &screen, "Worked for");
    assert_eq!(effects, vec![ChatEffect::OpenTurn(1)]);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("reply number 2"), "{screen}");
}

/// From the chat's oldest row, the focus walks up from the newest row on
/// screen to the first turn's line, and Enter opens that turn.
#[test]
fn the_first_turn_opens_from_the_top_by_the_keys() {
    use wire::TurnOutcome as O;
    let turns = (0..4)
        .map(|at| {
            let from = at * 3 + 1;
            let mut items = vec![prompt_item(from, &format!("prompt {at}"))];
            items.extend(replies(from + 1, from + 2));
            Turned::new(at + 1, items, O::Completed)
        })
        .collect();
    let state = turned_chat(turns);
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    feed(&mut view, &state);
    view.key(
        &state,
        KeyEvent::new(KeyCode::Home, KeyModifiers::CONTROL),
        theme(),
    );
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("prompt 0"), "{screen}");
    let mut steps = 0;
    while view.focus.as_deref() != Some("turn-line:1") {
        view.move_focus(&state, true, theme());
        feed(&mut view, &state);
        steps += 1;
        assert!(steps < 20, "{:?}", view.focus);
    }
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    assert_eq!(effects, vec![ChatEffect::OpenTurn(1)]);
}

/// Each way a turn ends has its line: worked, stopped, failed with its
/// words under its answer, and ended, with the provider's exit under it or
/// nothing more to say.
#[test]
fn the_turn_line_says_how_each_turn_ended() {
    use wire::TurnOutcome as O;
    let turn = |id: u64, from: u64, outcome, ran_ms, detail, answered: bool| {
        let mut items = vec![prompt_item(from, &format!("prompt {id}"))];
        if answered {
            items.extend(replies(from + 1, from + 1));
        }
        let mut turned = Turned::new(id, items, outcome);
        turned.ran_ms = ran_ms;
        turned.detail = detail;
        if !answered {
            turned.answer.clear();
        }
        turned
    };
    let state = turned_chat(vec![
        turn(1, 1, O::Completed, 91_000, "", true),
        turn(2, 3, O::Interrupted, 40_000, "", true),
        turn(3, 5, O::Failed, 3_000, "Invalid API key", true),
        turn(4, 7, O::Exited, 180_000, "exit code 1", true),
        turn(5, 9, O::Unspecified, 2_000, "", false),
    ]);
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let screen = text(&draw(&mut view, &state, 0, W, 60, theme()).0);
    for words in [
        "Worked for 1m 31s ›",
        "Stopped after 40s ›",
        "Failed after 3s ›",
        "Ended after 3m ›",
        "Ended after 2s ›",
    ] {
        assert!(screen.contains(words), "{words}:\n{screen}");
    }
    // A failure's and an exit's words sit under the turn's final message.
    assert!(
        row_of(&screen, "Failed after") < row_of(&screen, "reply number 6")
            && row_of(&screen, "reply number 6") < row_of(&screen, "Invalid API key"),
        "{screen}"
    );
    assert!(
        row_of(&screen, "reply number 8") < row_of(&screen, "Claude exited: exit code 1"),
        "{screen}"
    );
}

/// A failed turn that ran steps and never answered keeps its words under
/// its line when opened, rather than under its last step, which then
/// follows the line.
#[test]
fn a_failed_turn_with_no_answer_keeps_its_words_under_its_line_when_opened() {
    let mut items = vec![prompt_item(1, "go")];
    items.push(item(2, Some("src/a.rs")));
    items.push(item(3, Some("src/b.rs")));
    let mut turned = Turned::new(1, items, wire::TurnOutcome::Failed);
    turned.detail = "Invalid API key";
    turned.answer.clear();
    let state = turned_chat(vec![turned]);
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    view.fold.turns.insert(1);
    let screen = text(&draw(&mut view, &state, 0, W, 40, theme()).0);
    assert!(screen.contains("Read 2 files"), "{screen}");
    assert!(
        row_of(&screen, "Failed after") < row_of(&screen, "Invalid API key")
            && row_of(&screen, "Invalid API key") < row_of(&screen, "Read 2 files"),
        "{screen}"
    );
}

/// A command Claude described reads as its description, the command faint
/// under it; under way, its run shows only it below what the rest did, and
/// a failure the turn left keeps both lines when the run folds.
#[test]
fn a_described_command_reads_as_its_description_over_the_command() {
    use wire::claude_item::Kind as K;
    let described = |order: u64, line: &str, said: &str, state: ToolState, exit| {
        let mut item = item(order, Some("unused"));
        item.body = wire::ClaudeItem {
            kind: Some(K::Tool(wire::ClaudeToolCall {
                name: "Bash".into(),
                state: state as i32,
                class: ToolClass::Consequential as i32,
                input: Some(interpret::tool_input(
                    "Bash",
                    "",
                    &serde_json::json!({ "command": line, "description": said }),
                    "",
                )),
                exit_code: exit,
                ..Default::default()
            })),
        }
        .encode_to_vec();
        item
    };
    let mut items = replies(1, 1);
    items.push(item(2, Some("src/a.rs")));
    items.push(item(3, Some("src/b.rs")));
    items.push(described(
        4,
        "timeout 900 just premerge",
        "Run the quick checks",
        ToolState::Running,
        None,
    ));
    let state = chat(items.clone());
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("▸ Read 2 files"), "{screen}");
    assert!(!screen.contains("src/b.rs"), "{screen}");
    assert!(screen.contains("● Run the quick checks"), "{screen}");
    assert!(screen.contains("$ timeout 900 just premerge"), "{screen}");
    assert!(!screen.contains("Running"), "{screen}");

    // It failed and the turn ended there: the run folds and keeps it.
    items.pop();
    items.push(described(
        4,
        "timeout 900 just premerge",
        "Run the quick checks",
        ToolState::Succeeded,
        Some(1),
    ));
    items.extend(replies(5, 5));
    let state = turned_chat(vec![Turned::new(1, items, wire::TurnOutcome::Completed)]);
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (screen, _) = feed(&mut view, &state);
    click(&mut view, &state, &screen, "Worked for");
    // The line holds its place; at the bottom the whole turn shows.
    view.key(
        &state,
        KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL),
        theme(),
    );
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("▸ Read 2 files, ran 1 command"), "{screen}");
    assert!(
        screen.contains("✗ Run the quick checks · exit 1"),
        "{screen}"
    );
    assert!(screen.contains("$ timeout 900 just premerge"), "{screen}");
}

/// A layout file written when a chat could show or hide its tool steps
/// still loads, its choice ignored, and saving it again drops the field.
#[test]
fn an_old_layout_files_tool_steps_are_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("layout.json");
    std::fs::write(
        &path,
        r#"{"overview": true, "chats": {"01": {"folds": ["usage"], "tools": "hide", "changed_ms": 5}}}"#,
    )
    .unwrap();
    let mut layout = crate::app::Layout::load(Some(&path));
    assert!(layout.overview);
    assert_eq!(layout.chats["01"].folds, ["usage"]);
    layout.save(Some(&path));
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(!saved.contains("tools"), "{saved}");
}

/// The layout keeps only the most recently changed chats: an agent deleted
/// elsewhere is never named to this client, so age bounds the file.
#[test]
fn the_layout_keeps_the_most_recently_changed_chats() {
    use crate::chat::pane::Section;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("layout.json");
    let mut layout = crate::app::Layout::default();
    let folded: HashSet<Section> = [Section::Usage].into_iter().collect();
    for n in 0..crate::app::CHATS_KEPT + 5 {
        let id = (n as u32).to_be_bytes();
        assert!(layout.set_folds(&id, &folded));
        let key: String = id.iter().map(|b| format!("{b:02x}")).collect();
        layout.chats.get_mut(&key).unwrap().changed_ms = n as i64;
    }
    layout.save(Some(&path));
    let layout = crate::app::Layout::load(Some(&path));
    assert_eq!(layout.chats.len(), crate::app::CHATS_KEPT);
    assert!(layout.folds_of(&0u32.to_be_bytes()).is_empty());
    let newest = (crate::app::CHATS_KEPT as u32 + 4).to_be_bytes();
    assert_eq!(layout.folds_of(&newest), folded);
    let leftovers = std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(leftovers, 1, "no temporary file is left beside it");
}

/// The header names the agent under one blank line, and the composer is
/// boxed.
#[test]
fn the_chat_header_names_the_agent_and_offers_the_diff_and_home() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let state = chat_in_git(replies(1, 2), Some("main"));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let (screen, _) = feed(&mut view, &state);
    assert!(
        screen.lines().next().unwrap_or_default().trim().is_empty(),
        "{screen}"
    );
    let first = screen.lines().nth(1).unwrap_or_default();
    // The name, then the controls; where the chat stands is left to the
    // feed while nothing is wrong.
    assert!(first.trim_start().starts_with("worker"), "{screen}");
    assert!(
        first.contains("[Diff +42 −7]") && first.contains("[Home]"),
        "{screen}"
    );
    assert!(!first.contains("idle"), "{screen}");
    // The composer is boxed and the keys sit one blank line under it.
    let lines: Vec<&str> = screen.lines().collect();
    let edge = lines
        .iter()
        .rposition(|line| line.contains('╯'))
        .expect(&screen);
    assert!(lines[edge + 1].trim().is_empty(), "{screen}");
    assert!(lines[edge + 2].contains("ctrl+a more"), "{screen}");
    // [Home] goes home.
    let column = first.find("[Home]").expect(&screen);
    let column = first[..column].chars().count() as u16 + 1;
    let effects = view.mouse(
        &state,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row: 1,
            modifiers: KeyModifiers::NONE,
        },
        theme(),
    );
    assert!(matches!(effects.as_slice(), [ChatEffect::Home]));
}

/// A chat like `chat` whose agent works on a branch with changes, with
/// `base` as the branch it left.
fn chat_in_git(items: Vec<Item>, base: Option<&str>) -> SessionState {
    let totals = |files, added, removed| wire::ChangeTotals {
        files,
        added,
        removed,
    };
    let mut agent = fixtures::agent(Kind::ClaudeSdk);
    agent.status_mut().git = Some(wire::Git {
        checkout: None,
        branch: Some("topic".into()),
        base_branch: base.map(str::to_owned),
        uncommitted: Some(totals(2, 42, 7)),
        on_branch: Some(totals(5, 120, 30)),
    });
    let mut state = SessionState::new(agent, crate::chat::layout::CAP as usize);
    state.update(Msg::Connection(ui_state::Connection::Live));
    state.update(snapshot(Phase::Idle, vec![], vec![]));
    for item in items {
        state.update(event(session_event::Of::Item(item)));
    }
    state.update(caught_up(0));
    state
}

/// The header counts the comparison the person chose, from the agent's
/// row: uncommitted changes, or everything since the branch left its base.
#[test]
fn the_header_counts_the_comparison_chosen() {
    let state = chat_in_git(replies(1, 2), Some("main"));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let header = |view: &mut ChatView| feed(view, &state).0.lines().nth(1).unwrap().to_owned();
    assert!(header(&mut view).contains("[Diff +42 −7]"));
    assert!(view.switch_comparison(&state));
    assert!(header(&mut view).contains("[Diff vs main +120 −30]"));
    assert!(view.switch_comparison(&state));
    assert!(header(&mut view).contains("[Diff +42 −7]"));

    // With no base branch there is nothing to count the branch against.
    let state = chat_in_git(replies(1, 2), None);
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    assert!(!view.switch_comparison(&state));
    assert_eq!(view.comparison, crate::chat::Comparison::Uncommitted);
}

/// The overview fetches the changed files, without a patch, only while it
/// shows: once per comparison, and again when the row's totals move.
#[test]
fn the_overview_fetches_its_changed_files_once_per_comparison_and_totals() {
    use wire::get_changes_request::Base;

    use crate::chat::Comparison;
    let mut state = chat_in_git(replies(1, 2), Some("main"));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    assert!(view.wants_changes(&state).is_none(), "the pane is closed");

    view.open_pane();
    let (key, base) = view.wants_changes(&state).expect("asked on opening");
    assert_eq!(key.comparison, Comparison::Uncommitted);
    assert!(
        matches!(base, Some(Base::Head(_))),
        "the uncommitted work alone"
    );
    assert!(view.wants_changes(&state).is_none(), "asked once");

    assert!(view.switch_comparison(&state));
    let (key, base) = view.wants_changes(&state).expect("asked for the branch");
    assert_eq!(key.comparison, Comparison::OnBranch);
    assert_eq!(base, None, "the host's own rule picks the branch's base");
    assert!(view.wants_changes(&state).is_none(), "asked once");

    // The host's answer names the base it used, and the header names that
    // one, not the row's.
    let changes = wire::GetChangesResponse {
        base_branch: "origin/main".into(),
        ..working_tree_changes()
    };
    view.changes_fetched(key, changes);
    let header = feed(&mut view, &state).0.lines().nth(1).unwrap().to_owned();
    assert!(
        header.contains("[Diff vs origin/main +120 −30]"),
        "{header}"
    );

    // A turn end moves the branch's totals: the list is asked for again.
    let mut agent = state.agent().clone();
    if let Some(git) = agent.status_mut().git.as_mut() {
        git.on_branch = Some(wire::ChangeTotals {
            files: 6,
            added: 130,
            removed: 30,
        });
    }
    state.update(Msg::Entry(agent));
    assert!(view.wants_changes(&state).is_some());

    // Back to the uncommitted work: asked again, once, since the list
    // shown is always the chosen comparison's.
    assert!(view.switch_comparison(&state));
    assert!(view.wants_changes(&state).is_some());
    assert!(view.wants_changes(&state).is_none());
}

/// The overview lists each running background job with its command and
/// running time, the fetched files under their folders, and every usage
/// window with its name, fullness, state and reset.
#[test]
fn the_overview_lists_jobs_files_by_folder_and_usage_windows() {
    use crate::chat::{Comparison, FetchKey};
    let meter = |used_percent, state: wire::UsageState| {
        Some(wire::UsageMeter {
            used_percent,
            resets_at_ms: None,
            state: state as i32,
            used_unknown: false,
        })
    };
    let jobs = wire::BackgroundJobs {
        known: true,
        jobs: vec![wire::BackgroundJob {
            item_key: "k2".into(),
            command: "npm run dev".into(),
            started_at_ms: 0,
            ..Default::default()
        }],
    };
    let body = wire::ClaudeSnapshot {
        usage: Some(wire::ClaudeUsage {
            state: wire::UsageState::NearLimit as i32,
            windows: vec![
                wire::ClaudeUsageWindow {
                    limit: wire::Limit::FiveHour as i32,
                    meter: meter(91.0, wire::UsageState::NearLimit),
                    ..Default::default()
                },
                wire::ClaudeUsageWindow {
                    limit: wire::Limit::Weekly as i32,
                    model: Some("Fable".into()),
                    meter: meter(30.0, wire::UsageState::Ok),
                    ..Default::default()
                },
            ],
        }),
        ..Default::default()
    }
    .encode_to_vec();
    let mut state = chat_in_git(replies(1, 2), Some("main"));
    state.update(jobs_snapshot(Phase::Idle, body, jobs));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    view.open_pane();
    let file = |path: &str| wire::ChangedFile {
        path: path.into(),
        added: 1,
        ..Default::default()
    };
    view.changes_fetched(
        FetchKey {
            comparison: Comparison::Uncommitted,
            totals: None,
        },
        wire::GetChangesResponse {
            files: vec![
                file("src/b.rs"),
                file("README.md"),
                file("src/a.rs"),
                wire::ChangedFile {
                    old_path: Some("lib/c.rs".into()),
                    status: wire::FileStatus::Renamed as i32,
                    ..file("src/c.rs")
                },
            ],
            ..Default::default()
        },
    );
    let (buffer, _) = draw(&mut view, &state, 5 * 60_000, 140, 40, theme());
    let screen = text(&buffer);
    let pane: Vec<String> = screen
        .lines()
        .filter_map(|line| line.split_once('│').map(|(_, pane)| pane.trim().to_owned()))
        .filter(|line| !line.is_empty())
        .collect();
    let at = |words: &str| {
        pane.iter()
            .position(|line| line.starts_with(words))
            .unwrap_or_else(|| panic!("{words:?} not in the pane:\n{screen}"))
    };
    assert!(pane[at("npm run dev")].ends_with("5m"), "{screen}");
    // Root files first, then each folder with its files by name.
    assert!(at("README.md") < at("src/"));
    assert!(at("src/") < at("a.rs") && at("a.rs") < at("b.rs"));
    // A renamed file names where it came from.
    assert!(at("b.rs") < at("lib/c.rs \u{2192} c.rs"), "{screen}");
    assert!(pane[at("5-hour limit")].ends_with("91% used"), "{screen}");
    assert_eq!(pane[at("5-hour limit") + 1], "near");
    assert!(
        pane[at("Fable weekly limit")].ends_with("30% used"),
        "{screen}"
    );
    assert_eq!(pane[at("Fable weekly limit") + 1], "fine");
}

/// A window whose use the provider did not give reads "—" in the overview,
/// and never stands for the limit reached: the composer's edge names the
/// fullest window whose use is known.
#[test]
fn a_window_of_unknown_use_reads_a_dash_and_is_never_the_fullest() {
    let window =
        |limit: wire::Limit, name: &str, used_percent, used_unknown| wire::ClaudeUsageWindow {
            limit: limit as i32,
            provider_name: name.into(),
            meter: Some(wire::UsageMeter {
                used_percent,
                used_unknown,
                ..Default::default()
            }),
            ..Default::default()
        };
    let body = wire::ClaudeSnapshot {
        usage: Some(wire::ClaudeUsage {
            state: wire::UsageState::Blocked as i32,
            windows: vec![
                window(wire::Limit::FiveHour, "five_hour", 60.0, false),
                window(wire::Limit::Unspecified, "overage", 99.0, true),
            ],
        }),
        ..Default::default()
    }
    .encode_to_vec();
    let mut state = chat_in_git(replies(1, 2), Some("main"));
    state.update(snapshot(Phase::Idle, body, vec![]));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    view.open_pane();
    let (buffer, _) = draw(&mut view, &state, 5 * 60_000, 140, 40, theme());
    let screen = text(&buffer);
    let overage = screen
        .lines()
        .filter_map(|line| line.split_once('│').map(|(_, pane)| pane.trim()))
        .find(|line| line.starts_with("overage limit"))
        .unwrap_or_else(|| panic!("no overage window in the pane:\n{screen}"));
    assert!(overage.ends_with('—'), "{screen}");
    assert!(!screen.contains("99%"), "{screen}");
    assert!(screen.contains("5-hour limit reached"), "{screen}");
}

/// A background command reads as code; the provider's own subagent or
/// monitor, named by a description, reads as words after a tag saying
/// which it is.
#[test]
fn the_overview_tags_a_subagent_and_a_monitor_and_shows_a_command_as_code() {
    let job = |command: &str, kind: wire::BackgroundKind| wire::BackgroundJob {
        command: command.into(),
        kind: kind as i32,
        ..Default::default()
    };
    let jobs = wire::BackgroundJobs {
        known: true,
        jobs: vec![
            job("npm run dev", wire::BackgroundKind::Shell),
            job("Review the auth module", wire::BackgroundKind::Subagent),
            job("build log", wire::BackgroundKind::Monitor),
        ],
    };
    let body = wire::ClaudeSnapshot::default().encode_to_vec();
    let mut state = chat_in_git(replies(1, 2), Some("main"));
    state.update(jobs_snapshot(Phase::Idle, body, jobs));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    view.open_pane();
    let (buffer, _) = draw(&mut view, &state, 3 * 60_000, 140, 40, theme());
    let screen = text(&buffer);
    let line = |words: &str| {
        screen
            .lines()
            .filter_map(|line| line.split_once('│').map(|(_, pane)| pane.trim()))
            .find(|pane| pane.contains(words))
            .unwrap_or_else(|| panic!("{words:?} not in the pane:\n{screen}"))
            .to_owned()
    };
    assert!(line("npm run dev").starts_with("npm run dev"), "{screen}");
    assert!(
        line("Review the auth").starts_with("subagent  Review the auth module"),
        "{screen}"
    );
    assert!(
        line("build log").starts_with("monitor  build log"),
        "{screen}"
    );
    // The command in code's style, the descriptions in the text's.
    let style_of = |words: &str| {
        let (x, y) = (0..buffer.area.height)
            .flat_map(|y| (0..buffer.area.width).map(move |x| (x, y)))
            .find(|&(x, y)| {
                let row: String = (x..buffer.area.width)
                    .take(words.len())
                    .map(|x| buffer[(x, y)].symbol().to_owned())
                    .collect();
                row == words
            })
            .unwrap_or_else(|| panic!("{words:?} not drawn"));
        buffer[(x, y)].style().fg
    };
    let theme = theme();
    assert_eq!(style_of("npm run dev"), theme.code().fg);
    assert_eq!(style_of("Review the auth module"), theme.text().fg);
    assert_ne!(theme.code().fg, theme.text().fg);
}

// --- the chat: keys, the pinned prompt -------------------------------------

/// Your message at `order`, as the agent reflected it.
fn prompt_item(order: u64, words: &str) -> Item {
    use wire::claude_item::Kind as K;
    Item {
        key: format!("k{order}"),
        order,
        revision: order,
        text: words.into(),
        kind: Kind::ClaudeSdk as i32,
        body: wire::ClaudeItem {
            kind: Some(K::Prompt(wire::Prompt::default())),
        }
        .encode_to_vec(),
        at_ms: order as i64 * 1_000,
        ..Item::default()
    }
}

/// The key line: the screen's last line with anything on it.
fn keys_of(screen: &str) -> String {
    screen
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn the_keys_under_the_composer_follow_what_is_happening() {
    let mut state = chat(replies(1, 3));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    // Idle: nothing everyone knows, and always the way to more.
    let keys = keys_of(&feed(&mut view, &state).0);
    assert!(keys.trim_end().ends_with("ctrl+a more"), "{keys}");
    assert!(!keys.contains("enter"), "{keys}");
    assert!(
        !keys.contains("attach") && !keys.contains("review"),
        "{keys}"
    );
    // Working: Enter queues, and interrupting is at hand.
    state.update(snapshot(Phase::Working, vec![], vec![]));
    let keys = keys_of(&feed(&mut view, &state).0);
    assert!(keys.contains("enter queue"), "{keys}");
    assert!(keys.contains("ctrl+x interrupt"), "{keys}");
    // Exited: Enter resumes.
    let mut exited = fixtures::agent(Kind::ClaudeSdk);
    exited.lifecycle = wire::Lifecycle::Exited as i32;
    exited.exit = Some(wire::IncarnationEnd {
        cause: wire::ExitCause::Finished as i32,
        detail: None,
    });
    state.update(Msg::Entry(exited));
    let keys = keys_of(&feed(&mut view, &state).0);
    assert!(keys.contains("enter resume"), "{keys}");
    assert!(keys.trim_end().ends_with("ctrl+a more"), "{keys}");
}

#[test]
fn the_prompt_of_the_turn_at_the_top_is_pinned_under_the_header() {
    let mut items = vec![prompt_item(1, "first question")];
    items.extend(replies(2, 30));
    items.push(prompt_item(31, "second question"));
    items.extend(replies(32, 60));
    // Each item carries its turn, as the interpreters file them.
    for item in &mut items {
        item.turn = if item.order < 31 { 1 } else { 2 };
    }
    let state = chat(items);
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    let pinned = |view: &mut ChatView, state: &SessionState| {
        let (screen, _) = feed(view, state);
        // A blank line, the header, a blank line, then the pin.
        screen.lines().nth(3).unwrap_or_default().to_owned()
    };
    // Deep in the first turn: its prompt is pinned.
    view.anchor = crate::chat::layout::Anchor::Top {
        key: "k12".into(),
        offset: 0,
    };
    let line = pinned(&mut view, &state);
    assert!(line.contains("first question"), "{line}");
    // Deep in the second: the second's.
    view.anchor = crate::chat::layout::Anchor::Top {
        key: "k45".into(),
        offset: 0,
    };
    let line = pinned(&mut view, &state);
    assert!(line.contains("second question"), "{line}");
    // Clicking the pin scrolls to the prompt itself.
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    view.mouse(
        &state,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 10,
            row: 3,
            modifiers: KeyModifiers::NONE,
        },
        theme(),
    );
    assert_eq!(
        view.anchor,
        crate::chat::layout::Anchor::Top {
            key: "k31".into(),
            offset: 0
        }
    );
    // With the prompt's own block on screen below the top, nothing is
    // pinned: it is its own landmark.
    let (screen, _) = feed(&mut view, &state);
    assert_eq!(screen.matches("second question").count(), 1, "{screen}");
}

#[test]
fn scrolled_back_offers_the_way_to_the_newest() {
    let state = chat(replies(1, 60));
    let mut view = ChatView::new(b"agent".to_vec(), 0, false);
    view.anchor = crate::chat::layout::Anchor::Top {
        key: "k20".into(),
        offset: 0,
    };
    let (screen, _) = feed(&mut view, &state);
    let row = screen
        .lines()
        .position(|line| line.contains("Jump to Bottom"))
        .expect(&screen);
    let line = screen.lines().nth(row).unwrap_or_default();
    let column = line.find("Jump").expect(&screen);
    let column = line[..column].chars().count() as u16;
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    view.mouse(
        &state,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row: row as u16,
            modifiers: KeyModifiers::NONE,
        },
        theme(),
    );
    assert_eq!(view.anchor, crate::chat::layout::Anchor::Bottom);
}

/// Two questions as headless Claude asks them: pick one, then pick several.
fn two_questions() -> ui_view::AskCard {
    let option = |label: &str| ui_view::OptionView {
        label_runs: Vec::new(),
        description_runs: Vec::new(),
        label: label.into(),
        description: String::new(),
        preview: String::new(),
        recommended: false,
    };
    let question = |header: &str, multi_select| ui_view::QuestionView {
        header_runs: Vec::new(),
        question_runs: Vec::new(),
        header: header.into(),
        question: format!("{header}?"),
        multi_select,
        options: vec![option("one"), option("two"), option("three")],
        allow_other: true,
        secret: false,
    };
    ui_view::AskCard {
        kind: Kind::ClaudeSdk,
        key: "ask".into(),
        item_key: "k".into(),
        position: 1,
        count: 1,
        body: AskBody::Question(vec![
            question("Rollout", false),
            question("Platforms", true),
        ]),
        choices: vec![],
        question_note: true,
        question_skip: true,
        question_reply: true,
        reply_instead: false,
        stops_turn: true,
        default_to_no: false,
        state: CardState::Open,
    }
}

/// Presses `keys` on the card's box; the answer the last one sent.
fn pressed(card: &ui_view::AskCard, keys: &[KeyEvent]) -> Option<wire::ClaudeAnswer> {
    let mut ask = crate::chat::ask::AskUi::default();
    ask.sync(card);
    let mut sent = None;
    for key in keys {
        if let crate::chat::ask::AskAction::Answer(input) = ask.box_key(card, *key) {
            sent = Some(input);
        }
    }
    let input = sent?;
    match input.decode_body() {
        Some(wire::KindInput::ClaudeSdk(wire::ClaudeSdkInput {
            of: Some(wire::claude_sdk_input::Of::Answer(answer)),
        }))
        | Some(wire::KindInput::ClaudePty(wire::ClaudePtyInput {
            of: Some(wire::claude_pty_input::Of::Answer(answer)),
        })) => Some(answer),
        other => panic!("{other:?}"),
    }
}

fn chars(words: &str) -> Vec<KeyEvent> {
    words.chars().map(|c| key(KeyCode::Char(c))).collect()
}

#[test]
fn a_question_is_noted_with_tab_and_the_next_skipped() {
    let card = two_questions();
    // Tab opens the first question's note; Enter answers with the
    // highlighted option and the note. On the second, Esc then ↑ reaches
    // Skip, which leaves it and goes to the review; Enter sends.
    let mut keys = vec![key(KeyCode::Down), key(KeyCode::Tab)];
    keys.extend(chars("behind the flag"));
    keys.extend([
        key(KeyCode::Enter),
        key(KeyCode::Esc),
        key(KeyCode::Up),
        key(KeyCode::Enter),
        key(KeyCode::Enter),
    ]);
    let answer = pressed(&card, &keys).expect("the review sends the answers");
    let Some(wire::claude_answer::Of::Question(answers)) = answer.of else {
        panic!("{answer:?}");
    };
    assert_eq!(
        answers.answers,
        vec![
            wire::QuestionResponse {
                selected: vec![1],
                other: None,
                note: Some("behind the flag".into()),
            },
            wire::QuestionResponse::default(),
        ]
    );
}

#[test]
fn a_question_is_replied_to_instead_with_what_was_answered_so_far() {
    let card = two_questions();
    // The first answered; on the second, Esc points at Reply instead and
    // Enter opens it to type the words.
    let mut keys = vec![key(KeyCode::Enter), key(KeyCode::Esc), key(KeyCode::Enter)];
    keys.extend(chars("let's talk first"));
    keys.push(key(KeyCode::Enter));
    let answer = pressed(&card, &keys).expect("the reply is sent");
    let Some(wire::claude_answer::Of::Reply(reply)) = answer.of else {
        panic!("{answer:?}");
    };
    assert_eq!(reply.text, "let's talk first");
    assert_eq!(
        reply.answers_so_far,
        vec![
            wire::QuestionResponse {
                selected: vec![0],
                ..Default::default()
            },
            wire::QuestionResponse::default(),
        ]
    );
}

/// What the composer's box shows for `card`.
fn box_screen(card: &ui_view::AskCard) -> String {
    let mut ask = crate::chat::ask::AskUi::default();
    ask.sync(card);
    ask.box_lines(card, 100, theme())
        .lines
        .iter()
        .flat_map(|line| line.spans.iter().map(|span| span.content.to_string()))
        .collect()
}

#[test]
fn terminal_claude_takes_a_skip_and_a_note_on_any_question() {
    // Answers go back on Claude's hook, as headless Claude's do, so a
    // question may be skipped or carry a note whether Claude asked one or
    // several.
    let open = |count: usize| {
        move |state: &SessionState| {
            ask_card(state).is_some_and(|card| {
                card.state == CardState::Open
                    && matches!(&card.body, AskBody::Question(questions) if questions.len() == count)
            })
        }
    };
    let (state, _) = fixtures::frame_where(Kind::ClaudePty, "question_skip", open(3));
    let card = ask_card(&state).expect("three questions");
    assert!(card.question_skip && card.question_note);
    let screen = box_screen(&card);
    assert!(screen.contains("Skip"), "{screen}");
    assert!(screen.contains("Reply instead"), "{screen}");
    // Blue on the first; on the second, Esc then ↑ reaches Skip; Small on
    // the third; the review sends.
    let keys = [
        key(KeyCode::Down),
        key(KeyCode::Enter),
        key(KeyCode::Esc),
        key(KeyCode::Up),
        key(KeyCode::Enter),
        key(KeyCode::Enter),
        key(KeyCode::Enter),
    ];
    let answer = pressed(&card, &keys).expect("the review sends the answers");
    let Some(wire::claude_answer::Of::Question(answers)) = answer.of else {
        panic!("{answer:?}");
    };
    let picked = |index| wire::QuestionResponse {
        selected: vec![index],
        ..Default::default()
    };
    assert_eq!(
        answers.answers,
        vec![picked(1), wire::QuestionResponse::default(), picked(0)]
    );

    let (state, _) = fixtures::frame_where(Kind::ClaudePty, "question_skip", open(1));
    let card = ask_card(&state).expect("a lone question");
    assert!(card.question_skip && card.question_note);
    let screen = box_screen(&card);
    assert!(screen.contains("Skip"), "{screen}");
    assert!(screen.contains("Reply instead"), "{screen}");
}

#[test]
fn a_plan_reads_under_its_heading_and_folds_once_decided() {
    // For each kind, the plan fixture drawn while its last plan waits on
    // the person (its text in the feed, the decision in the composer's
    // box) and once it is decided (folded to its outcome).
    for (kind, name) in [
        (Kind::ClaudeSdk, "claude_sdk"),
        (Kind::ClaudePty, "claude_pty"),
        (Kind::Codex, "codex"),
    ] {
        let frames = fixtures::frames(kind, "plans");
        let plan_card = |state: &SessionState| {
            ask_card(state).filter(|card| {
                matches!(card.body, AskBody::Plan { ref title, ref body } if title.is_some() || !body.source.is_empty())
                    && card.state == CardState::Open
            })
        };
        // The fixture's last plan: an earlier one may have been dismissed.
        let open = frames
            .iter()
            .rposition(|(_, state, _)| plan_card(state).is_some())
            .unwrap_or_else(|| panic!("{name}: no plan waits on the person"));
        let decided = frames[open..]
            .iter()
            .position(|(_, state, _)| ask_card(state).is_none())
            .map(|after| open + after)
            .unwrap_or_else(|| panic!("{name}: the plan is never decided"));
        for (at, when) in [(open, "open"), (decided, "decided")] {
            let (_, state, now) = &frames[at];
            let mut view = ChatView::new(b"agent".to_vec(), *now, false);
            let (buffer, _) = draw(&mut view, state, *now, W, H, theme());
            let screen = text(&buffer);
            assert!(screen.contains("Plan"), "{name} {when}:\n{screen}");
            // Open, the plan reads unfolded and its decision waits in the
            // composer's box; decided, both are gone.
            let waiting = screen.contains("▾ Plan") && screen.contains("Plan ready");
            let folded = !screen.contains("▾ Plan") && !screen.contains("Plan ready");
            assert!(
                if when == "open" { waiting } else { folded },
                "{name} {when}:\n{screen}"
            );
            // Codex proposes its plan as its turn ends, so there is no turn
            // to interrupt; Claude asks mid-turn.
            if when == "open" {
                assert_eq!(
                    screen.contains("ctrl+x interrupt"),
                    kind != Kind::Codex,
                    "{name}:\n{screen}"
                );
            }
        }
    }
}

// --- keys pressed just as an ask appears --------------------------------------

/// An ask arms only after half a second with no key pressed: every key,
/// before or after the ask is drawn, restarts the window. A person typing
/// steadily as an ask opens has not read it, so their digits and their
/// Enter stay the draft's; once they have stopped for half a second, a
/// digit answers. (Round one's window ran from the ask's first draw, so a
/// tester typing a key every 300 ms to 1.5 s answered asks with the digits
/// of a sentence.)
#[test]
fn keys_typed_steadily_as_an_ask_appears_stay_in_the_draft_until_half_a_second_of_quiet() {
    let idle = chat(vec![]);
    let (asking, at) = fixtures::Named::ClaudePermissionAsk.state();
    let mut view = ChatView::new(b"agent".to_vec(), at - 900, false);
    // Typing before the ask, one key every 300 ms.
    for (i, c) in "I h".chars().enumerate() {
        view.key_at(
            &idle,
            key(KeyCode::Char(c)),
            theme(),
            at - 900 + 300 * i as i64,
        );
    }
    draw(&mut view, &asking, at, W, H, theme());
    // Still typing across the ask's opening, every 300 ms: at its draw,
    // then 300, 600 and 900 ms after it, so the last two are past half a
    // second from the draw but never half a second after a key.
    let mut answered = Vec::new();
    for (i, c) in ['a', '2', '3', '1'].into_iter().enumerate() {
        let now = at + 300 * i as i64;
        draw(&mut view, &asking, now, W, H, theme());
        answered.extend(
            view.key_at(&asking, key(KeyCode::Char(c)), theme(), now)
                .into_iter()
                .filter(|effect| matches!(effect, ChatEffect::Answer(_))),
        );
    }
    let now = at + 1_200;
    draw(&mut view, &asking, now, W, H, theme());
    answered.extend(
        view.key_at(&asking, key(KeyCode::Enter), theme(), now)
            .into_iter()
            .filter(|effect| matches!(effect, ChatEffect::Answer(_))),
    );
    assert!(
        answered.is_empty(),
        "keys typed every 300 ms answered the ask: {answered:?}"
    );
    assert_eq!(
        view.editor.text(),
        "I ha231",
        "the keys typed across the ask's opening are the draft's"
    );
    // Half a second of quiet: the ask is armed and a digit answers.
    let now = at + 1_200 + 500;
    draw(&mut view, &asking, now, W, H, theme());
    let effects = view.key_at(&asking, key(KeyCode::Char('1')), theme(), now);
    assert!(
        matches!(effects.as_slice(), [ChatEffect::Answer(_)]),
        "after half a second with no key a digit answers: {effects:?}"
    );
}

// --- focus on home's controls --------------------------------------------------

/// Focus on "+ New Agent" or a section heading carries the same › marker as
/// a focused agent row, so a keyboard user can see where Enter will land:
/// on a control it starts an agent or folds a section.
#[test]
fn a_focused_control_on_home_carries_the_agent_rows_marker() {
    let fleet = home_fleet();
    let mut home = new_home();
    home_screen(&mut home, &fleet, theme());
    let focused = |screen: &str, words: &str| -> String {
        screen
            .lines()
            .find(|line| line.contains(words))
            .unwrap_or_else(|| panic!("no {words} on\n{screen}"))
            .to_owned()
    };
    home.key(&fleet, key(KeyCode::Home));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("enter start"),
        "Home puts the keys on + New Agent: {screen}"
    );
    let new_agent = focused(&screen, "New Agent");
    home.key(&fleet, key(KeyCode::Down));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("enter hide"),
        "Down from + New Agent lands on the first heading: {screen}"
    );
    let heading = focused(&screen, "Needs you");
    assert!(
        new_agent.contains('›') && heading.contains('›'),
        "a focused control has no marker: {new_agent:?} and {heading:?}"
    );
}

/// A background job the provider can stop alone: `x` on its row in the
/// side pane asks first, naming it, and Stop sends the stop for its key. A
/// stop sent reads "Stopping…" on the row; a refused one shows the
/// provider's words; terminal Claude's jobs offer no stop.
#[test]
fn a_job_is_stopped_from_the_pane_behind_a_confirm_card() {
    let job = |key: &str, command: &str, stopping: bool, stop_error: &str| wire::BackgroundJob {
        item_key: format!("k-{key}"),
        command: command.into(),
        key: key.into(),
        stopping,
        stop_error: stop_error.into(),
        ..Default::default()
    };
    let shown = |jobs: Vec<wire::BackgroundJob>| {
        let jobs = wire::BackgroundJobs { known: true, jobs };
        let body = wire::ClaudeSnapshot::default().encode_to_vec();
        let mut state = chat(replies(1, 2));
        state.update(jobs_snapshot(Phase::Idle, body, jobs));
        let mut view = ChatView::new(b"agent".to_vec(), 0, false);
        view.open_pane();
        let _ = draw(&mut view, &state, 60_000, 140, 40, theme());
        (state, view)
    };
    let (state, mut view) = shown(vec![job("b1", "cargo test", false, "")]);
    assert_eq!(view.key(&state, key(KeyCode::Char('x')), theme()), vec![]);
    let (buffer, _) = draw(&mut view, &state, 60_000, 140, 40, theme());
    let screen = text(&buffer);
    assert!(
        screen.contains("Stop cargo test? The agent keeps running."),
        "{screen}"
    );
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    assert!(
        format!("{effects:?}").contains("StopJob") && format!("{effects:?}").contains("b1"),
        "{effects:?}"
    );

    let (state, mut view) = shown(vec![
        job("b1", "cargo test", true, ""),
        job("b2", "npm run dev", false, "Task b2 is not running"),
    ]);
    let (buffer, _) = draw(&mut view, &state, 60_000, 140, 40, theme());
    let screen = text(&buffer);
    assert!(screen.contains("Stopping…"), "{screen}");
    assert!(screen.contains("Task b2 is not running"), "{screen}");
}

/// While the box asks about a run's newest step, the steps before it keep
/// their line in the feed: the box shows the step it asks about, and the
/// line says what the rest of the run did.
#[test]
fn an_asked_steps_run_keeps_its_line_above_the_box() {
    let (state, at) =
        crate::fixtures::frame_where(Kind::Codex, "recorded_approval_scopes", |state| {
            ui_view::ask_card(state).is_some_and(|card| {
                ui_view::feed(state, &ui_view::FoldState::default())
                    .rows
                    .into_iter()
                    .find(|row| row.id == card.item_key)
                    .and_then(|row| row.run)
                    .is_some_and(|run| run.live && run.hidden.is_some())
            })
        });
    let mut view = ChatView::new(b"agent".to_vec(), at, false);
    let screen = screen_of(&mut view, &state, at);
    let box_top = screen
        .lines()
        .position(|line| line.trim_start().starts_with('╭'))
        .unwrap_or_else(|| panic!("{screen}"));
    assert!(
        screen
            .lines()
            .take(box_top)
            .any(|line| line.trim_start().starts_with("▸ ")),
        "{screen}"
    );
}

/// The pinned prompt is drawn over the feed's first two lines, so it never
/// takes a steer's or a turn line's place there: at the bottom of a chat of
/// short folded turns, every height shows each landmark the feed holds.
#[test]
fn the_pinned_prompt_never_hides_a_steer_or_a_turns_line() {
    use wire::TurnOutcome as O;
    let mut failed = Turned::new(1, vec![prompt_item(1, "Publish the notes.")], O::Failed);
    failed.detail = "Invalid API key";
    failed.answer.clear();
    let mut steered = Turned::new(
        2,
        vec![
            prompt_item(2, "Draft the release notes."),
            prompt_item(3, "Mention the store reset too."),
            item(4, None),
        ],
        O::Completed,
    );
    steered.steers = vec![3];
    let mut last = vec![prompt_item(5, "Start the nightly build.")];
    last.extend(replies(6, 6));
    let state = turned_chat(vec![failed, steered, Turned::new(3, last, O::Completed)]);
    // The feed's lines: under the blank line, the header and a blank line,
    // down to the composer's box.
    let feed_of = |height: u16| {
        let mut view = ChatView::new(b"agent".to_vec(), 0, false);
        let screen = text(&draw(&mut view, &state, 0, W, height, theme()).0);
        let lines: Vec<String> = screen.lines().map(str::to_owned).collect();
        let composer = lines
            .iter()
            .position(|line| line.contains('╭'))
            .expect(&screen);
        lines[3..composer].to_vec()
    };
    let whole = feed_of(60);
    assert!(whole.iter().any(|line| line.contains("Publish the notes.")));
    for height in 12..40 {
        let feed = feed_of(height);
        let held = &whole[whole.len() - feed.len()..];
        for landmark in [
            "Failed after",
            "Invalid API key",
            "Mention the store reset too.",
            "Worked for",
        ] {
            let count = |lines: &[String]| lines.iter().filter(|l| l.contains(landmark)).count();
            assert_eq!(
                count(&feed),
                count(held),
                "{landmark} at height {height}:\n{}",
                feed.join("\n")
            );
        }
    }
}
