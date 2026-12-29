//! A key an agent asks for, answered from a phone.

use app_core::approvals::GivenKey;
use app_core::asks::AskField;
use app_core::secrets::SecretLine;
use app_core::{AskBody, ChoiceOutcome, FieldId, RowState};
use app_phone::{PhoneIntent, PhonePage};
use app_world::asked;

use crate::support::on_each_phone;

const KEY: &str = "planted-key-7f3a";

/// The agent's device never opens anything: what is pasted on the phone is
/// saved from there, and goes with the answer to where the agent runs.
#[test]
fn what_is_pasted_on_the_phone_answers_the_agent_on_the_computer() {
    on_each_phone(|mut p| {
        let own = p.phone.as_opener();
        p.phone.secrets(|at| at.of(Vec::new(), &[own]));
        p.config.guards_secrets = true;
        p = p.killed();
        let agent = p.agent("slow-shop");
        let waiting = vec![asked::servers(1)];
        p.studio.approvals(&agent, |asked| asked.waiting = waiting);
        p.w.settle();
        let chat = p.chat(&agent);
        p.go(PhoneIntent::Open(PhonePage::Chat(chat.clone())));
        let card = |p: &crate::support::Pocket| {
            let chat = p.app.screen().chats.values().next();
            chat.and_then(|chat| chat.asks.clone())
        };
        let asks = card(&p).expect("a key is asked for");
        let AskBody::Key { title, .. } = &asks.card.body else {
            panic!("{:?}", asks.card.body);
        };
        assert_eq!(title, "Needs a Hetzner key");
        let field = FieldId::Ask(
            chat,
            asks.card.key.clone(),
            AskField::Key(0, SecretLine::Key),
        );
        p.app.type_into(&field, KEY);
        let asks = card(&p).expect("it still is");
        let allow = asks.main.expect("yes is expected");
        assert!(matches!(allow.outcome, ChoiceOutcome::AllowKey { .. }));
        p.app.press(&allow.press);
        p.w.settle();
        assert_eq!(card(&p), None);
        let answered = p.studio.answered();
        let given = answered[0].requests[0].allowed.as_ref().unwrap();
        let typed = GivenKey::Typed {
            name: "Hetzner".to_owned(),
            description: "Read-only key for the shop’s servers".to_owned(),
            key: KEY.to_owned(),
            saved: true,
        };
        assert_eq!(given[0].key, typed);
        p.phone.secrets(|at| assert_eq!(at.keys, [KEY]));
        let rows = p.app.screen().agents.iter();
        let mut waits = rows.filter(|row| row.row.card.state == RowState::NeedsYou);
        assert!(waits.next().is_none());
    });
}
