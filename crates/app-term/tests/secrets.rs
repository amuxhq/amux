//! The keys and passwords agents may ask for, from the keyboard.

use app_core::secrets::SecretsAct;
use app_core::{Act, ByteKey, Page};
use app_term::{Code, Go, Keys};

use crate::support::at_home;

#[test]
fn esc_puts_the_form_away_and_then_leaves_the_page() {
    let term = at_home();
    let own = term.here.as_opener();
    term.here.secrets(|at| at.in_use(&[own]));
    let mut term = term.again();
    assert!(term.app.screen().pages.secrets_offered);
    term.go(Go::Page(Page::Secrets));
    assert_eq!(term.on_page(), Some(Page::Secrets));
    let profile = ByteKey(term.here.profile());
    term.act(Act::Secrets(profile, SecretsAct::Add));
    assert_eq!(*term.keys(), Keys::Sheet);
    term.code(Code::Esc);
    assert_eq!(term.on_page(), Some(Page::Secrets));
    assert_ne!(*term.keys(), Keys::Sheet);
    term.code(Code::Esc);
    assert_ne!(term.on_page(), Some(Page::Secrets));
}
