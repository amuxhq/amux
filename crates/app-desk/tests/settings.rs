//! A device's own settings, which every app on it shares.

use app_core::accounts::AccountsAct;
use app_core::kit::{HostNews, KeysTarget, Kind};
use app_core::settings::{Setting, SettingLines, SettingsAct, SettingsPage, Switch};
use app_core::{Act, FieldId, NotTaken, Offer, Page, Why};
use app_desk::{DeskCore, DeskIntent, WindowAct};
use app_test::TestApp;
use app_world::{Machine, World};
use wire::{ByteKey, UpdateSettingsRequest};

/// How often an open page looks again, and a little more.
const A_LOOK: i64 = 1_100;

struct Person {
    w: World,
    laptop: Machine,
    app: TestApp<DeskCore>,
}

/// A person with the settings of their laptop open.
fn at_the_settings() -> Person {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    let mut app = w.attach::<DeskCore>(laptop);
    let front = AccountsAct::Switch(ByteKey(laptop.profile()));
    app.press_stale(Act::Accounts(front));
    app.press_stale(DeskIntent::OpenPage(Page::Settings));
    w.settle();
    Person { w, laptop, app }
}

impl Person {
    fn page(&self) -> &SettingsPage {
        self.app
            .screen()
            .pages
            .settings
            .as_ref()
            .expect("it is open")
    }

    fn lines(&self) -> &SettingLines {
        self.page().settings.as_ref().expect("they were read")
    }

    fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    fn act(&mut self, act: SettingsAct) {
        self.app.press_stale(Act::Settings(act));
        self.w.settle();
    }

    fn close(&mut self) {
        self.app
            .press_stale(DeskIntent::Window(WindowAct::CloseSettings));
        self.w.settle();
    }

    fn name_it(&mut self, name: &str) {
        self.app.write_over(&FieldId::DeviceName, name);
        self.w.settle();
    }

    fn name(&self) -> String {
        self.app.written(&FieldId::DeviceName).text
    }

    /// What did not take, and why not.
    fn problem(&self) -> Option<(Setting, NotTaken)> {
        let problem = self.page().problem.clone()?;
        Some((problem.setting, problem.why))
    }

    fn repositories(&self) -> Vec<&str> {
        let all = self.lines().repositories.iter();
        all.map(|one| one.path.as_str()).collect()
    }
}

/// Somebody changes this in another app on the same device.
fn elsewhere(change: impl FnOnce(&mut UpdateSettingsRequest)) -> UpdateSettingsRequest {
    let mut request = UpdateSettingsRequest::default();
    change(&mut request);
    request
}

// --- changing one -------------------------------------------------------

#[test]
fn a_switch_shows_at_once_and_is_then_in_force() {
    let mut p = at_the_settings();
    assert!(!p.lines().auto_reports.on);
    let held = p.w.hold_request(&p.app, Kind::UpdateSettings, p.laptop);
    let flip = p.lines().auto_reports.flip.clone();
    p.press(&flip);
    assert!(p.lines().auto_reports.on);
    assert!(!p.laptop.settings().auto_reports);
    p.w.release(held);
    p.w.settle();
    assert!(p.lines().auto_reports.on);
    assert!(p.laptop.settings().auto_reports);
}

#[test]
fn a_refused_change_goes_back_to_what_is_in_force_and_says_why() {
    let mut p = at_the_settings();
    // Nightly builds come on elsewhere, and need the counts.
    let flip = p.lines().telemetry.flip.clone();
    let held = p.w.hold_request(&p.app, Kind::UpdateSettings, p.laptop);
    p.press(&flip);
    assert!(!p.lines().telemetry.on);
    p.laptop.change_settings(&elsewhere(|change| {
        change.auto_reports = Some(true);
        change.nightly = Some(true);
    }));
    p.w.release(held);
    p.w.settle();
    assert!(p.lines().telemetry.on);
    let (setting, why) = p.problem().expect("it did not take");
    assert_eq!(setting, Setting::Switch(Switch::Telemetry));
    assert!(matches!(why, NotTaken::Said(_)), "{why:?}");

    let put_away = p.page().problem.clone().expect("it is said").put_away;
    p.press(&put_away);
    assert_eq!(p.problem(), None);
}

#[test]
fn a_refused_name_gives_way_to_the_one_in_force() {
    let mut p = at_the_settings();
    p.name_it("a name\nover two lines");
    p.act(SettingsAct::TakeName);
    assert_eq!(p.name(), "laptop");
    let (setting, _) = p.problem().expect("it did not take");
    assert_eq!(setting, Setting::Name);
}

#[test]
fn a_change_whose_answer_is_lost_is_looked_up_before_anything_is_said() {
    let mut p = at_the_settings();
    let flip = p.lines().auto_reports.flip.clone();
    let held = p.w.hold_reply(&p.app, Kind::UpdateSettings, p.laptop);
    p.press(&flip);
    p.w.until_held(&held);
    p.w.lose(held);
    p.w.settle();
    assert!(p.lines().auto_reports.on);
    assert_eq!(p.problem(), None);
}

#[test]
fn a_change_that_was_lost_on_the_way_is_said_to_be() {
    let mut p = at_the_settings();
    let flip = p.lines().auto_reports.flip.clone();
    let held = p.w.hold_request(&p.app, Kind::UpdateSettings, p.laptop);
    p.press(&flip);
    p.w.lose(held);
    p.w.settle();
    assert!(!p.lines().auto_reports.on);
    let lost = (Setting::Switch(Switch::AutoReports), NotTaken::Lost);
    assert_eq!(p.problem(), Some(lost));
}

#[test]
fn the_latest_of_two_quick_presses_is_the_one_in_force() {
    let mut p = at_the_settings();
    let held = p.w.hold_request(&p.app, Kind::UpdateSettings, p.laptop);
    for _ in 0..2 {
        let flip = p.lines().auto_reports.flip.clone();
        p.press(&flip);
    }
    assert!(!p.lines().auto_reports.on);
    p.w.release(held);
    p.w.settle();
    assert!(!p.lines().auto_reports.on);
    assert!(!p.laptop.settings().auto_reports);
}

#[test]
fn a_press_on_its_way_sets_what_it_showed_and_never_turns_it_back() {
    let mut p = at_the_settings();
    let Offer::Ready(on) = p.lines().auto_reports.flip.clone() else {
        panic!("it can be turned on");
    };
    p.laptop
        .change_settings(&elsewhere(|change| change.auto_reports = Some(true)));
    p.w.advance(A_LOOK);
    p.app.press_stale(on);
    p.w.settle();
    assert!(p.laptop.settings().auto_reports);
}

#[test]
fn changing_one_setting_leaves_another_as_it_was_changed_elsewhere() {
    let mut p = at_the_settings();
    p.laptop
        .change_settings(&elsewhere(|change| change.keep_awake = Some(false)));
    let flip = p.lines().auto_reports.flip.clone();
    p.press(&flip);
    let now = p.laptop.settings();
    assert!(now.auto_reports && !now.keep_awake);
}

#[test]
fn open_settings_follow_what_is_changed_elsewhere() {
    let mut p = at_the_settings();
    p.laptop.change_settings(&elsewhere(|change| {
        change.auto_reports = Some(true);
        change.host_name = Some("study".to_owned());
    }));
    p.w.advance(A_LOOK);
    assert!(p.lines().auto_reports.on);
    assert_eq!(p.name(), "study");
}

#[test]
fn opening_settings_shows_what_is_in_force_now() {
    let mut p = at_the_settings();
    p.close();
    p.laptop
        .change_settings(&elsewhere(|change| change.auto_reports = Some(true)));
    p.w.advance(60_000);
    assert!(p.app.screen().pages.settings.is_none());
    p.app.press_stale(DeskIntent::OpenPage(Page::Settings));
    p.w.settle();
    assert!(p.lines().auto_reports.on);
}

#[test]
fn settings_say_when_amux_does_not_answer() {
    let mut p = at_the_settings();
    let held = p.w.hold_request(&p.app, Kind::GetSettings, p.laptop);
    p.w.advance(A_LOOK);
    p.w.lose(held);
    p.w.settle();
    assert!(p.page().unread);
    p.w.advance(A_LOOK);
    assert!(!p.page().unread);
}

#[test]
fn starting_at_login_is_offered_only_where_the_system_starts_amux() {
    let p = at_the_settings();
    assert_eq!(p.lines().start_at_login, None);
}

// --- the device's name --------------------------------------------------

#[test]
fn a_name_typed_is_taken_as_the_person_goes_elsewhere() {
    let mut p = at_the_settings();
    p.name_it("  study  ");
    assert_eq!(p.laptop.settings().host_name, "laptop");
    p.close();
    assert_eq!(p.laptop.settings().host_name, "study");
}

#[test]
fn a_name_typed_is_taken_as_the_keyboard_goes_elsewhere() {
    let mut p = at_the_settings();
    let keys = |at| HostNews::Keys { at, asked: None };
    let field = KeysTarget::Field(FieldId::DeviceName);
    p.app.host(keys(Some(field)));
    p.name_it("study");
    p.w.settle();
    assert_eq!(p.laptop.settings().host_name, "laptop");
    p.app.host(keys(None));
    p.w.settle();
    assert_eq!(p.laptop.settings().host_name, "study");
}

#[test]
fn leaving_a_name_keeps_the_old_one() {
    let mut p = at_the_settings();
    let leaves = |p: &Person| p.lines().leave_name.clone();
    assert_eq!(leaves(&p), Offer::Hidden, "there is nothing to leave");
    p.name_it("study");
    assert!(leaves(&p).ready().is_some());
    p.act(SettingsAct::LeaveName);
    assert_eq!(leaves(&p), Offer::Hidden);
    assert_eq!(p.name(), "laptop");
    p.close();
    assert_eq!(p.laptop.settings().host_name, "laptop");
}

#[test]
fn a_name_cleared_goes_back_to_the_devices_own() {
    let mut p = at_the_settings();
    p.name_it("study");
    p.act(SettingsAct::TakeName);
    assert_eq!(p.laptop.settings().host_name, "study");
    p.name_it("");
    p.act(SettingsAct::TakeName);
    assert_eq!(p.laptop.settings().host_name, "laptop");
    assert_eq!(p.name(), "laptop");
}

#[test]
fn a_name_being_typed_is_not_replaced_by_one_given_elsewhere() {
    let mut p = at_the_settings();
    p.name_it("stu");
    p.laptop.change_settings(&elsewhere(|change| {
        change.host_name = Some("kitchen".to_owned());
    }));
    p.w.advance(A_LOOK);
    assert_eq!(p.name(), "stu");
}

// --- repositories -------------------------------------------------------

#[test]
fn a_repository_however_it_is_written_is_listed_once() {
    let mut p = at_the_settings();
    p.laptop.repo("amux");
    let path = p.laptop.home().join("amux");
    let path = path.to_str().expect("a plain path").to_owned();
    for written in ["~/amux", path.as_str()] {
        p.app.write_over(&FieldId::NewRepository, written);
        let add = p.lines().add_repository.clone();
        p.press(&add);
    }
    assert_eq!(p.repositories(), [path.as_str()]);
    assert_eq!(p.problem(), None);
    assert_eq!(p.app.written(&FieldId::NewRepository).text, "");
}

#[test]
fn a_repository_that_is_not_taken_stays_written() {
    let mut p = at_the_settings();
    p.app.write_over(&FieldId::NewRepository, "~/amux");
    let held = p.w.hold_request(&p.app, Kind::PinFolder, p.laptop);
    let add = p.lines().add_repository.clone();
    p.press(&add);
    assert_eq!(p.lines().adding, ["~/amux"]);
    p.w.lose(held);
    p.w.settle();
    assert_eq!(p.app.written(&FieldId::NewRepository).text, "~/amux");
    let lost = (Setting::Repository("~/amux".to_owned()), NotTaken::Lost);
    assert_eq!(p.problem(), Some(lost));
}

#[test]
fn a_folder_that_is_not_there_is_no_repository() {
    let mut p = at_the_settings();
    let path = p.laptop.home().join("srcc").to_str().unwrap().to_owned();
    p.app.write_over(&FieldId::NewRepository, &path);
    let add = p.lines().add_repository.clone();
    p.press(&add);
    assert_eq!(p.repositories(), Vec::<&str>::new());
    let why = NotTaken::Said(format!("there is no folder {path}"));
    let said = (Setting::Repository(path.clone()), why);
    assert_eq!(p.problem(), Some(said));
    assert_eq!(p.app.written(&FieldId::NewRepository).text, path);
}

#[test]
fn nothing_written_is_no_repository_to_add() {
    let p = at_the_settings();
    assert_eq!(
        p.lines().add_repository,
        Offer::Disabled(Why::NothingWritten)
    );
}

#[test]
fn removing_a_repository_takes_that_one_whatever_was_added_since() {
    let mut p = at_the_settings();
    let home = p.laptop.home();
    let path = |name: &str| home.join(name).to_str().expect("a plain path").to_owned();
    for name in ["amux", "site"] {
        p.laptop.repo(name);
    }
    p.act(SettingsAct::AddFolders(vec![path("amux"), path("site")]));
    let first = p.lines().repositories[0].clone();
    let mut other = p.w.attach::<DeskCore>(p.laptop);
    let front = AccountsAct::Switch(ByteKey(p.laptop.profile()));
    other.press_stale(Act::Accounts(front));
    other.press_stale(DeskIntent::OpenPage(Page::Settings));
    p.w.settle();
    p.laptop.repo("notes");
    let add = SettingsAct::AddFolders(vec![path("notes")]);
    other.press_stale(Act::Settings(add));
    p.w.settle();
    p.press(&first.remove);
    assert_eq!(p.repositories(), [path("site"), path("notes")]);
    assert!(home.join("amux").exists());
}

// --- experiments --------------------------------------------------------

#[test]
fn every_experiment_is_off_until_somebody_turns_it_on() {
    let p = at_the_settings();
    let mut listed = p.lines().experiments.iter();
    assert!(listed.all(|one| !one.switch.on && !one.applying));
}

// --- nightly builds -----------------------------------------------------

#[test]
fn nightly_builds_ask_first_where_they_would_turn_something_on() {
    let mut p = at_the_settings();
    let flip = p.lines().nightly.flip.clone();
    p.press(&flip);
    let no = p.page().nightly_question.clone().expect("it asks").no;
    p.press(&no);
    assert!(!p.lines().nightly.on && !p.lines().auto_reports.on);
    assert!(!p.laptop.settings().nightly);

    p.press(&flip);
    let yes = p.page().nightly_question.clone().expect("it asks").yes;
    p.press(&yes);
    let now = p.laptop.settings();
    assert!(now.nightly && now.telemetry && now.auto_reports);
    assert_eq!(p.page().nightly_question, None);
}

#[test]
fn nightly_builds_need_no_question_where_both_are_on() {
    let mut p = at_the_settings();
    let reports = p.lines().auto_reports.flip.clone();
    p.press(&reports);
    let flip = p.lines().nightly.flip.clone();
    p.press(&flip);
    assert_eq!(p.page().nightly_question, None);
    assert!(p.laptop.settings().nightly);
}

#[test]
fn what_nightly_builds_need_stays_on_with_them_and_after_them() {
    let mut p = at_the_settings();
    p.laptop.change_settings(&elsewhere(|change| {
        change.auto_reports = Some(true);
        change.nightly = Some(true);
    }));
    p.w.advance(A_LOOK);
    for line in [&p.lines().telemetry, &p.lines().auto_reports] {
        assert!(line.on);
        assert_eq!(line.flip, Offer::Disabled(Why::NightlyNeedsIt));
    }
    let flip = p.lines().nightly.flip.clone();
    p.press(&flip);
    let now = p.laptop.settings();
    assert!(!now.nightly && now.telemetry && now.auto_reports);
    let flip = p.lines().telemetry.flip.clone();
    p.press(&flip);
    assert!(!p.laptop.settings().telemetry);
}
