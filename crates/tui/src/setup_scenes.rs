//! Onboarding and the settings screen as the storybook draws them: each
//! screen built from authored data through the screens' own calls, with
//! the keys a person would press, and no daemon behind it.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;
use ui_state::{Connection, FleetMsg, FleetState};
use ui_view::SetupStep;
use wire::inventory_event::Of;
use wire::{OnboardingStepId as Id, StepState};

use crate::Theme;
use crate::onboarding::Onboarding;
use crate::pair::{Offer, PairNews};
use crate::settings_screen::SettingsScreen;

/// When every scene is drawn, in Unix milliseconds.
pub const NOW: i64 = 1_800_000_000_000;

/// The phone of the scenes, as it names itself.
pub const PHONE: &str = "Jordan's iPhone";

/// One onboarding screen over the authored desk.
pub struct SetupScene {
    pub onboarding: Onboarding,
    pub fleet: FleetState,
}

impl SetupScene {
    pub fn draw(&mut self, frame: &mut Frame<'_>, area: Rect, theme: Theme) {
        self.onboarding.draw(frame, area, None, theme);
    }

    /// The pairing it holds moves on.
    pub fn news(&mut self, news: PairNews) {
        let _ = self.onboarding.pair_news(news, &self.fleet, NOW);
    }

    /// A key pressed on the screen, as the person would press it.
    pub fn key(&mut self, key: impl Into<KeyEvent>) {
        let _ = self.onboarding.key(key.into(), &self.fleet);
    }
}

/// The settings screen.
pub struct SettingsScene {
    pub screen: SettingsScreen,
}

impl SettingsScene {
    pub fn draw(&mut self, frame: &mut Frame<'_>, area: Rect, theme: Theme) {
        self.screen.draw(frame, area, None, theme);
    }

    pub fn key(&mut self, key: impl Into<KeyEvent>) {
        let _ = self.screen.key(key.into());
    }
}

/// The desk's settings on a first run: a supervisor, so starting at login
/// is a choice; usage counts on; no repositories yet.
pub fn settings() -> wire::Settings {
    wire::Settings {
        host_name: "desk".to_owned(),
        start_at_login: Some(false),
        keep_awake: false,
        telemetry: true,
        auto_reports: false,
        nightly: false,
        experiments: Vec::new(),
        repositories: Vec::new(),
    }
}

/// The steps with `states` in their order (Welcome, the phone, keeping
/// ready, signing in, repositories, the first agent), on a machine with a
/// home network address.
pub fn steps(states: [StepState; 6]) -> wire::Onboarding {
    let ids = [
        Id::Welcome,
        Id::PairPhone,
        Id::KeepReachable,
        Id::SignIn,
        Id::Repositories,
        Id::FirstAgent,
    ];
    wire::Onboarding {
        profile_id: b"profile".to_vec(),
        steps: ids
            .iter()
            .zip(states)
            .map(|(id, state)| wire::OnboardingStep {
                id: *id as i32,
                state: state as i32,
            })
            .collect(),
        reach: Some(wire::Reach {
            private_address: true,
            tailscale_address: String::new(),
        }),
        ..Default::default()
    }
}

/// The desk's own entry offering Claude Code, signed in, and Codex, not
/// installed.
fn desk_entry() -> wire::HostEntry {
    let mut desk = wire::HostEntry::trusted_host(
        b"desk".as_slice(),
        "desk",
        wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Direct)),
    );
    let mut codex = crate::sessions::offered("codex", "Codex", wire::Kind::Codex);
    codex.installed = false;
    codex.signed_in = None;
    let mut claude = crate::sessions::offered("claude", "Claude", wire::Kind::Claude);
    if let Some(descriptor) = claude.descriptor.as_mut() {
        descriptor.version = "2.1.340 (Claude Code)".to_owned();
    }
    desk.providers = vec![claude, codex];
    desk
}

/// The desk alone, and the phone when it is paired: signed out, so the
/// account can be offered to it.
pub fn fleet(with_phone: bool) -> FleetState {
    let mut fleet = FleetState::new();
    let mut event = |of| {
        fleet.update(FleetMsg::Event(Box::new(wire::InventoryEvent {
            of: Some(of),
        })))
    };
    event(Of::Host(desk_entry()));
    if with_phone {
        let mut phone = wire::HostEntry::trusted_host(
            b"phone".as_slice(),
            PHONE,
            wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Direct)),
        );
        if let Some(host) = phone.host.as_mut() {
            host.platform = wire::Platform::Ios as i32;
            host.account_signed_in = Some(false);
        }
        event(Of::Host(phone));
    }
    event(Of::CaughtUp(wire::CaughtUp { revision: 0 }));
    fleet.update(FleetMsg::Connection(Connection::Live));
    fleet
}

/// The link the desk's QR code shows. The invitation names a home address
/// and a Tailscale one, the most a desk's names, and a seventeen-byte name,
/// so the link is as long as a usual one gets: 121 characters.
pub const LINK: &str = "https://amux.sh/p#Aow-GitNX0prjH2eDxorPE0BAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4fIBz8EUFkYSdzIE1hY0Jvb2sgUHJvwKgBGGRYDgM";

/// The code on show, on a machine with no other devices yet.
pub fn code() -> PairNews {
    PairNews::Code(LINK.to_owned(), Offer::pair(None))
}

/// The phone asking to pair with the desk.
pub fn ask() -> wire::WaitingAsk {
    wire::WaitingAsk {
        profile_id: b"profile".to_vec(),
        token: b"ask".to_vec(),
        peer: Some(wire::PairPeer {
            host_id: b"phone".to_vec(),
            name: PHONE.to_owned(),
            platform: wire::Platform::Ios as i32,
        }),
        number: 731_206,
        answered: false,
        until_ms: NOW as u64 + 120_000,
        others: None,
    }
}

/// The same phone asking a machine with two others.
pub fn ask_others() -> wire::WaitingAsk {
    wire::WaitingAsk {
        others: Some(others(&["studio", "winvm"])),
        ..ask()
    }
}

/// Other devices by these names, the tick on.
pub fn others(names: &[&str]) -> wire::PairOthers {
    wire::PairOthers {
        names: names.iter().map(|&name| name.to_owned()).collect(),
        on: true,
    }
}

fn opened(step: SetupStep, steps: wire::Onboarding, fleet: FleetState) -> SetupScene {
    opened_over(step, steps, fleet, false)
}

fn opened_over(
    step: SetupStep,
    steps: wire::Onboarding,
    fleet: FleetState,
    over_ssh: bool,
) -> SetupScene {
    let (onboarding, _) = Onboarding::open(
        step,
        false,
        steps,
        settings(),
        "Mac",
        b"desk",
        over_ssh,
        &fleet,
    );
    SetupScene { onboarding, fleet }
}

/// The first screen of a first run: the machine's name, which agents can
/// start here, and the reports choice.
pub fn welcome() -> SetupScene {
    opened(
        SetupStep::Welcome,
        steps([StepState::Needed; 6]),
        fleet(false),
    )
}

/// Welcome over SSH: the machine by its name, and the account next.
pub fn welcome_over_ssh() -> SetupScene {
    opened_over(
        SetupStep::Welcome,
        steps([StepState::Needed; 6]),
        fleet(false),
        true,
    )
}

fn after_welcome() -> wire::Onboarding {
    let mut now = steps([StepState::Needed; 6]);
    now.steps[0].state = StepState::Done as i32;
    now
}

/// Pairing: the QR code.
pub fn pair() -> SetupScene {
    let mut scene = opened(SetupStep::PairPhone, after_welcome(), fleet(false));
    scene.news(code());
    scene
}

/// Half a minute with no phone: the way round.
pub fn pair_cant_find() -> SetupScene {
    let mut scene = pair();
    let fleet = scene.fleet.clone();
    let _ = scene
        .onboarding
        .tick(NOW + ui_view::CANT_FIND_AFTER.as_millis() as i64, &fleet);
    scene
}

/// The desk's steps and fleet with its account signed in, opened on
/// pairing: over SSH, where the account comes first.
fn pair_signed_in(tier: wire::Tier, tailscale: bool) -> SetupScene {
    let mut now = after_welcome();
    now.steps[3].state = StepState::Done as i32;
    if let Some(reach) = now.reach.as_mut().filter(|_| tailscale) {
        reach.tailscale_address = "100.88.14.3".to_owned();
    }
    let mut scene = opened_over(SetupStep::PairPhone, now, fleet(false), true);
    scene.onboarding.account_changed(&profile_on(tier));
    scene.news(code());
    scene
}

/// Over SSH, signed in first: the phone pairs through the account.
pub fn pair_through_account() -> SetupScene {
    pair_signed_in(wire::Tier::Pro, false)
}

/// The same with the desk on Tailscale: a code the phone can scan there.
pub fn pair_account_first_tailscale() -> SetupScene {
    pair_signed_in(wire::Tier::Pro, true)
}

/// The same on the free plan, whose relay connects no phone.
pub fn pair_free_plan() -> SetupScene {
    pair_signed_in(wire::Tier::Free, false)
}

/// Over SSH: the account step, before signing in.
pub fn account_over_ssh() -> SetupScene {
    opened_over(SetupStep::SignIn, after_welcome(), fleet(false), true)
}

/// Over SSH with the account put off: a phone on the desk's network still
/// pairs with the code.
pub fn pair_over_ssh() -> SetupScene {
    let mut scene = account_over_ssh();
    scene.key(KeyCode::Esc);
    scene.news(code());
    scene
}

fn sign_in_code() -> wire::SignInCode {
    wire::SignInCode {
        verification_uri: "https://amux.sh/device".to_owned(),
        verification_uri_complete: "https://amux.sh/device?user_code=WDJB-MJHT".to_owned(),
        user_code: "WDJB-MJHT".to_owned(),
        expires_at_ms: NOW + 600_000,
    }
}

/// Over SSH, signing in: the device code and a QR code of the link, since
/// no browser opens there.
pub fn sign_in_over_ssh() -> SetupScene {
    let mut scene = account_over_ssh();
    scene.key(KeyCode::Enter);
    scene.onboarding.sign_in_code(sign_in_code(), false);
    scene
}

/// The machine's name being changed on Welcome.
pub fn welcome_rename() -> SetupScene {
    let mut scene = welcome();
    scene.key(KeyCode::Char('r'));
    for _ in 0..4 {
        scene.key(KeyCode::Backspace);
    }
    for c in "studio".chars() {
        scene.key(KeyCode::Char(c));
    }
    scene
}

/// The phone asks from its app: its number, in the code's place.
pub fn pair_asked() -> SetupScene {
    let mut scene = pair();
    let _ = scene
        .onboarding
        .asks_changed(vec![ask()], &scene.fleet, NOW);
    scene
}

/// The phone asks a machine that has other devices, which can pair with it
/// too.
pub fn pair_asked_others() -> SetupScene {
    let mut scene = pair();
    let _ = scene
        .onboarding
        .asks_changed(vec![ask_others()], &scene.fleet, NOW);
    scene
}

/// The phone scanned the code and is confirming.
pub fn pairing() -> SetupScene {
    let mut scene = pair();
    scene.news(PairNews::Joining(PHONE.to_owned()));
    scene
}

fn paired_peer() -> wire::Peer {
    wire::Peer {
        host_id: b"phone".to_vec(),
        name: PHONE.to_owned(),
        ..Default::default()
    }
}

/// Paired: keeping the machine reachable, both choices on.
pub fn paired() -> SetupScene {
    let mut scene = pairing();
    scene.fleet = fleet(true);
    scene.news(PairNews::Paired(paired_peer()));
    scene
}

/// Signing in, with the phone just paired ticked to be signed in too.
pub fn sign_in() -> SetupScene {
    let mut scene = paired();
    scene.key(KeyCode::Enter);
    let fleet = scene.fleet.clone();
    let _ = scene.onboarding.confirmed(SetupStep::KeepReachable, &fleet);
    scene
}

/// The browser opened at the approval page: the code to check there.
pub fn sign_in_waiting() -> SetupScene {
    let mut scene = sign_in();
    scene.key(KeyCode::Enter);
    scene.onboarding.sign_in_code(sign_in_code(), true);
    scene
}

/// No browser opened: where to go and the code, on any device.
pub fn sign_in_unopened() -> SetupScene {
    let mut scene = sign_in();
    scene.key(KeyCode::Enter);
    scene.onboarding.sign_in_code(sign_in_code(), false);
    scene
}

/// The phone signed in first and offers its account.
pub fn sign_in_offer() -> SetupScene {
    let mut scene = opened(
        SetupStep::SignIn,
        steps([
            StepState::Done,
            StepState::Done,
            StepState::Done,
            StepState::Needed,
            StepState::Needed,
            StepState::Needed,
        ]),
        fleet(true),
    );
    let _ = scene.onboarding.offers_changed(vec![wire::SignInOffer {
        host_id: b"phone".to_vec(),
        host_name: PHONE.to_owned(),
        email: "jordan@example.com".to_owned(),
        account_name: "Jordan".to_owned(),
    }]);
    scene
}

/// Set up but for the phone, the person came back and paired one, which
/// has yet to say whether it is signed in.
pub fn paired_later() -> SetupScene {
    let fleet = fleet(false);
    let set_up = steps([
        StepState::Done,
        StepState::Skipped,
        StepState::Done,
        StepState::Done,
        StepState::Done,
        StepState::Done,
    ]);
    let (mut onboarding, _) = Onboarding::open(
        SetupStep::PairPhone,
        true,
        set_up,
        settings(),
        "Mac",
        b"desk",
        false,
        &fleet,
    );
    onboarding.account_changed(&wire::Profile {
        email: "jordan@example.com".to_owned(),
        ..Default::default()
    });
    for news in [
        code(),
        PairNews::Joining(PHONE.to_owned()),
        PairNews::Paired(paired_peer()),
    ] {
        let _ = onboarding.pair_news(news, &fleet, NOW);
    }
    SetupScene { onboarding, fleet }
}

/// This machine is signed in and the phone just paired is not: it is
/// offered the account.
pub fn sign_in_phone() -> SetupScene {
    let mut scene = paired_later();
    scene.fleet = fleet(true);
    let fleet = scene.fleet.clone();
    let _ = scene.onboarding.fleet_changed(&fleet, NOW);
    scene
}

/// The recent chats each of [`repositories`]' folders has.
const RECENT: [(&str, u32); 4] = [
    ("/Users/jordan/src/amux", 4),
    ("/Users/jordan/src/amuxcloud", 2),
    ("/Users/jordan/work/payments-api", 3),
    ("/Users/jordan/notes", 1),
];

fn later_steps() -> wire::Onboarding {
    let mut now = steps([
        StepState::Done,
        StepState::Done,
        StepState::Done,
        StepState::Done,
        StepState::Needed,
        StepState::Needed,
    ]);
    now.recent_chats = RECENT
        .iter()
        .map(|&(folder, chats)| wire::RecentChats {
            folder: folder.to_owned(),
            chats,
        })
        .collect();
    now
}

fn entry(path: &str) -> wire::Folder {
    wire::Folder {
        path: path.to_owned(),
        name: path.rsplit('/').next().unwrap_or(path).to_owned(),
        kind: wire::FolderKind::History as i32,
        checkout: None,
        last_used_ms: None,
    }
}

/// The desk's entry, now offering `folders`.
pub fn desk_offering(fleet: &mut FleetState, folders: Vec<wire::Folder>) {
    let mut desk = desk_entry();
    desk.folders = folders;
    fleet.update(FleetMsg::Event(Box::new(wire::InventoryEvent {
        of: Some(Of::Host(desk)),
    })));
}

/// The repositories step opened while the desk's entry offers `folders`.
pub fn repositories_offered(folders: Vec<wire::Folder>) -> SetupScene {
    let mut fleet = fleet(true);
    desk_offering(&mut fleet, folders);
    opened(SetupStep::Repositories, later_steps(), fleet)
}

/// The folders the person's chats outside amux ran in lately, all ticked.
pub fn repositories() -> SetupScene {
    let mut scene = opened(SetupStep::Repositories, later_steps(), fleet(true));
    scene.onboarding.suggestions(vec![
        entry("/Users/jordan/src/amux"),
        entry("/Users/jordan/src/amuxcloud"),
        entry("/Users/jordan/work/payments-api"),
        entry("/Users/jordan/notes"),
    ]);
    scene.key(KeyCode::Down);
    scene.key(KeyCode::Down);
    scene.key(KeyCode::Char(' '));
    scene
}

/// A folder of the person's own being typed.
pub fn repositories_add() -> SetupScene {
    let mut scene = repositories();
    for _ in 0..2 {
        scene.key(KeyCode::Down);
    }
    scene.key(KeyCode::Enter);
    for c in "~/src/garden".chars() {
        scene.key(KeyCode::Char(c));
    }
    scene
}

/// A profile signed in to Jordan's account on a Pro trial, or signed out.
pub fn profile(signed_in: bool) -> wire::Profile {
    if signed_in {
        return profile_on(wire::Tier::Pro);
    }
    let mut profile = profile_on(wire::Tier::Pro);
    profile.cloud = Some(wire::CloudStanding {
        standing: Some(wire::cloud_standing::Standing::Unbound(wire::Empty {})),
    });
    profile
}

/// A profile signed in to Jordan's account on the plan `tier`.
fn profile_on(tier: wire::Tier) -> wire::Profile {
    use wire::cloud_standing::Standing;
    wire::Profile {
        id: b"profile".to_vec(),
        label: "default".to_owned(),
        email: "jordan@example.com".to_owned(),
        account_name: "Jordan".to_owned(),
        cloud: Some(wire::CloudStanding {
            standing: Some(Standing::SignedIn(wire::RelayLink {
                state: Some(wire::relay_link::State::Connected(wire::RelayConnected {
                    tier: tier as i32,
                })),
            })),
        }),
        ..Default::default()
    }
}

/// The settings screen of a desk that finished setting up.
pub fn settings_page(signed_in: bool) -> SettingsScene {
    let settings = wire::Settings {
        start_at_login: Some(true),
        keep_awake: true,
        auto_reports: true,
        experiments: vec![
            wire::Experiment {
                name: "workspaces".to_owned(),
                version: "workspaces/1".to_owned(),
                description: settings::experiments::WORKSPACES.description.to_owned(),
                enabled: true,
                applying: false,
            },
            wire::Experiment {
                name: "suspension".to_owned(),
                version: "suspension/1".to_owned(),
                description: settings::experiments::SUSPENSION.description.to_owned(),
                enabled: false,
                applying: false,
            },
        ],
        ..settings()
    };
    let settings = wire::Settings {
        repositories: vec![
            "/Users/jordan/src/amux".to_owned(),
            "/Users/jordan/src/amuxcloud".to_owned(),
        ],
        ..settings
    };
    let mut scene = SettingsScene {
        screen: SettingsScreen::new(settings, Some(profile(signed_in)), "Mac"),
    };
    if !signed_in {
        for _ in 0..10 {
            scene.key(KeyCode::Down);
        }
    }
    scene
}

/// On nightly builds, with usage counts and reports locked on, and the
/// focus on Nightly builds.
pub fn settings_nightly() -> SettingsScene {
    let mut scene = settings_page(true);
    let mut settings = scene.screen.settings().clone();
    settings.nightly = true;
    scene.screen.settings_changed(settings);
    for _ in 0..9 {
        scene.key(KeyCode::Down);
    }
    scene
}

/// The settings screen just after Suspension was switched on, while amux
/// restarts to run it, scrolled to the experiments.
pub fn settings_applying() -> SettingsScene {
    let mut scene = settings_page(true);
    let mut settings = scene.screen.settings().clone();
    let suspension = settings
        .experiments
        .iter_mut()
        .find(|experiment| experiment.name == "suspension")
        .expect("the scene lists suspension");
    suspension.enabled = true;
    suspension.applying = true;
    scene.screen.settings_changed(settings);
    for _ in 0..20 {
        scene.key(KeyCode::Down);
    }
    scene
}
