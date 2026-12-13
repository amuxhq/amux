//! The Usage screen: what its keys ask the app to do, what it says of each
//! account and of the activity, and home's word on the account nearest
//! running out.

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ui_view::{ActivityRange, ResetRedeemed};
use wire::ByteKey;

use super::*;
use crate::usage_scenes::{self as scenes, UsageScene};
use crate::usage_screen::UsageEffect;

fn screen(scene: &mut UsageScene, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| scene.draw(frame, frame.area(), theme()))
        .unwrap();
    text(terminal.backend().buffer())
}

/// The row and column where `words` start on the screen.
fn place(drawn: &str, words: &str) -> (u16, u16) {
    drawn
        .lines()
        .enumerate()
        .find_map(|(row, line)| {
            let at = line.find(words)?;
            Some((row as u16, line[..at].chars().count() as u16))
        })
        .unwrap_or_else(|| panic!("{words} is not on the screen:\n{drawn}"))
}

fn mouse(kind: MouseEventKind, (row, column): (u16, u16)) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

#[test]
fn the_overview_says_what_is_left_and_what_was_used() {
    let mut scene = scenes::overview();
    let drawn = screen(&mut scene, 100, 70);
    for words in [
        "Claude  ada@example.com · Max",
        "46% left  resets Sat 22:05",
        " 9% left  resets Sat 08:15",
        "empty around Fri 05:05 at this pace, 27 hours before it resets",
        "Claude  build-box · API key",
        "Paid by use, so no limits",
        "2 of 3 devices, not build-box",
        "91% read from cache",
        "some isn’t priced",
        "GPT Reserve",
        "not priced",
        "By repository",
    ] {
        assert!(drawn.contains(words), "{words}:\n{drawn}");
    }
    // Only the window nearest running out, and no agents, until an account
    // is opened.
    assert!(!drawn.contains("5-hour"), "{drawn}");
    assert!(!drawn.contains("Retry the relay handshake"), "{drawn}");
}

#[test]
fn the_highlight_opens_an_account_and_esc_goes_back_to_it() {
    let mut scene = scenes::overview();
    scene.key(KeyCode::Down);
    assert!(scene.key(KeyCode::Enter).is_empty());
    let drawn = screen(&mut scene, 100, 70);
    for words in [
        "Usage › Codex  ada@example.com · Pro",
        "updated 2 min ago",
        "5-hour",
        "Full reset (Weekly + 5 hr)  expires 22 Dec",
        "Rotate the certificates  infra · build-box · deleted",
    ] {
        assert!(drawn.contains(words), "{words}:\n{drawn}");
    }
    assert!(!drawn.contains("Opus 5.5"), "{drawn}");
    assert!(scene.key(KeyCode::Esc).is_empty());
    let drawn = screen(&mut scene, 100, 70);
    assert!(drawn.contains("› Codex"), "{drawn}");
    assert_eq!(scene.key(KeyCode::Esc), [UsageEffect::Close]);
}

#[test]
fn the_arrows_step_the_range_and_ask_for_it() {
    let mut scene = scenes::overview();
    assert_eq!(
        scene.key(KeyCode::Right),
        [UsageEffect::Ask(ActivityRange::Month)]
    );
    assert!(scene.key(KeyCode::Right).is_empty());
    let drawn = screen(&mut scene, 100, 70);
    let today = mouse(
        MouseEventKind::Down(MouseButton::Left),
        place(&drawn, "today"),
    );
    assert_eq!(
        scene.screen.mouse(today, &scene.fleet),
        [UsageEffect::Ask(ActivityRange::Today)]
    );
}

#[test]
fn a_reset_is_redeemed_only_once_confirmed() {
    let mut scene = scenes::account();
    scene.key(KeyCode::Enter);
    let drawn = screen(&mut scene, 100, 40);
    assert!(drawn.contains("Redeem this reset?"), "{drawn}");
    assert!(drawn.contains("Your weekly limit has"), "{drawn}");
    // It opens on Cancel, so Enter alone spends nothing.
    assert!(scene.key(KeyCode::Enter).is_empty());
    assert!(!screen(&mut scene, 100, 40).contains("Redeem this reset?"));

    scene.key(KeyCode::Enter);
    scene.key(KeyCode::Left);
    assert_eq!(
        scene.key(KeyCode::Enter),
        [UsageEffect::Redeem {
            account: ByteKey(vec![2]),
            credit: "first".to_owned(),
        }]
    );
    assert!(screen(&mut scene, 100, 40).contains("Redeeming…"));
    // Nothing more is redeemed while one is on its way.
    scene.key(KeyCode::Enter);
    assert!(!screen(&mut scene, 100, 40).contains("Redeem this reset?"));
    scene.screen.redeemed(Ok(ResetRedeemed::Reset));
    assert!(screen(&mut scene, 100, 40).contains("Your limits were reset."));
}

#[test]
fn a_bar_under_the_pointer_says_what_it_holds() {
    let mut scene = scenes::overview();
    let drawn = screen(&mut scene, 100, 70);
    let (row, column) = place(&drawn, "Fri 4");
    let bar = mouse(MouseEventKind::Moved, (row - 2, column));
    scene.screen.mouse(bar, &scene.fleet);
    let drawn = screen(&mut scene, 100, 70);
    assert!(drawn.contains("Fri 4 Dec  41M"), "{drawn}");
}

#[test]
fn a_page_taller_than_the_screen_scrolls_past_its_last_highlight() {
    let mut scene = scenes::overview();
    for _ in 0..80 {
        screen(&mut scene, 80, 24);
        scene.key(KeyCode::Down);
    }
    let drawn = screen(&mut scene, 80, 24);
    assert!(drawn.contains("By repository"), "{drawn}");
    for _ in 0..80 {
        scene.key(KeyCode::Up);
        screen(&mut scene, 80, 24);
    }
    let drawn = screen(&mut scene, 80, 24);
    assert!(drawn.contains("› Claude  ada@example.com"), "{drawn}");
}

#[test]
fn home_says_what_is_left_of_the_account_nearest_running_out() {
    let fleet = home_fleet();
    let mut home = new_home();
    let without = home_screen(&mut home, &fleet, theme());
    assert!(!without.contains("left"), "{without}");
    home.usage = scenes::nearly_out();
    let drawn = home_screen(&mut home, &fleet, theme());
    let at = place(&drawn, "Codex 9% left");
    let click = mouse(MouseEventKind::Down(MouseButton::Left), at);
    assert_eq!(home.mouse(&fleet, click), [FleetEffect::Usage]);
    assert_eq!(
        home.key(&fleet, key(KeyCode::Char('u'))),
        [FleetEffect::Usage]
    );
    // No account has limits: the way in stays, and claims no level.
    home.usage.nearest = None;
    let drawn = home_screen(&mut home, &fleet, theme());
    assert!(drawn.lines().nth(1).unwrap().contains("usage"), "{drawn}");
}
