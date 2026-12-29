//! The keys and passwords agents may ask for: what is saved, where the key
//! goes, and what is said once no device can open one.

use app_core::devices::DevicesAct;
use app_core::kit::{Effect, HostNews, LetInWent};
use app_core::secrets::{SecretLine, SecretSheet, SecretsAct, SecretsPage};
use app_core::{Act, FieldId, Notice, Offer, Page, Why};
use app_desk::{DeskConfig, DeskCore, DeskIntent};
use app_test::TestApp;
use app_world::{Machine, Secrets, VAULT, World, secret};
use wire::{ByteKey, SecretDevice};

const KEY: &str = "planted-key-7f3a";

struct Desk {
    w: World,
    mac: Machine,
    app: TestApp<DeskCore>,
}

/// The page about secrets on a Mac whose person has an iPhone too, in an app that keeps
/// no vault.
fn desk(change: impl FnOnce(&mut Secrets, &[SecretDevice])) -> Desk {
    desk_with(DeskConfig::default(), change)
}

/// The same, in one that does.
fn guarding(change: impl FnOnce(&mut Secrets, &[SecretDevice])) -> Desk {
    desk_with(guards(), change)
}

fn guards() -> DeskConfig {
    DeskConfig {
        guards_secrets: true,
        ..DeskConfig::default()
    }
}

fn desk_with(config: DeskConfig, change: impl FnOnce(&mut Secrets, &[SecretDevice])) -> Desk {
    let mut w = World::new(1);
    let (mac, phone) = (w.machine("mac"), w.phone("iPhone"));
    w.pair(mac, phone);
    mac.secrets(|at| change(at, &[mac.as_opener(), phone.as_opener()]));
    let app = w.attach_with::<DeskCore>(mac, config);
    let mut desk = Desk { w, mac, app };
    desk.w.settle();
    desk.go(DeskIntent::OpenPage(Page::Secrets));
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
        page.expect("their page is open")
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

    /// What is asked wherever the person is.
    fn asks(&self) -> Option<Notice> {
        let pages = &self.app.screen().pages;
        pages.notices.first().cloned()
    }

    /// Presses one of the buttons of what is asked.
    fn answers(&mut self, label: &str) {
        let asks = self.asks().expect("something is asked");
        let button = asks.buttons.iter().find(|it| it.label == label);
        let act = button.expect("it can be answered so").act.clone();
        self.press(&act);
    }

    /// The device being let in, and what the person is asked to allow.
    fn lets_in(&mut self) -> Option<(Vec<u8>, String)> {
        let effects = self.app.effects().into_iter();
        let mut lets_in = effects.filter_map(|effect| match effect {
            Effect::LetIn { to, why, .. } => Some((to, why)),
            _ => None,
        });
        lets_in.next()
    }

    fn went(&mut self, to: Vec<u8>, went: LetInWent) {
        let profile = self.mac.profile();
        self.app.host(HostNews::LetIn { profile, to, went });
        self.w.settle();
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
    let way = &desk.app.screen().frame.menu.secrets;
    assert_eq!(*way, app_core::kit::Offer::Hidden);
    assert!(!desk.app.screen().pages.secrets_offered);
}

#[test]
fn one_is_saved_with_its_key_sent_once_and_let_go_of() {
    let mut desk = desk(Secrets::in_use);
    assert_eq!(desk.names(), ["Hetzner", "Release key", "Sentry"]);
    let lines: Vec<_> = desk.page().secrets.iter().map(|it| it.said()).collect();
    assert_eq!(
        lines,
        [
            "Read-only · api.hetzner.cloud",
            "Signs the Android app · used by commands",
            "The shop’s errors · sentry.io"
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
    assert_eq!(desk.page().secrets[3].said(), "api.stripe.com");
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
    desk.choose("Hetzner", "Change…");
    let given: Vec<_> = (desk.sheet().lines.iter())
        .map(|it| it.given.words.text.clone())
        .collect();
    assert_eq!(given, ["", "Hetzner", "Read-only", "api.hetzner.cloud"]);
    desk.types(SecretLine::Key, KEY);
    desk.save();
    assert_eq!(desk.names(), ["Hetzner", "Release key", "Sentry"]);
    assert_ne!(desk.page().secrets[0].secret, was);
    assert_eq!(
        desk.page().secrets[0].said(),
        "Read-only · api.hetzner.cloud"
    );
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
fn leaving_the_page_lets_go_of_a_key_typed_there() {
    let mut desk = desk(Secrets::in_use);
    desk.does(SecretsAct::Add);
    desk.types(SecretLine::Key, KEY);
    desk.go(DeskIntent::OpenPage(Page::Usage));
    desk.go(DeskIntent::OpenPage(Page::Secrets));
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
    desk.choose("Sentry", "Change…");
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
fn the_first_secret_makes_a_vault_and_then_the_other_device_is_asked_about() {
    let mut desk = guarding(Secrets::none_opens);
    assert_eq!(desk.asks(), None, "there is nothing for it to open");
    let guarded = |effect: &Effect| matches!(effect, Effect::GuardSecrets { .. });
    let effects = desk.app.effects();
    assert_eq!(effects.iter().filter(|it| guarded(it)).count(), 1);
    desk.does(SecretsAct::Add);
    desk.types(SecretLine::Name, "Stripe");
    desk.types(SecretLine::Key, KEY);
    desk.save();
    assert_eq!(desk.names(), ["Stripe"]);
    let asks = desk.asks().expect("it is asked about");
    assert_eq!(asks.title, "Let iPhone use your secrets?");
    desk.answers("Allow with Touch ID");
    let (to, why) = desk.lets_in().expect("the driver is to let it in");
    assert_eq!(why, "let iPhone use your secrets");
    let asks = desk.asks().expect("until it is in");
    let working = |it: &app_core::Button| it.act == Offer::Disabled(Why::Working);
    assert!(asks.buttons.iter().all(working));

    // Saying no to the device's own question leaves this one as it was.
    desk.went(to.clone(), LetInWent::SaidNo);
    desk.answers("Allow with Touch ID");
    assert!(desk.lets_in().is_some());
    desk.mac.secrets(|at| {
        for device in &mut at.said.devices {
            device.opens_vaults = vec![VAULT.to_vec()];
        }
    });
    desk.went(to, LetInWent::Done);
    assert_eq!(desk.asks(), None);
    let opens = desk.page().opens.iter();
    assert!(opens.clone().all(|it| it.let_in.is_none()));
    assert_eq!(opens.count(), 2);
}

#[test]
fn not_now_is_kept_and_the_page_still_lets_it_in() {
    let mut desk = guarding(Secrets::one_opens);
    desk.answers("Not Now");
    assert_eq!(desk.asks(), None);
    desk.app = desk.w.relaunch_with(desk.app, guards());
    desk.w.settle();
    assert_eq!(desk.asks(), None, "it is not asked again");
    desk.go(DeskIntent::OpenPage(Page::Secrets));
    let opens = |desk: &Desk| desk.page().opens.last().cloned().expect("the iPhone");
    let row = opens(&desk);
    assert_eq!(row.line, "Can’t open them yet");
    let lets_in = row.let_in.expect("it may be let in");
    desk.app.effects();
    desk.press(&lets_in.act);
    assert_eq!(desk.sheet().title, "Let iPhone use your secrets?");
    assert_eq!(desk.lets_in(), None, "not before the person says so");
    desk.save();
    let (to, _) = desk.lets_in().expect("the driver is to let it in");
    assert_eq!(opens(&desk).line, "Letting it in…");

    // On the page it is said there, and nowhere else.
    desk.went(to, LetInWent::Failed("it left".to_owned()));
    let trouble = desk.page().trouble.clone().expect("it says why not");
    assert_eq!(trouble.title, "iPhone wasn’t let in.");
    assert_eq!(desk.asks(), None);
    desk.press(&trouble.buttons[0].act);
    assert_eq!(desk.page().trouble, None);

    desk.mac
        .secrets(|at| at.said.devices[1].can_be_let_in = false);
    desk.w.settle();
    let away = opens(&desk);
    assert!(away.let_in.is_none() && away.line.contains("Open amux there"));
}

#[test]
fn a_device_that_opens_none_or_guards_none_lets_nobody_in() {
    let desk = desk(Secrets::one_opens);
    assert_eq!(desk.asks(), None, "this app keeps no vault");
    assert_eq!(desk.page().opens.len(), 1);
    let desk = guarding(|at, all| at.one_opens(&[all[1].clone(), all[0].clone()]));
    assert_eq!(desk.asks(), None, "the iPhone is to be asked, not the Mac");
}

/// The page says which devices can allow a request, the one in hand first.
#[test]
fn the_page_says_who_can_open_them() {
    let desk = guarding(Secrets::one_opens);
    let opens = desk.page().opens.iter();
    let opens: Vec<_> = opens.map(|it| (&*it.name, &*it.line, it.can)).collect();
    assert_eq!(
        opens,
        [
            ("This Mac", "Touch ID or your password", true),
            ("iPhone", "Can’t open them yet", false),
        ]
    );
}

/// Clients show the first notice. One that stays until somebody mends it would
/// hide a question for good.
#[test]
fn a_question_comes_before_what_stays_as_it_is() {
    let mut desk = guarding(Secrets::one_opens);
    let atlas = desk.w.machine("atlas");
    desk.w.pair(desk.mac, atlas);
    desk.mac.sandboxes(|at| {
        at.on = true;
        at.said.sign_ins = vec![wire::ProgramSignInStatus {
            program: "codex".to_owned(),
            works: false,
            ..Default::default()
        }];
    });
    desk.w.nobody_said_whose(desk.mac, atlas);
    desk.app = desk.w.relaunch_with(desk.app, guards());
    desk.w.settle();
    let titles = |desk: &Desk| -> Vec<String> {
        let notices = desk.app.screen().pages.notices.iter();
        notices.map(|it| it.title.clone()).collect()
    };
    let signed_out = "Sandboxes are signed out of Codex.";
    assert_eq!(
        titles(&desk),
        [
            "Let iPhone use your secrets?",
            "Is atlas yours?",
            signed_out
        ]
    );
    let notices = desk.app.screen().pages.notices.iter();
    let asks: Vec<bool> = notices.map(|it| it.asks).collect();
    assert_eq!(asks, [true, true, false], "a question is no trouble");
    // Secrets are enough to ask whose a computer is: a command typed there is
    // offered them by name once it is the person's.
    desk.mac.sandboxes(|at| at.said.sign_ins.clear());
    desk.w.settle();
    assert_eq!(titles(&desk)[1..], ["Is atlas yours?"]);
    desk.mac.secrets(|at| at.said.secrets.clear());
    desk.w.settle();
    assert_eq!(titles(&desk), [""; 0], "there is nothing to share with it");
}

/// The websites say where the key may go, so they are locked with it, and only
/// a device that opens it can change them and go on with the key there is.
#[test]
fn a_description_is_changed_without_the_key_on_any_device() {
    for (guards, mut desk) in [
        (true, guarding(Secrets::in_use)),
        (false, desk(Secrets::in_use)),
    ] {
        desk.choose("Hetzner", "Change…");
        assert_eq!(desk.sheet().title, "Change Hetzner");
        assert_eq!(desk.sheet().does.act, Offer::Disabled(Why::NotFilledIn));
        desk.types(SecretLine::Description, ", for the shop");
        desk.save();
        assert_eq!(desk.page().sheet, None);
        let line = desk.page().secrets[0].said();
        assert_eq!(line, "Read-only, for the shop · api.hetzner.cloud");
        let keys = desk.mac.of_secrets(|at| at.keys.len());
        assert_eq!(keys, 0, "it kept its key");

        desk.choose("Hetzner", "Change…");
        desk.types(SecretLine::Websites, " hetzner.com");
        let can = desk.sheet().does.act.ready().is_some();
        assert_eq!(can, guards, "{:?}", desk.sheet());
    }
}

/// Another device may delete one while its form is up here.
#[test]
fn saving_one_that_was_deleted_meanwhile_says_so_and_takes_its_key() {
    for (line, typed) in [
        (SecretLine::Description, ", for the shop"),
        (SecretLine::Name, " 2"),
    ] {
        let mut desk = guarding(Secrets::in_use);
        desk.choose("Hetzner", "Change…");
        desk.types(line, typed);
        let id = desk.page().secrets[0].secret.0.clone();
        desk.mac
            .secrets(|at| at.said.secrets.retain(|one| one.id != id));
        desk.w.settle();
        assert_eq!(desk.names(), ["Release key", "Sentry"]);
        desk.save();
        let said = desk.sheet().problem.as_deref();
        let deleted = "Hetzner was deleted meanwhile. Paste its key to save it again.";
        assert_eq!(said, Some(deleted));
        desk.types(SecretLine::Key, KEY);
        desk.save();
        assert_eq!(desk.page().sheet, None);
        assert_eq!(desk.names().len(), 3);
    }
}

#[test]
fn unpairing_says_nothing_of_secrets_which_their_page_does() {
    let mut desk = desk(Secrets::in_use);
    let old = desk.w.machine("old-laptop");
    desk.w.pair(desk.mac, old);
    let held = secret("Hetzner", "", &[], VAULT);
    let named = wire::to_replace::What::SecretId(held.id);
    desk.mac.sandboxes(|at| at.to_replace = vec![named]);
    desk.w.settle();
    desk.go(DeskIntent::OpenPage(Page::Devices));
    let id = ByteKey(old.host_id());
    desk.go(Act::Devices(desk.profile(), DevicesAct::Unpair(id)));
    let list = desk.app.screen().pages.devices.clone().expect("the list");
    desk.press(&list.unpair.expect("it asks first").unpair);
    let list = desk.app.screen().pages.devices.clone().expect("the list");
    assert!(list.replace.is_none(), "{:?}", list.replace);
}
