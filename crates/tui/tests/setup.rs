//! Setting up, drawn over home on a first run.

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
