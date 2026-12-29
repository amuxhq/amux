//! The device list, and pairing devices with each other.

use app_core::accounts::{AccountView, AccountsAct, Holder, OfferFailure, SignInOfferView};
use app_core::devices::{
    AddChoices, AddEnd, AddFailed, AddStep, AskView, DeviceRow, DevicesAct, DevicesAround,
    DevicesView, ListChange, PairingStage,
};
use app_core::kit::{Effect, HostNews, KeysTarget, Kind};
use app_core::{
    Act, AddStepState, DeviceLine, DevicePlace, FieldId, NotTaken, Offer, Page, PairEnd,
};
use app_desk::{DeskConfig, DeskCore, DeskIntent, DeskNotice, Noticed, Rail, WindowAct};
use app_test::TestApp;
use app_world::{Machine, Sandboxes, World, shown};
use wire::ByteKey;

const ADA: &str = "ada@example.com";

/// A person at a laptop with its device list open, and another at a studio
/// on the same network, never paired.
struct Two {
    w: World,
    laptop: Machine,
    studio: Machine,
    here: TestApp<DeskCore>,
    there: TestApp<DeskCore>,
}

fn two() -> Two {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    let studio = w.machine("studio");
    w.nearby(laptop, studio);
    let here = w.attach::<DeskCore>(laptop);
    let there = w.attach::<DeskCore>(studio);
    let mut two = Two {
        w,
        laptop,
        studio,
        here,
        there,
    };
    two.go_here(DeskIntent::OpenPage(Page::Devices));
    two.go_there(DeskIntent::OpenPage(Page::Devices));
    two
}

/// The same, already paired.
fn paired() -> Two {
    let mut two = two();
    two.w.pair(two.laptop, two.studio);
    two
}

fn page(app: &TestApp<DeskCore>) -> &DevicesView {
    app.screen()
        .pages
        .devices
        .as_ref()
        .expect("the device list is open")
}

fn around(app: &TestApp<DeskCore>) -> &DevicesAround {
    &app.screen().pages.devices_around
}

fn row<'a>(app: &'a TestApp<DeskCore>, name: &str) -> &'a DeviceRow {
    let rows = &page(app).rows;
    rows.iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("{name} is listed: {rows:?}"))
}

fn listed(app: &TestApp<DeskCore>, name: &str) -> Option<DevicePlace> {
    let rows = &page(app).rows;
    rows.iter()
        .find(|row| row.name == name)
        .map(|row| row.place)
}

fn stage(app: &TestApp<DeskCore>) -> &PairingStage {
    &page(app)
        .pairing
        .as_ref()
        .expect("a pairing is on screen")
        .stage
}

fn compared(app: &TestApp<DeskCore>) -> Option<String> {
    match stage(app) {
        PairingStage::Compare { number, .. } => number.clone(),
        other => panic!("there is a number to compare: {other:?}"),
    }
}

fn ended(app: &TestApp<DeskCore>) -> PairEnd {
    match stage(app) {
        PairingStage::Ended { why, .. } => why.clone(),
        other => panic!("it ended: {other:?}"),
    }
}

fn only_ask(app: &TestApp<DeskCore>) -> &AskView {
    match around(app).asks.as_slice() {
        [ask] => ask,
        other => panic!("one device asks: {other:?}"),
    }
}

impl Two {
    fn go_here(&mut self, intent: impl Into<DeskIntent>) {
        self.here.press_stale(intent);
        self.w.settle();
    }

    fn go_there(&mut self, intent: impl Into<DeskIntent>) {
        self.there.press_stale(intent);
        self.w.settle();
    }

    fn here_does(&mut self, act: DevicesAct) {
        let profile = ByteKey(self.laptop.profile());
        self.go_here(Act::Devices(profile, act));
    }

    fn there_does(&mut self, act: DevicesAct) {
        let profile = ByteKey(self.studio.profile());
        self.go_there(Act::Devices(profile, act));
    }

    fn press_here(&mut self, offer: &Offer) {
        self.here.press(offer);
        self.w.settle();
    }

    fn press_there(&mut self, offer: &Offer) {
        self.there.press(offer);
        self.w.settle();
    }

    /// The laptop asks the studio, and the studio is asked.
    fn asks_the_studio(&mut self) {
        let pair = row(&self.here, "studio").pair.clone();
        self.press_here(&pair);
    }

    fn studio_asks_the_laptop(&mut self) {
        let pair = row(&self.there, "laptop").pair.clone();
        self.press_there(&pair);
    }

    fn says_they_match_here(&mut self) {
        let PairingStage::Compare { yes, .. } = stage(&self.here).clone() else {
            panic!("there is a number to compare");
        };
        self.press_here(&yes);
    }

    fn studio_says(&mut self, yes: bool) {
        let ask = only_ask(&self.there).clone();
        self.press_there(match yes {
            true => &ask.yes,
            false => &ask.no,
        });
    }
}

#[test]
fn every_device_is_listed_once_this_one_then_paired_then_ready_then_ignored() {
    let mut two = two();
    let pixel = two.w.phone("pixel");
    two.w.pair(two.laptop, pixel);
    let attic = two.w.machine("attic");
    two.w.nearby(two.laptop, attic);
    let ignore = row(&two.here, "attic").ignore.clone();
    two.press_here(&ignore);
    let rows = &page(&two.here).rows;
    let rows: Vec<(&str, DevicePlace)> = rows.iter().map(|row| (&*row.name, row.place)).collect();
    assert_eq!(
        rows,
        [
            ("laptop", DevicePlace::ThisDevice),
            ("pixel", DevicePlace::Paired),
            ("studio", DevicePlace::Ready),
            ("attic", DevicePlace::Ignored),
        ]
    );
}

#[test]
fn a_paired_device_out_of_reach_stays_listed_and_says_when_it_was_seen() {
    let mut two = paired();
    two.w.cut(two.laptop, two.studio);
    let studio = row(&two.here, "studio");
    assert_eq!(
        (studio.place, &studio.line),
        (DevicePlace::Paired, &DeviceLine::Offline)
    );
    assert!(studio.last_seen_ms.is_some());
    let laptop = row(&two.here, "laptop");
    assert_eq!(laptop.place, DevicePlace::ThisDevice);
    assert_eq!(
        laptop.last_seen_ms, None,
        "this device is not seen, it is here"
    );
}

#[test]
fn the_list_waits_rather_than_say_nothing_is_paired_before_it_is_read() {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    let (mut app, held) =
        w.attach_holding::<DeskCore>(laptop, DeskConfig::default(), Kind::Inventory);
    app.press_stale(DeskIntent::OpenPage(Page::Devices));
    w.settle();
    assert!(page(&app).loading);
    w.release(held);
    w.settle();
    assert!(!page(&app).loading);
}

#[test]
fn a_device_opened_from_the_list_has_the_page_and_adding_one_has_it_otherwise() {
    let mut two = paired();
    assert_eq!(page(&two.here).open, None);
    assert_eq!(page(&two.here).add_device, Offer::Hidden);
    let open = row(&two.here, "studio").open.clone();
    two.press_here(&open);
    let studio = ByteKey(two.studio.host_id());
    assert_eq!(page(&two.here).open, Some(studio));
    // It stays open while the person is elsewhere.
    two.go_here(DeskIntent::OpenPage(Page::Fleet));
    two.go_here(DeskIntent::OpenPage(Page::Devices));
    assert!(page(&two.here).open.is_some());
    let add = page(&two.here).add_device.clone();
    two.press_here(&add);
    assert_eq!(page(&two.here).open, None);
}

#[test]
fn a_code_stops_once_a_device_page_takes_the_place_of_adding_one() {
    let mut two = paired();
    let show = page(&two.here).show_code.clone();
    two.press_here(&show);
    assert!(page(&two.here).code.is_some());
    let open = row(&two.here, "laptop").open.clone();
    two.press_here(&open);
    // As closing it does: one that stopped is never shown again.
    assert!(page(&two.here).code.is_none());
}

#[test]
fn a_device_page_goes_with_its_device() {
    // Paired from afar: once forgotten, nothing lists it nearby.
    let mut w = World::new(1);
    let (laptop, studio) = (w.machine("laptop"), w.machine("studio"));
    w.pair(laptop, studio);
    let (here, there) = (w.attach::<DeskCore>(laptop), w.attach::<DeskCore>(studio));
    let mut two = Two {
        w,
        laptop,
        studio,
        here,
        there,
    };
    two.go_here(DeskIntent::OpenPage(Page::Devices));
    two.go_there(DeskIntent::OpenPage(Page::Devices));
    let open = row(&two.here, "studio").open.clone();
    two.press_here(&open);
    let unpair = row(&two.there, "laptop").unpair.clone();
    two.press_there(&unpair);
    let confirm = page(&two.there).unpair.clone().unwrap().unpair;
    two.press_there(&confirm);
    let remove = row(&two.here, "studio").remove.clone();
    two.press_here(&remove);
    assert_eq!(listed(&two.here, "studio"), None);
    assert_eq!(page(&two.here).open, None);
}

#[test]
fn a_paired_device_says_its_amux_its_account_its_coding_tools_and_when_it_paired() {
    let two = paired();
    let studio = row(&two.here, "studio");
    assert!(studio.version.is_some());
    assert_eq!(studio.signed_in, Some(false));
    assert!(studio.paired_at_ms.is_some());
    assert!(matches!(studio.reach, app_core::Reach::Online(_)));
    assert_eq!(studio.last_error, None);
    assert!(studio.addresses.is_empty());
    let tools: Vec<&str> = studio.tools.iter().map(|tool| tool.name.as_str()).collect();
    assert!(tools.contains(&"Claude Code"), "{tools:?}");
}

#[test]
fn a_device_nearby_says_where_it_was_found_and_a_phone_has_no_coding_tools() {
    let mut two = two();
    let pixel = two.w.phone("pixel");
    two.w.nearby(two.laptop, pixel);
    let studio = row(&two.here, "studio");
    assert!(!studio.addresses.is_empty());
    assert_eq!(studio.paired_at_ms, None);
    assert!(row(&two.here, "pixel").tools.is_empty());
}

#[test]
fn a_device_offers_its_files_and_a_new_agent_there_where_it_can_have_them() {
    let mut two = paired();
    let pixel = two.w.phone("pixel");
    two.w.pair(two.laptop, pixel);
    let (laptop, pixel) = (row(&two.here, "laptop"), row(&two.here, "pixel"));
    assert!(matches!(laptop.files, Offer::Ready(_)));
    // There is no need to go anywhere to start one here.
    assert_eq!(laptop.new_agent, Offer::Hidden);
    assert_eq!(
        (&pixel.files, &pixel.new_agent),
        (&Offer::Hidden, &Offer::Hidden)
    );

    let files = row(&two.here, "studio").files.clone();
    two.press_here(&files);
    let device = two
        .here
        .screen()
        .frame
        .device
        .clone()
        .expect("its files are up");
    assert_eq!(
        device.of,
        app_core::files::FilesOf::Device {
            profile: ByteKey(two.laptop.profile()),
            host: ByteKey(two.studio.host_id()),
        }
    );
    let new_agent = row(&two.here, "studio").new_agent.clone();
    two.press_here(&new_agent);
    let page = two
        .here
        .screen()
        .pages
        .new_agent
        .clone()
        .expect("New Agent is up");
    let chosen = page.devices.iter().find(|device| device.chosen);
    assert_eq!(chosen.map(|device| device.name.as_str()), Some("studio"));

    two.w.cut(two.laptop, two.studio);
    two.go_here(DeskIntent::OpenPage(Page::Devices));
    assert_eq!(row(&two.here, "studio").new_agent, Offer::Hidden);
}

#[test]
fn both_devices_show_one_number_and_nothing_pairs_until_both_say_it_matches() {
    let mut two = two();
    two.asks_the_studio();
    let number = compared(&two.here);
    assert_eq!(Some(only_ask(&two.there).number.clone()), number);
    let platform = page(&two.here)
        .pairing
        .as_ref()
        .map(|pairing| pairing.platform);
    assert_eq!(platform, Some(wire::Platform::Macos));
    two.says_they_match_here();
    // The number stays up for the other person to compare.
    assert_eq!(stage(&two.here), &PairingStage::Waiting { number });
    assert_eq!(listed(&two.here, "studio"), Some(DevicePlace::Ready));
    assert!(row(&two.here, "studio").new);
    two.studio_says(true);
    assert_eq!(stage(&two.here), &PairingStage::Paired);
    assert_eq!(listed(&two.here, "studio"), Some(DevicePlace::Paired));
    assert!(
        !row(&two.here, "studio").new,
        "the person paired it just now"
    );
    assert_eq!(listed(&two.there, "laptop"), Some(DevicePlace::Paired));
}

#[test]
fn that_a_device_was_paired_is_said_until_either_side_unpairs_it() {
    let unpair = |two: &mut Two, on_the_laptop: bool| {
        let (from, whom) = match on_the_laptop {
            true => (two.laptop, two.studio),
            false => (two.studio, two.laptop),
        };
        let mut other = two.w.attach::<DeskCore>(from);
        other.press_stale(DeskIntent::OpenPage(Page::Devices));
        two.w.settle();
        let profile = ByteKey(from.profile());
        let host = ByteKey(whom.host_id());
        other.press_stale(Act::Devices(profile.clone(), DevicesAct::Unpair(host)));
        other.press_stale(Act::Devices(profile, DevicesAct::ConfirmUnpair));
        two.w.settle();
    };
    for on_the_laptop in [true, false] {
        let mut two = two();
        two.asks_the_studio();
        two.says_they_match_here();
        two.studio_says(true);
        assert_eq!(stage(&two.here), &PairingStage::Paired);
        unpair(&mut two, on_the_laptop);
        assert!(page(&two.here).pairing.is_none());
    }
}

#[test]
fn a_device_opened_from_the_list_takes_the_place_of_a_pairing_that_is_over() {
    let mut two = two();
    two.asks_the_studio();
    two.says_they_match_here();
    two.studio_says(true);
    let host = ByteKey(two.studio.host_id());
    two.here_does(DevicesAct::Open(host.clone()));
    assert!(page(&two.here).pairing.is_none());
    assert_eq!(page(&two.here).open, Some(host));
}

#[test]
fn a_pairing_put_away_is_withdrawn_on_the_other_device_too() {
    let mut two = two();
    two.asks_the_studio();
    assert_eq!(around(&two.there).asks.len(), 1);
    let put_away = page(&two.here).pairing.as_ref().unwrap().put_away.clone();
    two.press_here(&put_away);
    assert!(page(&two.here).pairing.is_none());
    assert!(around(&two.there).asks.is_empty());
}

#[test]
fn leaving_the_device_list_withdraws_the_ask() {
    let mut two = two();
    two.asks_the_studio();
    two.go_here(DeskIntent::OpenPage(Page::Fleet));
    assert!(around(&two.there).asks.is_empty());
}

#[test]
fn an_ask_ends_with_the_account_it_was_made_in() {
    let mut two = two();
    let work = two.laptop.add_profile("work");
    two.asks_the_studio();
    two.go_here(Act::Accounts(AccountsAct::Switch(ByteKey(work.profile()))));
    assert!(around(&two.there).asks.is_empty());
    let shown = two.here.screen().pages.devices.as_ref();
    assert!(shown.is_none_or(|page| page.pairing.is_none()));
}

#[test]
fn a_no_there_ends_the_pairing_saying_so_and_trying_again_asks_afresh() {
    let mut two = two();
    two.asks_the_studio();
    two.studio_says(false);
    assert_eq!(ended(&two.here), PairEnd::SaidNo);
    let PairingStage::Ended { try_again, .. } = stage(&two.here).clone() else {
        unreachable!()
    };
    two.press_here(&try_again);
    // The studio takes no ask for a moment after one ends.
    two.w.advance(10_000);
    assert!(compared(&two.here).is_some());
    assert_eq!(around(&two.there).asks.len(), 1);
}

#[test]
fn a_device_that_already_asked_here_is_answered_rather_than_asked_again() {
    let mut two = two();
    two.studio_asks_the_laptop();
    two.asks_the_studio();
    let PairingStage::Asked(ask) = stage(&two.here).clone() else {
        panic!("its question opens: {:?}", stage(&two.here));
    };
    assert_eq!(ask.name, "studio");
    assert!(
        around(&two.there).asks.is_empty(),
        "the studio is not asked"
    );
    two.press_here(&ask.yes);
    let PairingStage::Compare { yes, .. } = stage(&two.there).clone() else {
        panic!("the studio compares");
    };
    two.press_there(&yes);
    assert_eq!(stage(&two.here), &PairingStage::Paired);
}

#[test]
fn an_ask_is_told_wherever_the_person_is_and_waits_there_until_answered() {
    let mut two = two();
    two.go_here(DeskIntent::OpenPage(Page::Fleet));
    two.studio_asks_the_laptop();
    let ask = only_ask(&two.here).clone();
    assert_eq!(
        (ask.name.as_str(), ask.other_profile.as_ref()),
        ("studio", None)
    );
    assert_eq!(Some(ask.number.clone()), compared(&two.there));
    two.press_here(&ask.yes);
    assert!(only_ask(&two.here).waiting);
    assert_eq!(only_ask(&two.here).yes, Offer::Hidden);
    let PairingStage::Compare { yes, .. } = stage(&two.there).clone() else {
        unreachable!()
    };
    two.press_there(&yes);
    assert!(around(&two.here).asks.is_empty());
    assert_eq!(listed(&two.there, "laptop"), Some(DevicePlace::Paired));
}

#[test]
fn an_ask_for_another_profile_names_it_and_a_yes_pairs_that_profile() {
    let mut two = two();
    let work = two.laptop.add_profile("work");
    two.w.nearby(work, two.studio);
    let rows = &page(&two.there).rows;
    let work_row = |rows: &[DeviceRow]| {
        let host = ByteKey(work.host_id());
        rows.iter()
            .find(|row| row.host == host)
            .cloned()
            .expect("the work profile is listed")
    };
    let pair = work_row(rows).pair;
    two.press_there(&pair);
    let ask = only_ask(&two.here).clone();
    assert_eq!(ask.other_profile.as_deref(), Some("work"));
    two.press_here(&ask.yes);
    let PairingStage::Compare { yes, .. } = stage(&two.there).clone() else {
        unreachable!()
    };
    two.press_there(&yes);
    assert_eq!(work_row(&page(&two.there).rows).place, DevicePlace::Paired);
    assert_eq!(listed(&two.here, "studio"), Some(DevicePlace::Ready));
}

#[test]
fn a_yes_said_on_another_window_leaves_nothing_to_answer_here() {
    let mut two = two();
    let mut other = two.w.attach::<DeskCore>(two.laptop);
    two.w.settle();
    two.studio_asks_the_laptop();
    let yes = only_ask(&other).yes.clone();
    other.press(&yes);
    two.w.settle();
    let ask = only_ask(&two.here);
    assert!(ask.waiting);
    assert_eq!((&ask.yes, &ask.no), (&Offer::Hidden, &Offer::Hidden));
}

#[test]
fn a_yes_that_does_not_pair_says_why_naming_the_device() {
    let mut two = two();
    two.studio_asks_the_laptop();
    let yes = only_ask(&two.here).yes.clone();
    two.press_here(&yes);
    let put_away = page(&two.there).pairing.as_ref().unwrap().put_away.clone();
    two.press_there(&put_away);
    let failed = around(&two.here).failed.clone();
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0].name, "studio");
    two.press_here(&failed[0].put_away);
    assert!(around(&two.here).failed.is_empty());
}

#[test]
fn an_ignored_device_leaves_the_offered_ones_on_every_window_and_can_be_restored() {
    let mut two = two();
    let ignore = row(&two.here, "studio").ignore.clone();
    two.press_here(&ignore);
    assert_eq!(listed(&two.here, "studio"), Some(DevicePlace::Ignored));
    let mut other = two.w.attach::<DeskCore>(two.laptop);
    other.press_stale(DeskIntent::OpenPage(Page::Devices));
    two.w.settle();
    assert_eq!(listed(&other, "studio"), Some(DevicePlace::Ignored));
    let restore = row(&two.here, "studio").restore.clone();
    two.press_here(&restore);
    assert_eq!(listed(&two.here, "studio"), Some(DevicePlace::Ready));
}

#[test]
fn ignored_devices_are_listed_when_asked_for_until_the_list_is_left() {
    let mut two = two();
    assert_eq!(page(&two.here).show_ignored, Offer::Hidden);
    let ignore = row(&two.here, "studio").ignore.clone();
    two.press_here(&ignore);
    assert!(!page(&two.here).ignored_shown);
    let show = page(&two.here).show_ignored.clone();
    two.press_here(&show);
    assert!(page(&two.here).ignored_shown);
    two.go_here(DeskIntent::OpenPage(Page::Usage));
    two.go_here(DeskIntent::OpenPage(Page::Devices));
    assert!(!page(&two.here).ignored_shown);
}

#[test]
fn an_ignored_device_that_asks_bothers_nobody_and_hears_only_no() {
    let mut two = two();
    let ignore = row(&two.here, "studio").ignore.clone();
    two.press_here(&ignore);
    two.studio_asks_the_laptop();
    assert!(around(&two.here).asks.is_empty());
    assert_eq!(ended(&two.there), PairEnd::SaidNo);
}

#[test]
fn ignoring_that_was_not_done_says_why() {
    let mut two = two();
    let held = two.w.hold_reply(&two.here, Kind::SetIgnored, two.laptop);
    let ignore = row(&two.here, "studio").ignore.clone();
    two.press_here(&ignore);
    assert_eq!(
        row(&two.here, "studio").restore,
        Offer::Disabled(app_core::Why::Working)
    );
    two.w.lose(held);
    two.w.settle();
    let problem = page(&two.here).problem.clone().expect("it says so");
    assert_eq!(
        (problem.change, problem.name.as_str(), problem.why),
        (ListChange::Ignore, "studio", NotTaken::Lost)
    );
}

#[test]
fn a_code_pairs_whoever_scans_it_with_no_number_to_compare() {
    let mut two = two();
    let show = page(&two.here).show_code.clone();
    two.press_here(&show);
    let link = page(&two.here)
        .code
        .as_ref()
        .unwrap()
        .link
        .clone()
        .expect("a code is up");
    two.there_does(DevicesAct::PairByLink(link));
    assert_eq!(compared(&two.there), None);
    assert_eq!(
        page(&two.here).code.as_ref().unwrap().joining.as_deref(),
        Some("studio")
    );
    let PairingStage::Compare { yes, .. } = stage(&two.there).clone() else {
        unreachable!()
    };
    two.press_there(&yes);
    assert_eq!(stage(&two.there), &PairingStage::Paired);
    assert_eq!(
        page(&two.here).code.as_ref().unwrap().paired.as_deref(),
        Some("studio")
    );
    assert_eq!(listed(&two.here, "studio"), Some(DevicePlace::Paired));
}

#[test]
fn a_code_stops_working_once_it_is_closed() {
    let mut two = two();
    two.here_does(DevicesAct::ShowCode);
    let link = page(&two.here).code.as_ref().unwrap().link.clone().unwrap();
    two.here_does(DevicesAct::CloseCode);
    two.there_does(DevicesAct::PairByLink(link));
    assert_eq!(ended(&two.there), PairEnd::CodeUsed);
}

#[test]
fn a_code_somebody_scanned_and_left_works_again() {
    let mut two = two();
    two.here_does(DevicesAct::ShowCode);
    let link = page(&two.here).code.as_ref().unwrap().link.clone().unwrap();
    two.there_does(DevicesAct::PairByLink(link.clone()));
    two.there_does(DevicesAct::PutAwayPairing);
    let code = page(&two.here).code.as_ref().unwrap();
    assert_eq!(
        (code.joining.as_ref(), code.link.as_ref()),
        (None, Some(&link))
    );
}

#[test]
fn a_code_whose_daemon_restarted_is_replaced_by_one_that_works() {
    let mut two = two();
    two.here_does(DevicesAct::ShowCode);
    two.w.restart_daemon(two.laptop);
    // The app links to the daemon again a moment later.
    two.w.advance(1_000);
    let link = page(&two.here)
        .code
        .as_ref()
        .unwrap()
        .link
        .clone()
        .expect("a code is up again");
    two.there_does(DevicesAct::PairByLink(link));
    assert_eq!(compared(&two.there), None);
}

#[test]
fn whether_the_others_follow_is_fixed_in_a_code_so_changing_it_makes_another() {
    let mut two = two();
    let attic = two.w.machine("attic");
    two.w.pair(two.laptop, attic);
    two.here_does(DevicesAct::ShowCode);
    let code = page(&two.here).code.clone().unwrap();
    assert_eq!(
        (code.others.names.clone(), code.others.on),
        (vec!["attic".to_owned()], true)
    );
    two.press_here(&code.others.turn_off);
    let now = page(&two.here).code.clone().unwrap();
    assert!(!now.others.on);
    assert_ne!(now.link, code.link);
    two.there_does(DevicesAct::PairByLink(code.link.unwrap()));
    assert_eq!(ended(&two.there), PairEnd::CodeUsed);
}

#[test]
fn the_number_names_the_others_the_device_would_pair_with_too() {
    let mut two = two();
    let pixel = two.w.phone("pixel");
    two.w.pair(two.laptop, pixel);
    two.asks_the_studio();
    let PairingStage::Compare { others, .. } = stage(&two.here).clone() else {
        unreachable!()
    };
    assert_eq!((others.names, others.on), (vec!["pixel".to_owned()], true));
    two.press_here(&others.turn_off);
    let PairingStage::Compare { others, .. } = stage(&two.here).clone() else {
        unreachable!()
    };
    assert!(!others.on);
    assert_ne!(others.turn_on, Offer::Hidden);
}

/// The person at `machine` gives it a name another device may have.
fn renamed(w: &mut World, machine: Machine, name: &str) -> Machine {
    machine.change_settings(&wire::UpdateSettingsRequest {
        host_name: Some(name.to_owned()),
        ..wire::UpdateSettingsRequest::default()
    });
    w.settle();
    machine
}

/// The start of a device's id, as it tells two of one name apart.
fn start_of_id(machine: Machine) -> String {
    let id = machine.host_id();
    format!("{:02x}{:02x}", id[0], id[1])
}

#[test]
fn two_devices_of_one_name_are_told_apart_by_what_they_are() {
    let mut two = paired();
    let phone = two.w.phone("phone");
    let phone = renamed(&mut two.w, phone, "studio");
    two.w.pair(two.laptop, phone);
    let names = |two: &Two| -> Vec<String> {
        let rows = &page(&two.here).rows;
        rows.iter().map(|row| row.name.clone()).collect()
    };
    assert_eq!(names(&two), ["laptop", "studio · iPhone", "studio · Mac"]);
    let unpair = row(&two.here, "studio · iPhone").unpair.clone();
    two.press_here(&unpair);
    let question = page(&two.here).unpair.clone().unwrap();
    assert_eq!(question.name, "studio · iPhone");
    assert_eq!(question.others, ["studio · Mac"]);
    two.press_here(&question.unpair);
    assert!(names(&two).contains(&"studio".to_owned()));
}

#[test]
fn a_strangers_device_does_not_change_what_a_paired_one_is_called() {
    let mut two = paired();
    let stranger = two.w.machine("stranger");
    let stranger = renamed(&mut two.w, stranger, "studio");
    two.w.nearby(two.laptop, stranger);
    assert_eq!(listed(&two.here, "studio"), Some(DevicePlace::Paired));
    let named = format!("studio · {}", start_of_id(stranger));
    assert_eq!(listed(&two.here, &named), Some(DevicePlace::Ready));
}

#[test]
fn pairing_a_device_whose_name_is_taken_suggests_renaming_one() {
    let mut two = two();
    two.asks_the_studio();
    two.says_they_match_here();
    two.studio_says(true);
    assert_eq!(stage(&two.here), &PairingStage::Paired);
    assert!(!page(&two.here).pairing.as_ref().unwrap().name_taken);

    // The name may be this device's own.
    let twin = two.w.machine("twin");
    let twin = renamed(&mut two.w, twin, "laptop");
    two.w.nearby(two.laptop, twin);
    let named = format!("laptop · {}", start_of_id(twin));
    let pair = row(&two.here, &named).pair.clone();
    two.press_here(&pair);
    assert!(!page(&two.here).pairing.as_ref().unwrap().name_taken);
    let mut there = two.w.attach::<DeskCore>(twin);
    two.w.settle();
    let yes = only_ask(&there).yes.clone();
    there.press(&yes);
    two.w.settle();
    two.says_they_match_here();
    assert_eq!(stage(&two.here), &PairingStage::Paired);
    let pairing = page(&two.here).pairing.clone().unwrap();
    assert!(pairing.name_taken);
    two.press_here(&pairing.put_away);
    assert!(page(&two.here).pairing.is_none());
}

#[test]
fn the_others_a_device_would_pair_with_are_told_apart_too() {
    let mut two = two();
    let (mac, phone) = (two.w.machine("mac"), two.w.phone("pixel"));
    let mac = renamed(&mut two.w, mac, "pixel");
    two.w.pair(two.laptop, mac);
    two.w.pair(two.laptop, phone);
    two.asks_the_studio();
    let PairingStage::Compare { others, .. } = stage(&two.here) else {
        unreachable!()
    };
    let mut names = others.names.clone();
    names.sort();
    assert_eq!(names, ["pixel · Mac", "pixel · iPhone"]);
}

#[test]
fn unpairing_asks_first_and_can_be_called_off() {
    let mut two = paired();
    let unpair = row(&two.here, "studio").unpair.clone();
    two.press_here(&unpair);
    let question = page(&two.here).unpair.clone().expect("it asks first");
    assert_eq!(question.name, "studio");
    two.press_here(&question.cancel);
    assert!(page(&two.here).unpair.is_none());
    assert_eq!(listed(&two.here, "studio"), Some(DevicePlace::Paired));
}

#[test]
fn unpairing_can_have_the_other_devices_forget_it_too() {
    let mut two = paired();
    let pixel = two.w.phone("pixel");
    two.w.pair(two.laptop, pixel);
    let unpair = row(&two.here, "pixel").unpair.clone();
    two.press_here(&unpair);
    let question = page(&two.here).unpair.clone().unwrap();
    assert_eq!(
        (question.others.clone(), question.others_too),
        (vec!["studio".to_owned()], true)
    );
    two.press_here(&question.unpair);
    assert!(page(&two.here).unpair.is_none());
    assert_ne!(listed(&two.here, "pixel"), Some(DevicePlace::Paired));
}

#[test]
fn an_unpair_question_holds_its_device_and_goes_once_that_device_does() {
    let mut two = paired();
    let unpair = row(&two.here, "studio").unpair.clone();
    two.press_here(&unpair);
    let mut other = two.w.attach::<DeskCore>(two.laptop);
    let profile = ByteKey(two.laptop.profile());
    let host = ByteKey(two.studio.host_id());
    other.press_stale(DeskIntent::OpenPage(Page::Devices));
    two.w.settle();
    other.press_stale(Act::Devices(profile.clone(), DevicesAct::Unpair(host)));
    other.press_stale(Act::Devices(profile, DevicesAct::ConfirmUnpair));
    two.w.settle();
    assert!(page(&two.here).unpair.is_none());
}

#[test]
fn an_unpairing_that_was_not_done_says_so_and_can_be_tried_again() {
    let mut two = paired();
    let unpair = row(&two.here, "studio").unpair.clone();
    two.press_here(&unpair);
    let held = two.w.hold_reply(&two.here, Kind::Unpair, two.laptop);
    let confirm = page(&two.here).unpair.clone().unwrap().unpair;
    two.press_here(&confirm);
    two.w.lose(held);
    two.w.settle();
    let question = page(&two.here).unpair.clone().expect("it stays");
    assert_eq!(question.failed, Some(NotTaken::Lost));
    assert!(matches!(question.unpair, Offer::Ready(_)));
}

#[test]
fn a_device_that_unpaired_this_one_offers_pairing_again_and_goes_with_no_question() {
    let mut two = paired();
    let unpair = row(&two.there, "laptop").unpair.clone();
    two.press_there(&unpair);
    let confirm = page(&two.there).unpair.clone().unwrap().unpair;
    two.press_there(&confirm);
    let studio = row(&two.here, "studio").clone();
    assert_eq!(studio.line, DeviceLine::Unpaired);
    assert!(matches!(studio.pair, Offer::Ready(_)));
    assert_eq!(studio.unpair, Offer::Hidden);
    two.press_here(&studio.remove);
    assert!(page(&two.here).unpair.is_none());
    assert_ne!(listed(&two.here, "studio"), Some(DevicePlace::Paired));
}

#[test]
fn a_new_device_is_marked_until_the_list_is_looked_at_then_on_every_window() {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    let studio = w.machine("studio");
    let mut here = w.attach::<DeskCore>(laptop);
    let other = w.attach::<DeskCore>(laptop);
    w.nearby(laptop, studio);
    assert!(around(&here).new);
    here.press_stale(DeskIntent::OpenPage(Page::Devices));
    w.settle();
    assert!(!around(&here).new);
    assert!(row(&here, "studio").new, "marked while the list is open");
    assert!(!around(&other).new);
    here.press_stale(DeskIntent::OpenPage(Page::Fleet));
    w.settle();
    here.press_stale(DeskIntent::OpenPage(Page::Devices));
    w.settle();
    assert!(!row(&here, "studio").new);
}

#[test]
fn a_new_device_stays_new_until_the_person_is_in_front_of_the_list() {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    let studio = w.machine("studio");
    let mut here = w.attach::<DeskCore>(laptop);
    here.press_stale(DeskIntent::OpenPage(Page::Devices));
    here.host(HostNews::Active(false));
    w.settle();
    w.nearby(laptop, studio);
    assert!(around(&here).new);
    here.host(HostNews::Active(true));
    w.settle();
    assert!(!around(&here).new);
}

/// The laptop with its device list open, and a studio SSH reaches from it,
/// asking `asks` first.
fn over_ssh(asks: &[(&str, &str)]) -> Two {
    over_ssh_with(asks, |_| {})
}

fn over_ssh_with(asks: &[(&str, &str)], change: impl FnOnce(&mut Sandboxes)) -> Two {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    laptop.sandboxes(change);
    let studio = w.machine("studio");
    w.reaches_over_ssh(laptop, studio, asks);
    let here = w.attach::<DeskCore>(laptop);
    let there = w.attach::<DeskCore>(studio);
    let mut two = Two {
        w,
        laptop,
        studio,
        here,
        there,
    };
    two.go_here(DeskIntent::OpenPage(Page::Devices));
    two
}

fn choices(app: &TestApp<DeskCore>) -> &AddChoices {
    page(app).choosing.as_ref().expect("the choices are up")
}

impl Two {
    /// Opens the choices for adding the studio.
    fn chooses_the_studio(&mut self) {
        let ssh = &page(&self.here).ssh;
        let studio = ssh.iter().find(|machine| machine.name == "studio");
        let add = studio
            .unwrap_or_else(|| panic!("the studio is offered: {ssh:?}"))
            .add
            .clone();
        self.press_here(&add);
    }

    fn adds_the_studio(&mut self) {
        self.chooses_the_studio();
        let add = choices(&self.here).add.clone();
        self.press_here(&add);
    }

    fn replies(&mut self, text: &str) {
        let field = FieldId::SshReply(ByteKey(self.laptop.profile()));
        self.here.type_into(&field, text);
        let question = page(&self.here).adding.as_ref().unwrap().question.clone();
        self.press_here(&question.expect("ssh asks").send);
    }
}

#[test]
fn the_list_comes_back_with_its_ssh_machines_and_then_any_new_one() {
    let names = |two: &Two| -> Vec<String> {
        let machines = &page(&two.here).ssh;
        machines.iter().map(|ssh| ssh.name.clone()).collect()
    };
    let mut two = over_ssh(&[]);
    assert_eq!(names(&two), ["studio"]);

    two.go_here(DeskIntent::OpenPage(Page::Usage));
    let attic = two.w.machine("attic");
    two.w.reaches_over_ssh(two.laptop, attic, &[]);
    two.here.press_stale(DeskIntent::OpenPage(Page::Devices));
    assert_eq!(names(&two), ["studio"], "before the answer comes");
    assert!(!page(&two.here).ssh_looking, "those it had stand meanwhile");

    two.w.settle();
    let mut now = names(&two);
    now.sort();
    assert_eq!(now, ["attic", "studio"]);
}

#[test]
fn a_device_paired_while_the_list_is_open_is_offered_to_the_next_one_added() {
    let mut two = over_ssh(&[]);
    two.chooses_the_studio();
    assert!(
        choices(&two.here).introduce.is_none(),
        "there are no others"
    );
    let pixel = two.w.phone("pixel");
    two.w.pair(two.laptop, pixel);
    let introduce = choices(&two.here).introduce.clone();
    assert!(introduce.is_some_and(|tick| tick.on));
}

#[test]
fn a_machine_ssh_reaches_is_offered_and_added_step_by_step() {
    let mut two = over_ssh(&[]);
    two.adds_the_studio();
    let adding = page(&two.here).adding.clone().unwrap();
    let steps: Vec<(AddStep, AddStepState)> = adding
        .steps
        .iter()
        .map(|step| (step.step, step.state))
        .collect();
    assert_eq!(
        steps,
        [
            (AddStep::Connect, AddStepState::Done),
            (AddStep::Install, AddStepState::Done),
            (AddStep::Start, AddStepState::Done),
            (AddStep::Pair, AddStepState::Done),
        ]
    );
    assert!(matches!(adding.end, Some(AddEnd::Added { .. })));
    assert_eq!(listed(&two.here, "studio"), Some(DevicePlace::Paired));
}

/// ssh knows it by another name than it has.
#[test]
fn a_machine_added_over_ssh_whose_name_is_taken_suggests_renaming_one() {
    let mut two = over_ssh(&[]);
    two.studio.sign_in("bob@example.com");
    renamed(&mut two.w, two.studio, "laptop");
    two.adds_the_studio();
    let adding = page(&two.here).adding.clone().unwrap();
    assert!(matches!(adding.end, Some(AddEnd::Added { .. })));
    assert_eq!(adding.name, "studio");
    assert_eq!(adding.name_taken.as_deref(), Some("laptop"));
}

#[test]
fn what_ssh_asks_is_put_to_the_person_and_a_secret_is_said_to_be_one() {
    let mut two = over_ssh(&[("studio's password:", "hunter2")]);
    two.adds_the_studio();
    let question = page(&two.here)
        .adding
        .clone()
        .unwrap()
        .question
        .expect("ssh asks");
    assert_eq!(question.text, "studio's password:");
    two.replies("hunter2");
    assert!(matches!(
        page(&two.here).adding.as_ref().unwrap().end,
        Some(AddEnd::Added { .. })
    ));
}

#[test]
fn a_failed_step_says_why_the_rest_wait_and_trying_again_picks_up() {
    let mut two = over_ssh(&[("studio's password:", "hunter2")]);
    two.adds_the_studio();
    two.replies("wrong");
    let adding = page(&two.here).adding.clone().unwrap();
    let Some(AddEnd::Failed { step, why }) = adding.end else {
        panic!("it failed: {:?}", adding.end);
    };
    assert_eq!(step, AddStep::Connect);
    // Each app ends the sentence it says it in.
    assert!(matches!(why, AddFailed::Said(words) if !words.is_empty() && !words.ends_with('.')));
    assert_eq!(adding.steps[1].state, AddStepState::Next);
    two.press_here(&adding.again);
    two.replies("hunter2");
    assert_eq!(listed(&two.here, "studio"), Some(DevicePlace::Paired));
}

#[test]
fn stopping_part_way_adds_nothing() {
    let mut two = over_ssh(&[("studio's password:", "hunter2")]);
    two.adds_the_studio();
    let stop = page(&two.here).adding.clone().unwrap().stop;
    two.press_here(&stop);
    assert!(page(&two.here).adding.is_none());
    assert_ne!(listed(&two.here, "studio"), Some(DevicePlace::Paired));
}

#[test]
fn a_machine_signed_in_to_its_own_account_keeps_it_and_says_so() {
    let mut two = over_ssh(&[]);
    two.laptop.sign_in(ADA);
    two.studio.sign_in("bob@example.com");
    two.w.settle();
    two.adds_the_studio();
    let adding = page(&two.here).adding.clone().unwrap();
    assert_eq!(adding.own_account.as_deref(), Some("bob@example.com"));
    assert_eq!(
        two.studio.signed_in_as().as_deref(),
        Some("bob@example.com")
    );
}

#[test]
fn a_machine_added_over_ssh_is_signed_in_to_this_account() {
    let mut two = over_ssh(&[]);
    two.laptop.sign_in(ADA);
    two.w.settle();
    two.adds_the_studio();
    let adding = page(&two.here).adding.clone().unwrap();
    assert_eq!(
        adding.steps.last().map(|step| step.step),
        Some(AddStep::SignIn)
    );
    assert_eq!(adding.account.as_deref(), Some(ADA));
    assert_eq!(two.studio.signed_in_as().as_deref(), Some(ADA));
}

#[test]
fn adding_a_machine_asks_how_first_and_cancelling_adds_nothing() {
    let mut two = over_ssh(&[]);
    two.chooses_the_studio();
    let asked = choices(&two.here).clone();
    assert_eq!(asked.connects_as.words.text, "person@studio");
    assert_eq!(asked.name.words.text, "studio");
    assert!(asked.start_at_boot.on);
    // Nothing to sign it in to, and no other device to pair it with.
    assert_eq!((asked.sign_in, asked.introduce), (None, None));
    two.press_here(&asked.cancel);
    assert!(page(&two.here).choosing.is_none() && page(&two.here).adding.is_none());
    assert_ne!(listed(&two.here, "studio"), Some(DevicePlace::Paired));
}

#[test]
fn a_machine_typed_by_hand_is_added_as_typed_and_named_after_its_host() {
    let mut two = over_ssh(&[]);
    assert_eq!(
        page(&two.here).add_typed,
        Offer::Disabled(app_core::Why::NothingWritten)
    );
    let field = FieldId::SshTarget(ByteKey(two.laptop.profile()));
    two.here.type_into(&field, " person@studio ");
    let add = page(&two.here).add_typed.clone();
    two.press_here(&add);
    assert_eq!(two.here.written(&field).text, "");
    let asked = choices(&two.here).clone();
    assert_eq!(
        (
            asked.connects_as.words.text.as_str(),
            asked.name.words.text.as_str()
        ),
        ("person@studio", "studio")
    );
    two.press_here(&asked.add);
    assert!(page(&two.here).choosing.is_none());
    assert_eq!(listed(&two.here, "studio"), Some(DevicePlace::Paired));
}

#[test]
fn the_choices_for_a_machine_open_with_the_keys_in_what_ssh_is_given() {
    let mut two = over_ssh(&[]);
    let profile = ByteKey(two.laptop.profile());
    two.chooses_the_studio();
    let connects_as = KeysTarget::Field(FieldId::SshConnectsAs(profile.clone()));
    assert_eq!(two.here.keys(), Some(connects_as));
    let name = KeysTarget::Field(FieldId::SshName(profile));
    two.here.click_into(Some(name.clone()));
    assert_eq!(two.here.keys(), Some(name.clone()));
    let cancel = choices(&two.here).cancel.clone();
    two.press_here(&cancel);
    assert_ne!(two.here.keys(), Some(name), "gone with the choices");
}

#[test]
fn an_address_typed_by_hand_leaves_the_machine_its_own_name() {
    let mut two = over_ssh(&[]);
    let field = FieldId::SshTarget(ByteKey(two.laptop.profile()));
    two.here.type_into(&field, "person@10.0.0.7");
    let add = page(&two.here).add_typed.clone();
    two.press_here(&add);
    assert_eq!(choices(&two.here).name.words.text, "");
}

#[test]
fn a_machine_added_with_the_account_unticked_is_left_signed_out() {
    let mut two = over_ssh(&[]);
    two.laptop.sign_in(ADA);
    two.w.settle();
    two.chooses_the_studio();
    let sign_in = choices(&two.here)
        .sign_in
        .clone()
        .expect("the account is offered");
    assert_eq!(choices(&two.here).account.as_deref(), Some(ADA));
    assert!(sign_in.on);
    two.press_here(&sign_in.turn);
    let add = choices(&two.here).add.clone();
    two.press_here(&add);
    assert_eq!(listed(&two.here, "studio"), Some(DevicePlace::Paired));
    assert_eq!(page(&two.here).adding.as_ref().unwrap().account, None);
    assert_eq!(two.studio.signed_in_as(), None);
}

#[test]
fn a_device_nobody_answers_that_ssh_reaches_is_offered_adding_over_ssh() {
    let mut two = two();
    two.w.reaches_over_ssh(two.laptop, two.studio, &[]);
    two.go_here(DeskIntent::OpenPage(Page::Fleet));
    two.go_here(DeskIntent::OpenPage(Page::Devices));
    let pair = row(&two.here, "studio").pair.clone();
    two.w.cut(two.laptop, two.studio);
    two.press_here(&pair);
    two.w.advance(60_000);
    assert_eq!(ended(&two.here), PairEnd::Unreachable);
    let PairingStage::Ended { add_over_ssh, .. } = stage(&two.here).clone() else {
        unreachable!()
    };
    assert!(matches!(add_over_ssh, Offer::Ready(_)));
}

/// A computer and a phone on one network, neither paired, an app open on
/// each: the phone's keeps its own accounts. Each is signed in to the
/// account given before the two find each other.
fn computer_and_phone(
    computer_account: Option<&str>,
    phone_account: Option<&str>,
) -> (
    World,
    Machine,
    Machine,
    TestApp<DeskCore>,
    TestApp<DeskCore>,
) {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    let pixel = w.phone("pixel");
    for (machine, account) in [(laptop, computer_account), (pixel, phone_account)] {
        if let Some(email) = account {
            machine.sign_in(email);
        }
    }
    w.nearby(laptop, pixel);
    let computer = w.attach::<DeskCore>(laptop);
    let config = DeskConfig {
        holder: Holder::App,
        ..DeskConfig::default()
    };
    let mut phone = w.attach_with::<DeskCore>(pixel, config);
    phone.press_stale(DeskIntent::OpenPage(Page::Devices));
    w.settle();
    (w, laptop, pixel, computer, phone)
}

fn account(app: &TestApp<DeskCore>) -> &AccountView {
    app.screen()
        .pages
        .account
        .as_ref()
        .expect("there is a profile")
}

/// The phone asks the computer, and both people say the number matches.
fn phone_pairs(w: &mut World, computer: &mut TestApp<DeskCore>, phone: &mut TestApp<DeskCore>) {
    let pair = row(phone, "laptop").pair.clone();
    phone.press(&pair);
    w.settle();
    let yes = only_ask(computer).yes.clone();
    computer.press(&yes);
    w.settle();
    let PairingStage::Compare { yes, .. } = stage(phone).clone() else {
        panic!("the phone compares: {:?}", stage(phone));
    };
    phone.press(&yes);
    w.settle();
}

fn may_offer(app: &TestApp<DeskCore>) -> Option<(String, Offer)> {
    match account(app).offer.clone() {
        Some(SignInOfferView::MayMake {
            device_name, make, ..
        }) => Some((device_name, make)),
        _ => None,
    }
}

#[test]
fn a_new_phone_just_paired_with_a_signed_in_computer_is_offered_its_account() {
    let (mut w, _, pixel, mut computer, mut phone) = computer_and_phone(Some(ADA), None);
    phone_pairs(&mut w, &mut computer, &mut phone);
    let (name, make) = may_offer(&computer).expect("the computer may offer its account");
    assert_eq!(name, "pixel");
    computer.press(&make);
    w.settle();
    let Some(SignInOfferView::Received { accept, email, .. }) = account(&phone).offer.clone()
    else {
        panic!("the phone is offered: {:?}", account(&phone).offer);
    };
    assert_eq!(email, ADA);
    phone.press(&accept);
    w.settle();
    assert_eq!(pixel.signed_in_as().as_deref(), Some(ADA));
}

#[test]
fn a_phone_signed_out_is_offered_the_account_as_a_new_one_is() {
    let (mut w, _, pixel, mut computer, mut phone) = computer_and_phone(Some(ADA), Some(ADA));
    pixel.sign_out();
    w.settle();
    phone_pairs(&mut w, &mut computer, &mut phone);
    assert!(may_offer(&computer).is_some());
}

#[test]
fn a_computer_offers_nothing_to_a_phone_signed_in_already() {
    let (mut w, _, _, mut computer, mut phone) = computer_and_phone(Some(ADA), Some(ADA));
    phone_pairs(&mut w, &mut computer, &mut phone);
    assert_eq!(may_offer(&computer), None);
}

#[test]
fn a_signed_in_phone_offers_its_account_to_a_new_computer_it_just_paired() {
    let (mut w, _, _, mut computer, mut phone) = computer_and_phone(None, Some(ADA));
    phone_pairs(&mut w, &mut computer, &mut phone);
    let (name, _) = may_offer(&phone).expect("the phone may offer its account");
    assert_eq!(name, "laptop");
}

#[test]
fn taking_an_offer_from_a_device_out_of_reach_says_so_and_the_offer_stands() {
    let (mut w, laptop, pixel, mut computer, mut phone) = computer_and_phone(Some(ADA), None);
    phone_pairs(&mut w, &mut computer, &mut phone);
    let (_, make) = may_offer(&computer).expect("the computer may offer its account");
    computer.press(&make);
    w.settle();
    w.cut(laptop, pixel);
    let Some(SignInOfferView::Received { accept, .. }) = account(&phone).offer.clone() else {
        panic!("the phone is offered: {:?}", account(&phone).offer);
    };
    phone.press(&accept);
    w.settle();
    let Some(SignInOfferView::Received { failed, accept, .. }) = account(&phone).offer.clone()
    else {
        panic!("the offer stands: {:?}", account(&phone).offer);
    };
    assert_eq!(failed, Some(OfferFailure::OutOfReach));
    assert!(matches!(accept, Offer::Ready(_)));
    assert_eq!(pixel.signed_in_as(), None);
}

// --- notices ------------------------------------------------------------------

fn notices(app: &TestApp<DeskCore>) -> Vec<String> {
    let notices = app.screen().frame.notices.iter();
    notices.map(|notice| asks(notice).name.clone()).collect()
}

fn asks(notice: &DeskNotice) -> &AskView {
    match &notice.of {
        Noticed::Pairing(ask) => ask,
        Noticed::Command(_) => panic!("a device asks: {notice:?}"),
    }
}

#[test]
fn an_ask_that_comes_while_amux_is_not_in_front_is_noticed_until_it_is_over() {
    let mut two = two();
    two.here.host(HostNews::Active(false));
    two.studio_asks_the_laptop();
    assert_eq!(notices(&two.here), ["studio"]);
    let notice = asks(&two.here.screen().frame.notices[0]).clone();
    assert_eq!(notice.number, only_ask(&two.here).number);
    let put_away = page(&two.there).pairing.as_ref().unwrap().put_away.clone();
    two.press_there(&put_away);
    assert!(notices(&two.here).is_empty());
}

#[test]
fn an_ask_that_comes_while_amux_is_in_front_is_not_noticed_even_once_it_is_left() {
    let mut two = two();
    two.studio_asks_the_laptop();
    two.here.host(HostNews::Active(false));
    two.w.settle();
    assert!(notices(&two.here).is_empty());
}

#[test]
fn a_notice_opens_the_question_in_the_profile_it_asked_and_goes() {
    let mut two = two();
    let work = two.laptop.add_profile("work");
    two.w.nearby(work, two.studio);
    two.go_here(DeskIntent::Window(WindowAct::Close));
    two.here.host(HostNews::Active(false));
    let host = ByteKey(work.host_id());
    let pair = page(&two.there).rows.iter().find(|row| row.host == host);
    let pair = pair.expect("the work profile is listed").pair.clone();
    two.press_there(&pair);
    let notice = two.here.screen().frame.notices.clone();
    let [notice] = notice.as_slice() else {
        panic!("one ask is noticed: {notice:?}");
    };
    assert_eq!(asks(notice).other_profile.as_deref(), Some("work"));
    two.here.host(HostNews::Active(true));
    two.here.press(&notice.open);
    two.w.settle();
    let frame = &two.here.screen().frame;
    assert!(frame.windows.main);
    assert_eq!(frame.rail, Rail::Devices);
    assert!(frame.notices.is_empty());
    let devices = page(&two.here);
    assert_eq!(devices.profile, ByteKey(work.profile()));
    assert_eq!(devices.open, Some(ByteKey(two.studio.host_id())));
    assert!(matches!(stage(&two.here), PairingStage::Asked(_)));
}

/// The studio asks the laptop to pair, which opens the app there only for
/// that.
fn opened_for_an_ask() -> Two {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    let studio = w.machine("studio");
    w.nearby(laptop, studio);
    let mut there = w.attach::<DeskCore>(studio);
    there.press_stale(DeskIntent::OpenPage(Page::Devices));
    w.settle();
    let pair = row(&there, "laptop").pair.clone();
    there.press(&pair);
    w.settle();
    let config = DeskConfig {
        opened_for_ask: true,
        ..DeskConfig::default()
    };
    let mut here = w.attach_with::<DeskCore>(laptop, config);
    here.host(HostNews::Active(false));
    w.settle();
    Two {
        w,
        laptop,
        studio,
        here,
        there,
    }
}

#[test]
fn an_app_opened_only_for_an_ask_shows_no_window_and_quits_once_none_waits() {
    let mut two = opened_for_an_ask();
    assert!(!two.here.screen().frame.windows.main);
    assert_eq!(notices(&two.here), ["studio"]);
    two.here.effects();
    let put_away = page(&two.there).pairing.as_ref().unwrap().put_away.clone();
    two.press_there(&put_away);
    assert_eq!(two.here.effects(), [Effect::Quit]);
}

#[test]
fn an_app_opened_for_an_ask_whose_window_was_shown_stays() {
    let mut two = opened_for_an_ask();
    two.go_here(DeskIntent::Window(WindowAct::Show));
    two.here.effects();
    let put_away = page(&two.there).pairing.as_ref().unwrap().put_away.clone();
    two.press_there(&put_away);
    assert!(!two.here.effects().contains(&Effect::Quit));
}

#[test]
fn quitting_takes_back_every_notice() {
    let mut two = two();
    two.here.host(HostNews::Active(false));
    two.studio_asks_the_laptop();
    assert_eq!(notices(&two.here).len(), 1);
    two.here.host(HostNews::Quitting);
    assert!(notices(&two.here).is_empty());
}

#[test]
fn a_phone_paired_here_has_the_app_ask_to_notify_and_a_computer_does_not() {
    let (mut w, _, _, mut computer, mut phone) = computer_and_phone(None, None);
    computer.effects();
    phone_pairs(&mut w, &mut computer, &mut phone);
    w.settle();
    let asked = computer.effects();
    assert_eq!(
        asked
            .iter()
            .filter(|effect| **effect == Effect::AskToNotify)
            .count(),
        1,
        "{asked:?}"
    );

    let mut two = two();
    two.here.effects();
    two.studio_asks_the_laptop();
    let yes = only_ask(&two.here).yes.clone();
    two.press_here(&yes);
    let PairingStage::Compare { yes, .. } = stage(&two.there).clone() else {
        panic!("the studio compares");
    };
    two.press_there(&yes);
    assert_eq!(listed(&two.here, "studio"), Some(DevicePlace::Paired));
    assert!(!two.here.effects().contains(&Effect::AskToNotify));
}

// --- a computer that can run sandboxes ----------------------------------------------------

/// The laptop runs sandboxes, and SSH reaches a computer from it.
fn with_a_computer(says: Option<wire::SandboxesOnHost>) -> Two {
    let mut two = over_ssh_with(&[], Sandboxes::all_well);
    let atlas = two.w.server("atlas");
    if says.is_some() {
        atlas.says_of_sandboxes(says);
    }
    two.w.reaches_over_ssh(two.laptop, atlas, &[]);
    two.go_here(DeskIntent::OpenPage(Page::Usage));
    two.go_here(DeskIntent::OpenPage(Page::Devices));
    let ssh = &page(&two.here).ssh;
    let add = ssh.iter().find(|machine| machine.name == "atlas");
    let add = add.expect("the server is offered").add.clone();
    two.press_here(&add);
    let add = choices(&two.here).add.clone();
    two.press_here(&add);
    two
}

#[test]
fn a_computer_that_can_run_sandboxes_says_so_where_adding_it_ends() {
    let can = shown::offered("ada", wire::RootAccess::Password, "");
    let mut two = with_a_computer(Some(can));
    let adding = page(&two.here).adding.clone().unwrap();
    assert!(matches!(adding.end, Some(AddEnd::Added { .. })));
    two.press_here(&adding.sandboxes.expect("it can run them").set_up.act);
    let sheet = two.here.screen().pages.sandboxes_around.sheet.clone();
    assert_eq!(sheet.expect("it asks how much").title, "Set Up atlas");
    assert!(page(&two.here).adding.is_none(), "that is done with");
    assert_eq!(listed(&two.here, "atlas"), Some(DevicePlace::Paired));
}

/// Nothing turns up under what they were about to press.
#[test]
fn a_computer_that_says_nothing_of_sandboxes_ends_its_adding_a_little_later() {
    let mut two = with_a_computer(None);
    let adding = page(&two.here).adding.clone().unwrap();
    assert_eq!(adding.end, None);
    assert!(adding.put_away.ready().is_none());
    two.w.advance(6_000);
    let adding = page(&two.here).adding.clone().unwrap();
    assert!(matches!(adding.end, Some(AddEnd::Added { .. })));
    assert_eq!(adding.sandboxes, None);
}

#[test]
fn unpairing_a_server_says_that_its_sandboxes_stay() {
    let mut two = over_ssh_with(&[], Sandboxes::all_well);
    let atlas = two.w.server("atlas");
    two.w.pair(two.laptop, atlas);
    let asks = |two: &mut Two| {
        let unpair = row(&two.here, "atlas").unpair.clone();
        two.press_here(&unpair);
        let question = page(&two.here).unpair.clone().expect("it asks first");
        two.press_here(&question.cancel);
        question.sandboxes
    };
    two.w.settle();
    assert_eq!(asks(&mut two), None);
    two.laptop
        .sandboxes(|at| at.on_a_computer(atlas.host_id(), "atlas"));
    two.w.settle();
    assert_eq!(
        asks(&mut two).as_deref(),
        Some("Your 3 sandboxes stay on it.")
    );
}
