//! The keys and passwords agents may ask for, as the terminal draws them.

use app_world::{World, asked};
use crossterm::event::KeyCode;
use shot::seen::Seen;
use ui_state::AgentKey;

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

/// An agent's request to run a script with a key, on a screen too short for
/// all of it.
fn runs_a_script(keyed: bool) -> (Seen, AgentKey) {
    let mut w = World::new(1);
    let here = w.machine("studio");
    let own = here.as_opener();
    here.secrets(|at| match keyed {
        true => at.in_use(&[own]),
        false => at.of(Vec::new(), &[own]),
    });
    here.write("src/shop/README.md", "# Shop\n");
    let agent = here.agent_of("claude", "slow-shop", "~/src/shop");
    here.say(&agent, asked::TASK);
    here.agent_says(&agent, asked::SAYS);
    here.approvals(&agent, |asked| {
        asked.waiting = vec![asked::runs_a_script(1)]
    });
    let mut seen = Seen::start(w, here);
    seen.w.settle();
    seen.resize(60, 18);
    seen.open(&agent);
    seen.w.advance(1000);
    seen.draw();
    (seen, agent)
}

fn waits(seen: &Seen, agent: &AgentKey) -> bool {
    let mut waits = false;
    seen.here
        .approvals(agent, |asked| waits = !asked.waiting.is_empty());
    waits
}

#[test]
fn a_command_that_takes_a_key_is_read_before_it_is_answered() {
    let (mut seen, agent) = runs_a_script(true);
    let top = seen.text();
    assert!(top.contains("Run a command with"), "{top}");
    assert!(top.contains("npm run deploy"), "{top}");
    assert!(top.contains("read on"), "{top}");
    let mut presses = 0;
    while seen.shows("read on") {
        assert!(presses < 5, "it is never read:\n{}", seen.text());
        seen.code(KeyCode::Enter);
        presses += 1;
    }
    assert!(waits(&seen, &agent), "reading on answered it");
    assert!(presses > 0 && !seen.shows("Run a command with"));
    for _ in 0..presses {
        seen.code(KeyCode::Up);
    }
    assert!(seen.shows("Run a command with"), "{}", seen.text());
    for _ in 0..presses {
        seen.code(KeyCode::Down);
    }
    assert!(!seen.shows("read on"), "{}", seen.text());
}

#[test]
fn a_key_pasted_shows_where_it_goes() {
    let (mut seen, agent) = runs_a_script(false);
    assert!(seen.shows("Needs a Hetzner key"), "{}", seen.text());
    seen.paste("planted-key");
    let text = seen.text();
    assert!(text.contains(&"•".repeat(11)), "{text}");
    assert!(!text.contains("planted"), "{text}");
    assert!(waits(&seen, &agent));
}
