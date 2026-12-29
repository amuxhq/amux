//! The Agents tab: first run, no agents, busy fleet, families/subagents,
//! search/filtering, signed out, large text, settled, and what stands over
//! the list.

use app_core::accounts::Standing;
use app_core::devices::DevicesAct;
use app_core::fleet::{FleetAct, NoAgents};
use app_core::kit::{HostNews, Kind, LocalNetwork, Notifying};
use app_core::network::Sight;
use app_core::{Act, DeviceLine, FieldId, RowState};
use app_phone::{PhoneConfig, PhoneIntent, PhonePage};
use app_world::{Step, World};
use wire::ByteKey;

use crate::pocket::{
    ADA, BarePhone, HOUR, MAC, MINUTE, PHONE, Pocket, Scene, Screens, asks_to_run, finishes,
    qr_link_for, repositories, said, titled, works,
};

pub const SCENES: &[Scene] = &[
    first_run,
    no_agents,
    busy_and_friends,
    unsent,
    subagents,
    signed_out,
    kept_away,
    not_started,
];

/// A phone paired with nothing, which can run agents in the cloud.
fn first_run_in_the_cloud() -> Pocket {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    phone.sandboxes(|at| at.on = true);
    Pocket::at(w, phone, PhoneConfig::android())
}

fn first_run(screens: &Screens) {
    // 1. fleet.first-run: unpaired, signed in, one nearby machine found.
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    phone.sign_in(ADA);
    w.nearby(phone, mac);
    phone.sandboxes(|at| at.on = true);
    let mut p = Pocket::at(w, phone, PhoneConfig::android());
    let list = p
        .app
        .screen()
        .pages
        .fleet
        .as_ref()
        .expect("fleet is on screen");
    assert_eq!(list.nothing, Some(NoAgents::None { paired: false }));
    p.write(screens, "fleet.first-run");

    // 2. fleet.first-run-looking: unpaired, signed in, nothing nearby after patience.
    let mut p = first_run_in_the_cloud();
    p.phone.sign_in(ADA);
    p.w.advance(4_500);
    let net = p
        .app
        .screen()
        .pages
        .network
        .as_ref()
        .expect("network is shown");
    assert_eq!(net.sight, Sight::Looking);
    assert!(net.found_nothing);
    p.write(screens, "fleet.first-run-looking");

    // 3. fleet.first-run-refused: unpaired, local network refused.
    let mut p = Pocket::alone(PhoneConfig::android());
    p.phone.sign_in(ADA);
    p.host(HostNews::LocalNetwork(LocalNetwork::Denied));
    let net = p
        .app
        .screen()
        .pages
        .network
        .as_ref()
        .expect("network is shown");
    assert!(matches!(net.sight, Sight::Refused { .. }));
    p.write(screens, "fleet.first-run-refused");

    // 4. fleet.first-run-signed-out: unpaired, no account, nothing nearby.
    let mut p = Pocket::alone(PhoneConfig::android());
    p.w.advance(4_500);
    let list = p
        .app
        .screen()
        .pages
        .fleet
        .as_ref()
        .expect("fleet is on screen");
    assert_eq!(list.nothing, Some(NoAgents::None { paired: false }));
    p.write(screens, "fleet.first-run-signed-out");

    // 5. fleet.first-run-on-the-account-free: unpaired, free plan, relay-only candidate.
    let relay = wire::Host {
        host_id: b"relay".to_vec(),
        capabilities: Some(wire::HostCapabilities {
            cloud_relay: true,
            ..wire::HostCapabilities::default()
        }),
        ..Default::default()
    };
    let on_account = wire::HostEntry {
        host: Some(wire::Host {
            host_id: vec![2; 16],
            name: MAC.to_owned(),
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
    let mut bare = BarePhone::new(Some((ADA, wire::Tier::Free)), vec![on_account]);
    let devices = bare
        .app
        .screen()
        .pages
        .devices
        .as_ref()
        .expect("devices peek");
    assert!(
        devices
            .rows
            .iter()
            .any(|row| row.line == DeviceLine::NeedsPro)
    );
    bare.write(screens, "fleet.first-run-on-the-account-free");
}

fn no_agents(screens: &Screens) {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    phone.sign_in(ADA);
    w.pair(phone, mac);
    let mut p = Pocket::at(w, phone, PhoneConfig::android());
    let list = p
        .app
        .screen()
        .pages
        .fleet
        .as_ref()
        .expect("fleet is on screen");
    assert_eq!(list.nothing, Some(NoAgents::None { paired: true }));
    p.write(screens, "fleet.no-agents");
}

/// A day's agents on several machines (one away): needs you, working, idle,
/// a family, failed/exited, and settled.
fn make_busy(signed_in: bool) -> Pocket {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    let build_box = w.machine("build-box");
    let studio = w.machine("studio");
    if signed_in {
        phone.sign_in(ADA);
        w.at_account(ADA, |a| a.pays = true);
    }
    w.pair(phone, mac);
    w.pair(phone, build_box);
    w.pair(phone, studio);
    repositories(
        mac,
        &[
            "src/amux",
            "src/website",
            "src/console",
            "src/amuxcloud",
            "src/skills",
        ],
    );
    repositories(build_box, &["src/amuxcloud", "src/console"]);
    repositories(studio, &["src/amux"]);
    let mut p = Pocket::at(w, phone, PhoneConfig::android());

    let settled = [
        (
            mac,
            "src/amux",
            "Rename the crates",
            "Renamed all twelve; the build is green.",
        ),
        (
            mac,
            "src/website",
            "Draft the launch post",
            "The draft is in notes/launch.md.",
        ),
        (
            build_box,
            "src/amuxcloud",
            "Measure cold start",
            "Cold start is 410 ms on the M1.",
        ),
    ];
    for (at, folder, title, saying) in settled {
        let agent = titled(at, "claude", folder, title);
        finishes(at, &agent, title, saying);
        p.w.advance(MINUTE);
        let profile = p.profile();
        p.go(Act::Fleet(profile, FleetAct::Settle(agent)));
    }

    let failed = titled(mac, "claude", "src/amux", "Bump the toolchain");
    mac.say(&failed, "Bump the toolchain to the newest stable.");
    mac.agent_does(
        &failed,
        &[said("rustup was not found."), Step::Exit { code: 1 }],
    );
    p.w.advance(MINUTE);

    let pinned = titled(mac, "claude", "src/amux", "Ship 0.9.0");
    finishes(
        mac,
        &pinned,
        "Go through the release list for 0.9.0.",
        "Everything on the list is done but the App Store build.",
    );
    let profile = p.profile();
    p.go(Act::Fleet(profile, FleetAct::Pin(pinned)));
    p.w.advance(MINUTE);

    let review = titled(
        build_box,
        "claude",
        "src/amuxcloud",
        "Review the store migration",
    );
    finishes(
        build_box,
        &review,
        "Review the store migration.",
        "The migration is safe; two nits inside.",
    );
    p.w.advance(HOUR);

    let away = titled(studio, "claude", "src/amux", "Profile the phone build");
    works(studio, &away, "Profile the phone build's first frame.");
    p.w.advance(MINUTE);

    let settings = titled(build_box, "claude", "src/console", "Tidy the settings page");
    works(build_box, &settings, "Tidy the settings page.");
    for helper in ["settings-copy", "settings-layout"] {
        let helper = build_box.starts(&settings, build_box, helper);
        works(build_box, &helper, "Take your part of the settings page.");
    }
    p.w.advance(MINUTE);

    let first_frame = titled(mac, "codex", "src/amux", "Speed up the first frame");
    works(mac, &first_frame, "Find where the first frame's time goes.");
    p.w.advance(MINUTE);

    let explorer = titled(mac, "claude", "src/amux", "Tidy the file explorer");
    finishes(
        mac,
        &explorer,
        "Tidy the file explorer.",
        "Both sizes are in and the tests pass.",
    );
    p.w.advance(MINUTE);

    let notes = titled(mac, "claude", "src/website", "Write the release notes");
    works(
        mac,
        &notes,
        "Draft the release notes for 0.9.0 from the changelog.",
    );
    p.w.advance(MINUTE);

    let flaky = titled(mac, "claude", "src/amux", "Fix the flaky relay test");
    mac.say(&flaky, "The relay test fails one run in ten. Find out why.");
    mac.agent_does(
        &flaky,
        &[said("It looks like a race on reconnect."), asks_to_run()],
    );
    p.w.settle();

    p.w.cut(phone, studio);
    p.w.advance(MINUTE);
    assert_eq!(p.row_state(&flaky), RowState::NeedsYou);
    assert_eq!(p.row_state(&away), RowState::HostOffline);
    assert!(matches!(p.row_state(&failed), RowState::Exited(_)));
    p
}

fn busy_and_friends(screens: &Screens) {
    let mut p = make_busy(true);
    p.write(screens, "fleet.busy");
    p.write(screens, "fleet.large-text");

    // fleet.filter: narrowed to agents matching "relay"
    let search = FieldId::AgentSearch(p.profile());
    p.app.write_over(&search, "relay");
    p.w.settle();
    assert!(!p.app.screen().agents.is_empty());
    p.write(screens, "fleet.filter");

    // fleet.no-matches: narrowed to nothing
    p.app.write_over(&search, "zzzz-no-match");
    p.w.settle();
    let list = p
        .app
        .screen()
        .pages
        .fleet
        .as_ref()
        .expect("fleet is on screen");
    assert_eq!(list.nothing, Some(NoAgents::NoneFound));
    let show_all = list.show_all.clone();
    p.write(screens, "fleet.no-matches");

    // Clear search and open Settled page for fleet.settled extra story
    p.press(&show_all);
    p.go(PhoneIntent::Open(PhonePage::Settled));
    assert_eq!(p.settled_names().len(), 3);
    p.write(screens, "fleet.settled");
}

/// Messages begun to three agents and never sent, back at the list. The one
/// that failed says so rather than that something waits for it.
fn unsent(screens: &Screens) {
    let mut p = make_busy(true);
    let begun = [
        ("Ship 0.9.0", "Hold the App Store build until"),
        ("Tidy the file explorer", "Now do the same for"),
        ("Bump the toolchain", "Try it with"),
    ];
    for (title, words) in begun {
        let mut rows = p.app.screen().agents.iter();
        let row = rows.find(|row| row.row.card.name == title);
        let agent = row.expect("it is listed").row.card.agent.clone();
        let message = FieldId::Message(p.phone.chat(&agent));
        let profile = p.profile();
        p.go(Act::Fleet(profile, FleetAct::Open(agent)));
        p.app.type_into(&message, words);
        p.w.advance(2_000);
        p.back();
    }
    let rows = p.app.screen().agents.iter();
    let drafts = rows.filter(|row| row.row.card.draft).count();
    assert_eq!(drafts, begun.len());
    p.write(screens, "fleet.unsent");
}

fn subagents(screens: &Screens) {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    phone.sign_in(ADA);
    w.at_account(ADA, |a| a.pays = true);
    w.pair(phone, mac);
    repositories(mac, &["src/amux"]);
    let mut p = Pocket::at(w, phone, PhoneConfig::android());

    let parent = titled(mac, "claude", "src/amux", "Audit the pairing code");
    mac.say(&parent, "Audit the pairing code four ways at once.");
    mac.calls_inside(&parent, "Survey the relay's retry path");
    mac.calls_inside(&parent, "Check the Windows build");
    mac.asks_inside(&parent, "Check the Windows build", "windows");
    mac.calls_inside(&parent, "Find every INVALID_PIN reader");
    mac.ends_inside(&parent, "Find every INVALID_PIN reader");
    mac.calls_inside(&parent, "Read the pairing spec");
    p.w.settle();

    let other = titled(mac, "claude", "src/amux", "Tidy the file explorer");
    finishes(
        mac,
        &other,
        "Tidy the file explorer.",
        "Both sizes are in and the tests pass.",
    );
    p.w.settle();
    assert!(p.app.screen().agents.len() >= 2);
    p.write(screens, "fleet.subagents");
}

fn signed_out(screens: &Screens) {
    let mut p = make_busy(false);
    p.write(screens, "fleet.signed-out");
}

/// What keeps agents out of reach, or would tell of them, and can be mended.
fn kept_away(screens: &Screens) {
    let mut p = make_busy(true);
    p.host(HostNews::Notifying(Notifying::NotAsked));
    let notifications = &p.app.screen().pages.notifications;
    assert!(notifications.as_ref().is_some_and(|it| it.offer));
    p.write(screens, "fleet.notifications-offered");

    p.host(HostNews::Notifying(Notifying::Allowed));
    p.w.end_sign_ins(ADA);
    p.w.advance(MINUTE);
    let account = p.app.screen().pages.account.as_ref();
    let standing = account.map(|it| it.account.standing);
    assert_eq!(standing, Some(Standing::SignInAgain));
    p.write(screens, "fleet.sign-in-again");

    let studio = wire::HostEntry::trusted_host(
        vec![2; 16],
        "Studio",
        wire::trusted::Reach::Away(wire::Away {}),
    );
    let mut bare = BarePhone::new(Some((ADA, wire::Tier::Free)), vec![studio]);
    // With one paired, the list of agents hears of the devices only while
    // another is being paired.
    let profile = ByteKey(bare.profile.clone());
    let link = DevicesAct::PairByLink(qr_link_for(MAC));
    bare.go(Act::Devices(profile, link));
    let devices = bare.app.screen().pages.devices.as_ref();
    let mut rows = devices.expect("one is being paired").rows.iter();
    assert!(rows.any(|row| row.line == DeviceLine::Away));
    bare.write(screens, "fleet.device-away");
}

/// A message left in New Agent, and one that comes back there with nothing
/// started.
fn not_started(screens: &Screens) {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    phone.sign_in(ADA);
    w.at_account(ADA, |a| a.pays = true);
    w.pair(phone, mac);
    repositories(mac, &["src/amux"]);
    let mut p = Pocket::at(w, phone, PhoneConfig::android());
    let tidy = titled(mac, "claude", "src/amux", "Tidy the file explorer");
    let said = "Both sizes are in and the tests pass.";
    finishes(mac, &tidy, "Tidy the file explorer.", said);
    p.w.settle();

    p.go(PhoneIntent::Open(PhonePage::NewAgent));
    let page = p.app.screen().pages.new_agent.as_ref();
    let page = page.expect("New Agent is open");
    let folder = page.folder.as_ref().expect("one is chosen").path.clone();
    std::fs::rename(&folder, format!("{folder}-moved")).expect("it is moved away");
    let start = page.start.clone();
    let made = p.w.hold_request(&p.app, Kind::CreateAgent, mac);
    p.press(&start);
    // Written to the new agent while it was on its way.
    let top = p.app.screen().frame.stack.last();
    let chat = top
        .and_then(|at| at.page.chat())
        .expect("its chat is on top");
    let field = FieldId::Message(chat.clone());
    p.app
        .type_into(&field, "Find out why the first frame takes so long.");
    p.w.settle();
    p.back();
    p.w.release(made);
    p.w.settle();
    assert!(p.app.screen().frame.not_made.is_some());
    p.write(screens, "fleet.not-started");

    p.go(PhoneIntent::Open(PhonePage::NewAgent));
    p.write(screens, "new-agent.not-started");

    p.back();
    assert!(p.app.screen().frame.waiting.is_some());
    p.write(screens, "fleet.draft-in-new-agent");
}
