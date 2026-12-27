//! Pages over home: the keys, settings and usage.

use app_core::Act;
use app_core::files::{FilesAct, FilesOf};
use shot::seen::Seen;
use tui::face::{Face, Job};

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
fn a_long_settings_label_stands_clear_of_its_value() {
    let mut seen = Seen::at_home();
    seen.press(',');
    let text = seen.text();
    let line = text
        .lines()
        .find(|line| line.contains("plugged in"))
        .unwrap_or_else(|| panic!("{text}"));
    assert!(
        line.contains("plugged in   on") || line.contains("plugged in   off"),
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
    // The row says its keys once walked to; a click along it adds too.
    seen.click_on("gpu-box");
    let choosing = seen.text();
    assert!(choosing.contains("Add gpu-box over SSH"), "{choosing}");
    assert!(choosing.contains("Connect as"), "{choosing}");
    assert!(
        choosing.contains("Start amux when the machine restarts"),
        "{choosing}"
    );
    // The choices ask to be answered, so they are walked to and the keys
    // row says how.
    assert!(choosing.contains("enter add device"), "{choosing}");
    assert!(choosing.contains("c cancel"), "{choosing}");
    seen.code(crossterm::event::KeyCode::Enter);
    let added = seen.text();
    assert!(added.contains("gpu-box was added."), "{added}");
}

/// The first letter gives Enter something to do there, and the rest still
/// goes where the first did.
#[test]
fn what_is_typed_in_a_pages_field_all_goes_there() {
    let mut seen = Seen::at_home();
    seen.press(',');
    seen.click_on("a folder");
    seen.typed("~/shop");
    assert!(seen.shows("~/shop"), "{}", seen.text());

    let mut seen = Seen::at_home();
    seen.press('h');
    seen.click_on("user@host");
    seen.typed("ada@atlas");
    assert!(seen.shows("ada@atlas"), "{}", seen.text());
}

#[test]
fn settings_opens_the_accounts_page() {
    let mut seen = Seen::at_home();
    seen.press(',');
    // The account's row opens the accounts page, by a click along it or
    // Enter once walked to.
    seen.click_on("signed in");
    assert!(seen.shows("Accounts"), "{}", seen.text());
    seen.code(crossterm::event::KeyCode::Esc);
    assert_eq!(seen.frame().at, app_term::At::Home);
}

/// Going through files faster than they are coloured starts one at a time,
/// and the next is the one on screen, not those closed since.
#[test]
fn files_opened_in_a_row_are_coloured_one_at_a_time_and_only_while_open() {
    let mut seen = Seen::at_home();
    let names = ["one", "two", "three"];
    for name in names {
        seen.here
            .write(&format!("relay/{name}.rs"), &format!("fn {name}() {{}}\n"));
    }
    let agent = seen.here.agent_in("fix-login", "~/relay");
    seen.w.settle();
    seen.open(&agent);
    seen.chord('f');
    let files = FilesOf::Agent(seen.chat_of(&agent));

    // A face whose jobs the test does when it likes.
    let mut face = Face::new(seen.face.theme(), seen.face.leader(), None);
    face.resize(100, 30);
    let backend = ratatui::backend::TestBackend::new(100, 30);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    let mut draw = |face: &mut Face, seen: &Seen| -> (Vec<Job>, String) {
        face.show(seen.app.screen().clone());
        face.hold_files(|key| seen.app.beside(|core| core.file(key)));
        let frame = terminal.draw(|frame| {
            face.draw(frame, seen.now());
        });
        let text = shot::seen::text(frame.unwrap().buffer);
        (face.jobs(|_| None).0, text)
    };

    let mut started = Vec::new();
    for name in names {
        let link = ui_format::FileLink {
            path: format!("{name}.rs"),
            line: None,
            last_line: None,
        };
        // Each takes the place of the last, which closes.
        let open = FilesAct::Open { link, aside: false };
        seen.send(Act::Files(files.clone(), open));
        started.extend(draw(&mut face, &seen).0);
    }
    assert_eq!(started.len(), 1, "one at a time");
    face.made(started.remove(0).run());
    let (mut next, text) = draw(&mut face, &seen);
    assert!(
        text.contains("Reading…"),
        "the one done was closed:\n{text}"
    );
    assert_eq!(next.len(), 1, "the one on screen");
    face.made(next.remove(0).run());
    let (left, text) = draw(&mut face, &seen);
    assert!(text.contains("fn three() {}"), "{text}");
    assert!(left.is_empty(), "the second was closed before its turn");
}
