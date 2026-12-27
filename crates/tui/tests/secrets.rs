//! The keys and passwords agents may ask for, as the terminal draws them.

use app_world::World;
use crossterm::event::KeyCode;
use shot::seen::Seen;

fn seen() -> Seen {
    let mut w = World::new(1);
    let here = w.machine("studio");
    let own = here.as_opener();
    here.secrets(|at| at.in_use(&[own]));
    Seen::start(w, here)
}

#[test]
fn one_is_added_from_the_settings_and_its_key_never_shows() {
    let mut seen = seen();
    seen.press(',');
    assert!(seen.shows("Secrets"), "{}", seen.text());
    seen.click_on("The keys and passwords");
    seen.click_on("Add a Secret");
    seen.typed("Stripe");
    seen.code(KeyCode::Down);
    // Its first letter makes Save ready, and the rest still goes there.
    seen.typed("pl");
    seen.paste("anted-key");
    let text = seen.text();
    assert!(text.contains(&"•".repeat(11)), "{text}");
    assert!(!text.contains("planted"), "{text}");
    seen.code(KeyCode::Enter);
    assert!(
        seen.shows("Stripe") && !seen.shows("[Save]"),
        "{}",
        seen.text()
    );
    let keys = seen.here.of_secrets(|at| at.keys.clone());
    assert_eq!(keys, ["planted-key"]);
}

#[test]
fn deleting_one_begins_on_the_way_out() {
    let mut seen = seen();
    seen.send(app_term::TermIntent::Go(app_term::Go::Page(
        app_core::Page::Secrets,
    )));
    seen.draw();
    seen.code(KeyCode::Down);
    seen.press('d');
    assert!(seen.shows("Delete Hetzner?"), "{}", seen.text());
    seen.code(KeyCode::Enter);
    assert!(seen.shows("Hetzner"), "Enter left it as it was");
    seen.code(KeyCode::Down);
    seen.press('d');
    seen.code(KeyCode::Up);
    seen.code(KeyCode::Enter);
    assert!(!seen.shows("Hetzner"), "{}", seen.text());
}
