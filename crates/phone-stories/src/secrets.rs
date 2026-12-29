//! The keys and passwords agents may ask for, on their page.

use app_core::secrets::{SecretLine, SecretsAct};
use app_core::{Act, FieldId};
use app_phone::{PhoneConfig, PhoneIntent, PhonePage};
use app_world::{Secrets, World};
use wire::SecretDevice;

use crate::pocket::{ADA, MAC, PHONE, Pocket, Scene, Screens};

pub const SCENES: &[Scene] = &[
    there,
    none_yet,
    no_device_opens,
    after_removing_two,
    another_may_be_let_in,
    a_linux_computer,
];

/// Their page, on a phone whose person has a Mac too.
fn kept(change: impl FnOnce(&mut Secrets, &[SecretDevice])) -> Pocket {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    phone.sign_in(ADA);
    w.pair(phone, mac);
    phone.secrets(|at| change(at, &[phone.as_opener(), mac.as_opener()]));
    let config = PhoneConfig {
        guards_secrets: true,
        ..PhoneConfig::android()
    };
    let mut p = Pocket::at(w, phone, config);
    p.go(PhoneIntent::Open(PhonePage::Secrets));
    p
}

/// Nobody has said yet whose the Linux computer beside the phone is.
fn a_linux_computer(screens: &Screens) {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let atlas = w.machine("atlas");
    phone.sign_in(ADA);
    w.pair(phone, atlas);
    phone.secrets(|at| at.in_use(&[phone.as_opener()]));
    phone.sandboxes(|at| {
        at.on = true;
        at.said.ask_about_host_ids = vec![atlas.host_id()];
    });
    let config = PhoneConfig {
        guards_secrets: true,
        ..PhoneConfig::android()
    };
    Pocket::at(w, phone, config).write(screens, "secrets.is-it-yours");
}

fn does(p: &mut Pocket, act: SecretsAct) {
    p.go(Act::Secrets(p.profile(), act));
}

fn types(p: &mut Pocket, line: SecretLine, text: &str) {
    let field = FieldId::Secret(p.profile(), line);
    p.app.type_into(&field, text);
}

fn there(screens: &Screens) {
    let mut p = kept(Secrets::in_use);
    p.write(screens, "secrets.page");
    does(&mut p, SecretsAct::Add);
    types(&mut p, SecretLine::Name, "Stripe");
    types(&mut p, SecretLine::Key, "sk_test_not_a_key");
    types(&mut p, SecretLine::Description, "Test mode");
    types(&mut p, SecretLine::Websites, "stripe");
    p.write(screens, "secrets.add");
    does(&mut p, SecretsAct::Save);
    p.write(screens, "secrets.add-refused");
    let page = p.app.screen().pages.secrets.as_ref();
    let first = page.expect("the page is open").secrets[0].secret.clone();
    does(&mut p, SecretsAct::Replace(first.clone()));
    p.write(screens, "secrets.replace");
    does(&mut p, SecretsAct::Delete(first));
    p.write(screens, "secrets.delete");
}

fn none_yet(screens: &Screens) {
    let mut p = kept(|at, opens| at.of(Vec::new(), opens));
    p.write(screens, "secrets.none");
}

fn no_device_opens(screens: &Screens) {
    kept(Secrets::stranded).write(screens, "secrets.stranded");
}

fn after_removing_two(screens: &Screens) {
    kept(Secrets::after_removing).write(screens, "secrets.removed");
}

fn another_may_be_let_in(screens: &Screens) {
    let mut p = kept(Secrets::one_opens);
    p.write(screens, "secrets.let-in");
    let page = p.app.screen().pages.secrets.as_ref();
    let mac = page.expect("the page is open").opens.last();
    let mac = mac.expect("the Mac is there").device.clone();
    does(&mut p, SecretsAct::AskToLetIn(mac));
    p.write(screens, "secrets.let-in-asks");
}
