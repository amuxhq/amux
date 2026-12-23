//! The settings window: the Mac's own settings, and the account its
//! profile is signed in to. And a report of a problem.

use app_core::kit::{FileBytes, Input};
use app_core::reports::{FrameSize, Frozen, Picture, ReportStanding, ReportView, ReportsAct};
use app_core::settings::{SettingLines, SettingsAct};
use app_core::{Act, FieldId, Offer, Page, Why};
use app_desk::DeskIntent;
use app_world::World;
use wire::UpdateSettingsRequest;

use crate::desk::{Scene, Screens};
use crate::fleet::{MAC, Window, repositories};

/// The Mac's settings open in their window: usage counts sent and two
/// repositories kept; its profile signed in as `email`.
fn settings(email: Option<&str>, nightly: bool) -> Window {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    if let Some(email) = email {
        mac.sign_in(email);
    }
    mac.change_settings(&UpdateSettingsRequest {
        telemetry: Some(true),
        auto_reports: nightly.then_some(true),
        nightly: nightly.then_some(true),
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

pub const SCENES: &[Scene] = &[write, report];

fn write(screens: &Screens) {
    let mut window = settings(Some("ada@example.com"), false);
    let account = window.app.screen().pages.account.as_ref();
    assert_eq!(
        account.expect("there is a profile").account.email,
        "ada@example.com"
    );
    window.write(screens, "settings.machine");

    let mut window = settings(None, false);
    let account = window.app.screen().pages.account.as_ref();
    assert!(
        account
            .expect("there is a profile")
            .account
            .email
            .is_empty()
    );
    window.write(screens, "settings.machine-signed-out");

    let mut window = settings(Some("ada@example.com"), true);
    let now = lines(&window);
    assert!(now.nightly.on);
    for needed in [&now.telemetry, &now.auto_reports] {
        assert!(needed.on);
        assert_eq!(needed.flip, Offer::Disabled(Why::NightlyNeedsIt));
    }
    window.write(screens, "settings.nightly");
}

fn report(screens: &Screens) {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    mac.sign_in("ada@example.com");
    let mut window = Window::at(w, mac);
    let frozen = Frozen {
        size: FrameSize::Points {
            width: 1280.0,
            height: 820.0,
            scale: 2,
        },
        pictures: vec![Picture {
            name: "frame.png".to_owned(),
            source: 1,
        }],
        detail: None,
        build: "0.11.0".to_owned(),
        git_sha: String::new(),
    };
    window.go(Act::Reports(ReportsAct::Begin(frozen)));
    window.write(screens, "report.ready");

    let note = "The list jumped as I scrolled it.";
    window.app.write_over(&FieldId::ReportNote, note);
    window.go(Act::Reports(ReportsAct::Send));
    let read = Ok(FileBytes::of(b"a picture".to_vec()));
    window.app.step(Input::FileRead { source: 1, read });
    window.w.settle();
    let Some(ReportView::Open(open)) = &window.app.screen().pages.report else {
        panic!("the report is open");
    };
    assert!(matches!(open.standing, ReportStanding::Sent { .. }));
    window.write(screens, "report.sent");
}
