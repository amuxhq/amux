//! Setting up, drawn over home on a first run.

use app_core::kit::Handed as _;
use app_world::World;
use crossterm::event::KeyCode;
use shot::seen::Seen;

/// amux run for the first time on a device.
fn first_run() -> Seen {
    let mut w = World::new(1);
    let here = w.machine("studio");
    here.first_run();
    Seen::start(w, here)
}

/// Rows the QR code takes, which draws in half blocks.
fn code_rows(text: &str) -> usize {
    text.lines()
        .filter(|line| line.contains('▀') || line.contains('▄') || line.contains('█'))
        .count()
}

#[test]
fn every_step_draws_at_any_size() {
    for (width, height) in [(120, 40), (80, 24), (60, 20), (40, 12), (20, 6)] {
        let mut seen = first_run();
        seen.resize(width, height);
        for _ in 0..5 {
            seen.draw();
            seen.code(KeyCode::Esc);
        }
    }
}

#[test]
fn the_name_typed_on_welcome_names_the_device() {
    let mut seen = first_run();
    assert!(seen.shows("Welcome to amux"), "{}", seen.text());
    for _ in 0.."studio".len() {
        seen.code(KeyCode::Backspace);
    }
    seen.typed("attic");
    assert!(seen.shows("▎ attic"), "{}", seen.text());
    seen.code(KeyCode::Enter);
    assert!(seen.shows("Connect your phone"), "{}", seen.text());
    assert_eq!(seen.here.settings().host_name, "attic");
}

#[test]
fn the_qr_code_fits_the_window_or_it_says_how_to_make_room() {
    let mut seen = first_run();
    seen.code(KeyCode::Esc);
    seen.resize(140, 60);
    let roomy = seen.text();
    assert!(
        roomy.contains("Scan the QR code") && roomy.contains("Or ask from the app"),
        "{roomy}"
    );
    let whole = code_rows(&roomy);
    assert!(whole > 0, "{roomy}");
    seen.resize(80, 24);
    let usual = seen.text();
    assert!(
        usual.contains("Get the app") && usual.contains("Pair from the app"),
        "{usual}"
    );
    let page = code_rows(&usual);
    assert!(
        page > 0 && page < whole,
        "the page's smaller code:\n{usual}"
    );
    seen.resize(60, 24);
    let small = seen.text();
    assert_eq!(code_rows(&small), 0, "{small}");
    assert!(small.contains("Make this window at least"), "{small}");
}

#[test]
fn repositories_arriving_later_keep_enter_on_continue() {
    let mut w = World::new(1);
    let here = w.machine("studio");
    here.first_run();
    here.write("code/app/README.md", "hello");
    here.used_outside("code/app");
    let mut seen = Seen::start(w, here);
    // Walk past Welcome, Phone, and Account to Repositories.
    seen.code(KeyCode::Esc);
    seen.code(KeyCode::Esc);
    seen.code(KeyCode::Esc);
    assert!(seen.shows("Where should agents work?"), "{}", seen.text());

    // Simulate Repositories opening before the daemon has sent its scanned
    // repositories, then the repositories arriving on the next frame.
    let mut empty = seen.app.screen().clone();
    if let Some(setup) = empty.pages.setup.as_mut()
        && let Some(step) = setup.step.as_mut()
        && let app_core::setup::SetupScreen::Repositories(repos) = &mut step.screen
    {
        repos.rows.clear();
        repos.bring_in = None;
    }
    let mut face = tui::face::Face::new(seen.face.theme(), seen.face.leader(), None);
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30))
        .expect("a test terminal");
    let now = seen.app.now();
    face.level(empty.since(None));
    terminal
        .draw(|frame| {
            face.draw(frame, now);
        })
        .expect("empty repositories frame");
    let populated = seen.app.screen().clone();
    face.level(populated.since(Some(&empty)));
    terminal
        .draw(|frame| {
            face.draw(frame, now);
        })
        .expect("populated repositories frame");

    // Pressing Enter must continue (forwarded as Key(Enter) to the core),
    // rather than unticking a newly arrived repository.
    let outs = face.input(crossterm::event::Event::Key(
        crossterm::event::KeyEvent::new(KeyCode::Enter, crossterm::event::KeyModifiers::NONE),
    ));
    assert_eq!(
        outs.len(),
        1,
        "expected one intent from Enter, got {outs:?}"
    );
    let tui::face::Out::Do(intent) = outs.into_iter().next().unwrap() else {
        panic!("expected Out::Do from Enter");
    };
    assert!(
        matches!(intent, app_term::TermIntent::Key(_)),
        "expected Enter to pass through to continue rather than toggling a tickbox: {intent:?}"
    );
    seen.send(intent);
    assert!(
        !seen.shows("Where should agents work?"),
        "expected Enter to leave Repositories:\n{}",
        seen.text()
    );
    assert_eq!(seen.here.settings().repositories.len(), 1);
}
