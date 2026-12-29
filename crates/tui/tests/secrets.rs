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
    // The row is still walked to.
    seen.press('d');
    seen.code(KeyCode::Up);
    seen.code(KeyCode::Enter);
    assert!(!seen.shows("Hetzner"), "{}", seen.text());
}

/// Nothing may draw it again until a key comes.
#[test]
fn the_field_a_sheet_opens_on_has_its_caret_the_first_time_it_is_drawn() {
    let mut seen = seen();
    seen.send(app_term::TermIntent::Go(app_term::Go::Page(
        app_core::Page::Secrets,
    )));
    seen.draw();
    let profile = seen.here.profile();
    seen.send(app_core::Act::Secrets(
        profile.into(),
        app_core::secrets::SecretsAct::Add,
    ));
    let at = at_caret(&mut seen);
    assert!(at.is_some(), "{}", seen.text());
}

/// An agent's request to run a script with a key, on a screen too short for
/// all of it.
fn runs_a_script(keyed: bool) -> (Seen, AgentKey) {
    let mut w = World::new(1);
    let here = w.machine("studio");
    let own = here.as_opener();
    here.secrets(|at| match keyed {
        true => at.in_use(&[own]),
        false => at.of(Vec::new(), &[]),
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
    assert!(top.contains("./scripts/deploy.sh"), "{top}");
    assert!(top.contains("read on"), "{top}");
    let mut presses = 0;
    while seen.shows("read on") {
        assert!(presses < 5, "it is never read:\n{}", seen.text());
        seen.code(KeyCode::Enter);
        presses += 1;
    }
    assert!(waits(&seen, &agent), "reading on answered it");
    assert!(presses > 0 && !seen.shows("Run a command with"));
    // What there is to press, as the script to read, is gone to on the way.
    for _ in 0..=presses {
        seen.code(KeyCode::Up);
    }
    assert!(seen.shows("Run a command with"), "{}", seen.text());
    for _ in 0..=presses {
        seen.code(KeyCode::Down);
    }
    assert!(!seen.shows("read on"), "{}", seen.text());
}

/// A command waiting in a terminal is listed with what is to be known of its
/// script, and which file that is: the terminal app doesn't open it.
#[test]
fn a_script_run_in_a_terminal_is_named_where_it_can_t_be_opened() {
    let mut w = World::new(1);
    let here = w.machine("studio");
    let own = here.as_opener();
    here.secrets(|at| at.in_use(&[own]));
    let mut seen = Seen::start(w, here);
    let mut asks = asked::runs_a_script(1);
    asks.from = Some(wire::approval_request::From::Command(wire::FromCommand {}));
    here.waits_in_terminals(vec![asks]);
    seen.w.settle();
    seen.draw();
    let text = seen.text();
    let warned = text.split("This script was changed on this branch.").nth(1);
    let after = warned.unwrap_or_else(|| panic!("it isn't said:\n{text}"));
    assert!(after.contains("/home/jo/shop/scripts/deploy.sh"), "{text}");
    assert!(!text.contains("Read It"), "{text}");
}

#[test]
fn a_key_is_pasted_in_sight_of_where_it_goes_and_isn_t_kept() {
    let (mut seen, agent) = runs_a_script(false);
    assert!(seen.shows("Needs a Hetzner key"), "{}", seen.text());
    // What is under the edge is read first.
    for _ in 0..5 {
        if seen.shows("read on") {
            seen.code(KeyCode::Enter);
        }
    }
    seen.code(KeyCode::Enter);
    assert!(seen.shows("Paste the key first."), "{}", seen.text());
    assert!(seen.shows("It isn’t saved"), "{}", seen.text());
    seen.paste("planted-key");
    let text = seen.text();
    assert!(text.contains(&"•".repeat(11)), "{text}");
    assert!(!text.contains("planted"), "{text}");
    assert!(waits(&seen, &agent));
}

/// A chat a request for a key has just come up in, and is yet to have the
/// keys.
fn comes_up() -> (Seen, AgentKey) {
    let mut w = World::new(1);
    let here = w.machine("studio");
    here.secrets(|at| at.of(Vec::new(), &[]));
    let mut seen = Seen::start(w, here);
    let agent = seen.agent("slow-shop");
    seen.open(&agent);
    seen.w.advance(5_000);
    here.approvals(&agent, |asked| asked.waiting = vec![asked::servers(1)]);
    seen.w.settle();
    assert!(seen.shows("Needs a Hetzner key"), "{}", seen.text());
    (seen, agent)
}

/// The words before the caret on its line, where there is one.
fn at_caret(seen: &mut Seen) -> Option<String> {
    let (x, y) = seen.caret()?;
    let text = seen.text();
    let line = text.lines().nth(y.into())?;
    Some(line.chars().take(x.into()).collect())
}

/// Whoever sees a caret types there, and a key typed anywhere else is read by
/// the agent.
#[test]
fn a_request_for_a_key_shows_a_caret_once_what_is_typed_goes_to_it() {
    let (mut seen, _) = comes_up();
    assert_eq!(at_caret(&mut seen), None);
    assert!(!seen.shows("Key: ▎"), "{}", seen.text());
    seen.w.advance(600);
    let at = at_caret(&mut seen).expect("it has the keys");
    assert!(at.contains("Key: ▎"), "{at}");

    // Writing under way goes on in the message, where the caret is.
    let (mut seen, _) = comes_up();
    seen.typed("and then");
    seen.w.advance(600);
    let at = at_caret(&mut seen).expect("the message has the keys");
    assert!(at.contains("and then"), "{at}");
    assert!(!seen.shows("Key: ▎"), "{}", seen.text());

    // The overview has them.
    let (mut seen, _) = comes_up();
    seen.ctrl('o');
    seen.w.advance(600);
    assert_eq!(at_caret(&mut seen), None, "{}", seen.text());
}

#[test]
fn a_key_pasted_before_its_request_has_the_keys_goes_nowhere() {
    let (mut seen, agent) = comes_up();
    seen.paste("planted-key");
    assert!(!seen.shows("planted"), "{}", seen.text());
    assert!(seen.shows("Not pasted"), "{}", seen.text());
    seen.code(KeyCode::Enter);
    assert_eq!(seen.here.asked_of(&agent), []);
    seen.w.advance(600);
    seen.paste("planted-key");
    let text = seen.text();
    assert!(text.contains(&"•".repeat(11)), "{text}");
    seen.code(KeyCode::Enter);
    seen.w.settle();
    assert!(!waits(&seen, &agent), "{}", seen.text());
}
