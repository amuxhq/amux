//! The keys and passwords agents may ask for: what is saved, where the key
//! goes, and what is said once no device can open one.

use app_core::devices::DevicesAct;
use app_core::secrets::{SecretLine, SecretSheet, SecretsAct, SecretsPage};
use app_core::{Act, FieldId, Offer, Page, Why};
use app_desk::{DeskCore, DeskIntent, WindowAct};
use app_test::TestApp;
use app_world::{Machine, Secrets, VAULT, World, secret};
use wire::{ByteKey, SecretDevice};

const KEY: &str = "planted-key-7f3a";

struct Desk {
    w: World,
    mac: Machine,
    app: TestApp<DeskCore>,
}

/// The settings of a Mac whose person has an iPhone too.
fn desk(change: impl FnOnce(&mut Secrets, &[SecretDevice])) -> Desk {
    let mut w = World::new(1);
    let (mac, phone) = (w.machine("mac"), w.phone("iPhone"));
    w.pair(mac, phone);
    mac.secrets(|at| change(at, &[mac.as_opener(), phone.as_opener()]));
    let app = w.attach::<DeskCore>(mac);
    let mut desk = Desk { w, mac, app };
    desk.w.settle();
    desk.go(DeskIntent::OpenPage(Page::Settings));
    desk
}

impl Desk {
    fn go(&mut self, intent: impl Into<DeskIntent>) {
        self.app.press_stale(intent);
        self.w.settle();
    }

    fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    fn profile(&self) -> ByteKey {
        ByteKey(self.mac.profile())
    }

    fn does(&mut self, act: SecretsAct) {
        self.go(Act::Secrets(self.profile(), act));
    }

    fn page(&self) -> &SecretsPage {
        let page = self.app.screen().pages.secrets.as_ref();
        page.expect("the settings are open")
    }

    fn sheet(&self) -> &SecretSheet {
        self.page().sheet.as_ref().expect("something is asked")
    }

    fn names(&self) -> Vec<&str> {
        self.page().secrets.iter().map(|it| &*it.name).collect()
    }

    fn choose(&mut self, name: &str, label: &str) {
        let page = self.page();
        let mut rows = page.secrets.iter().chain(&page.lost);
        let row = rows.find(|it| it.name == name).expect("it is there");
        let button = row.does.iter().find(|it| it.label == label);
        let act = button.expect("it can be done").act.clone();
        self.press(&act);
    }

    fn types(&mut self, line: SecretLine, text: &str) {
        let field = FieldId::Secret(self.profile(), line);
        self.app.type_into(&field, text);
    }

    fn save(&mut self) {
        let save = self.sheet().does.act.clone();
        self.press(&save);
    }

    /// Whether the key is anywhere on screen.
    fn shows_the_key(&self) -> bool {
        let lines = self.page().sheet.iter().flat_map(|it| &it.lines);
        let mut lines = lines.filter(|it| !it.hidden);
        lines.any(|it| format!("{it:?}").contains(KEY))
    }
}

#[test]
fn nothing_of_them_shows_where_the_daemon_keeps_none() {
    let desk = desk(|_, _| {});
    assert!(desk.page().loading);
    assert!(!desk.app.screen().pages.secrets_offered);
}

#[test]
fn one_is_saved_with_its_key_sent_once_and_let_go_of() {
    let mut desk = desk(Secrets::in_use);
    assert_eq!(desk.names(), ["Hetzner", "Release key", "Sentry"]);
    let lines: Vec<_> = desk.page().secrets.iter().map(|it| &*it.line).collect();
    assert_eq!(
        lines,
        [
            "api.hetzner.cloud · Read-only",
            "Only for commands · Signs the Android app",
            "sentry.io · The shop’s errors"
        ]
    );
    let add = desk.page().add.act.clone();
    desk.press(&add);
    assert_eq!(desk.sheet().does.act, Offer::Disabled(Why::NotFilledIn));
    desk.types(SecretLine::Name, " Stripe ");
    desk.types(SecretLine::Key, &format!("{KEY}\n"));
    desk.types(SecretLine::Websites, "https://api.stripe.com/v1/charges");
    assert!(!desk.shows_the_key());
    desk.save();
    assert_eq!(desk.page().sheet, None);
    assert_eq!(desk.names(), ["Hetzner", "Release key", "Sentry", "Stripe"]);
    assert_eq!(desk.page().secrets[3].line, "api.stripe.com");
    assert_eq!(desk.mac.of_secrets(|at| at.keys.clone()), [KEY]);
    // Neither the form that is opened next nor the app's state has it.
    desk.does(SecretsAct::Add);
    assert!(!format!("{:?}", desk.page()).contains(KEY));
}

#[test]
fn what_is_wrong_is_said_where_it_was_typed_and_nothing_is_sent() {
    let mut desk = desk(Secrets::in_use);
    desk.does(SecretsAct::Add);
    desk.types(SecretLine::Name, "hetzner");
    desk.types(SecretLine::Key, KEY);
    desk.save();
    let said = desk.sheet().problem.clone().expect("it is taken");
    assert_eq!(said, "You already have a secret called hetzner.");
    desk.types(SecretLine::Name, " 2");
    assert_eq!(desk.sheet().problem, None, "typing takes it back");
    desk.types(SecretLine::Websites, "hetzner");
    desk.save();
    let said = desk.sheet().problem.clone().expect("it is no website");
    assert!(said.starts_with("“hetzner” isn’t"), "{said}");
    assert_eq!(desk.mac.of_secrets(|at| at.keys.len()), 0);

    // What the daemon refuses is said there too, with the form as it was.
    let field = FieldId::Secret(desk.profile(), SecretLine::Websites);
    desk.app.write_over(&field, "api.hetzner.cloud");
    desk.mac
        .secrets(|at| at.refuses = Some("The disk is full".into()));
    desk.save();
    assert_eq!(desk.sheet().problem.as_deref(), Some("The disk is full"));
    desk.save();
    assert_eq!(desk.page().sheet, None);
}

#[test]
fn a_new_key_takes_the_place_of_the_old_one() {
    let mut desk = desk(Secrets::in_use);
    let was = desk.page().secrets[0].secret.clone();
    desk.choose("Hetzner", "Replace…");
    let given: Vec<_> = (desk.sheet().lines.iter())
        .map(|it| it.given.words.text.clone())
        .collect();
    assert_eq!(given, ["", "Hetzner", "Read-only", "api.hetzner.cloud"]);
    desk.types(SecretLine::Key, KEY);
    desk.save();
    assert_eq!(desk.names(), ["Hetzner", "Release key", "Sentry"]);
    assert_ne!(desk.page().secrets[0].secret, was);
    assert_eq!(desk.page().secrets[0].line, "api.hetzner.cloud · Read-only");
}

#[test]
fn one_is_deleted_once_that_is_confirmed_or_why_not_is_said() {
    let mut desk = desk(Secrets::in_use);
    desk.choose("Sentry", "Delete…");
    assert_eq!(desk.sheet().title, "Delete Sentry?");
    let cancel = desk.sheet().put_away.act.clone();
    desk.press(&cancel);
    assert_eq!(desk.names().len(), 3);
    desk.mac
        .secrets(|at| at.refuses = Some("The disk is full".into()));
    for _ in 0..2 {
        desk.choose("Sentry", "Delete…");
        desk.save();
        if let Some(it) = desk.page().trouble.clone() {
            assert_eq!(it.title, "Sentry wasn’t deleted.");
            assert_eq!(it.detail.as_deref(), Some("The disk is full"));
            desk.press(&it.buttons[0].act);
        }
    }
    assert_eq!(desk.names(), ["Hetzner", "Release key"]);
    assert_eq!(desk.page().trouble, None);
}

#[test]
fn leaving_the_settings_lets_go_of_a_key_typed_there() {
    let mut desk = desk(Secrets::in_use);
    desk.does(SecretsAct::Add);
    desk.types(SecretLine::Key, KEY);
    desk.go(DeskIntent::Window(WindowAct::CloseSettings));
    desk.go(DeskIntent::OpenPage(Page::Settings));
    assert_eq!(desk.page().sheet, None);
}

#[test]
fn one_nothing_can_open_is_set_apart_and_none_is_added() {
    let mut desk = desk(|at, _| at.of(vec![secret("Hetzner", "", &[], VAULT)], &[]));
    let page = desk.page();
    assert!(page.secrets.is_empty() && page.opens.is_empty());
    assert_eq!(page.lost[0].name, "Hetzner");
    let labels: Vec<_> = page.lost[0].does.iter().map(|it| &*it.label).collect();
    assert_eq!(labels, ["Delete…"], "its key can't be replaced");
    assert_eq!(page.add.act, Offer::Disabled(Why::NoVault));
    assert!(page.cannot_add.is_some());
    desk.choose("Hetzner", "Delete…");
    desk.save();
    assert!(desk.page().lost.is_empty());
}

/// Each goes once its key is another or it is deleted, and the device with the
/// last of them.
#[test]
fn what_a_removed_device_could_open_is_said_until_it_is_replaced() {
    let mut desk = desk(Secrets::after_removing);
    let removed = |desk: &Desk| desk.page().removed.clone();
    let said = removed(&desk);
    assert_eq!(
        said[..2],
        [
            "You removed Old iPhone, which could open Hetzner, Release key and Sentry.",
            "You removed laptop, which could open Sentry.",
        ]
    );
    assert!(said[2].contains("may have one of them"), "{said:?}");
    desk.choose("Sentry", "Replace…");
    desk.types(SecretLine::Key, KEY);
    desk.save();
    let said = removed(&desk);
    assert_eq!(
        said[0],
        "You removed Old iPhone, which could open Hetzner and Release key."
    );
    assert!(said[1].contains("may have it"), "{said:?}");
    for name in ["Hetzner", "Release key"] {
        desk.choose(name, "Delete…");
        desk.save();
    }
    assert_eq!(removed(&desk), [""; 0]);
}

#[test]
fn unpairing_the_only_device_that_opens_them_says_so() {
    let mut desk = desk(Secrets::in_use);
    let phone = desk.page().opens.iter().find(|it| it.name == "iPhone");
    let phone = phone.expect("it opens them").device.clone();
    let asks = |desk: &mut Desk| {
        desk.go(DeskIntent::OpenPage(Page::Devices));
        let unpair = DevicesAct::Unpair(phone.clone());
        desk.go(Act::Devices(desk.profile(), unpair));
        let list = desk.app.screen().pages.devices.clone().expect("the list");
        let question = list.unpair.expect("it asks first");
        desk.press(&question.cancel);
        question.secrets
    };
    assert_eq!(asks(&mut desk), None, "the Mac opens them too");
    desk.mac.secrets(|at| {
        let is_it = |it: &SecretDevice| it.host_id == phone.0;
        at.said.devices.retain(is_it);
    });
    desk.w.settle();
    let said = asks(&mut desk);
    assert_eq!(
        said.as_deref(),
        Some("Only iPhone can open your 3 secrets.")
    );
}

#[test]
fn a_device_unpaired_says_which_secrets_it_could_open() {
    let mut desk = desk(Secrets::in_use);
    let old = desk.w.machine("old-laptop");
    desk.w.pair(desk.mac, old);
    let held = secret("Hetzner", "", &[], VAULT);
    let named = |held: &wire::SavedSecret| {
        let id = held.id.iter().map(|byte| format!("{byte:02x}"));
        format!("secret/{}", id.collect::<String>())
    };
    let gone = secret("Deleted since", "", &[], VAULT);
    desk.mac
        .sandboxes(|at| at.to_replace = vec![named(&held), named(&gone)]);
    desk.w.settle();
    desk.go(DeskIntent::OpenPage(Page::Devices));
    let id = ByteKey(old.host_id());
    desk.go(Act::Devices(desk.profile(), DevicesAct::Unpair(id)));
    let list = desk.app.screen().pages.devices.clone().expect("the list");
    desk.press(&list.unpair.expect("it asks first").unpair);
    let list = desk.app.screen().pages.devices.clone().expect("the list");
    let things = list.replace.expect("it says what is to replace").things;
    assert_eq!(things.len(), 1, "{things:?}");
    assert_eq!(things[0].name, "Hetzner");
    let said = format!("{:?}", things[0]);
    assert!(
        said.contains("make a new key at api.hetzner.cloud"),
        "{said}"
    );
}
