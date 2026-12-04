use super::*;

// --- layout from the anchor ------------------------------------------------

#[test]
fn the_feed_follows_the_newest_row() {
    let state = chat(replies(1, 60));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (_, page) = feed(&mut view, &state);
    assert!(page);
    // Once asked, it waits for the window to grow before asking again.
    view.page_sent(&state);
    let (_, page) = feed(&mut view, &state);
    assert!(!page);

    // A page's worth above the screen: no fetch.
    let state = chat(replies(51, 200));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (_, page) = feed(&mut view, &state);
    assert!(!page);
}

#[test]
fn a_scrolled_reader_keeps_its_place_as_rows_arrive() {
    let mut state = chat(replies(1, 60));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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
pub(super) fn offering(
    kind: Kind,
    name: &str,
    pred: impl Fn(&SessionState) -> bool,
) -> SessionState {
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
        capabilities: Some(Box::new(wire::AgentCapabilities::codex())),
        ..wire::Snapshot::default()
    })));
    state
}

/// The settings input a key sent, if it sent one.
pub(super) fn sent(effects: &[ChatEffect]) -> Option<wire::KindInput> {
    match effects {
        [ChatEffect::Answer(input)] => input.decode_body(),
        _ => None,
    }
}

/// Claude holds plan and its permission in one setting, so
/// Shift+Tab steps one cycle through both, as Claude's own does: from
/// accept edits it moves into plan, a mode, and the composer names the key
/// as the permission's. The edge names a permission other than its normal
/// one.
#[test]
fn shift_tab_moves_claude_to_the_next_permission_that_still_asks() {
    let state = offering(Kind::Claude, "recorded_controls", |state| {
        state.agent_state().permission.as_deref() == Some("acceptEdits")
    });
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("shift+tab permission"), "{screen}");
    assert!(screen.contains(" accept edits ─╯"), "{screen}");
    let effects = view.key(&state, key(KeyCode::BackTab), theme());
    let Some(wire::KindInput::Claude(wire::ClaudeInput {
        of: Some(wire::claude_input::Of::Mode(mode)),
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
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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
    let (screen, _) = feed(&mut ChatView::new(b"agent".to_vec(), 0), &planning);
    assert!(screen.contains("· full access · plan"), "{screen}");
}

/// Claude's permission and whether it plans are two settings,
/// and Ctrl+S then p opens one picker with a section for each, its
/// current values marked: the key line names the permission, a pick in the mode
/// section sends the mode, and one in the permission section the
/// permission, though both sections hold a `default`.
#[test]
fn claudes_permission_key_opens_its_permission_and_mode() {
    let state = offering(Kind::Claude, "recorded_controls", |state| {
        state.agent_state().permission.as_deref() == Some("acceptEdits")
    });
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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
    let Some(wire::KindInput::Claude(wire::ClaudeInput {
        of: Some(wire::claude_input::Of::Mode(mode)),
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
    let Some(wire::KindInput::Claude(wire::ClaudeInput {
        of: Some(wire::claude_input::Of::Permission(permission)),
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
