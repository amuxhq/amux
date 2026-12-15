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
