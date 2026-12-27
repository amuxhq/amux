//! Sandboxes as the terminal draws them: a key that never shows, the keys a
//! question takes, and the page's rows.

use app_core::kit::{Kind, Request};
use app_world::{Sandboxes, World, shown};
use crossterm::event::KeyCode;
use shot::seen::Seen;

fn boxed(change: impl FnOnce(&mut Sandboxes)) -> Seen {
    let mut w = World::new(1);
    let here = w.machine("studio");
    here.sandboxes(change);
    Seen::start(w, here)
}

/// What was asked of the daemon about sandboxes, of these.
fn asked<T>(seen: &Seen, of: impl Fn(&Request) -> Option<T>) -> Vec<T> {
    (seen.here).of_sandboxes(|at| at.asked.iter().filter_map(&of).collect())
}

#[test]
fn a_providers_key_is_pasted_and_sent_and_never_shows() {
    let mut seen = boxed(|at| {
        at.on = true;
        at.keys.insert("qwboat_secret".to_owned());
    });
    seen.press('w');
    seen.click_on("+ boat");
    assert!(seen.shows("Connect boat"), "{}", seen.text());
    // The letters of home and of the leader are the key's.
    seen.typed("qw");
    seen.paste("boat_secret");
    let text = seen.text();
    assert!(text.contains(&"•".repeat(13)), "{text}");
    assert!(!text.contains("secret") && !text.contains("qw"), "{text}");
    seen.code(KeyCode::Enter);
    assert!(!seen.shows("Connect boat"), "it was taken: {}", seen.text());
}

#[test]
fn deleting_a_machine_begins_on_the_way_out() {
    let mut seen = boxed(|at| {
        at.all_well();
        at.left_over(vec![9; 16]);
    });
    seen.press('w');
    let deletes = |seen: &Seen| {
        asked(seen, |asked| {
            matches!(asked, Request::DeleteMachine(_)).then_some(())
        })
        .len()
    };
    for _ in 0..40 {
        if seen.shows("d delete") {
            break;
        }
        seen.code(KeyCode::Down);
    }
    seen.press('d');
    assert!(seen.shows("[Delete]"), "{}", seen.text());
    seen.code(KeyCode::Enter);
    assert!(!seen.shows("[Delete]"));
    assert_eq!(deletes(&seen), 0, "Enter left it as it was");
    seen.press('d');
    seen.code(KeyCode::Up);
    seen.code(KeyCode::Enter);
    assert_eq!(deletes(&seen), 1);
}

#[test]
fn after_the_settings_key_the_letters_say_what_they_change() {
    let mut seen = boxed(Sandboxes::all_well);
    seen.press('n');
    seen.ctrl('s');
    assert!(seen.shows("w runs in"), "{}", seen.text());
    seen.press('w');
    seen.click_on("New Sandbox");
    seen.ctrl('s');
    let text = seen.text();
    assert!(
        text.contains("h runs on") && text.contains("f starts from"),
        "{text}"
    );
}

/// The person has nothing else to tell it by: the agent's own state is still
/// that of its last turn.
#[test]
fn a_message_that_waits_for_its_sandbox_says_so_with_a_clock() {
    let mut w = World::new(1);
    let (here, sandbox) = (w.machine("studio"), w.machine("boat"));
    w.pair(here, sandbox);
    here.sandboxes(Sandboxes::all_well);
    here.has_as_a_sandbox(sandbox, false);
    let mut seen = Seen::start(w, here);
    sandbox.repo("shop");
    let agent = sandbox.agent_in("cart-totals", "~/shop");
    seen.w.settle();
    seen.open(&agent);
    let _held = (seen.w).hold_request(&seen.app, Kind::SendInput, &agent);
    seen.typed("Add a test.");
    seen.code(KeyCode::Enter);
    let asked = seen.now();
    here.sandboxes(|at| {
        let starts = |at: &mut wire::SandboxStatus, asked| at.starting_since_ms = Some(asked);
        at.said.sandboxes = vec![shown::starts(sandbox.host_id(), starts, asked)];
    });
    seen.w.advance(5_000);
    seen.draw();
    assert!(seen.shows("Working"), "{}", seen.text());
    seen.w.advance(9_000);
    seen.draw();
    assert!(seen.shows("Starting the sandbox · 14s"), "{}", seen.text());
    seen.w.advance(48_000);
    seen.draw();
    let text = seen.text();
    assert!(text.contains("Starting the sandbox · 1m 2s"), "{text}");
    assert!(text.contains("boat is taking longer than usual"), "{text}");
}
