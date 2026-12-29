//! The keys and passwords agents may ask for, from the keyboard.

use app_core::secrets::SecretsAct;
use app_core::{Act, ByteKey, Page};
use app_term::{Code, Keys, SECRETS_KEY};

use crate::support::at_home;

#[test]
fn esc_puts_the_form_away_and_then_leaves_the_page() {
    let term = at_home();
    let own = term.here.as_opener();
    term.here.secrets(|at| at.in_use(&[own]));
    let mut term = term.again();
    assert!(term.app.screen().pages.secrets_offered);
    term.press(SECRETS_KEY);
    assert_eq!(term.on_page(), Some(Page::Secrets));
    let profile = ByteKey(term.here.profile());
    term.act(Act::Secrets(profile, SecretsAct::Add));
    assert_eq!(*term.keys(), Keys::Sheet);
    term.code(Code::Esc);
    assert_eq!(term.on_page(), Some(Page::Secrets));
    assert_ne!(*term.keys(), Keys::Sheet);
    term.code(Code::Esc);
    assert!(term.at_home());
}

#[test]
fn their_page_opens_from_a_chat_and_goes_back_there() {
    let term = at_home();
    let own = term.here.as_opener();
    term.here.secrets(|at| at.in_use(&[own]));
    let mut term = term.again();
    let agent = term.agent("fix-login");
    term.open(&agent);
    term.chord(SECRETS_KEY);
    assert_eq!(term.on_page(), Some(Page::Secrets));
    term.code(Code::Esc);
    assert_eq!(term.chat(), Some(term.chat_of(&agent)));
}

#[test]
fn with_none_kept_the_key_does_nothing() {
    let mut term = at_home();
    term.press(SECRETS_KEY);
    assert!(term.at_home());
}
