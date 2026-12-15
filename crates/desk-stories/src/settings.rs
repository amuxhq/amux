//! The settings window: the Mac's own settings, and the account its
//! profile is signed in to.

use app_core::settings::{SettingLines, SettingsAct};
use app_core::{Act, Offer, Page, Why};
use app_desk::DeskIntent;
use app_world::{World, experiments};
use wire::{ExperimentList, UpdateSettingsRequest};

use crate::desk::Screens;
use crate::fleet::{MAC, Window, repositories};

/// The Mac's settings open in their window: usage counts sent, two
/// repositories kept, and workspaces on; its profile signed in as `email`.
fn settings(email: Option<&str>, nightly: bool) -> Window {
    let mut w = World::new(1);
    let mac = w.machine_running(MAC, &[&experiments::WORKSPACES]);
    if let Some(email) = email {
        mac.sign_in(email);
    }
    mac.change_settings(&UpdateSettingsRequest {
        telemetry: Some(true),
        auto_reports: nightly.then_some(true),
        nightly: nightly.then_some(true),
        experiments: Some(ExperimentList {
            names: vec!["workspaces".to_owned()],
        }),
        ..Default::default()
    });
    let folders = ["src/amux", "src/website"];
    repositories(mac, &folders);
    let mut window = Window::at(w, mac);
    let home = mac.home();
    let kept = folders.map(|folder| home.join(folder).to_string_lossy().into_owned());
    window.go(Act::Settings(SettingsAct::AddFolders(kept.to_vec())));
    window.go(DeskIntent::OpenPage(Page::Settings));
    assert!(window.app.screen().frame.windows.settings);
    assert_eq!(lines(&window).repositories.len(), 2);
    window
}

fn lines(window: &Window) -> &SettingLines {
    let page = window.app.screen().pages.settings.as_ref();
    let page = page.expect("the settings are open");
    page.settings.as_ref().expect("they were read")
}

pub fn write(screens: &Screens) {
    let mut window = settings(Some("ada@example.com"), false);
    let account = window.app.screen().pages.account.as_ref();
    assert_eq!(
        account.expect("there is a profile").account.email,
        "ada@example.com"
    );
    window.write(screens, "settings.machine");

    let mut experiments = lines(&window).experiments.iter();
    let suspension = experiments.find(|one| one.name == "suspension");
    let flip = suspension
        .expect("suspension is offered")
        .switch
        .flip
        .clone();
    window.press(&flip);
    let mut experiments = lines(&window).experiments.iter();
    let suspension = experiments.find(|one| one.name == "suspension");
    let suspension = suspension.expect("suspension is offered");
    assert!(suspension.switch.on && suspension.applying);
    window.write(screens, "settings.experiment-applying");

    let window = settings(None, false);
    let account = window.app.screen().pages.account.as_ref();
    assert!(
        account
            .expect("there is a profile")
            .account
            .email
            .is_empty()
    );
    window.write(screens, "settings.machine-signed-out");

    let window = settings(Some("ada@example.com"), true);
    let now = lines(&window);
    assert!(now.nightly.on);
    for needed in [&now.telemetry, &now.auto_reports] {
        assert!(needed.on);
        assert_eq!(needed.flip, Offer::Disabled(Why::NightlyNeedsIt));
    }
    window.write(screens, "settings.nightly");
}
