//! The keys and passwords agents may ask for, in the settings window.

use app_core::secrets::{SecretLine, SecretsAct, SecretsPage};
use app_core::{Act, FieldId, Page};
use app_desk::DeskIntent;
use app_world::{Secrets, World};

use crate::desk::{Scene, Screens};
use crate::fleet::{MAC, Window};

pub const SCENES: &[Scene] = &[there, none_yet, no_device_opens, none_can_be_added];

/// The settings of a Mac whose person has an iPhone too, down at the secrets.
fn kept(change: impl FnOnce(&mut Secrets, &[&[u8]])) -> Window {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    let phone = w.phone("iPhone");
    w.pair(mac, phone);
    mac.sign_in("ada@example.com");
    mac.secrets(|at| change(at, &[&mac.host_id(), &phone.host_id()]));
    let mut window = Window::at(w, mac);
    window.go(DeskIntent::OpenPage(Page::Settings));
    window
}

fn does(window: &mut Window, act: SecretsAct) {
    let profile = window.profile();
    window.go(Act::Secrets(profile, act));
}

fn types(window: &mut Window, line: SecretLine, text: &str) {
    let field = FieldId::Secret(window.profile(), line);
    window.app.type_into(&field, text);
}

fn page(window: &Window) -> &SecretsPage {
    let page = window.app.screen().pages.secrets.as_ref();
    page.expect("the settings are open")
}

fn there(screens: &Screens) {
    let mut window = kept(Secrets::in_use);
    window.show(screens, "secrets.page");
    does(&mut window, SecretsAct::Add);
    types(&mut window, SecretLine::Name, "Stripe");
    types(&mut window, SecretLine::Key, "sk_test_not_a_key");
    types(&mut window, SecretLine::Note, "Test mode");
    types(&mut window, SecretLine::Websites, "stripe");
    window.show(screens, "secrets.add");
    does(&mut window, SecretsAct::Save);
    window.show(screens, "secrets.add-refused");
    let first = page(&window).secrets[0].secret.clone();
    does(&mut window, SecretsAct::Replace(first.clone()));
    window.show(screens, "secrets.replace");
    does(&mut window, SecretsAct::Delete(first));
    window.show(screens, "secrets.delete");
}

fn none_yet(screens: &Screens) {
    let mut window = kept(|at, opens| at.of(Vec::new(), opens));
    window.show(screens, "secrets.none");
}

fn no_device_opens(screens: &Screens) {
    kept(Secrets::stranded).show(screens, "secrets.stranded");
}

/// A PC whose person has no other device yet.
fn none_can_be_added(screens: &Screens) {
    kept(|at, _| at.of(Vec::new(), &[])).show(screens, "secrets.no-vault");
}
