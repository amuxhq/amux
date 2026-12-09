//! The five input states, resolution from CaughtUp on, the exited composer and
//! steering a queued prompt.

use ui_state::{Composer, InputOutcome, InputState, Msg, Refusal, SessionState};
use wire::{Kind, Phase};

use crate::spec::harness::*;

fn live(kind: Kind, phase: Phase, queue: &[(&[u8], bool)]) -> SessionState {
    let mut state = SessionState::new(with_phase(agent(kind), phase), CAP);
    apply_checked(
        &mut state,
        ev_snapshot(snapshot(kind, 5, phase, &[], queue)),
    );
    apply_checked(&mut state, ev_item(text(kind, 1, 5, "hello")));
    apply_checked(&mut state, caught_up(5));
    state
}

#[test]
fn a_prompt_is_sent_then_settled_by_its_reflection() {
    for kind in KINDS {
        let mut state = live(kind, Phase::Idle, &[]);
        apply_checked(&mut state, Msg::Send(prompt_input(kind, b"p1", "go")));
        assert_eq!(state.input_state(b"p1"), Some(InputState::Sent));
        assert_eq!(state.sending().count(), 1, "the optimistic row exists");
        apply_checked(&mut state, Msg::Sent(b"p1".to_vec(), accepted(false)));
        assert_eq!(
            state.input_state(b"p1"),
            Some(InputState::Sent),
            "accepted, waiting for the reflection"
        );
        apply_checked(&mut state, ev_item(prompt(kind, 2, 6, "go", b"p1")));
        assert_eq!(state.input_state(b"p1"), Some(InputState::Settled));
        assert_eq!(
            state.sending().count(),
            0,
            "the reflection replaces the optimistic row"
        );
    }
}

#[test]
fn a_reflection_that_beats_the_reply_settles_it() {
    for kind in KINDS {
        let mut state = live(kind, Phase::Idle, &[]);
        apply_checked(&mut state, Msg::Send(prompt_input(kind, b"p1", "go")));
        apply_checked(&mut state, ev_item(prompt(kind, 2, 6, "go", b"p1")));
        apply_checked(&mut state, Msg::Sent(b"p1".to_vec(), accepted(false)));
        assert_eq!(state.input_state(b"p1"), Some(InputState::Settled));
    }
}

#[test]
fn a_queued_prompt_is_queued_until_it_leaves_the_queue() {
    for kind in KINDS {
        let mut state = live(kind, Phase::Working, &[]);
        apply_checked(&mut state, Msg::Send(prompt_input(kind, b"p1", "next")));
        apply_checked(&mut state, Msg::Sent(b"p1".to_vec(), accepted(true)));
        assert_eq!(state.input_state(b"p1"), Some(InputState::Queued));
        // A snapshot from before the queueing does not settle it.
        apply_checked(
            &mut state,
            ev_snapshot(snapshot(kind, 6, Phase::Working, &[], &[])),
        );
        assert_eq!(state.input_state(b"p1"), Some(InputState::Queued));
        apply_checked(
            &mut state,
            ev_snapshot(snapshot(kind, 7, Phase::Working, &[], &[(b"p1", false)])),
        );
        let queue = state.queue();
        assert_eq!(queue.len(), 1);
        assert!(!queue[0].steered);
        apply_checked(
            &mut state,
            ev_snapshot(snapshot(kind, 8, Phase::Working, &[], &[])),
        );
        assert_eq!(state.input_state(b"p1"), Some(InputState::Settled));
    }
}

/// The snapshot that lists a queued prompt can beat the reply accepting it.
/// Once the prompt has been seen listed, a snapshot without it means it
/// left the queue (withdrawn or submitted), whichever arrived first.
#[test]
fn a_queued_prompt_listed_before_its_reply_settles_when_it_leaves() {
    for kind in KINDS {
        // Withdrawn after the reply.
        let mut state = live(kind, Phase::Working, &[]);
        apply_checked(&mut state, Msg::Send(prompt_input(kind, b"p1", "next")));
        apply_checked(
            &mut state,
            ev_snapshot(snapshot(kind, 6, Phase::Working, &[], &[(b"p1", false)])),
        );
        apply_checked(&mut state, Msg::Sent(b"p1".to_vec(), accepted(true)));
        assert_eq!(state.input_state(b"p1"), Some(InputState::Queued));
        apply_checked(
            &mut state,
            ev_snapshot(snapshot(kind, 7, Phase::Working, &[], &[])),
        );
        assert_eq!(state.input_state(b"p1"), Some(InputState::Settled));

        // Withdrawn before the reply arrived.
        let mut state = live(kind, Phase::Working, &[]);
        apply_checked(&mut state, Msg::Send(prompt_input(kind, b"p2", "next")));
        apply_checked(
            &mut state,
            ev_snapshot(snapshot(kind, 6, Phase::Working, &[], &[(b"p2", false)])),
        );
        apply_checked(
            &mut state,
            ev_snapshot(snapshot(kind, 7, Phase::Working, &[], &[])),
        );
        apply_checked(&mut state, Msg::Sent(b"p2".to_vec(), accepted(true)));
        assert_eq!(state.input_state(b"p2"), Some(InputState::Settled));
    }
}

#[test]
fn a_rejection_is_final_and_touches_no_row() {
    for kind in KINDS {
        let mut state = live(kind, Phase::Idle, &[]);
        let before = projection(state.transcript());
        apply_checked(&mut state, Msg::Send(prompt_input(kind, b"p1", "go")));
        let outcome = apply_checked(
            &mut state,
            Msg::Sent(b"p1".to_vec(), rejected(wire::Refusal::Draining)),
        );
        assert!(outcome.changed.is_empty());
        assert_eq!(
            state.input_state(b"p1"),
            Some(InputState::Rejected(Refusal::of(wire::Refusal::Draining)))
        );
        assert_eq!(projection(state.transcript()), before);
    }
}

#[test]
fn an_uncertain_input_found_in_the_queue_or_items_at_caught_up_resolves() {
    for kind in KINDS {
        let mut state = live(kind, Phase::Working, &[]);
        apply_checked(
            &mut state,
            Msg::Send(prompt_input(kind, b"q", "queued one")),
        );
        apply_checked(
            &mut state,
            Msg::Send(prompt_input(kind, b"r", "reflected one")),
        );
        apply_checked(
            &mut state,
            Msg::Connection(ui_state::Connection::Reconnecting),
        );
        apply_checked(&mut state, Msg::Sent(b"q".to_vec(), InputOutcome::Lost));
        apply_checked(&mut state, Msg::Sent(b"r".to_vec(), InputOutcome::Lost));
        assert_eq!(state.input_state(b"q"), Some(InputState::Uncertain));
        apply_checked(
            &mut state,
            ev_snapshot(snapshot(kind, 9, Phase::Working, &[], &[(b"q", false)])),
        );
        apply_checked(
            &mut state,
            ev_item(prompt(kind, 2, 8, "reflected one", b"r")),
        );
        assert_eq!(
            state.input_state(b"q"),
            Some(InputState::Uncertain),
            "judged only at CaughtUp"
        );
        assert_eq!(
            state.input_state(b"r"),
            Some(InputState::Uncertain),
            "judged only at CaughtUp"
        );
        assert!(
            state.queue().is_empty(),
            "an uncertain input is not shown as queued"
        );
        apply_checked(&mut state, caught_up(9));
        assert_eq!(state.input_state(b"q"), Some(InputState::Queued));
        assert_eq!(state.input_state(b"r"), Some(InputState::Settled));
        assert_eq!(state.queue().len(), 1);
    }
}

/// After a daemon restart a chat opens on what the store holds, and its
/// CaughtUp can come before the host has read what the agent wrote since.
/// What the agent did with an uncertain input then arrives live: a listing
/// in the queue makes it queued, and a reflection settles it.
#[test]
fn an_uncertain_input_is_resolved_by_what_arrives_after_caught_up() {
    for kind in KINDS {
        let mut state = live(kind, Phase::Working, &[]);
        apply_checked(
            &mut state,
            Msg::Send(prompt_input(kind, b"q", "queued one")),
        );
        apply_checked(&mut state, Msg::Send(prompt_input(kind, b"r", "taken one")));
        apply_checked(
            &mut state,
            Msg::Connection(ui_state::Connection::Reconnecting),
        );
        apply_checked(&mut state, Msg::Sent(b"q".to_vec(), InputOutcome::Lost));
        apply_checked(&mut state, Msg::Sent(b"r".to_vec(), InputOutcome::Lost));
        // The reopened chat is caught up on the store as it stood.
        apply_checked(&mut state, caught_up(5));
        assert_eq!(state.input_state(b"q"), Some(InputState::Uncertain));
        assert_eq!(state.input_state(b"r"), Some(InputState::Uncertain));
        // The host reads the agent's backlog.
        apply_checked(
            &mut state,
            ev_snapshot(snapshot(kind, 6, Phase::Working, &[], &[(b"q", false)])),
        );
        apply_checked(&mut state, ev_item(prompt(kind, 2, 7, "taken one", b"r")));
        assert_eq!(state.input_state(b"q"), Some(InputState::Queued));
        assert_eq!(state.queue().len(), 1, "drawn as queued");
        assert_eq!(state.input_state(b"r"), Some(InputState::Settled));
        // Leaving the queue settles it as for any queued input.
        apply_checked(
            &mut state,
            ev_snapshot(snapshot(kind, 8, Phase::Working, &[], &[])),
        );
        assert_eq!(state.input_state(b"q"), Some(InputState::Settled));
    }
}

/// The origin-rewind case: the prompt withdrawn just before the reconnect is
/// never shown as queued, through the Reset and after the swap.
#[test]
fn a_prompt_withdrawn_before_a_reset_is_never_shown_as_queued() {
    for kind in KINDS {
        let mut state = live(kind, Phase::Working, &[]);
        apply_checked(
            &mut state,
            Msg::Send(prompt_input(kind, b"W", "withdraw me")),
        );
        apply_checked(&mut state, Msg::Sent(b"W".to_vec(), InputOutcome::Lost));
        let mut ever_queued = false;
        for msg in [
            ev_snapshot(snapshot(kind, 6, Phase::Working, &[], &[(b"W", false)])),
            reset(1),
            ev_snapshot(snapshot(kind, 3, Phase::Idle, &[], &[])),
            ev_item(text(kind, 1, 1, "rebuilt")),
            caught_up(3),
        ] {
            apply_checked(&mut state, msg);
            ever_queued |=
                !state.queue().is_empty() || state.input_state(b"W") == Some(InputState::Queued);
        }
        assert!(!ever_queued);
        assert_eq!(state.input_state(b"W"), Some(InputState::Uncertain));
    }
}

#[test]
fn an_exited_chat_offers_resume_for_the_draft() {
    for kind in KINDS {
        let mut state = live(kind, Phase::Idle, &[]);
        apply_checked(
            &mut state,
            Msg::Entry(exited(agent(kind), wire::ExitCause::Finished)),
        );
        assert_eq!(state.composer(), Composer::Resume);
        assert!(!state.can_send());
        // Resume starts a new incarnation; the entry flips live.
        let mut resumed = agent(kind);
        resumed.incarnation = 2;
        apply_checked(&mut state, Msg::Entry(resumed));
        assert_eq!(state.composer(), Composer::Send);
    }
}

#[test]
fn a_send_that_raced_the_exit_flips_the_composer_to_resume() {
    for kind in KINDS {
        let mut state = live(kind, Phase::Idle, &[]);
        apply_checked(&mut state, Msg::Send(prompt_input(kind, b"p1", "draft")));
        apply_checked(
            &mut state,
            Msg::Sent(b"p1".to_vec(), rejected(wire::Refusal::Exited)),
        );
        assert_eq!(
            state.composer(),
            Composer::Resume,
            "before the entry says so"
        );
        assert_eq!(
            state.input_state(b"p1"),
            Some(InputState::Rejected(Refusal::of(wire::Refusal::Exited)))
        );
        let draft = &state.inputs().get(b"p1").unwrap().input;
        assert_eq!(
            draft,
            &prompt_input(kind, b"p1", "draft"),
            "the draft is intact"
        );
        // A stale live entry of the same incarnation does not undo it.
        apply_checked(&mut state, Msg::Entry(agent(kind)));
        assert_eq!(state.composer(), Composer::Resume);
        let mut resumed = agent(kind);
        resumed.incarnation = 2;
        apply_checked(&mut state, Msg::Entry(resumed));
        assert_eq!(state.composer(), Composer::Send);
    }
}

#[test]
fn late_results_after_a_reopen_are_ignored() {
    for kind in KINDS {
        let mut state = live(kind, Phase::Idle, &[]);
        let before = state.clone();
        let outcome = apply_checked(
            &mut state,
            Msg::Sent(b"from-the-last-open".to_vec(), accepted(true)),
        );
        assert!(!outcome.session);
        assert_eq!(state, before);
    }
}

#[test]
fn send_now_marks_a_queued_prompt_steered_until_its_reflection() {
    for kind in KINDS {
        let mut state = live(kind, Phase::Working, &[]);
        apply_checked(
            &mut state,
            Msg::Send(prompt_input(kind, b"p1", "also check x")),
        );
        apply_checked(&mut state, Msg::Sent(b"p1".to_vec(), accepted(true)));
        apply_checked(
            &mut state,
            ev_snapshot(snapshot(kind, 6, Phase::Working, &[], &[(b"p1", false)])),
        );
        assert!(
            !state.queue()[0].steered,
            "prompts never steer on their own"
        );
        apply_checked(&mut state, Msg::Send(send_now_input(kind, b"s1", b"p1")));
        assert!(
            state.queue()[0].steered,
            "steered while Send now is in flight"
        );
        apply_checked(&mut state, Msg::Sent(b"s1".to_vec(), accepted(false)));
        assert_eq!(state.input_state(b"s1"), Some(InputState::Settled));
        apply_checked(
            &mut state,
            ev_snapshot(snapshot(kind, 7, Phase::Working, &[], &[(b"p1", true)])),
        );
        assert!(state.queue()[0].steered, "the queue's steer flag holds it");
        let mut steer = item(kind, 2, 8, "also check x", Body::Prompt);
        steer.input_id = b"p1".to_vec();
        apply_checked(&mut state, ev_item(steer));
        apply_checked(
            &mut state,
            ev_snapshot(snapshot(kind, 8, Phase::Working, &[], &[])),
        );
        assert!(state.queue().is_empty());
        assert_eq!(state.input_state(b"p1"), Some(InputState::Settled));
    }
}

/// A prompt refused because its host could not be reached never left: it
/// is refused like any other, never uncertain, and is listed for the
/// composer to take back. Nothing sends it again, neither catching up nor
/// the host's word that it is back.
#[test]
fn a_host_unreachable_rejection_refuses_the_prompt_and_never_sends_it_again() {
    for kind in KINDS {
        let mut state = live(kind, Phase::Idle, &[]);
        apply_checked(&mut state, Msg::Send(prompt_input(kind, b"p1", "go")));
        apply_checked(
            &mut state,
            Msg::Sent(b"p1".to_vec(), InputOutcome::NotSent { detail: None }),
        );
        let refused = Some(InputState::Rejected(Refusal::of(
            ui_state::RefusalReason::HostUnreachable,
        )));
        assert_eq!(state.input_state(b"p1"), refused);
        assert_eq!(state.not_confirmed().count(), 0);
        assert_eq!(state.sending().count(), 0);
        apply_checked(
            &mut state,
            Msg::Host(wire::HostEntry::trusted_host(
                b"host".to_vec(),
                "desk",
                wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Direct)),
            )),
        );
        apply_checked(
            &mut state,
            Msg::Event(wire::SessionEvent {
                of: Some(wire::session_event::Of::CaughtUp(wire::CaughtUp::default())),
            }),
        );
        assert_eq!(state.input_state(b"p1"), refused);
    }
}
