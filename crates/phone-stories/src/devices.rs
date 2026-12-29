//! The Devices tab: paired devices, ignored, unpaired, empty, network
//! refused, free plan relay-only, device page, and every pairing stage.

use app_core::devices::{DeviceRow, DevicesAct, DevicesView, PairingStage};
use app_core::kit::{HostNews, Kind, LocalNetwork};
use app_core::new_agent::NewAgentAct;
use app_core::sandboxes::SandboxesAct;
use app_core::{Act, DeviceLine, DevicePlace, Offer, PairEnd};
use app_phone::{PhoneConfig, PhoneCore, PhoneIntent, Tab};
use app_test::TestApp;
use app_world::{Machine, World, shown};
use wire::ByteKey;

use crate::pocket::{ADA, BarePhone, HOUR, MAC, PHONE, Pocket, Scene, Screens, qr_link_for};

pub const SCENES: &[Scene] = &[
    hosts,
    unpaired,
    empty_and_refused,
    on_the_account_free,
    asking_and_paired,
    nobody,
    unreachable,
    already_paired,
    needs_pro,
    scanned,
    needs_account,
    unpairing_a_computer,
    coding_tools,
];

fn open_devices(w: World, phone: Machine) -> Pocket {
    let mut p = Pocket::at(w, phone, PhoneConfig::android());
    p.go(PhoneIntent::Tab(Tab::Devices));
    assert_eq!(p.app.screen().frame.tab, Tab::Devices);
    p
}

fn page(app: &TestApp<PhoneCore>) -> &DevicesView {
    app.screen()
        .pages
        .devices
        .as_ref()
        .expect("the device list is open")
}

fn row(app: &TestApp<PhoneCore>, name: &str) -> DeviceRow {
    let rows = &page(app).rows;
    rows.iter()
        .find(|row| row.name == name)
        .cloned()
        .unwrap_or_else(|| panic!("{name} is listed: {rows:?}"))
}

fn stage(app: &TestApp<PhoneCore>) -> PairingStage {
    page(app)
        .pairing
        .as_ref()
        .expect("a pairing is on screen")
        .stage
        .clone()
}

/// The coding tools of a computer nobody sits at, signed in from the
/// phone; and one whose keychain is locked.
fn coding_tools(screens: &Screens) {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let atlas = w.machine("atlas");
    let studio = w.machine("Studio");
    phone.sign_in(ADA);
    w.pair(phone, atlas);
    w.pair(phone, studio);
    w.at_provider("claude", ADA, |account| account.plan = "Max".to_owned());
    shown::tools(atlas, ADA);
    phone.sandboxes(|at| at.on = true);
    atlas.says_of_sandboxes(Some(shown::offered("ada", wire::RootAccess::Free, "")));
    let locked = wire::program_sign_in_card::State::Locked(true);
    studio.sandboxes(|at| {
        at.sign_ins.insert("claude".to_owned(), vec![locked]);
    });
    let mut p = open_devices(w, phone);
    let open = row(&p.app, "atlas").open;
    p.press(&open);
    p.write(screens, "hosts.tools");
    let profile = ByteKey(phone.profile());
    let mut signs_in = |on: Machine, program: &str, name: &str| {
        let act = SandboxesAct::SignInOn {
            device: ByteKey(on.host_id()),
            program: program.to_owned(),
        };
        p.go(Act::Sandboxes(profile.clone(), act));
        p.write(screens, name);
    };
    signs_in(atlas, "codex", "hosts.sign-in-code");
    signs_in(atlas, "claude", "hosts.sign-in");
    signs_in(studio, "claude", "hosts.sign-in-locked");
    p.go(Act::Sandboxes(profile.clone(), SandboxesAct::PutAwaySheet));
    let new_agent = row(&p.app, "atlas").new_agent;
    p.press(&new_agent);
    let codex = NewAgentAct::Agent("codex".to_owned());
    p.go(Act::NewAgent(profile, codex));
    p.write(screens, "new-agent.signed-out");
}

fn hosts(screens: &Screens) {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    let build_box = w.machine("build-box");
    let studio = w.machine("Studio");
    let mini = w.machine("mini");
    phone.sign_in(ADA);
    w.at_account(ADA, |a| a.pays = true);
    mac.signs_in_to("claude", ADA);
    mac.signs_out_of("codex");
    w.pair(phone, mac);
    w.pair(phone, build_box);
    w.pair(phone, studio);
    w.cut(phone, studio);
    w.advance(26 * HOUR);
    w.nearby(phone, mini);
    let mut p = open_devices(w, phone);

    assert_eq!(row(&p.app, MAC).line, DeviceLine::Direct);
    assert_eq!(row(&p.app, "Studio").line, DeviceLine::Offline);
    assert_eq!(row(&p.app, "mini").place, DevicePlace::Ready);
    p.write(screens, "hosts.list");
    p.write(screens, "hosts.large-text");

    // host.page: open Mac's device details page
    let open = row(&p.app, MAC).open;
    p.press(&open);
    assert_eq!(page(&p.app).open, Some(ByteKey(mac.host_id())));
    p.write(screens, "host.page");
    let add_device = page(&p.app).add_device.clone();
    p.press(&add_device);

    // hosts.ignored: two more nearby, ignore lab-3
    let laptop = p.w.machine("laptop");
    let lab = p.w.machine("lab-3");
    p.w.nearby(phone, laptop);
    p.w.nearby(phone, lab);
    let ignore = row(&p.app, "lab-3").ignore;
    p.press(&ignore);
    assert_eq!(row(&p.app, "lab-3").place, DevicePlace::Ignored);
    assert!(matches!(row(&p.app, "lab-3").restore, Offer::Ready(_)));
    p.write(screens, "hosts.ignored");
}

fn unpaired(screens: &Screens) {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let build_box = w.machine("build-box");
    let nova = w.machine("nova");
    let winvm = w.machine("winvm");
    let old_studio = w.machine("old-studio");
    w.pair(build_box, nova);
    w.pair(build_box, winvm);
    w.pair(phone, old_studio);
    old_studio.unpair(phone);
    w.nearby(phone, build_box);
    w.nearby(phone, nova);

    let mut there = Pocket::at(w, build_box, PhoneConfig::android());
    there.go(PhoneIntent::Tab(Tab::Devices));
    let mut app = there
        .w
        .attach_with::<PhoneCore>(phone, PhoneConfig::android());
    let profile = ByteKey(phone.profile());
    app.press_stale(Act::Accounts(app_core::accounts::AccountsAct::Switch(
        profile,
    )));
    app.press_stale(PhoneIntent::Tab(Tab::Devices));
    there.w.settle();
    app.host(HostNews::Active(false));

    // Phone asks build-box to pair; build-box brings nova and winvm along.
    let pair = row(&app, "build-box").pair;
    app.press(&pair);
    there.w.settle();
    let ask = there
        .app
        .screen()
        .pages
        .devices_around
        .asks
        .first()
        .cloned()
        .expect("phone asks build-box");
    there.press(&ask.yes);
    let PairingStage::Compare { yes, .. } = stage(&app) else {
        panic!("phone compares: {:?}", stage(&app));
    };
    app.press(&yes);
    there.w.settle();

    // Put away the paired sheet so the devices list itself is on screen.
    let put_away = page(&app)
        .pairing
        .as_ref()
        .expect("paired")
        .put_away
        .clone();
    app.press(&put_away);
    there.w.settle();

    assert_eq!(row(&app, "build-box").place, DevicePlace::Paired);
    assert_eq!(row(&app, "old-studio").line, DeviceLine::Unpaired);
    assert_eq!(row(&app, "winvm").line, DeviceLine::NotYet);
    screens.write("hosts.unpaired", &mut there.w, &mut app);
}

fn empty_and_refused(screens: &Screens) {
    let mut p = Pocket::alone(PhoneConfig::android());
    p.go(PhoneIntent::Tab(Tab::Devices));
    assert!(!page(&p.app).loading);
    p.write(screens, "hosts.empty");

    p.host(HostNews::LocalNetwork(LocalNetwork::Denied));
    p.write(screens, "hosts.network-refused");
}

fn on_the_account_free(screens: &Screens) {
    let relay = wire::Host {
        host_id: b"relay".to_vec(),
        capabilities: Some(wire::HostCapabilities {
            cloud_relay: true,
            ..wire::HostCapabilities::default()
        }),
        ..Default::default()
    };
    let paired_mac = wire::HostEntry::trusted_host(
        vec![2; 16],
        MAC,
        wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Local)),
    );
    let far_studio = wire::HostEntry {
        host: Some(wire::Host {
            host_id: vec![3; 16],
            name: "Studio".to_owned(),
            platform: wire::Platform::Macos as i32,
            ..Default::default()
        }),
        standing: Some(wire::host_entry::Standing::Candidate(wire::Candidate {
            announced_by: vec![relay],
            needs_pro: true,
            ..Default::default()
        })),
        ..Default::default()
    };
    let mut bare = BarePhone::new(Some((ADA, wire::Tier::Free)), vec![paired_mac, far_studio]);
    bare.go(PhoneIntent::Tab(Tab::Devices));
    assert_eq!(row(&bare.app, "Studio").line, DeviceLine::NeedsPro);
    bare.write(screens, "hosts.on-the-account-free");
}

fn studio_nearby() -> (Pocket, Machine, TestApp<PhoneCore>) {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    let build_box = w.machine("build-box");
    let studio = w.machine("Studio");
    w.pair(phone, mac);
    w.pair(phone, build_box);
    w.nearby(phone, studio);
    let mut there = w.attach_with::<PhoneCore>(studio, PhoneConfig::android());
    let profile = ByteKey(studio.profile());
    there.press_stale(Act::Accounts(app_core::accounts::AccountsAct::Switch(
        profile,
    )));
    there.press_stale(PhoneIntent::Tab(Tab::Devices));
    let p = open_devices(w, phone);
    (p, studio, there)
}

fn asking_and_paired(screens: &Screens) {
    let (mut p, _, mut there) = studio_nearby();
    let held = p.w.hold_request(&p.app, Kind::AskToPair, p.phone);
    let pair = row(&p.app, "Studio").pair;
    p.press(&pair);
    assert_eq!(stage(&p.app), PairingStage::Asking);
    p.write(screens, "pair.connecting");

    p.w.release(held);
    p.w.settle();
    let PairingStage::Compare {
        number,
        others,
        yes,
        ..
    } = stage(&p.app)
    else {
        panic!("compare: {:?}", stage(&p.app));
    };
    assert!(number.is_some());
    assert_eq!(others.names.len(), 2, "{others:?}");
    p.write(screens, "pair.compare");

    p.press(&yes);
    assert!(matches!(stage(&p.app), PairingStage::Waiting { .. }));
    p.write(screens, "pair.waiting");

    let ask = there
        .screen()
        .pages
        .devices_around
        .asks
        .first()
        .cloned()
        .expect("studio sees ask");
    there.press(&ask.yes);
    p.w.settle();
    assert_eq!(stage(&p.app), PairingStage::Paired);
    p.write(screens, "pair.paired");
}

fn nobody(screens: &Screens) {
    let (mut p, _, _there) = studio_nearby();
    let pair = row(&p.app, "Studio").pair;
    p.press(&pair);
    p.w.advance(2 * 60 * 1_000 + 1_000);
    let PairingStage::Ended { why, try_again, .. } = stage(&p.app) else {
        panic!("ended: {:?}", stage(&p.app));
    };
    assert_eq!(why, PairEnd::Unanswered);
    assert!(matches!(try_again, Offer::Ready(_)));
    p.write(screens, "pair.nobody");
}

fn unreachable(screens: &Screens) {
    let (mut p, studio, _there) = studio_nearby();
    let pair = row(&p.app, "Studio").pair;
    p.w.cut(p.phone, studio);
    p.press(&pair);
    p.w.advance(60_000);
    let PairingStage::Ended { why, .. } = stage(&p.app) else {
        panic!("ended: {:?}", stage(&p.app));
    };
    assert_eq!(why, PairEnd::Unreachable);
    p.write(screens, "pair.unreachable");
}

fn already_paired(screens: &Screens) {
    let laptop = wire::HostEntry {
        host: Some(wire::Host {
            host_id: vec![4; 16],
            name: "laptop".to_owned(),
            platform: wire::Platform::Macos as i32,
            ..Default::default()
        }),
        standing: Some(wire::host_entry::Standing::Candidate(wire::Candidate {
            addrs: vec!["192.168.1.20:4000".to_owned()],
            ..Default::default()
        })),
        ..Default::default()
    };
    let mut bare = BarePhone::new(Some((ADA, wire::Tier::Pro)), vec![laptop]);
    bare.go(PhoneIntent::Tab(Tab::Devices));
    let pair = row(&bare.app, "laptop").pair;
    bare.press(&pair);
    bare.fail_ask_to_pair(
        wire::pairing_error::Reason::AlreadyPaired,
        "Already paired with laptop. Unpair it first.",
    );
    assert!(matches!(
        stage(&bare.app),
        PairingStage::Ended {
            why: PairEnd::AlreadyPaired { .. },
            ..
        }
    ));
    bare.write(screens, "pair.already-paired");
}

fn needs_pro(screens: &Screens) {
    let relay = wire::Host {
        host_id: b"relay".to_vec(),
        capabilities: Some(wire::HostCapabilities {
            cloud_relay: true,
            ..wire::HostCapabilities::default()
        }),
        ..Default::default()
    };
    let laptop = wire::HostEntry {
        host: Some(wire::Host {
            host_id: vec![5; 16],
            name: "laptop".to_owned(),
            platform: wire::Platform::Macos as i32,
            ..Default::default()
        }),
        standing: Some(wire::host_entry::Standing::Candidate(wire::Candidate {
            announced_by: vec![relay],
            ..Default::default()
        })),
        ..Default::default()
    };
    let mut bare = BarePhone::new(Some((ADA, wire::Tier::Free)), vec![laptop]);
    bare.go(PhoneIntent::Tab(Tab::Devices));
    let pair = row(&bare.app, "laptop").pair;
    bare.press(&pair);
    bare.fail_ask_to_pair(
        wire::pairing_error::Reason::NeedsPro,
        "laptop is only reachable through amux’s relay, which needs Pro.",
    );
    let PairingStage::Ended { why, get_pro, .. } = stage(&bare.app) else {
        panic!("ended: {:?}", stage(&bare.app));
    };
    assert_eq!(why, PairEnd::NeedsPro);
    assert!(matches!(get_pro, Offer::Ready(_)));
    bare.write(screens, "pair.needs-pro");
}

fn scanned(screens: &Screens) {
    // pair.scanned: Studio shows code, phone scans it (no number to compare)
    let (mut p, studio, mut there) = studio_nearby();
    let studio_profile = ByteKey(studio.profile());
    there.press_stale(Act::Devices(studio_profile.clone(), DevicesAct::ShowCode));
    p.w.settle();
    let link = page(&there)
        .code
        .as_ref()
        .and_then(|c| c.link.clone())
        .expect("code link is up");
    let phone_profile = p.profile();
    p.go(Act::Devices(
        phone_profile.clone(),
        DevicesAct::PairByLink(link.clone()),
    ));
    let PairingStage::Compare { number, .. } = stage(&p.app) else {
        panic!("compare scanned: {:?}", stage(&p.app));
    };
    assert_eq!(number, None);
    p.write(screens, "pair.scanned");

    // Put away so the code stays usable for the next check, then close it on studio
    p.go(Act::Devices(
        phone_profile.clone(),
        DevicesAct::PutAwayPairing,
    ));
    there.press_stale(Act::Devices(studio_profile, DevicesAct::CloseCode));
    p.w.settle();
    p.go(Act::Devices(phone_profile, DevicesAct::PairByLink(link)));
    let PairingStage::Ended { why, .. } = stage(&p.app) else {
        panic!("code used: {:?}", stage(&p.app));
    };
    assert_eq!(why, PairEnd::CodeUsed);
    p.write(screens, "pair.scanned-used");

    // pair.scanned-unreachable: Studio shows code, cut network, phone scans
    let (mut p, studio, mut there) = studio_nearby();
    let studio_profile = ByteKey(studio.profile());
    there.press_stale(Act::Devices(studio_profile, DevicesAct::ShowCode));
    p.w.settle();
    let link = page(&there)
        .code
        .as_ref()
        .and_then(|c| c.link.clone())
        .expect("code link is up");
    p.w.cut(p.phone, studio);
    let phone_profile = p.profile();
    p.go(Act::Devices(phone_profile, DevicesAct::PairByLink(link)));
    p.w.advance(60_000);
    let PairingStage::Ended { why, .. } = stage(&p.app) else {
        panic!("unreachable: {:?}", stage(&p.app));
    };
    assert_eq!(why, PairEnd::Unreachable);
    p.write(screens, "pair.scanned-unreachable");
}

fn needs_account(screens: &Screens) {
    let mut bare = BarePhone::new(None, Vec::new());
    bare.go(PhoneIntent::Tab(Tab::Devices));
    let profile = ByteKey(bare.profile.clone());
    let link = qr_link_for(MAC);
    bare.go(Act::Devices(profile, DevicesAct::PairByLink(link)));
    bare.fail_ask_to_pair(
        wire::pairing_error::Reason::NeedsPro,
        "Sign in to pair through the relay.",
    );
    assert_eq!(page(&bare.app).pairing.as_ref().expect("pairing").name, MAC);
    bare.write(screens, "pair.needs-account");
}

fn unpairing_a_computer(screens: &Screens) {
    let mut w = World::new(1);
    let (phone, atlas) = (w.phone(PHONE), w.server("atlas"));
    w.pair(phone, atlas);
    phone.sandboxes(|at| at.on_a_computer(atlas.host_id(), "atlas"));
    atlas.says_of_sandboxes(Some(shown::held(|_| {})));
    let mut p = Pocket::at(w, phone, PhoneConfig::android());
    p.go(PhoneIntent::Tab(Tab::Devices));
    let unpair = row(&p.app, "atlas").unpair;
    p.press(&unpair);
    p.write(screens, "hosts.unpair-computer");
}
