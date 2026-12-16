//! Pages over home: the keys, settings and usage.

use shot::seen::Seen;

#[test]
fn the_keys_reference_wraps_at_80_columns() {
    let mut seen = Seen::at_home();
    seen.resize(80, 60);
    seen.press('?');
    let text = seen.text();
    for words in [
        "agents keep running",
        "settle (a message resumes it)",
        "option+drag in iTerm2",
    ] {
        assert!(text.contains(words), "{words:?}:\n{text}");
    }
}

#[test]
fn a_long_settings_label_keeps_a_space_before_its_value() {
    let mut seen = Seen::at_home();
    seen.press(',');
    let text = seen.text();
    let line = text
        .lines()
        .find(|line| line.contains("plugged in"))
        .unwrap_or_else(|| panic!("{text}"));
    assert!(
        line.contains("plugged in on") || line.contains("plugged in off"),
        "{line}"
    );
}

#[test]
fn usage_draws_each_account() {
    let mut seen = Seen::at_home();
    seen.press('u');
    let text = seen.text();
    assert!(text.contains("Usage"), "{text}");
}

#[test]
fn adding_an_ssh_machine_shows_its_choices_and_confirms() {
    let mut w = app_world::World::new(1);
    let here = w.machine("studio");
    let remote = w.machine("gpu-box");
    w.reaches_over_ssh(here, remote, &[]);
    let mut seen = Seen::start(w, here);
    seen.resize(100, 40);
    seen.press('h');
    let before = seen.text();
    assert!(before.contains("Add over SSH"), "{before}");
    assert!(before.contains("gpu-box"), "{before}");
    assert!(before.contains("user@host"), "{before}");
    seen.click_on("[add]");
    let choosing = seen.text();
    assert!(choosing.contains("Add gpu-box over SSH"), "{choosing}");
    assert!(choosing.contains("Connect as"), "{choosing}");
    assert!(
        choosing.contains("Start amux when the machine restarts"),
        "{choosing}"
    );
    assert!(choosing.contains("[add device]"), "{choosing}");
    assert!(choosing.contains("[cancel]"), "{choosing}");
    seen.click_on("[add device]");
    let added = seen.text();
    assert!(added.contains("gpu-box was added."), "{added}");
}

#[test]
fn settings_opens_the_accounts_page() {
    let mut seen = Seen::at_home();
    seen.press(',');
    assert!(seen.shows("[accounts]"), "{}", seen.text());
    seen.click_on("[accounts]");
    assert!(seen.shows("Accounts"), "{}", seen.text());
    seen.code(crossterm::event::KeyCode::Esc);
    assert_eq!(seen.frame().at, app_term::At::Home);
}
