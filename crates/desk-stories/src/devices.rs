//! The Devices part: the device list, pairing, and adding a machine over
//! SSH, each as the core stands in front of devices that run in memory.

use app_core::devices::{
    AddEnd, AddFailed, AddStep, AddingView, AskView, DeviceRow, DevicesAct, DevicesView,
    PairingStage,
};
use app_core::kit::{HostNews, Kind};
use app_core::new_agent::NewAgentAct;
use app_core::sandboxes::SandboxesAct;
use app_core::{
    Act, AddStepState, DeviceLine, DevicePlace, FieldId, NotTaken, Offer, Page, PairEnd,
};
use app_desk::{DeskCore, DeskIntent, Rail};
use app_test::TestApp;
use app_world::{Machine, Sandboxes, World, shown};
use wire::{ByteKey, RootAccess};

use crate::desk::{Scene, Screens};

const MAC: &str = "Ada’s MacBook Pro";
const PHONE: &str = "Ada’s iPhone";
const ADA: &str = "ada@example.com";

pub const SCENES: &[Scene] = &[
    hosts,
    unpaired,
    empty,
    asking,
    name_taken,
    nobody,
    nobody_over_ssh,
    asked,
    asked_other_profile,
    adding_a_device,
    no_code,
    adding_over_ssh,
    adding_a_computer,
    unpairing_a_computer,
    coding_tools,
];

/// A person at their Mac with Devices in front.
struct List {
    w: World,
    mac: Machine,
    app: TestApp<DeskCore>,
}

impl List {
    fn open(mut w: World, mac: Machine) -> Self {
        let app = w.attach::<DeskCore>(mac);
        let mut list = Self { w, mac, app };
        list.go(DeskIntent::OpenPage(Page::Devices));
        assert_eq!(list.app.screen().frame.rail, Rail::Devices);
        list
    }

    fn go(&mut self, intent: impl Into<DeskIntent>) {
        self.app.press_stale(intent);
        self.w.settle();
    }

    fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    fn does(&mut self, act: DevicesAct) {
        let profile = ByteKey(self.mac.profile());
        self.go(Act::Devices(profile, act));
    }

    /// Types a reply to what ssh asks and sends it, without letting what
    /// comes of it happen.
    fn reply(&mut self, text: &str) {
        let field = FieldId::SshReply(ByteKey(self.mac.profile()));
        self.app.type_into(&field, text);
        let question = self.adding().question.expect("ssh asks");
        self.app.press(&question.send);
    }

    fn signs_in(&mut self, on: Machine, program: &str) {
        let act = SandboxesAct::SignInOn {
            device: ByteKey(on.host_id()),
            program: program.to_owned(),
        };
        self.go(Act::Sandboxes(ByteKey(self.mac.profile()), act));
    }

    fn page(&self) -> &DevicesView {
        page(&self.app)
    }

    fn row(&self, name: &str) -> DeviceRow {
        row(&self.app, name)
    }

    fn stage(&self) -> PairingStage {
        stage(&self.app)
    }

    fn asks(&self) -> &[AskView] {
        &self.app.screen().pages.devices_around.asks
    }

    fn adding(&self) -> AddingView {
        self.page()
            .adding
            .clone()
            .expect("a machine is being added")
    }

    fn places(&self) -> Vec<(&str, DevicePlace)> {
        let rows = &self.page().rows;
        rows.iter().map(|row| (&*row.name, row.place)).collect()
    }

    fn show(&mut self, screens: &Screens, name: &str) {
        screens.show(name, &mut self.w, &mut self.app);
    }
}

fn page(app: &TestApp<DeskCore>) -> &DevicesView {
    let pages = &app.screen().pages;
    pages.devices.as_ref().expect("the device list is open")
}

fn row(app: &TestApp<DeskCore>, name: &str) -> DeviceRow {
    let rows = &page(app).rows;
    let found = rows.iter().find(|row| row.name == name);
    found
        .cloned()
        .unwrap_or_else(|| panic!("{name} is listed: {rows:?}"))
}

fn stage(app: &TestApp<DeskCore>) -> PairingStage {
    let pairing = page(app).pairing.as_ref();
    pairing.expect("a pairing is on screen").stage.clone()
}

/// The Mac paired with build-box, the iPhone, and a studio that has been
/// off for a day; mini, on the network, is not paired.
fn paired() -> List {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    let build_box = w.machine("build-box");
    let phone = w.phone(PHONE);
    let studio = w.machine("Studio");
    let mini = w.machine("mini");
    w.pair(mac, build_box);
    w.pair(mac, phone);
    w.pair(mac, studio);
    w.cut(mac, studio);
    w.advance(26 * 60 * 60 * 1_000);
    w.nearby(mac, mini);
    List::open(w, mac)
}

/// The coding tools of a computer nobody sits at, signed in from the Mac;
/// and one whose keychain is locked.
fn coding_tools(screens: &Screens) {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    let atlas = w.machine("atlas");
    let studio = w.machine("Studio");
    w.pair(mac, atlas);
    w.pair(mac, studio);
    w.at_provider("claude", ADA, |account| account.plan = "Max".to_owned());
    shown::tools(atlas, ADA);
    mac.sandboxes(|at| at.on = true);
    atlas.says_of_sandboxes(Some(shown::offered("ada", wire::RootAccess::Free, "")));
    shown::tools(studio, ADA);
    let locked = wire::program_sign_in_card::State::Locked(true);
    studio.sandboxes(|at| {
        at.sign_ins.insert("claude".to_owned(), vec![locked]);
    });
    let mut list = List::open(w, mac);
    let open = list.row("atlas").open;
    list.press(&open);
    list.show(screens, "hosts.tools");
    let new_agent = list.row("atlas").new_agent;
    list.press(&new_agent);
    let codex = NewAgentAct::Agent("codex".to_owned());
    list.go(Act::NewAgent(ByteKey(mac.profile()), codex));
    list.show(screens, "new-agent.signed-out");
    list.go(DeskIntent::OpenPage(Page::Devices));
    list.signs_in(atlas, "codex");
    list.show(screens, "hosts.sign-in-code");
    list.signs_in(atlas, "claude");
    list.show(screens, "hosts.sign-in");
    list.signs_in(studio, "claude");
    list.show(screens, "hosts.sign-in-locked");
}

fn hosts(screens: &Screens) {
    let mut list = paired();
    assert_eq!(
        list.places(),
        [
            (MAC, DevicePlace::ThisDevice),
            (PHONE, DevicePlace::Paired),
            ("build-box", DevicePlace::Paired),
            ("Studio", DevicePlace::Paired),
            ("mini", DevicePlace::Ready),
        ]
    );
    assert_eq!(list.row("build-box").line, DeviceLine::Direct);
    assert_eq!(list.row("Studio").line, DeviceLine::Offline);
    assert!(list.row("Studio").last_seen_ms.is_some());
    list.show(screens, "hosts.list");

    // Two more turn up while the list is open, and one of them is put out
    // of sight.
    let laptop = list.w.machine("laptop");
    let lab = list.w.machine("lab-3");
    list.w.nearby(list.mac, laptop);
    list.w.nearby(list.mac, lab);
    let ignore = list.row("lab-3").ignore;
    list.press(&ignore);
    assert_eq!(list.row("lab-3").place, DevicePlace::Ignored);
    assert!(matches!(list.row("lab-3").restore, Offer::Ready(_)));
    assert!(list.row("laptop").new);
    assert!(matches!(list.row("laptop").pair, Offer::Ready(_)));
    list.show(screens, "hosts.ready");
    list.show(screens, "hosts.ignored");

    let unpair = list.row(PHONE).unpair;
    list.press(&unpair);
    let question = list.page().unpair.clone().expect("it asks first");
    assert_eq!(question.name, PHONE);
    assert!(!question.others.is_empty());
    list.show(screens, "hosts.unpair");

    let held = list.w.hold_request(&list.app, Kind::Unpair, list.mac);
    list.press(&question.unpair);
    list.w.lose(held);
    list.w.settle();
    let question = list.page().unpair.clone().expect("the question stays");
    assert_eq!(question.failed, Some(NotTaken::Lost));
    assert!(matches!(question.unpair, Offer::Ready(_)));
    list.show(screens, "hosts.unpair-failed");
}

/// Devices this Mac cannot talk to yet or any more: build-box asked to
/// pair and brought along the two it was paired with, nova on this network
/// and winvm, which has not connected since; old-studio unpaired the Mac.
fn unpaired(screens: &Screens) {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    let build_box = w.machine("build-box");
    let nova = w.machine("nova");
    let winvm = w.machine("winvm");
    let old_studio = w.machine("old-studio");
    w.pair(build_box, nova);
    w.pair(build_box, winvm);
    w.pair(mac, old_studio);
    old_studio.unpair(mac);
    w.nearby(mac, build_box);
    w.nearby(mac, nova);
    let mut there = w.attach::<DeskCore>(build_box);
    there.press_stale(DeskIntent::OpenPage(Page::Devices));
    let mut list = List::open(w, mac);
    // Which device brought one along is said until the person has looked at
    // the list, so the window is in the background as they are paired.
    list.app.host(HostNews::Active(false));

    let pair = row(&there, MAC).pair;
    there.press(&pair);
    list.w.settle();
    let ask = list.asks().first().cloned().expect("build-box asks");
    assert!(ask.others.on, "{ask:?}");
    list.press(&ask.yes);
    let PairingStage::Compare { yes, .. } = stage(&there) else {
        panic!("build-box compares: {:?}", stage(&there));
    };
    there.press(&yes);
    list.w.settle();

    assert_eq!(list.row("build-box").place, DevicePlace::Paired);
    assert_eq!(list.row("old-studio").line, DeviceLine::Unpaired);
    let nova = list.row("nova");
    assert_eq!(
        (nova.place, nova.introduced_by.as_deref()),
        (DevicePlace::Paired, Some("build-box"))
    );
    assert_eq!(list.row("winvm").line, DeviceLine::NotYet);
    list.show(screens, "hosts.unpaired");
}

fn empty(screens: &Screens) {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    let mut list = List::open(w, mac);
    assert_eq!(list.places(), [(MAC, DevicePlace::ThisDevice)]);
    assert!(!list.page().loading);
    list.show(screens, "hosts.empty");
}

/// The Mac paired with the iPhone and build-box, which a new device can be
/// paired with too, and a studio on its network that is not, with Devices
/// open on each computer.
fn studio_nearby() -> (List, Machine, TestApp<DeskCore>) {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    let phone = w.phone(PHONE);
    let build_box = w.machine("build-box");
    let studio = w.machine("Studio");
    w.pair(mac, phone);
    w.pair(mac, build_box);
    w.nearby(mac, studio);
    let mut there = w.attach::<DeskCore>(studio);
    there.press_stale(DeskIntent::OpenPage(Page::Devices));
    (List::open(w, mac), studio, there)
}

fn asking(screens: &Screens) {
    let (mut list, _, _there) = studio_nearby();
    let held = list.w.hold_request(&list.app, Kind::AskToPair, list.mac);
    let pair = list.row("Studio").pair;
    list.press(&pair);
    assert_eq!(list.stage(), PairingStage::Asking);
    list.show(screens, "pair.connecting");

    list.w.release(held);
    list.w.settle();
    let PairingStage::Compare {
        number,
        others,
        yes,
        ..
    } = list.stage()
    else {
        panic!("there is a number to compare: {:?}", list.stage());
    };
    assert!(number.is_some());
    assert_eq!(others.names.len(), 2, "{others:?}");
    list.show(screens, "pair.compare");

    list.press(&yes);
    assert!(matches!(list.stage(), PairingStage::Waiting { .. }));
    list.show(screens, "pair.waiting");
}

/// A device paired by the name of the Mac's own, with the list naming both.
fn name_taken(screens: &Screens) {
    let (mut list, studio, mut there) = studio_nearby();
    studio.change_settings(&wire::UpdateSettingsRequest {
        host_name: Some(MAC.to_owned()),
        ..wire::UpdateSettingsRequest::default()
    });
    list.w.settle();
    let ready = |list: &List| {
        let rows = &list.page().rows;
        let row = rows.iter().find(|row| row.place == DevicePlace::Ready);
        row.expect("the studio is on the network").pair.clone()
    };
    let pair = ready(&list);
    list.press(&pair);
    let asks = &there.screen().pages.devices_around.asks;
    let yes = asks.first().expect("the Mac asks").yes.clone();
    there.press(&yes);
    list.w.settle();
    let PairingStage::Compare { yes, .. } = list.stage() else {
        panic!("there is a number to compare: {:?}", list.stage());
    };
    list.press(&yes);
    assert_eq!(list.stage(), PairingStage::Paired);
    assert!(list.page().pairing.as_ref().unwrap().name_taken);
    list.show(screens, "pair.name-taken");
}

fn nobody(screens: &Screens) {
    let (mut list, _, _there) = studio_nearby();
    let pair = list.row("Studio").pair;
    list.press(&pair);
    list.w.advance(2 * 60 * 1_000 + 1_000);
    let PairingStage::Ended { why, try_again, .. } = list.stage() else {
        panic!("it ended: {:?}", list.stage());
    };
    assert_eq!(why, PairEnd::Unanswered);
    assert!(matches!(try_again, Offer::Ready(_)));
    list.show(screens, "pair.nobody");
}

fn nobody_over_ssh(screens: &Screens) {
    let (mut list, studio, _there) = studio_nearby();
    let mac = list.mac;
    list.w.reaches_over_ssh(mac, studio, &[]);
    // The machines SSH reaches are read as the list opens.
    list.go(DeskIntent::OpenPage(Page::Fleet));
    list.go(DeskIntent::OpenPage(Page::Devices));
    let pair = list.row("Studio").pair;
    list.w.cut(mac, studio);
    list.press(&pair);
    list.w.advance(60_000);
    let PairingStage::Ended {
        why, add_over_ssh, ..
    } = list.stage()
    else {
        panic!("it ended: {:?}", list.stage());
    };
    assert_eq!(why, PairEnd::Unreachable);
    assert!(matches!(add_over_ssh, Offer::Ready(_)));
    list.show(screens, "pair.nobody-over-ssh");
}

fn asked(screens: &Screens) {
    let (mut list, _, mut there) = studio_nearby();
    let pair = row(&there, MAC).pair;
    there.press(&pair);
    list.w.settle();
    let ask = list.asks().first().cloned().expect("the studio asks");
    assert_eq!(ask.name, "Studio");
    assert!(list.page().pairing.is_none());
    list.show(screens, "pair.asked");

    let open = list.row("Studio").pair;
    list.press(&open);
    let PairingStage::Asked(ask) = list.stage() else {
        panic!("its question opens: {:?}", list.stage());
    };
    assert!(matches!(ask.no, Offer::Ready(_)));
    assert!(matches!(ask.ignore, Offer::Ready(_)));
    list.show(screens, "pair.asked-open");
}

fn asked_other_profile(screens: &Screens) {
    let (mut list, studio, mut there) = studio_nearby();
    let work = list.mac.add_profile("work");
    list.w.nearby(work, studio);
    let host = ByteKey(work.host_id());
    let rows = &page(&there).rows;
    let work_row = rows.iter().find(|row| row.host == host);
    let pair = work_row.expect("the work profile is listed").pair.clone();
    there.press(&pair);
    list.w.settle();
    let ask = list.asks().first().cloned().expect("the studio asks");
    assert_eq!(ask.other_profile.as_deref(), Some("work"));
    list.press(&ask.yes);
    let ask = list.asks().first().cloned().expect("the ask waits");
    assert!(ask.waiting);
    list.show(screens, "pair.asked-other-profile");
}

/// The Mac paired with the iPhone and build-box, with nova reached over
/// SSH.
fn to_add() -> List {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    let phone = w.phone(PHONE);
    let build_box = w.machine("build-box");
    let nova = w.machine("nova");
    w.pair(mac, phone);
    w.pair(mac, build_box);
    w.reaches_over_ssh(mac, nova, &[]);
    List::open(w, mac)
}

fn adding_a_device(screens: &Screens) {
    let mut list = to_add();
    assert!(list.page().code.is_none());
    assert!(matches!(list.page().show_code, Offer::Ready(_)));
    assert_eq!(list.page().ssh.len(), 1);
    list.show(screens, "pair.add-closed");

    list.does(DevicesAct::ShowCode);
    let code = list.page().code.clone().expect("the code is on screen");
    assert!(code.link.is_some());
    assert_eq!(code.others.names, ["build-box"]);
    list.show(screens, "pair.add");
}

fn no_code(screens: &Screens) {
    let mut list = to_add();
    let _held = list.w.hold_reply(&list.app, Kind::Invite, list.mac);
    list.does(DevicesAct::ShowCode);
    let code = list
        .page()
        .code
        .clone()
        .expect("the code's place is on screen");
    assert_eq!(code.link, None);
    list.show(screens, "pair.add-no-code");
}

fn adding_over_ssh(screens: &Screens) {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    let phone = w.phone(PHONE);
    let nova = w.machine("nova");
    w.pair(mac, phone);
    mac.sign_in(ADA);
    w.reaches_over_ssh(mac, nova, &[("ada@nova’s password:", "hunter2")]);
    let mut list = List::open(w, mac);
    let offered = list.page().ssh.first().cloned().expect("nova is offered");
    assert_eq!(offered.name, "nova");
    list.show(screens, "add.machine");

    list.press(&offered.add);
    let choices = list.page().choosing.clone().expect("its choices are open");
    assert!(choices.sign_in.is_some());
    list.show(screens, "add.choices");

    list.press(&choices.add);
    let adding = list.adding();
    let question = adding.question.clone().expect("ssh asks");
    assert!(question.secret);
    assert_eq!(adding.steps[0].state, AddStepState::Now);
    assert_eq!(
        adding.steps.last().map(|step| step.step),
        Some(AddStep::SignIn)
    );
    list.show(screens, "add.question");

    list.reply("123456");
    list.w.settle();
    let adding = list.adding();
    let Some(AddEnd::Failed { step, why }) = adding.end else {
        panic!("it failed: {:?}", adding.end);
    };
    assert_eq!(step, AddStep::Connect);
    assert!(matches!(why, AddFailed::Said(_)));
    assert!(matches!(adding.again, Offer::Ready(_)));
    list.show(screens, "add.failed");

    list.press(&adding.again);
    list.reply("hunter2");
    // Stopped part way, as it pairs.
    let pairing = |app: &TestApp<DeskCore>| {
        let adding = page(app).adding.as_ref();
        let adding = adding.filter(|adding| adding.end.is_none());
        adding.is_some_and(|adding| {
            let mut steps = adding.steps.iter();
            steps.any(|step| step.step == AddStep::Pair && step.state == AddStepState::Now)
        })
    };
    while !pairing(&list.app) {
        assert!(list.w.step(), "adding came to rest before it paired");
    }
    let states: Vec<_> = list.adding().steps.iter().map(|step| step.state).collect();
    assert_eq!(
        states,
        [
            AddStepState::Done,
            AddStepState::Done,
            AddStepState::Done,
            AddStepState::Now,
            AddStepState::Next,
        ]
    );
    list.show(screens, "add.steps");

    list.w.settle();
    let adding = list.adding();
    assert!(
        matches!(adding.end, Some(AddEnd::Added { .. })),
        "{:?}",
        adding.end
    );
    assert_eq!(list.row("nova").place, DevicePlace::Paired);
    list.show(screens, "add.done");
}

/// One that can run sandboxes says so where adding it ends.
fn adding_a_computer(screens: &Screens) {
    let mut w = World::new(1);
    let (mac, atlas) = (w.machine(MAC), w.server("atlas"));
    mac.sign_in(ADA);
    mac.sandboxes(Sandboxes::all_well);
    atlas.says_of_sandboxes(Some(shown::offered("ada", RootAccess::Password, "")));
    w.reaches_over_ssh(mac, atlas, &[]);
    let mut list = List::open(w, mac);
    let offered = list.page().ssh.first().cloned().expect("atlas is offered");
    list.press(&offered.add);
    let choices = list.page().choosing.clone().expect("its choices are open");
    list.press(&choices.add);
    list.w.settle();
    list.show(screens, "add.done-computer");
}

fn unpairing_a_computer(screens: &Screens) {
    let mut w = World::new(1);
    let (mac, atlas) = (w.machine(MAC), w.server("atlas"));
    w.pair(mac, atlas);
    mac.sandboxes(|at| at.on_a_computer(atlas.host_id(), "atlas"));
    atlas.says_of_sandboxes(Some(shown::held(|_| {})));
    let mut list = List::open(w, mac);
    let unpair = list.row("atlas").unpair;
    list.press(&unpair);
    list.show(screens, "hosts.unpair-computer");
}
