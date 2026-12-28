//! A key an agent asks for, answered from the keyboard.

use app_core::approvals::GivenKey;
use app_core::asks::AskField;
use app_core::secrets::SecretLine;
use app_core::{AskBody, FieldId};
use app_term::{Code, Keys};
use app_world::{Secrets, asked};

use crate::support::{Term, at_home};

const KEY: &str = "planted-key-7f3a";

fn asks_for_a_key(change: impl FnOnce(&mut Secrets, &[wire::SecretDevice])) -> Term {
    let term = at_home();
    let own = term.here.as_opener();
    term.here.secrets(|at| change(at, &[own]));
    // A device that keeps none says so once, as the app starts.
    let mut term = term.again();
    let agent = term.agent("slow-shop");
    term.open(&agent);
    let waiting = vec![asked::servers(1)];
    term.here.approvals(&agent, |asked| asked.waiting = waiting);
    // The card waits for the person to have stopped typing.
    term.w.advance(1000);
    let asks = term.pane().asks.as_ref().expect("a key is asked for");
    assert!(matches!(asks.card.body, AskBody::Key { .. }));
    assert!(matches!(term.keys(), Keys::Ask(_)));
    term
}

#[test]
fn a_key_is_pasted_and_sent_with_return() {
    let mut term = asks_for_a_key(|at, opens| at.of(Vec::new(), opens));
    let ask = term.pane().asks.as_ref().unwrap().card.key.clone();
    let field = FieldId::Ask(term.chat().unwrap(), ask, AskField::Key(0, SecretLine::Key));
    term.app.type_into(&field, KEY);
    term.code(Code::Enter);
    term.w.advance(1000);
    assert_eq!(term.pane().asks, None);
    let answered = term.here.answered();
    let given = answered[0].requests[0].allowed.as_ref().unwrap();
    let typed = GivenKey::Typed {
        name: "Hetzner".to_owned(),
        description: "Read-only key for the shop’s servers".to_owned(),
        key: KEY.to_owned(),
        saved: true,
    };
    assert_eq!(given[0].key, typed);
}

/// A terminal opens nothing that is saved.
#[test]
fn a_saved_key_is_pasted_for_once_and_stopped_from_the_bar() {
    let mut term = asks_for_a_key(Secrets::in_use);
    let asks = term.pane().asks.as_ref().unwrap();
    let key = asks.key.as_ref().unwrap();
    let warning = "Hetzner can’t be opened here. Allow it in the amux app on studio, or paste the \
                   key for this once.";
    assert_eq!(key.warning.as_deref(), Some(warning));
    assert_eq!(key.tick, None);
    let field = FieldId::Ask(
        term.chat().unwrap(),
        asks.card.key.clone(),
        AskField::Key(0, SecretLine::Key),
    );
    term.app.type_into(&field, KEY);
    term.code(Code::Enter);
    term.w.advance(1000);
    term.here.secrets(|at| assert!(at.keys.is_empty()));
    let used = term.pane().keys_in_use.clone().expect("it reads");
    term.app.press(&used.stop);
    term.w.advance(1000);
    assert_eq!(term.pane().keys_in_use, None);
}
