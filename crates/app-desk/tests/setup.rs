//! Setting up a computer the first time amux opens on it, and what home
//! offers of it afterwards.

use app_core::accounts::{AccountView, AccountsAct, Holder, OfferFailure, SignInOfferView};
use app_core::devices::{DevicesAct, DevicesView, PairingStage};
use app_core::kit::{KeysTarget, Kind};
use app_core::settings::SettingsAct;
use app_core::setup::{
    SetupAct, SetupAgentState, SetupHome, SetupPairing, SetupPairingWay, SetupRepositories,
    SetupScreen, SetupSignIn, SetupStepView, SetupView,
};
use app_core::{Act, FieldId, HomeCard, Offer, Page, SetupOrder, SetupStep, Why};
use app_desk::{DeskConfig, DeskCore, DeskIntent};
use app_test::TestApp;
use app_world::{Machine, World};
use wire::ByteKey;

const ADA: &str = "ada@example.com";

/// A laptop nobody has set up, with the app just opened on it.
struct Setting {
    w: World,
    laptop: Machine,
    desk: TestApp<DeskCore>,
}

fn first_run() -> Setting {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    laptop.first_run();
    laptop.sandboxes(|at| at.on = true);
    let desk = w.attach::<DeskCore>(laptop);
    w.settle();
    Setting { w, laptop, desk }
}

/// The same, with a phone on the same network and its devices open.
struct WithPhone {
    s: Setting,
    pixel: Machine,
    phone: TestApp<DeskCore>,
}

fn with_phone(laptop_account: Option<&str>, phone_account: Option<&str>) -> WithPhone {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    laptop.first_run();
    let pixel = w.phone("pixel");
    for (machine, account) in [(laptop, laptop_account), (pixel, phone_account)] {
        if let Some(email) = account {
            machine.sign_in(email);
        }
    }
    w.nearby(laptop, pixel);
    let desk = w.attach::<DeskCore>(laptop);
    let config = DeskConfig {
        holder: Holder::App,
        ..DeskConfig::default()
    };
    let mut phone = w.attach_with::<DeskCore>(pixel, config);
    phone.press_stale(DeskIntent::OpenPage(Page::Devices));
    w.settle();
    WithPhone {
        s: Setting { w, laptop, desk },
        pixel,
        phone,
    }
}

fn page(app: &TestApp<DeskCore>) -> &SetupView {
    app.screen()
        .pages
        .setup
        .as_ref()
        .expect("setting up is wanted")
}

fn step(app: &TestApp<DeskCore>) -> &SetupStepView {
    page(app).step.as_ref().expect("a step is on show")
}

fn at(app: &TestApp<DeskCore>) -> Option<SetupStep> {
    page(app).step.as_ref().map(|step| step.step)
}

fn pairing(app: &TestApp<DeskCore>) -> &SetupPairing {
    match &step(app).screen {
        SetupScreen::PairPhone(pairing) => pairing,
        other => panic!("the pairing step is on show: {other:?}"),
    }
}

fn signing_in(app: &TestApp<DeskCore>) -> &SetupSignIn {
    match &step(app).screen {
        SetupScreen::SignIn(sign_in) => sign_in,
        other => panic!("the sign-in step is on show: {other:?}"),
    }
}

fn repositories(app: &TestApp<DeskCore>) -> &SetupRepositories {
    match &step(app).screen {
        SetupScreen::Repositories(repositories) => repositories,
        other => panic!("the repositories step is on show: {other:?}"),
    }
}

fn past(app: &mut TestApp<DeskCore>) {
    let step = step(app);
    let offer = match step.later {
        Offer::Ready(_) => step.later.clone(),
        _ => step.next.clone(),
    };
    app.press(&offer);
}

fn home(app: &TestApp<DeskCore>) -> &SetupHome {
    assert_eq!(at(app), None, "setting up is over");
    &page(app).home
}

fn account(app: &TestApp<DeskCore>) -> &AccountView {
    app.screen()
        .pages
        .account
        .as_ref()
        .expect("there is a profile")
}

fn devices(app: &TestApp<DeskCore>) -> &DevicesView {
    app.screen()
        .pages
        .devices
        .as_ref()
        .expect("devices are open")
}

impl Setting {
    fn profile(&self) -> ByteKey {
        ByteKey(self.laptop.profile())
    }

    fn does(&mut self, act: SetupAct) {
        let profile = self.profile();
        self.desk.press_stale(Act::Setup(profile, act));
        self.w.settle();
    }

    fn press(&mut self, offer: &Offer) {
        self.desk.press(offer);
        self.w.settle();
    }

    fn later(&mut self) {
        let later = step(&self.desk).later.clone();
        self.press(&later);
    }

    fn next(&mut self) {
        let next = step(&self.desk).next.clone();
        self.press(&next);
    }

    /// Goes past the step choosing nothing: puts it off, or goes on from
    /// Welcome, which cannot be put off.
    fn past(&mut self) {
        past(&mut self.desk);
        self.w.settle();
    }

    /// Goes past each step on the way to this one.
    fn walk_to(&mut self, wanted: SetupStep) {
        while at(&self.desk) != Some(wanted) {
            assert!(at(&self.desk).is_some(), "{wanted:?} came on the way");
            self.past();
        }
    }

    fn walk_home(&mut self) {
        while at(&self.desk).is_some() {
            self.past();
        }
    }

    fn signs_in(&mut self) {
        let sign_in = signing_in(&self.desk).sign_in.clone();
        self.press(&sign_in);
        self.w.approve_sign_in(ADA);
    }

    fn name_field(&self) -> FieldId {
        FieldId::SetupName(self.profile())
    }
}

impl WithPhone {
    /// The phone scans the code on the pairing step, and its person says
    /// yes.
    fn phone_scans(&mut self) {
        let link = pairing(&self.s.desk).code.clone().expect("a code is up");
        self.phone_does(DevicesAct::PairByLink(link));
        let yes = match &devices(&self.phone).pairing.as_ref().unwrap().stage {
            PairingStage::Compare { yes, .. } => yes.clone(),
            other => panic!("the phone is pairing: {other:?}"),
        };
        self.phone.press(&yes);
        self.s.w.settle();
    }

    /// The phone asks the laptop to pair.
    fn phone_asks(&mut self) {
        let rows = &devices(&self.phone).rows;
        let row = rows
            .iter()
            .find(|row| row.name == "laptop")
            .expect("listed");
        let pair = row.pair.clone();
        self.phone.press(&pair);
        self.s.w.settle();
    }

    fn phone_does(&mut self, act: DevicesAct) {
        let profile = ByteKey(self.pixel.profile());
        self.phone.press_stale(Act::Devices(profile, act));
        self.s.w.settle();
    }

    /// Pairs the phone on the pairing step, by its code.
    fn pairs(&mut self) {
        self.s.walk_to(SetupStep::PairPhone);
        self.phone_scans();
    }
}

// --- opening and order ------------------------------------------------------

#[test]
fn a_first_run_opens_setting_up_at_welcome_which_cannot_be_put_off_and_it_takes_the_window() {
    let s = first_run();
    let welcome = step(&s.desk);
    assert_eq!(
        (welcome.step, welcome.part, welcome.order),
        (SetupStep::Welcome, 1, SetupOrder::PhoneFirst)
    );
    // Welcome is gone on from, never put off.
    assert_eq!(welcome.later, Offer::Hidden);
    let pages = &s.desk.screen().pages;
    assert!(pages.fleet.is_none() && pages.new_agent.is_none());
}

#[test]
fn putting_each_step_off_walks_the_phone_first_and_home_offers_to_finish_them() {
    let mut s = first_run();
    let mut walked = Vec::new();
    while let Some(step) = at(&s.desk) {
        walked.push(step);
        s.past();
    }
    // Nothing is asked about staying reachable without a phone, where amux
    // has nothing to start at login.
    assert_eq!(
        walked,
        [
            SetupStep::Welcome,
            SetupStep::PairPhone,
            SetupStep::SignIn,
            SetupStep::Repositories
        ]
    );
    assert_eq!(
        home(&s.desk).finish.as_ref().map(|it| it.steps.len()),
        Some(3)
    );
    assert!(s.desk.screen().pages.fleet.is_some());
}

#[test]
fn a_step_put_off_does_not_open_by_itself_again_and_the_next_launch_resumes_after_it() {
    let mut s = first_run();
    s.next();
    s.later();
    let desk = s.w.relaunch(s.desk);
    s.w.settle();
    assert_eq!(at(&desk), Some(SetupStep::SignIn));
}

#[test]
fn finishing_later_walks_only_the_steps_still_open() {
    let mut s = first_run();
    s.walk_home();
    s.laptop.sign_in(ADA);
    s.w.settle();
    let finish = home(&s.desk).finish.clone().expect("it offers to finish");
    assert_eq!(finish.steps.len(), 2);
    s.press(&finish.finish);
    let mut walked = Vec::new();
    while let Some(step) = at(&s.desk) {
        walked.push(step);
        s.later();
    }
    assert_eq!(walked, [SetupStep::PairPhone, SetupStep::Repositories]);
}

#[test]
fn dismissing_the_offer_to_finish_takes_it_off_every_client_until_another_step_opens() {
    let mut s = first_run();
    s.laptop.sign_in(ADA);
    let mut other = s.w.attach::<DeskCore>(s.laptop);
    s.w.settle();
    s.walk_home();
    let finish = home(&s.desk).finish.clone().expect("it offers to finish");
    s.press(&finish.dismiss);
    assert_eq!(home(&s.desk).finish, None);
    // The other app opened setting up too; it is put off there as well.
    while at(&other).is_some() {
        past(&mut other);
        s.w.settle();
    }
    assert_eq!(home(&other).finish, None);
    s.laptop.sign_out();
    s.w.settle();
    assert_eq!(
        home(&s.desk).finish.as_ref().map(|it| it.steps.len()),
        Some(1)
    );
}

#[test]
fn a_step_done_on_another_client_is_not_asked_again() {
    let mut s = first_run();
    s.laptop.sign_in(ADA);
    s.w.settle();
    s.walk_to(SetupStep::PairPhone);
    s.later();
    assert_eq!(at(&s.desk), Some(SetupStep::Repositories));
}

#[test]
fn a_sign_in_from_another_client_moves_the_sign_in_step_on() {
    let mut s = first_run();
    s.walk_to(SetupStep::SignIn);
    s.laptop.sign_in(ADA);
    s.w.settle();
    assert_eq!(at(&s.desk), Some(SetupStep::Repositories));
}

#[test]
fn another_profile_asks_only_for_its_own_phone_and_account() {
    let mut s = first_run();
    s.next();
    s.walk_to(SetupStep::Repositories);
    s.next();
    assert_eq!(at(&s.desk), None);
    let work = s.laptop.add_profile("work");
    s.desk
        .press_stale(Act::Accounts(AccountsAct::Switch(ByteKey(work.profile()))));
    s.w.settle();
    let mut walked = Vec::new();
    while let Some(step) = at(&s.desk) {
        walked.push(step);
        s.later();
    }
    assert_eq!(walked, [SetupStep::PairPhone, SetupStep::SignIn]);
}

// --- welcome and staying reachable --------------------------------------------

#[test]
fn the_computer_is_renamed_from_welcome_for_paired_devices_to_call_it() {
    let mut s = first_run();
    let field = s.name_field();
    s.desk.write_over(&field, "studio mac");
    s.next();
    assert_eq!(s.laptop.settings().host_name, "studio mac");
    assert_eq!(at(&s.desk), Some(SetupStep::PairPhone));
}

#[test]
fn welcome_gives_the_name_the_keyboard_once() {
    let mut s = first_run();
    let Some(KeysTarget::Field(FieldId::SetupName(profile))) = s.desk.keys() else {
        panic!("the name has the keys: {:?}", s.desk.keys());
    };
    // The person puts them elsewhere, and typing there brings nothing back.
    s.desk.click_into(Some(KeysTarget::Other));
    s.desk
        .press_stale(Act::Setup(profile, SetupAct::Reports(true)));
    s.w.settle();
    assert_eq!(s.desk.keys(), Some(KeysTarget::Other));
}

#[test]
fn escape_leaves_the_name_as_it_was() {
    let mut s = first_run();
    let was = s.laptop.settings().host_name;
    let field = s.name_field();
    s.desk.write_over(&field, "studio mac");
    s.does(SetupAct::KeepName);
    assert_eq!(s.desk.written(&field).text, was);
}

#[test]
fn a_name_being_typed_is_not_replaced_by_one_given_elsewhere() {
    let mut s = first_run();
    let field = s.name_field();
    s.desk.write_over(&field, "mine");
    s.laptop.change_settings(&wire::UpdateSettingsRequest {
        host_name: Some("theirs".to_owned()),
        ..wire::UpdateSettingsRequest::default()
    });
    s.w.settle();
    assert_eq!(s.desk.written(&field).text, "mine");
}

#[test]
fn going_past_welcome_leaves_reports_off_unless_they_were_chosen() {
    let mut s = first_run();
    s.next();
    assert!(!s.laptop.settings().auto_reports);
}

#[test]
fn welcome_says_by_itself_when_an_agent_program_signs_in() {
    let s = first_run();
    let claude = |s: &Setting| {
        let SetupScreen::Welcome(welcome) = &step(&s.desk).screen else {
            panic!("welcome is on show");
        };
        let mut agents = welcome.agents.iter();
        agents
            .find(|agent| agent.provider == "claude")
            .map(|agent| agent.state.clone())
    };
    let mut s = s;
    let mut said = s.laptop.provider("claude").expect("it has Claude");
    said.signed_in = Some(false);
    s.laptop.says_of_provider(said.clone());
    s.w.settle();
    assert!(matches!(
        claude(&s),
        Some(SetupAgentState::SignedOut { .. })
    ));
    said.signed_in = Some(true);
    s.laptop.says_of_provider(said);
    s.w.settle();
    assert_eq!(claude(&s), Some(SetupAgentState::SignedIn));
}

#[test]
fn choices_that_cannot_be_saved_keep_the_step_say_why_and_stay() {
    let mut s = first_run();
    let field = s.name_field();
    s.desk.write_over(&field, "studio mac");
    let held = s.w.hold_request(&s.desk, Kind::UpdateSettings, s.laptop);
    s.next();
    s.w.lose(held);
    s.w.settle();
    let welcome = step(&s.desk);
    assert_eq!(welcome.step, SetupStep::Welcome);
    assert!(welcome.problem.is_some());
    assert_eq!(s.desk.written(&field).text, "studio mac");
}

#[test]
fn a_step_being_saved_cannot_be_put_off_or_confirmed_again() {
    let mut s = first_run();
    s.walk_to(SetupStep::Repositories);
    let held = s.w.hold_reply(&s.desk, Kind::AnswerSetup, s.laptop);
    s.next();
    let saving = step(&s.desk);
    assert_eq!(
        (&saving.later, &saving.next),
        (
            &Offer::Disabled(Why::Working),
            &Offer::Disabled(Why::Working)
        )
    );
    // A press that was on its way counts for nothing.
    s.does(SetupAct::Later);
    s.w.release(held);
    s.w.settle();
    assert_eq!(at(&s.desk), None);
    // Kept, not put off: only the phone and the account are left.
    assert_eq!(
        home(&s.desk).finish.as_ref().map(|it| it.steps.len()),
        Some(2)
    );
}

#[test]
fn a_phone_paired_moves_on_to_staying_awake_which_is_on_and_applied_only_on_going_on() {
    let mut p = with_phone(None, None);
    let was = p.s.laptop.settings().keep_awake;
    p.pairs();
    let reachable = step(&p.s.desk);
    assert_eq!(reachable.step, SetupStep::KeepReachable);
    assert_eq!(reachable.paired.as_deref(), Some("pixel"));
    let SetupScreen::KeepReachable(choices) = &reachable.screen else {
        unreachable!()
    };
    assert!(choices.keep_awake.on && choices.start_at_login.is_none());
    assert_eq!(choices.computer, "laptop");
    assert_eq!(p.s.laptop.settings().keep_awake, was);
    p.s.next();
    assert!(p.s.laptop.settings().keep_awake);
    assert_eq!(at(&p.s.desk), Some(SetupStep::SignIn));
}

// --- pairing ------------------------------------------------------------------

#[test]
fn the_pairing_step_shows_a_code_without_a_press_that_stops_working_once_left() {
    let mut p = with_phone(None, None);
    p.s.walk_to(SetupStep::PairPhone);
    let link = pairing(&p.s.desk).code.clone().expect("a code is up");
    assert_eq!(pairing(&p.s.desk).computer, "laptop");
    p.s.later();
    p.phone_does(DevicesAct::PairByLink(link));
    let stage = &devices(&p.phone).pairing.as_ref().unwrap().stage;
    assert!(matches!(stage, PairingStage::Ended { .. }), "{stage:?}");
}

#[test]
fn a_code_already_given_up_never_takes_the_place_of_the_newer_one() {
    let mut p = with_phone(None, None);
    let held = p.s.w.hold_reply(&p.s.desk, Kind::Invite, p.s.laptop);
    p.s.walk_to(SetupStep::PairPhone);
    assert_eq!(pairing(&p.s.desk).code, None);
    // Signing in takes the code down, and putting it off asks for another.
    let through = pairing(&p.s.desk).through_account.clone();
    p.s.press(&through);
    p.s.later();
    let code = pairing(&p.s.desk).code.clone().expect("a new code");
    p.s.w.release(held);
    p.s.w.settle();
    assert_eq!(pairing(&p.s.desk).code, Some(code));
}

#[test]
fn a_phone_that_asks_takes_the_place_of_the_code_and_no_brings_the_code_back() {
    let mut p = with_phone(None, None);
    p.s.walk_to(SetupStep::PairPhone);
    p.phone_asks();
    let ask = pairing(&p.s.desk).ask.clone().expect("the phone asks");
    assert_eq!(ask.name, "pixel");
    assert!(!ask.number.is_empty());
    p.s.press(&ask.no);
    let after = pairing(&p.s.desk);
    assert!(after.ask.is_none() && after.code.is_some());
    assert_eq!(at(&p.s.desk), Some(SetupStep::PairPhone));
}

#[test]
fn a_phone_that_asked_on_another_step_is_told_there_and_asks_on_the_pairing_step() {
    let mut p = with_phone(None, None);
    p.phone_asks();
    assert_eq!(at(&p.s.desk), Some(SetupStep::Welcome));
    let asks = &p.s.desk.screen().pages.devices_around.asks;
    assert_eq!(asks.len(), 1);
    p.s.next();
    assert!(pairing(&p.s.desk).ask.is_some());
}

#[test]
fn a_yes_that_does_not_pair_says_why_and_leaves_the_code_up() {
    let mut p = with_phone(None, None);
    p.s.walk_to(SetupStep::PairPhone);
    p.phone_asks();
    let yes = pairing(&p.s.desk).ask.clone().unwrap().yes;
    let held = p.s.w.hold_request(&p.s.desk, Kind::AnswerAsk, p.s.laptop);
    p.s.press(&yes);
    p.s.w.lose(held);
    p.s.w.settle();
    assert_eq!(p.s.desk.screen().pages.devices_around.failed.len(), 1);
    assert!(pairing(&p.s.desk).code.is_some());
    assert_eq!(at(&p.s.desk), Some(SetupStep::PairPhone));
}

#[test]
fn a_computer_that_pairs_on_the_phone_step_is_named_and_a_new_code_goes_up() {
    let mut s = first_run();
    let studio = s.w.machine("studio");
    s.w.nearby(s.laptop, studio);
    let mut there = s.w.attach::<DeskCore>(studio);
    there.press_stale(DeskIntent::OpenPage(Page::Devices));
    s.w.settle();
    s.walk_to(SetupStep::PairPhone);
    let link = pairing(&s.desk).code.clone().unwrap();
    there.press_stale(Act::Devices(
        ByteKey(studio.profile()),
        DevicesAct::PairByLink(link.clone()),
    ));
    s.w.settle();
    let PairingStage::Compare { yes, .. } = devices(&there).pairing.clone().unwrap().stage else {
        panic!("the studio is pairing");
    };
    there.press(&yes);
    s.w.settle();
    let after = pairing(&s.desk);
    assert_eq!(after.other_paired.as_deref(), Some("studio"));
    assert!(after.code.as_ref().is_some_and(|code| *code != link));
    assert_eq!(at(&s.desk), Some(SetupStep::PairPhone));
}

#[test]
fn a_phone_paired_from_another_client_moves_the_pairing_step_on_there() {
    let mut p = with_phone(None, None);
    let mut other = p.s.w.attach::<DeskCore>(p.s.laptop);
    p.s.w.settle();
    p.s.walk_to(SetupStep::PairPhone);
    while at(&other) != Some(SetupStep::PairPhone) {
        let later = step(&other).later.clone();
        other.press(&later);
        p.s.w.settle();
    }
    p.phone_scans();
    assert_eq!(at(&other), Some(SetupStep::KeepReachable));
}

#[test]
fn what_keeps_a_phone_from_finding_the_computer_comes_forward_after_half_a_minute() {
    let mut p = with_phone(None, None);
    p.s.walk_to(SetupStep::PairPhone);
    let pairing_now = pairing(&p.s.desk);
    assert!(!pairing_now.way_round);
    assert!(matches!(pairing_now.show_way_round, Offer::Ready(_)));
    p.s.w.advance(30_000);
    assert!(pairing(&p.s.desk).way_round);
}

#[test]
fn pairing_through_the_account_signs_in_first_then_pairs_through_it() {
    let mut p = with_phone(None, None);
    p.s.walk_to(SetupStep::PairPhone);
    let through = pairing(&p.s.desk).through_account.clone();
    p.s.press(&through);
    assert_eq!(at(&p.s.desk), Some(SetupStep::SignIn));
    p.s.signs_in();
    let after = pairing(&p.s.desk);
    assert_eq!(after.way, SetupPairingWay::ThroughAccount { free: true });
    assert_eq!(after.code, None);
}

#[test]
fn putting_the_account_off_on_the_way_round_brings_the_code_back_for_a_phone_nearby() {
    let mut p = with_phone(None, None);
    p.s.walk_to(SetupStep::PairPhone);
    let through = pairing(&p.s.desk).through_account.clone();
    p.s.press(&through);
    let later = step(&p.s.desk).later.clone();
    p.s.desk.press(&later);
    let way = |s: &Setting| pairing(&s.desk).way.clone();
    assert_eq!(way(&p.s), SetupPairingWay::AccountPutOff, "at once");
    p.s.w.settle();
    let after = pairing(&p.s.desk);
    assert_eq!(after.way, SetupPairingWay::AccountPutOff);
    assert!(after.code.is_some());
    assert!(matches!(after.through_account, Offer::Ready(_)));
}

#[test]
fn pairing_through_the_account_after_putting_it_off_opens_signing_in() {
    let mut s = first_run();
    s.walk_home();
    let finish = home(&s.desk).finish.clone().unwrap();
    s.press(&finish.finish);
    s.walk_to(SetupStep::PairPhone);
    let through = pairing(&s.desk).through_account.clone();
    s.press(&through);
    assert_eq!(at(&s.desk), Some(SetupStep::SignIn));
}

// --- the account --------------------------------------------------------------

#[test]
fn cancelling_a_sign_in_keeps_the_step_and_does_not_put_it_off() {
    let mut s = first_run();
    s.walk_to(SetupStep::SignIn);
    let sign_in = signing_in(&s.desk).sign_in.clone();
    s.press(&sign_in);
    let cancel = account(&s.desk)
        .signing_in
        .clone()
        .expect("under way")
        .cancel;
    s.press(&cancel);
    assert_eq!(at(&s.desk), Some(SetupStep::SignIn));
    let desk = s.w.relaunch(s.desk);
    s.w.settle();
    assert_eq!(at(&desk), Some(SetupStep::SignIn));
}

#[test]
fn signing_in_with_the_phone_just_paired_ticked_offers_it_the_account() {
    let mut p = with_phone(None, None);
    p.pairs();
    p.s.next();
    let also = signing_in(&p.s.desk)
        .also
        .clone()
        .expect("the phone is named");
    assert_eq!((also.name.as_str(), also.tick.on), ("pixel", true));
    p.s.signs_in();
    let offer = account(&p.phone).offer.clone();
    assert!(
        matches!(&offer, Some(SignInOfferView::Received { email, .. }) if email == ADA),
        "{offer:?}"
    );
    assert_eq!(at(&p.s.desk), Some(SetupStep::Repositories));
}

#[test]
fn unticked_the_phone_just_paired_is_not_offered_the_account() {
    let mut p = with_phone(None, None);
    p.pairs();
    p.s.next();
    let tick = signing_in(&p.s.desk).also.clone().unwrap().tick.turn;
    p.s.press(&tick);
    p.s.signs_in();
    assert_eq!(account(&p.phone).offer, None);
    assert_eq!(account(&p.s.desk).offer, None);
    assert_eq!(at(&p.s.desk), Some(SetupStep::Repositories));
}

#[test]
fn a_signed_out_phone_paired_on_a_signed_in_computer_is_asked_about_once() {
    let mut p = with_phone(Some(ADA), None);
    p.pairs();
    p.s.next();
    let asked = signing_in(&p.s.desk);
    assert!(asked.signed_in);
    let Some(SignInOfferView::MayMake {
        make, device_name, ..
    }) = asked.offer.clone()
    else {
        panic!("the phone may be offered the account: {asked:?}");
    };
    assert_eq!(device_name, "pixel");
    p.s.press(&make);
    assert!(matches!(
        account(&p.phone).offer,
        Some(SignInOfferView::Received { .. })
    ));
    assert_eq!(at(&p.s.desk), Some(SetupStep::Repositories));
}

#[test]
fn a_phone_that_goes_quiet_once_paired_is_offered_the_account_once_it_says_it_has_none() {
    let mut p = with_phone(Some(ADA), None);
    p.s.walk_to(SetupStep::PairPhone);
    let link = pairing(&p.s.desk).code.clone().expect("a code is up");
    p.phone_does(DevicesAct::PairByLink(link));
    let stage = &devices(&p.phone).pairing.as_ref().unwrap().stage;
    let PairingStage::Compare { yes, .. } = stage else {
        panic!("the phone is pairing: {stage:?}");
    };
    let yes = yes.clone();
    p.phone.press(&yes);
    // The computer hears of the pairing and nothing more.
    p.s.w.step();
    p.s.w.cut(p.s.laptop, p.pixel);
    assert_eq!(at(&p.s.desk), Some(SetupStep::PairPhone));
    p.s.w.advance(3_000);
    p.s.next();
    // Nothing is offered to one that may have an account already.
    assert_eq!(at(&p.s.desk), Some(SetupStep::Repositories));
    assert_eq!(account(&p.s.desk).offer, None);
    p.s.w.mend(p.s.laptop, p.pixel);
    p.s.w.settle();
    p.s.walk_home();
    let offer = account(&p.s.desk).offer.clone();
    assert!(
        matches!(&offer, Some(SignInOfferView::MayMake { device_name, .. }) if device_name == "pixel"),
        "{offer:?}"
    );
}

#[test]
fn an_account_a_paired_phone_offers_is_named_on_the_sign_in_step() {
    let mut p = with_phone(None, Some(ADA));
    p.pairs();
    let Some(SignInOfferView::MayMake { make, .. }) = account(&p.phone).offer.clone() else {
        panic!("the phone may offer its account");
    };
    p.phone.press(&make);
    p.s.w.settle();
    p.s.next();
    let offer = signing_in(&p.s.desk).offer.clone();
    assert!(
        matches!(&offer, Some(SignInOfferView::Received { email, .. }) if email == ADA),
        "{offer:?}"
    );
}

#[test]
fn accepting_an_offer_from_a_phone_out_of_reach_says_so_and_the_offer_stands() {
    let mut p = with_phone(None, Some(ADA));
    p.pairs();
    let Some(SignInOfferView::MayMake { make, .. }) = account(&p.phone).offer.clone() else {
        panic!("the phone may offer its account");
    };
    p.phone.press(&make);
    p.s.w.settle();
    p.s.next();
    p.s.w.cut(p.s.laptop, p.pixel);
    p.s.w.settle();
    let Some(SignInOfferView::Received { accept, .. }) = signing_in(&p.s.desk).offer.clone() else {
        panic!("the offer is named");
    };
    p.s.press(&accept);
    p.s.w.advance(60_000);
    let Some(SignInOfferView::Received { failed, .. }) = signing_in(&p.s.desk).offer.clone() else {
        panic!("the offer stands");
    };
    assert_eq!(failed, Some(OfferFailure::OutOfReach));
}

#[test]
fn an_offer_turned_down_is_not_asked_about_again() {
    let mut p = with_phone(None, Some(ADA));
    p.pairs();
    let Some(SignInOfferView::MayMake { make, .. }) = account(&p.phone).offer.clone() else {
        panic!("the phone may offer its account");
    };
    p.phone.press(&make);
    p.s.w.settle();
    p.s.next();
    let Some(SignInOfferView::Received { decline, .. }) = signing_in(&p.s.desk).offer.clone()
    else {
        panic!("the offer is named");
    };
    p.s.press(&decline);
    p.s.w.cut(p.s.laptop, p.pixel);
    p.s.w.mend(p.s.laptop, p.pixel);
    p.s.w.settle();
    assert_eq!(signing_in(&p.s.desk).offer, None);
}

// --- repositories -------------------------------------------------------------

/// A laptop whose person ran agents outside amux in two folders.
fn used_outside() -> Setting {
    let s = first_run();
    found(&s, "code/app");
    found(&s, "code/site");
    s
}

/// Somebody ran an agent outside amux in this folder.
fn found(s: &Setting, folder: &str) {
    s.laptop.write(&format!("{folder}/README.md"), "hello");
    s.laptop.used_outside(folder);
}

fn path(s: &Setting, folder: &str) -> String {
    let mut out = s.laptop.home();
    for part in folder.split('/').filter(|part| !part.is_empty()) {
        out.push(part);
    }
    out.to_string_lossy().into_owned()
}

fn rows(s: &Setting) -> Vec<(String, bool)> {
    let rows = repositories(&s.desk).rows.iter();
    rows.map(|row| (row.path.clone(), row.tick.on)).collect()
}

#[test]
fn repositories_offers_the_folders_used_outside_amux_ticked_and_keeps_those_left_ticked() {
    let mut s = used_outside();
    s.walk_to(SetupStep::Repositories);
    let (app, site) = (path(&s, "code/app"), path(&s, "code/site"));
    assert_eq!(rows(&s), [(site.clone(), true), (app.clone(), true)]);
    s.does(SetupAct::Tick {
        path: app,
        on: false,
    });
    s.next();
    assert_eq!(s.laptop.settings().repositories, [site]);
    assert_eq!(at(&s.desk), None);
}

#[test]
fn a_repository_offered_wears_the_mark_its_checkout_draws_everywhere() {
    let mut s = first_run();
    s.laptop.repo("code/app");
    found(&s, "code/app");
    found(&s, "code/notes");
    s.w.settle();
    s.walk_to(SetupStep::Repositories);
    let marks = repositories(&s.desk).rows.iter();
    let marks: Vec<_> = marks
        .map(|row| row.mark.as_ref().map(|mark| mark.name.as_str()))
        .collect();
    // Outside Git there is no checkout to draw it from.
    assert_eq!(marks, [None, Some("app")]);
}

#[test]
fn the_last_step_offers_sandboxes_where_this_computer_can_run_them() {
    let mut s = used_outside();
    s.walk_to(SetupStep::Repositories);
    assert_eq!(repositories(&s.desk).sandboxes, None);

    let mut s = used_outside();
    app_world::shown::offered_here(&mut s.w, s.laptop);
    s.walk_to(SetupStep::Repositories);
    let can = repositories(&s.desk).sandboxes.clone();
    let can = can.expect("this Mac can run sandboxes");
    s.desk.press(&can.set_up.act);
    s.w.settle();
    let sheet = s.desk.screen().pages.sandboxes_around.sheet.as_ref();
    assert_eq!(sheet.map(|it| it.title.as_str()), Some("Set Up This Mac"));
}

#[test]
fn a_folder_kept_already_is_not_asked_about() {
    let mut s = used_outside();
    let app = path(&s, "code/app");
    s.desk
        .press_stale(Act::Settings(SettingsAct::AddFolders(vec![app.clone()])));
    s.w.settle();
    s.walk_to(SetupStep::Repositories);
    assert!(rows(&s).iter().all(|(path, _)| *path != app));
}

#[test]
fn folders_found_after_the_step_opened_join_it_and_nothing_ticked_moves() {
    let mut s = first_run();
    found(&s, "code/app");
    s.w.settle();
    s.walk_to(SetupStep::Repositories);
    let app = path(&s, "code/app");
    s.does(SetupAct::Tick {
        path: app.clone(),
        on: false,
    });
    found(&s, "code/site");
    s.w.settle();
    assert_eq!(rows(&s), [(app, false), (path(&s, "code/site"), true)]);
}

#[test]
fn a_folder_added_that_is_listed_already_is_ticked_where_it_stands() {
    let mut s = used_outside();
    s.walk_to(SetupStep::Repositories);
    let app = path(&s, "code/app");
    s.does(SetupAct::Tick {
        path: app.clone(),
        on: false,
    });
    s.does(SetupAct::AddFolder(format!("{app}/")));
    assert_eq!(rows(&s), [(path(&s, "code/site"), true), (app, true)]);
}

#[test]
fn recent_chats_in_the_folders_ticked_are_offered_to_be_brought_in() {
    let mut s = used_outside();
    s.laptop
        .has_chats_outside(&[("code/app", 4), ("code/site", 9)]);
    s.w.settle();
    s.walk_to(SetupStep::Repositories);
    let offered = |s: &Setting| {
        let step = repositories(&s.desk);
        (
            step.recent_chats,
            step.bring_in.as_ref().map(|tick| tick.on),
        )
    };
    assert_eq!(offered(&s), (10, Some(true)), "the ten newest");
    s.does(SetupAct::Tick {
        path: path(&s, "code/site"),
        on: false,
    });
    assert_eq!(offered(&s), (4, Some(true)));
    s.does(SetupAct::Tick {
        path: path(&s, "code/app"),
        on: false,
    });
    assert_eq!(offered(&s), (0, None));
}

#[test]
fn a_folder_that_cannot_be_kept_keeps_the_step_and_says_why() {
    let mut s = first_run();
    s.walk_to(SetupStep::Repositories);
    s.does(SetupAct::AddFolder("not/a/full/path".to_owned()));
    s.next();
    assert_eq!(at(&s.desk), Some(SetupStep::Repositories));
    assert!(step(&s.desk).problem.is_some());
    assert_eq!(rows(&s), [("not/a/full/path".to_owned(), true)]);
}

// --- home afterwards ----------------------------------------------------------

fn phone_card(app: &TestApp<DeskCore>) -> Option<(String, Offer)> {
    home(app).cards.iter().find_map(|card| match &card.card {
        HomeCard::TryFromPhone { phone } => Some((phone.clone(), card.dismiss.clone())),
        HomeCard::Trial { .. } => None,
    })
}

#[test]
fn home_suggests_starting_an_agent_from_the_phone_paired() {
    let mut p = with_phone(None, None);
    p.pairs();
    p.s.walk_home();
    let (phone, _) = phone_card(&p.s.desk).expect("it suggests the phone");
    assert_eq!(phone, "pixel");
}

#[test]
fn a_card_dismissed_is_gone_for_good() {
    let mut p = with_phone(None, None);
    p.pairs();
    p.s.walk_home();
    let (_, dismiss) = phone_card(&p.s.desk).unwrap();
    p.s.press(&dismiss);
    let desk = p.s.w.relaunch(p.s.desk);
    p.s.w.settle();
    assert_eq!(phone_card(&desk), None);
}

#[test]
fn the_first_agent_started_from_the_phone_opens_on_the_computer_saying_where_it_came_from() {
    let mut p = with_phone(None, None);
    p.pairs();
    p.s.walk_home();
    p.s.laptop.write("web/.git/HEAD", "ref: refs/heads/main\n");
    p.s.laptop.agent_in("web-first", "~/web");
    p.phone.press_stale(DeskIntent::OpenPage(Page::NewAgent));
    p.s.w.settle();
    let new_agent = |phone: &TestApp<DeskCore>| {
        let page = phone
            .screen()
            .pages
            .new_agent
            .as_ref()
            .expect("new agent is open");
        page.clone()
    };
    let laptop = new_agent(&p.phone);
    let pick = laptop
        .devices
        .iter()
        .find(|at| at.name == "laptop")
        .unwrap()
        .pick
        .clone();
    p.phone.press(&pick);
    p.s.w.settle();
    let field = FieldId::NewAgent(ByteKey(p.pixel.profile()));
    p.phone.type_into(&field, "fix the login");
    let start = new_agent(&p.phone).start;
    p.phone.press(&start);
    p.s.w.settle();
    let started = home(&p.s.desk)
        .started
        .clone()
        .expect("it says where it came from");
    assert_eq!(started.device, "pixel");
    let agent = app_core::AgentKey {
        host: p.s.laptop.host_id(),
        agent: started.agent.0,
    };
    assert!(
        p.s.desk
            .screen()
            .chats
            .contains_key(&p.s.laptop.chat(&agent))
    );
    assert_eq!(phone_card(&p.s.desk), None);
    // An agent started before this launch is not announced again.
    let desk = p.s.w.relaunch(p.s.desk);
    p.s.w.settle();
    assert_eq!(home(&desk).started, None);
}

#[test]
fn the_trial_is_offered_once_an_agent_has_done_something_on_the_free_plan() {
    let mut s = first_run();
    s.w.at_account(ADA, |account| account.trial_days = Some(7));
    s.laptop.sign_in(ADA);
    s.w.settle();
    s.walk_home();
    let agent = s.laptop.agent("fix-login");
    s.laptop.say(&agent, "hello");
    s.laptop.agent_says(&agent, "hello yourself");
    s.w.settle();
    let trial = home(&s.desk).cards.iter().find_map(|card| match card.card {
        HomeCard::Trial { days } => Some((days, card.dismiss.clone())),
        HomeCard::TryFromPhone { .. } => None,
    });
    let (days, dismiss) = trial.expect("the trial is offered");
    assert_eq!(days, 7);
    s.press(&dismiss);
    assert!(home(&s.desk).cards.is_empty());
}
