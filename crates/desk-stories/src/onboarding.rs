//! Setting up this Mac the first time amux opens on it, a step at a time,
//! and what home offers once it is done.

use app_core::accounts::{AccountView, Holder, SignInOfferView};
use app_core::devices::{DevicesAct, DevicesView, PairingStage};
use app_core::setup::{
    SetupAct, SetupAgentState, SetupHome, SetupPairing, SetupPairingWay, SetupScreen, SetupSignIn,
    SetupStepView, SetupView,
};
use app_core::{Act, FieldId, HomeCard, Offer, Page, SetupStep};
use app_desk::{DeskConfig, DeskCore, DeskIntent};
use app_test::TestApp;
use app_world::{Machine, World};
use wire::ByteKey;

use crate::desk::{Scene, Screens};

const MAC: &str = "Ada's MacBook Pro";
const PHONE: &str = "Ada's iPhone";
const ADA: &str = "ada@example.com";

pub const SCENES: &[Scene] = &[
    welcome,
    pairing,
    asked,
    through_account,
    offered,
    repositories,
    home_cards,
    trial,
];

/// Welcome, as it opens and with the Mac's name being changed.
fn welcome(screens: &Screens) {
    let mut s = Setting::new(None, None);
    let SetupScreen::Welcome(welcome) = &step(&s.desk).screen else {
        panic!("welcome is on show");
    };
    let state = |name: &str| {
        let agent = welcome.agents.iter().find(|agent| agent.name == name);
        agent.map(|agent| agent.state.clone())
    };
    assert_eq!(state("Claude"), Some(SetupAgentState::SignedIn));
    assert!(matches!(
        state("Codex"),
        Some(SetupAgentState::NotInstalled { .. })
    ));
    s.show(screens, "onboarding.welcome");

    let field = FieldId::SetupName(s.profile());
    s.desk.write_over(&field, "Ada's Studio Mac");
    assert_eq!(s.desk.written(&field).text, "Ada's Studio Mac");
    s.show(screens, "onboarding.welcome-rename");
}

/// The phone scans the code, and the steps after it: staying reachable and
/// signing in.
fn pairing(screens: &Screens) {
    let mut s = Setting::new(None, None);
    s.walk_to(SetupStep::PairPhone);
    let code = pairing_of(&s.desk);
    assert!(code.code.is_some() && code.ask.is_none() && !code.way_round);
    assert_eq!(code.way, SetupPairingWay::Code);
    s.show(screens, "onboarding.pair");

    let help = pairing_of(&s.desk).show_way_round.clone();
    s.press(&help);
    assert!(pairing_of(&s.desk).way_round);
    s.show(screens, "onboarding.pair-help");
    let back = pairing_of(&s.desk).show_way_round.clone();
    s.press(&back);

    let link = pairing_of(&s.desk).code.clone().expect("a code is up");
    s.phone_does(DevicesAct::PairByLink(link));
    assert_eq!(pairing_of(&s.desk).joining.as_deref(), Some(PHONE));
    s.show(screens, "onboarding.pairing");

    s.phone_says_yes();
    s.w.settle();
    let reachable = step(&s.desk);
    assert_eq!(reachable.paired.as_deref(), Some(PHONE));
    let SetupScreen::KeepReachable(choices) = &reachable.screen else {
        panic!("staying reachable is on show: {reachable:?}");
    };
    assert!(choices.keep_awake.on);
    s.show(screens, "onboarding.paired");

    s.next();
    let also = signing_in(&s.desk)
        .also
        .clone()
        .expect("the phone is named");
    assert_eq!((also.name.as_str(), also.tick.on), (PHONE, true));
    s.show(screens, "onboarding.sign-in");

    let sign_in = signing_in(&s.desk).sign_in.clone();
    s.press(&sign_in);
    let signing = account(&s.desk).signing_in.clone().expect("under way");
    assert!(signing.code.is_some_and(|code| !code.code.is_empty()));
    s.show(screens, "onboarding.sign-in-waiting");
}

/// The phone asks from its app instead of scanning, and this person says
/// the numbers match.
fn asked(screens: &Screens) {
    let mut s = Setting::new(None, None);
    s.walk_to(SetupStep::PairPhone);
    s.phone_asks();
    let ask = pairing_of(&s.desk).ask.clone().expect("the phone asks");
    assert_eq!(ask.name, PHONE);
    assert!(!ask.number.is_empty() && !ask.waiting);
    s.show(screens, "onboarding.pair-asked");

    s.press(&ask.yes);
    let ask = pairing_of(&s.desk)
        .ask
        .clone()
        .expect("the phone still asks");
    assert!(ask.waiting);
    s.show(screens, "onboarding.pair-answered");
}

/// Pairing through the account: signing in first, then the phone signs in
/// to the same account and asks.
fn through_account(screens: &Screens) {
    let mut s = Setting::new(None, None);
    s.walk_to(SetupStep::PairPhone);
    let through = pairing_of(&s.desk).through_account.clone();
    s.press(&through);
    let sign_in = signing_in(&s.desk);
    assert!(!sign_in.signed_in && sign_in.also.is_none() && sign_in.offer.is_none());
    assert_eq!(step(&s.desk).paired, None);
    s.show(screens, "onboarding.sign-in-account-first");

    s.w.at_account(ADA, |account| account.pays = true);
    s.signs_in();
    let after = pairing_of(&s.desk);
    assert_eq!(after.way, SetupPairingWay::ThroughAccount { free: false });
    s.show(screens, "onboarding.pair-through-account");
}

/// The account offered across: the phone's to this Mac, and this Mac's to
/// the phone.
fn offered(screens: &Screens) {
    let mut s = Setting::new(None, Some(ADA));
    s.pairs();
    let Some(SignInOfferView::MayMake { make, .. }) = account(&s.pocket).offer.clone() else {
        panic!("the phone may offer its account");
    };
    s.pocket.press(&make);
    s.w.settle();
    s.next();
    let offer = signing_in(&s.desk).offer.clone();
    assert!(
        matches!(&offer, Some(SignInOfferView::Received { email, .. }) if email == ADA),
        "{offer:?}"
    );
    s.show(screens, "onboarding.sign-in-offer");

    // On a Mac signed in, the step names the phone just paired until the
    // phone says whether it is signed in too, which decides what comes
    // next.
    let mut s = Setting::new(Some(ADA), None);
    s.walk_to(SetupStep::PairPhone);
    let link = pairing_of(&s.desk).code.clone().expect("a code is up");
    s.phone_does(DevicesAct::PairByLink(link));
    s.phone_says_yes();
    let desk = &s.desk;
    s.w.until(|_| {
        let step = step(desk);
        step.step == SetupStep::PairPhone && step.paired.is_some()
    });
    s.show(screens, "onboarding.paired-phone");
    s.w.settle();
    s.next();
    let sign_in = signing_in(&s.desk);
    assert!(sign_in.signed_in);
    let offer = sign_in.offer.clone();
    assert!(
        matches!(&offer, Some(SignInOfferView::MayMake { device_name, .. }) if device_name == PHONE),
        "{offer:?}"
    );
    s.show(screens, "onboarding.sign-in-phone");
}

/// The folders agents ran in outside amux, one unticked.
fn repositories(screens: &Screens) {
    let mut s = Setting::new(None, None);
    // Each folder used goes to the top, so the newest is used last.
    for folder in ["scratch/old-api", "notes", "src/amux", "src/website"] {
        s.mac.write(&format!("{folder}/README.md"), "# Notes\n");
        s.mac.used_outside(folder);
    }
    let can = app_world::shown::offered("ada", wire::RootAccess::Free, "");
    s.mac.says_of_sandboxes(Some(can));
    s.w.settle();
    s.walk_to(SetupStep::Repositories);
    let path = s.mac.home().join("scratch").join("old-api");
    let path = path.to_string_lossy().into_owned();
    s.does(SetupAct::Tick {
        path: path.clone(),
        on: false,
    });
    let SetupScreen::Repositories(repositories) = &step(&s.desk).screen else {
        panic!("the repositories step is on show");
    };
    let rows = repositories.rows.iter();
    let ticked: Vec<_> = rows.map(|row| (row.path == path, row.tick.on)).collect();
    assert_eq!(
        ticked,
        [(false, true), (false, true), (false, true), (true, false)]
    );
    s.show(screens, "onboarding.repositories");
}

/// Home after every step was done, suggesting starting an agent from the
/// phone just paired.
fn home_cards(screens: &Screens) {
    let mut s = Setting::new(None, None);
    s.pairs();
    s.next();
    s.signs_in();
    assert_eq!(step(&s.desk).step, SetupStep::Repositories);
    s.next();
    let home = home(&s.desk);
    assert_eq!(home.finish, None);
    let phone = home.cards.iter().find_map(|card| match &card.card {
        HomeCard::TryFromPhone { phone } => Some(phone.as_str()),
        HomeCard::Trial { .. } => None,
    });
    assert_eq!(phone, Some(PHONE));
    s.show(screens, "onboarding.home-cards");
}

/// The Pro trial on the free plan, once the first agent finished a turn,
/// beside that agent's chat.
fn trial(screens: &Screens) {
    let mut s = Setting::new(None, None);
    s.w.at_account(ADA, |account| account.trial_days = Some(7));
    s.mac.sign_in(ADA);
    s.w.settle();
    s.walk_home();
    let agent = s.mac.agent("fix-login");
    s.mac.say(&agent, "Why does signing in twice fail?");
    s.mac.agent_says(
        &agent,
        "The second sign-in replaces the session cookie before the old one is checked, \
         so the check reads a cookie that is already gone. Keeping the old cookie until \
         the new one is checked fixes it.",
    );
    let docs = s.mac.agent("write-docs");
    s.mac
        .say(&docs, "Write up how signing in works for the README.");
    s.w.settle();
    let chat = s.mac.chat(&agent);
    s.desk.press_stale(DeskIntent::OpenChat(chat.clone()));
    s.w.settle();
    assert!(s.desk.screen().chats.contains_key(&chat));
    let days = home(&s.desk).cards.iter().find_map(|card| match card.card {
        HomeCard::Trial { days } => Some(days),
        HomeCard::TryFromPhone { .. } => None,
    });
    assert_eq!(days, Some(7));
    s.show(screens, "onboarding.trial");
}

/// A Mac nobody has set up, with the app just opened on it, and a phone on
/// the same network with its Devices open.
struct Setting {
    w: World,
    mac: Machine,
    phone: Machine,
    desk: TestApp<DeskCore>,
    /// The app on the phone.
    pocket: TestApp<DeskCore>,
}

impl Setting {
    fn new(mac_account: Option<&str>, phone_account: Option<&str>) -> Self {
        let mut w = World::new(1);
        w.at_account(ADA, |account| {
            account.name = Some("Ada Lovelace".to_owned());
        });
        let mac = w.machine(MAC);
        mac.first_run();
        mac.sandboxes(|at| at.on = true);
        // Claude Code signed in and Codex not installed: what Welcome
        // checks.
        let mut claude = mac.provider("claude").expect("it has Claude");
        claude.signed_in = Some(true);
        if let Some(said) = &mut claude.descriptor {
            said.version = "2.1.340".to_owned();
        }
        mac.says_of_provider(claude);
        let mut codex = mac.provider("codex").expect("it has Codex");
        codex.installed = false;
        mac.says_of_provider(codex);
        let phone = w.phone(PHONE);
        for (machine, account) in [(mac, mac_account), (phone, phone_account)] {
            if let Some(email) = account {
                machine.sign_in(email);
            }
        }
        w.nearby(mac, phone);
        let desk = w.attach::<DeskCore>(mac);
        let config = DeskConfig {
            holder: Holder::App,
            ..DeskConfig::default()
        };
        let mut pocket = w.attach_with::<DeskCore>(phone, config);
        pocket.press_stale(DeskIntent::OpenPage(Page::Devices));
        w.settle();
        Self {
            w,
            mac,
            phone,
            desk,
            pocket,
        }
    }

    fn profile(&self) -> ByteKey {
        ByteKey(self.mac.profile())
    }

    fn show(&mut self, screens: &Screens, name: &str) {
        screens.show(name, &mut self.w, &mut self.desk);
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

    fn next(&mut self) {
        let next = step(&self.desk).next.clone();
        self.press(&next);
    }

    /// Goes past the step choosing nothing: puts it off, or goes on from
    /// Welcome, which cannot be put off.
    fn past(&mut self) {
        let step = step(&self.desk);
        let offer = match step.later {
            Offer::Ready(_) => step.later.clone(),
            _ => step.next.clone(),
        };
        self.press(&offer);
    }

    fn walk_to(&mut self, wanted: SetupStep) {
        while step(&self.desk).step != wanted {
            self.past();
        }
    }

    fn walk_home(&mut self) {
        while page(&self.desk).step.is_some() {
            self.past();
        }
    }

    fn signs_in(&mut self) {
        let sign_in = signing_in(&self.desk).sign_in.clone();
        self.press(&sign_in);
        self.w.approve_sign_in(ADA);
    }

    /// Pairs the phone on the pairing step, by its code.
    fn pairs(&mut self) {
        self.walk_to(SetupStep::PairPhone);
        let link = pairing_of(&self.desk).code.clone().expect("a code is up");
        self.phone_does(DevicesAct::PairByLink(link));
        self.phone_says_yes();
        self.w.settle();
    }

    /// The phone's person says the pairing it scanned for is theirs.
    fn phone_says_yes(&mut self) {
        let pairing = devices(&self.pocket).pairing.as_ref();
        let yes = match &pairing.expect("the phone is pairing").stage {
            PairingStage::Compare { yes, .. } => yes.clone(),
            other => panic!("the phone is comparing: {other:?}"),
        };
        self.pocket.press(&yes);
    }

    /// The phone asks this Mac to pair, from its Devices.
    fn phone_asks(&mut self) {
        let rows = &devices(&self.pocket).rows;
        let row = rows.iter().find(|row| row.name == MAC).expect("listed");
        let pair = row.pair.clone();
        self.pocket.press(&pair);
        self.w.settle();
    }

    fn phone_does(&mut self, act: DevicesAct) {
        let profile = ByteKey(self.phone.profile());
        self.pocket.press_stale(Act::Devices(profile, act));
        self.w.settle();
    }
}

fn page(app: &TestApp<DeskCore>) -> &SetupView {
    let setup = app.screen().pages.setup.as_ref();
    setup.expect("setting up is wanted")
}

fn step(app: &TestApp<DeskCore>) -> &SetupStepView {
    page(app).step.as_ref().expect("a step is on show")
}

fn home(app: &TestApp<DeskCore>) -> &SetupHome {
    let page = page(app);
    assert!(page.step.is_none(), "setting up is over");
    &page.home
}

fn pairing_of(app: &TestApp<DeskCore>) -> &SetupPairing {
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

fn account(app: &TestApp<DeskCore>) -> &AccountView {
    let account = app.screen().pages.account.as_ref();
    account.expect("there is a profile")
}

fn devices(app: &TestApp<DeskCore>) -> &DevicesView {
    let devices = app.screen().pages.devices.as_ref();
    devices.expect("devices are open")
}
