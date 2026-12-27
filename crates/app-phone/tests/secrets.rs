//! The keys and passwords agents may ask for, from a phone: their page and
//! the way back from it.

use app_core::secrets::{SecretLine, SecretsAct};
use app_core::{Act, FieldId};
use app_phone::{PhoneIntent, PhonePage};

use crate::support::on_each_phone;

#[test]
fn back_puts_the_form_away_and_then_the_page() {
    on_each_phone(|mut p| {
        assert!(!p.app.screen().pages.secrets_offered);
        let own = p.phone.as_opener();
        p.phone.secrets(|at| at.in_use(&[own]));
        p = p.killed();
        assert!(p.app.screen().pages.secrets_offered);
        p.go(PhoneIntent::Open(PhonePage::Secrets));
        assert_eq!(p.stack(), [PhonePage::Secrets]);
        p.go(Act::Secrets(p.profile(), SecretsAct::Add));
        let field = FieldId::Secret(p.profile(), SecretLine::Key);
        p.app.type_into(&field, "planted");
        let sheet = |p: &crate::support::Pocket| {
            let page = p.app.screen().pages.secrets.as_ref().unwrap();
            page.sheet.clone()
        };
        let away = sheet(&p).expect("the form is up").put_away.act;
        p.app.press(&away);
        p.w.settle();
        assert_eq!(sheet(&p), None);
        assert_eq!(p.stack(), [PhonePage::Secrets]);
        p.back();
        assert_eq!(p.stack(), []);
        assert!(p.app.screen().pages.secrets.is_none());
    });
}
