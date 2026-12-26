//! Sandboxes as the terminal draws them: a key that never shows, the keys a
//! question takes, and the page's rows.

use app_core::kit::Request;
use app_world::{Sandboxes, World};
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
