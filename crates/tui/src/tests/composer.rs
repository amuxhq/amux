use super::*;

// --- the composer ----------------------------------------------------------

/// A draft is taken at any time, but Enter sends it only once the chat is
/// current: before then nothing goes, the words stay in the composer and
/// its top edge says why. Caught up, the same Enter sends it.
#[test]
fn a_draft_is_taken_any_time_and_sent_only_once_the_chat_is_current() {
    let mut state = SessionState::new(
        fixtures::agent(Kind::Claude),
        crate::chat::layout::CAP as usize,
    );
    state.update(Msg::Connection(ui_state::Connection::Live));
    state.update(snapshot(Phase::Idle, vec![], vec![]));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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
    let (_, state, at) = fixtures::frames(Kind::Claude, "recorded_sign_in_problem")
        .pop()
        .expect("the recording has frames");
    assert!(
        ui_view::sign_in(&state).is_some(),
        "the recording ends needing a sign-in"
    );
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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

/// A new agent whose start got no answer says above the composer that it is
/// not known whether it started, and that its chat goes on if it did.
#[test]
fn a_start_nobody_heard_the_end_of_says_so() {
    let state = chat(replies(1, 1));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let unknown = crate::chat::START_UNKNOWN;
    assert!(!text(&buffer).contains(unknown));
    view.start_unknown = true;
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(screen.contains(unknown), "{screen}");
    assert!(screen.contains("this chat carries on"), "{screen}");
}

#[test]
fn an_exited_entry_offers_resume_with_the_draft() {
    let mut state = chat(replies(1, 3));
    let mut exited = fixtures::agent(Kind::Claude);
    exited.lifecycle = wire::Lifecycle::Exited as i32;
    exited.exit = Some(wire::IncarnationEnd {
        cause: wire::ExitCause::Finished as i32,
        detail: None,
        ..Default::default()
    });
    state.update(Msg::Entry(exited));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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

pub(super) fn prompt(id: &[u8], words: &str) -> wire::Input {
    let mut input = ui_runtime::inputs::prompt(Kind::Claude, words, vec![]).unwrap();
    input.input_id = id.to_vec();
    input
}

#[test]
fn an_unconfirmed_prompt_offers_resend_and_discard() {
    let mut state = chat(replies(1, 3));
    state.update(Msg::Send(prompt(b"p1", "did this land")));
    state.update(Msg::Sent(b"p1".to_vec(), InputOutcome::Lost));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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
    agent.review = Some(wire::AgentReview {
        drafts: 1,
        counter: 4,
        moved: false,
        review_id: b"review".to_vec(),
    });
    state.update(Msg::Entry(agent));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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
    let summary = wire::ReviewSummary {
        id: b"review".to_vec(),
        snapshot: "5".repeat(40),
        ..Default::default()
    };
    let draft = wire::ReviewComment {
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
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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

/// A pasted file is stored through `put_blob` and keeps the place it was
/// pasted at: words typed while it is stored go after it, not before.
#[test]
fn ctrl_v_attaches_a_file_through_put_blob() {
    let state = chat(replies(1, 3));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    typed(&mut view, &state, "see ");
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
    typed(&mut view, &state, "first");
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
        text(&buffer).contains("see [shot.png · 9 B] first"),
        "{}",
        text(&buffer)
    );
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    let [ChatEffect::Prompt { text, attachments }] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    assert_eq!(text, &format!("see {} first", attachments::PLACEHOLDER));
    assert_eq!(attachments.len(), 1);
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
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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

    let screen = devices_window(&fleet, b"laptop");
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
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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

    let rows = devices_window(&fleet, b"laptop");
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
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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
            ..Default::default()
        }));
    }
    inventory(&mut fleet, desk);

    let screen = devices_window(&fleet, b"laptop");
    assert!(screen.contains("unpaired this device"), "{screen}");
    assert!(!screen.contains("not signed in"), "{screen}");

    let mut state = chat(replies(1, 5));
    state.update(Msg::Host(fleet.host(b"host").unwrap().clone()));
    state.update(event(session_event::Of::Detached(wire::Detached {})));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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
    assert!(screen.contains("desk unpaired this device · h"), "{screen}");
    assert!(!screen.contains("away"), "{screen}");
}

#[test]
fn a_reset_keeps_the_rows_until_caught_up_then_shows_the_newest() {
    let mut state = chat(replies(1, 60));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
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

pub(super) fn inventory(fleet: &mut FleetState, of: wire::inventory_event::Of) {
    fleet.update(FleetMsg::Event(Box::new(wire::InventoryEvent {
        of: Some(of),
    })));
}

/// How a test host reads.
#[derive(Clone, Copy)]
pub(super) enum Reads {
    Online,
    Away,
    Offline,
    Candidate,
}

pub(super) fn host(id: &[u8], name: &str, reads: Reads) -> wire::inventory_event::Of {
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

/// The devices window as `local` reads it.
fn devices_window(fleet: &FleetState, local: &[u8]) -> String {
    window(&crate::devices::Devices::default(), fleet, local)
}

fn window(devices: &crate::devices::Devices, fleet: &FleetState, local: &[u8]) -> String {
    devices
        .draw(fleet, local, &Default::default(), theme())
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

fn candidate(
    id: &[u8],
    name: &str,
    change: impl FnOnce(&mut wire::Candidate),
) -> wire::inventory_event::Of {
    let mut entry = wire::HostEntry::candidate_host(id, name, Vec::new());
    if let Some(wire::host_entry::Standing::Candidate(candidate)) = &mut entry.standing {
        change(candidate);
    }
    wire::inventory_event::Of::Host(entry)
}

/// The window lists the paired devices, the ones ready to pair and, folded
/// into one row, the ignored; keys act on the one under the highlight, which
/// starts on the first there is to pair.
#[test]
fn the_devices_window_lists_every_device_and_acts_on_one() {
    use crate::devices::{Devices, DevicesAct};
    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"a", "studio", Reads::Online));
    inventory(&mut fleet, host(b"b", "laptop", Reads::Offline));
    inventory(&mut fleet, host(b"c", "den mac", Reads::Candidate));
    inventory(
        &mut fleet,
        candidate(b"d", "nova", |nova| nova.needs_pro = true),
    );
    inventory(
        &mut fleet,
        candidate(b"e", "work", |work| work.ignored = true),
    );
    let mut devices = Devices::default();
    let screen = window(&devices, &fleet, b"a");
    let row = |screen: &str, name: &str| {
        screen
            .lines()
            .find(|line| line.trim_start_matches(['›', ' ']).starts_with(name))
            .unwrap_or_else(|| panic!("{name}\n{screen}"))
            .to_owned()
    };
    assert!(row(&screen, "studio").ends_with("this device"), "{screen}");
    assert!(row(&screen, "laptop").ends_with("offline"), "{screen}");
    assert!(row(&screen, "den mac").starts_with("› "), "{screen}");
    assert!(row(&screen, "den mac").ends_with("nearby"), "{screen}");
    assert!(row(&screen, "nova").ends_with("needs Pro"), "{screen}");
    assert!(
        screen.contains("enter pair   i ignore   a add another   esc close"),
        "{screen}"
    );
    assert!(screen.contains("1 ignored"), "{screen}");
    assert!(!screen.contains("work"), "{screen}");
    let at = |words: &str| screen.find(words).unwrap();
    assert!(at("laptop") < at("Ready to pair") && at("Ready to pair") < at("den mac"));

    let mut press = |code| devices.key(&fleet, b"a", &Default::default(), key(code));
    assert_eq!(
        press(KeyCode::Enter),
        Some(DevicesAct::Pair {
            host: b"c".to_vec(),
            name: "den mac".into()
        })
    );
    assert_eq!(press(KeyCode::Char('a')), Some(DevicesAct::AddAnother));
    assert_eq!(
        press(KeyCode::Char('i')),
        Some(DevicesAct::Ignore {
            host: b"c".to_vec(),
            ignored: true
        })
    );
    // Unfolded, an ignored device is restored by the same key.
    for code in [KeyCode::Down, KeyCode::Down, KeyCode::Enter, KeyCode::Down] {
        assert_eq!(press(code), None);
    }
    assert_eq!(
        press(KeyCode::Char('i')),
        Some(DevicesAct::Ignore {
            host: b"e".to_vec(),
            ignored: false
        })
    );
    // Unpairing asks first.
    for _ in 0..4 {
        press(KeyCode::Up);
    }
    assert_eq!(press(KeyCode::Char('x')), None);
    let asking = window(&devices, &fleet, b"a");
    assert!(
        asking.contains("Unpair laptop? It can no longer reach this device."),
        "{asking}"
    );
    assert_eq!(
        devices.key(&fleet, b"a", &Default::default(), key(KeyCode::Enter)),
        Some(DevicesAct::Unpair {
            host: b"b".to_vec(),
            will: None,
        })
    );
}

/// The person's other devices may unpair one too: those that can be paired
/// with it, unless the tick is turned off.
#[test]
fn unpairing_can_have_the_others_unpair_it_too() {
    use crate::devices::{Devices, DevicesAct};
    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"a", "studio", Reads::Online));
    for (id, name, platform) in [
        (b"b", "iPhone", wire::Platform::Ios),
        (b"c", "old phone", wire::Platform::Android),
        (b"d", "winvm", wire::Platform::Windows),
        (b"e", "laptop", wire::Platform::Macos),
    ] {
        let mut host = host(id, name, Reads::Online);
        if let wire::inventory_event::Of::Host(entry) = &mut host {
            entry.host.as_mut().unwrap().platform = platform as i32;
        }
        inventory(&mut fleet, host);
    }
    let mut devices = Devices::default();
    let press =
        |devices: &mut Devices, code| devices.key(&fleet, b"a", &Default::default(), key(code));
    press(&mut devices, KeyCode::Char('x'));
    let asking = window(&devices, &fleet, b"a");
    assert!(
        asking.contains("[x] Unpair it from laptop and winvm too"),
        "{asking}"
    );
    assert_eq!(
        press(&mut devices, KeyCode::Enter),
        Some(DevicesAct::Unpair {
            host: b"b".to_vec(),
            will: Some("laptop and winvm will unpair it too when they’re next on.".into()),
        })
    );
    press(&mut devices, KeyCode::Char('x'));
    press(&mut devices, KeyCode::Char(' '));
    let asking = window(&devices, &fleet, b"a");
    assert!(asking.contains("[ ] Unpair it from"), "{asking}");
    assert_eq!(
        press(&mut devices, KeyCode::Enter),
        Some(DevicesAct::Unpair {
            host: b"b".to_vec(),
            will: None,
        })
    );
}

/// A device nobody has looked at yet shows on home's top line and is marked
/// in the window.
#[test]
fn a_new_device_shows_on_home_until_the_window_is_looked_at() {
    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"a", "studio", Reads::Online));
    let mut den = host(b"c", "den mac", Reads::Candidate);
    if let wire::inventory_event::Of::Host(entry) = &mut den {
        entry.fresh = true;
    }
    inventory(&mut fleet, den);
    let mut home = crate::home::Home::new(crate::home::Place {
        local_host: b"a".to_vec(),
        ..Default::default()
    });
    let screen = fleet_screen(&mut home, &fleet);
    assert!(screen.contains("• new device · h"), "{screen}");
    assert_eq!(
        home.key(&fleet, key(KeyCode::Char('h'))),
        vec![crate::home::FleetEffect::AddOverSsh(
            crate::add_machine::AddAct::Look
        )]
    );
    let screen = fleet_screen(&mut home, &fleet);
    assert!(screen.contains("den mac •"), "{screen}");
    assert_eq!(
        home.key(&fleet, key(KeyCode::Esc)),
        vec![crate::home::FleetEffect::DevicesSeen]
    );
}

/// A machine SSH reaches is added from the devices window: what to call it
/// and give it, what ssh asks, and each step as it is done.
#[test]
fn a_machine_is_added_over_ssh_from_the_devices_window() {
    use wire::add_over_ssh_response::News;

    use crate::add_machine::{AddAct, SshMachines};
    use crate::home::FleetEffect;
    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"a", "studio", Reads::Online));
    inventory(&mut fleet, host(b"c", "den mac", Reads::Candidate));
    let mut home = crate::home::Home::new(crate::home::Place {
        local_host: b"a".to_vec(),
        ..Default::default()
    });
    let machine = |name: &str, platform: wire::Platform, on_tailnet| wire::SshMachine {
        target: name.into(),
        name: name.into(),
        user: "ada".into(),
        platform: platform as i32,
        on_tailnet,
        in_config: !on_tailnet,
    };
    home.ssh = SshMachines {
        machines: vec![
            machine("den mac", wire::Platform::Macos, true),
            machine("nova", wire::Platform::Linux, true),
            machine("nova-test", wire::Platform::Unspecified, false),
            machine("winvm", wire::Platform::Windows, true),
        ],
        others: vec!["iPhone".into()],
        account: Some("ada@example.com".into()),
    };
    let added = |act| vec![FleetEffect::AddOverSsh(act)];
    home.key(&fleet, key(KeyCode::Char('h')));
    home.key(&fleet, key(KeyCode::Down));
    let screen = fleet_screen(&mut home, &fleet);
    assert_eq!(screen.matches("den mac").count(), 1, "{screen}");
    for words in [
        "Add over SSH",
        "› nova ",
        "linux · tailscale",
        "ssh config",
        "windows · install amux there",
        "enter add",
    ] {
        assert!(screen.contains(words), "{words}\n{screen}");
    }
    home.key(&fleet, key(KeyCode::Enter));
    let screen = fleet_screen(&mut home, &fleet);
    for words in [
        "ada@nova",
        "[x] Sign it in to your account, ada@example.com",
        "[x] Also pair it with iPhone",
        "[x] Start amux when it restarts",
    ] {
        assert!(screen.contains(words), "{words}\n{screen}");
    }
    // The last tick is turned off and the name is added to.
    for code in [
        "-2".chars().map(KeyCode::Char).collect(),
        vec![KeyCode::Down; 3],
    ]
    .concat()
    {
        home.key(&fleet, key(code));
    }
    home.key(&fleet, key(KeyCode::Char(' ')));
    let started = home.key(&fleet, key(KeyCode::Enter));
    let Some(FleetEffect::AddOverSsh(AddAct::Start(asked))) = started.first() else {
        panic!("{started:?}");
    };
    assert_eq!((&*asked.target, &*asked.name), ("nova", "nova-2"));
    assert!(asked.sign_in && asked.introduce && !asked.start_at_boot);
    // What ssh asks is answered without being shown.
    home.add_news(News::Question(wire::SshQuestion {
        text: "ada@nova's password:".into(),
        secret: true,
    }));
    for c in "pw".chars() {
        home.key(&fleet, key(KeyCode::Char(c)));
    }
    let screen = fleet_screen(&mut home, &fleet);
    assert!(screen.contains("ada@nova's password:"), "{screen}");
    assert!(screen.contains("› ••"), "{screen}");
    assert_eq!(
        home.key(&fleet, key(KeyCode::Enter)),
        added(AddAct::Reply("pw".into()))
    );
    home.add_news(News::Failed(wire::AddFailed {
        stage: wire::AddStage::Install as i32,
        reason: wire::AddFailure::Unspecified as i32,
        message: "no space left on device".into(),
    }));
    let screen = fleet_screen(&mut home, &fleet);
    assert!(screen.contains("✓ Connected over SSH as ada"), "{screen}");
    assert!(
        screen.contains("Installing amux didn’t work: no space left on device."),
        "{screen}"
    );
    // Tried again, as it was asked for the first time.
    assert_eq!(home.key(&fleet, key(KeyCode::Enter)), started);
    home.add_news(News::Added(wire::AddedMachine {
        others: vec!["iPhone".into()],
        ..Default::default()
    }));
    let screen = fleet_screen(&mut home, &fleet);
    assert!(
        screen.contains("✓ Signed in as ada@example.com"),
        "{screen}"
    );
    assert!(
        screen.contains("iPhone will pair with it when it’s next on."),
        "{screen}"
    );
    assert_eq!(home.key(&fleet, key(KeyCode::Enter)), added(AddAct::Look));
    // One that is not listed is typed in, from the window `a` opens.
    home.key(&fleet, key(KeyCode::Char('a')));
    assert_eq!(
        home.key(&fleet, key(KeyCode::Char('s'))),
        vec![FleetEffect::Pair(crate::pair::PairAct::Stop)]
    );
    for c in "root@box".chars() {
        home.key(&fleet, key(KeyCode::Char(c)));
    }
    let started = home.key(&fleet, key(KeyCode::Enter));
    assert!(
        matches!(&started[..], [FleetEffect::AddOverSsh(AddAct::Start(asked))] if asked.target == "root@box"),
        "{started:?}"
    );
    assert_eq!(home.key(&fleet, key(KeyCode::Esc)), added(AddAct::Stop));
}

/// Pairing from the devices window: both screens show one number, only `y`
/// agrees to it, and how it ends is said in the window.
#[test]
fn a_device_is_asked_to_pair_from_the_devices_window() {
    use crate::home::FleetEffect;
    use crate::pair::{Offer, PairAct, PairNews};
    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"a", "studio", Reads::Online));
    inventory(&mut fleet, host(b"c", "den mac", Reads::Candidate));
    let mut home = crate::home::Home::new(crate::home::Place {
        local_host: b"a".to_vec(),
        ..Default::default()
    });
    home.key(&fleet, key(KeyCode::Char('h')));
    let ask = vec![FleetEffect::Pair(PairAct::Ask(b"c".to_vec()))];
    assert_eq!(home.key(&fleet, key(KeyCode::Enter)), ask);
    let screen = fleet_screen(&mut home, &fleet);
    assert!(screen.contains("Getting a number to compare"), "{screen}");
    home.pair_news(PairNews::Compare {
        token: b"t".to_vec(),
        name: "den mac".into(),
        number: Some(482_913),
        offer: Offer::pair(Some(wire::PairOthers {
            names: vec!["winvm".into()],
            on: true,
        })),
    });
    let screen = fleet_screen(&mut home, &fleet);
    assert!(
        screen.contains("Does den mac show this number?"),
        "{screen}"
    );
    assert!(screen.contains("482 913"), "{screen}");
    assert!(screen.contains("[x] Also pair it with winvm"), "{screen}");
    assert!(screen.contains("When winvm is next on"), "{screen}");
    assert_eq!(home.key(&fleet, key(KeyCode::Enter)), vec![]);
    assert_eq!(
        home.key(&fleet, key(KeyCode::Char('y'))),
        vec![FleetEffect::Pair(PairAct::Answer {
            profile: Vec::new(),
            token: b"t".to_vec(),
            answer: wire::answer_ask_request::Answer::Pair(wire::PairYes { introduce: true }),
            will: Some("winvm will pair with it when it’s next on.".into()),
        })]
    );
    let screen = fleet_screen(&mut home, &fleet);
    assert!(screen.contains("Waiting for den mac"), "{screen}");
    home.pair_news(PairNews::Ended(ui_view::PairEnd::Unanswered));
    let screen = fleet_screen(&mut home, &fleet);
    assert!(screen.contains("Nobody answered on den mac."), "{screen}");
    assert_eq!(home.key(&fleet, key(KeyCode::Enter)), ask);
    // Leaving withdraws the ask and goes back to the devices.
    assert_eq!(
        home.key(&fleet, key(KeyCode::Esc)),
        vec![FleetEffect::Pair(PairAct::Stop)]
    );
    let screen = fleet_screen(&mut home, &fleet);
    assert!(screen.contains("Ready to pair"), "{screen}");
}

/// A device asking to pair is the first line of home, and is answered from
/// there; pressing Pair on that device opens the same ask.
#[test]
fn an_ask_waits_at_the_top_of_home() {
    use wire::answer_ask_request::Answer;

    use crate::home::FleetEffect;
    use crate::pair::PairAct;
    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"a", "studio", Reads::Online));
    inventory(&mut fleet, host(b"c", "laptop", Reads::Candidate));
    inventory(&mut fleet, agent_row(b"p", "planner", Phase::Working, None));
    let mut home = crate::home::Home::new(crate::home::Place {
        local_host: b"a".to_vec(),
        ..Default::default()
    });
    let ask = wire::WaitingAsk {
        profile_id: b"work".to_vec(),
        token: b"t".to_vec(),
        peer: Some(wire::PairPeer {
            host_id: b"c".to_vec(),
            name: "laptop".into(),
            ..Default::default()
        }),
        number: 731_206,
        ..Default::default()
    };
    home.asks_changed(vec![ask.clone()]);
    let screen = fleet_screen(&mut home, &fleet);
    let at = |words: &str| {
        screen
            .find(words)
            .unwrap_or_else(|| panic!("{words}\n{screen}"))
    };
    assert!(at("laptop wants to pair · 731 206") < at("New Agent"));
    home.key(&fleet, key(KeyCode::Char('g')));
    assert_eq!(home.key(&fleet, key(KeyCode::Enter)), vec![]);
    let screen = fleet_screen(&mut home, &fleet);
    assert!(
        screen.contains("It can then run agents here as you."),
        "{screen}"
    );
    let no = |ignore| {
        vec![FleetEffect::Pair(PairAct::Answer {
            profile: b"work".to_vec(),
            token: b"t".to_vec(),
            answer: Answer::No(wire::PairNo { ignore }),
            will: None,
        })]
    };
    assert_eq!(home.key(&fleet, key(KeyCode::Char('i'))), no(true));

    home.key(&fleet, key(KeyCode::Char('h')));
    assert_eq!(home.key(&fleet, key(KeyCode::Enter)), vec![]);
    // Withdrawn over there, the window says so rather than take an answer.
    home.asks_changed(Vec::new());
    let screen = fleet_screen(&mut home, &fleet);
    assert!(screen.contains("laptop is no longer asking."), "{screen}");
    assert_eq!(home.key(&fleet, key(KeyCode::Char('y'))), vec![]);
    home.key(&fleet, key(KeyCode::Esc));

    // Answered on the Mac app, the window waits with it and goes once the
    // ask is over.
    home.asks_changed(vec![ask.clone()]);
    home.key(&fleet, key(KeyCode::Char('g')));
    home.key(&fleet, key(KeyCode::Enter));
    let answered = wire::WaitingAsk {
        answered: true,
        ..ask
    };
    home.asks_changed(vec![answered]);
    let screen = fleet_screen(&mut home, &fleet);
    assert!(screen.contains("Waiting for laptop"), "{screen}");
    home.asks_changed(Vec::new());
    let screen = fleet_screen(&mut home, &fleet);
    assert!(!screen.contains("wants to pair"), "{screen}");
}

pub(super) fn agent_row(
    id: &[u8],
    name: &str,
    phase: Phase,
    parent: Option<&[u8]>,
) -> wire::inventory_event::Of {
    wire::inventory_event::Of::Agent(wire::Agent {
        agent_id: id.to_vec(),
        host_id: b"a".to_vec(),
        kind: Kind::Claude as i32,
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

pub(super) fn fleet_screen(view: &mut crate::home::Home, fleet: &FleetState) -> String {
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

/// This machine, `a`, offering Claude, as the agents `agent_row` lists
/// were started, and Codex.
pub(super) fn studio_host() -> wire::inventory_event::Of {
    wire::inventory_event::Of::Host(wire::HostEntry {
        providers: vec![
            crate::sessions::offered("claude", "Claude", Kind::Claude),
            crate::sessions::offered("codex", "Codex", Kind::Codex),
        ],
        ..wire::HostEntry::trusted_host(
            b"a",
            "studio",
            wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Direct)),
        )
    })
}

#[test]
fn an_answered_question_row_reads_the_question_and_what_was_picked() {
    for (kind, name, row) in [
        (
            Kind::Claude,
            "recorded_question_asked",
            "Which color do you prefer?\n  │   → Blue",
        ),
        (
            Kind::Claude,
            "recorded_question_every_shape",
            "Answered 4 questions",
        ),
    ] {
        let (_, state, at) = fixtures::frames(kind, name).pop().unwrap();
        let mut view = ChatView::new(b"agent".to_vec(), at);
        let (buffer, _) = draw(&mut view, &state, at, W, H, theme());
        let screen = text(&buffer);
        assert!(screen.contains(row), "{name}:\n{screen}");
        if name == "recorded_question_every_shape" {
            assert!(screen.contains("→ Hammer, Drill"), "{screen}");
            assert!(screen.contains("→ Whatever is fresh"), "{screen}");
        } else {
            assert!(screen.contains("Answered a question"), "{screen}");
        }
    }
}
