//! Sandboxes as a person meets them: starting one, what is said when one is
//! not at work, and the page about them.

use std::time::{SystemTime, UNIX_EPOCH};

use app_core::asks::{AskField, AsksView};
use app_core::composer::{Notice, UnderwayView};
use app_core::devices::DevicesAct;
use app_core::files::FilesOf;
use app_core::fleet::{AgentQuestion, FleetAct, SandboxGoes};
use app_core::kit::{ChatId, Effect, HostNews, Kind, Request};
use app_core::new_agent::{
    Need, NeedState, NeedsCard, NewAgentAct, NewAgentView, NewSandboxView, RunsIn, StartPoint,
};
use app_core::previews::PreviewsAct;
use app_core::sandboxes::{
    FileTick, MachineSize, PersonalPage, ProviderKind, ProviderRow, SandboxGroup, SandboxSheet,
    SandboxWait, SandboxesAct, SandboxesPage, SheetText,
};
use app_core::terminals::{TerminalState, TerminalsAct};
use app_core::{
    Act, ActivityNotice, AskBody, Button, CardState, ExitCause, FieldId, NewAgentPick,
    Notice as Told, Offer, Page, RowKind, RowState, SecondLine, SectionKind, Tool, Why,
};
use app_desk::{DeskCore, DeskIntent, Shows, ToolsAct};
use app_test::TestApp;
use app_world::{KEY_PAGE, Machine, Sandboxes, Step, World, shown};
use ui_state::AgentKey;
use wire::to_replace::What;
use wire::{
    ByteKey, Said, SandboxPower, SandboxSize, SandboxStatus, SandboxStep, SandboxTrouble,
    SetUpAnswer,
};

const SHOP: &str = "github.com/acme/shop";
const ADA: &str = "ada@example.com";

/// A person on their laptop, and a machine that is one of their sandboxes.
struct Desk {
    w: World,
    laptop: Machine,
    sandbox: Machine,
    app: TestApp<DeskCore>,
}

fn boat() -> wire::SandboxProviderStatus {
    let size = |memory_gb, cpus| SandboxSize { cpus, memory_gb };
    wire::SandboxProviderStatus {
        sandbox_provider_id: b"boat".to_vec(),
        kind: wire::SandboxProviderKind::Boat as i32,
        label: "ada@acme.dev".into(),
        sizes: vec![size(8, 4), size(16, 8)],
        default_size: Some(size(8, 4)),
        resizes: true,
        usage: Some(wire::SandboxProviderUsage {
            billing_url: "https://boat.dev/dashboard?tab=billing".into(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn sign_in(program: &str, works: bool) -> wire::ProgramSignInStatus {
    wire::ProgramSignInStatus {
        program: program.into(),
        works,
        ..Default::default()
    }
}

/// Boat is connected, everything is signed in, and `shop` is set up.
fn all_well(at: &mut Sandboxes) {
    at.on = true;
    at.said.providers = vec![boat()];
    at.said.sign_ins = ["claude", "codex", "github"]
        .map(|program| sign_in(program, true))
        .into();
    at.said.repositories = vec![wire::SandboxRepositoryStatus {
        address: SHOP.into(),
        at: vec![wire::RepositoryAtProvider {
            sandbox_provider_id: b"boat".to_vec(),
            copy_made_at_ms: Some(0),
            ..wire::RepositoryAtProvider::default()
        }],
        ..Default::default()
    }];
}

/// The laptop has `shop` checked out, and `change` says what it says of
/// sandboxes. One of them is asleep or awake with no agent yet.
fn desk_with(asleep: bool, change: impl FnOnce(&mut Sandboxes)) -> Desk {
    desk_on(World::machine, asleep, change)
}

/// The same on whatever computer `laptop` makes.
fn desk_on(
    laptop: fn(&mut World, &str) -> Machine,
    asleep: bool,
    change: impl FnOnce(&mut Sandboxes),
) -> Desk {
    let mut w = World::new(1);
    w.at_account(ADA, |account| {
        (account.pays, account.trial_days) = (true, Some(7));
    });
    let (laptop, sandbox) = (laptop(&mut w, "laptop"), w.machine("boat"));
    laptop.sign_in(ADA);
    w.pair(laptop, sandbox);
    laptop.repo("shop");
    laptop.git(
        "shop",
        &["remote", "add", "origin", &format!("https://{SHOP}.git")],
    );
    laptop.agent_in("shop-first", "~/shop");
    laptop.sandboxes(change);
    laptop.has_as_a_sandbox(sandbox, asleep);
    let app = w.attach::<DeskCore>(laptop);
    let mut desk = Desk {
        w,
        laptop,
        sandbox,
        app,
    };
    desk.w.settle();
    desk
}

fn desk() -> Desk {
    desk_with(false, all_well)
}

impl Desk {
    fn profile(&self) -> ByteKey {
        ByteKey(self.laptop.profile())
    }

    fn go(&mut self, intent: impl Into<DeskIntent>) {
        self.app.press_stale(intent);
        self.w.settle();
    }

    fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    /// Presses the button with these words on it.
    fn choose(&mut self, buttons: &[Button], label: &str) {
        let button = buttons.iter().find(|button| button.label == label);
        let labels: Vec<&str> = buttons.iter().map(|button| &*button.label).collect();
        let button = button.unwrap_or_else(|| panic!("no {label:?} of {labels:?}"));
        self.press(&button.act.clone());
    }

    fn does(&mut self, act: SandboxesAct) {
        let profile = self.profile();
        self.go(Act::Sandboxes(profile, act));
    }

    fn says(&mut self, change: impl FnOnce(&mut Sandboxes)) {
        self.laptop.sandboxes(change);
        self.w.settle();
    }

    // --- the New Agent page ---------------------------------------------------

    fn page_of_new(&mut self) -> &NewAgentView {
        self.go(DeskIntent::OpenPage(Page::NewAgent));
        self.new_page()
    }

    fn new_page(&self) -> &NewAgentView {
        let page = self.app.screen().pages.new_agent.as_ref();
        page.expect("the New Agent page is open")
    }

    fn new_does(&mut self, act: NewAgentAct) {
        let profile = self.profile();
        self.go(Act::NewAgent(profile, act));
    }

    fn write(&mut self, text: &str) {
        let field = FieldId::NewAgent(self.profile());
        self.app.type_into(&field, text);
    }

    fn written(&self) -> String {
        self.app.written(&FieldId::NewAgent(self.profile())).text
    }

    fn new_sandbox(&mut self) -> &NewSandboxView {
        self.page_of_new();
        self.new_does(NewAgentAct::RunIn(RunsIn::NewSandbox));
        self.its_sandbox()
    }

    fn its_sandbox(&self) -> &NewSandboxView {
        let sandbox = self.new_page().sandbox.as_ref();
        sandbox.expect("it runs in a sandbox")
    }

    /// What it needs before it can start, while something is missing or it is
    /// its repository's first.
    fn needs(&self) -> Option<NeedsCard> {
        self.its_sandbox().needs.clone()
    }

    /// Of that, the row with this name.
    fn need(&self, name: &str) -> Need {
        let needs = self.needs().expect("it needs something");
        let row = needs.rows.iter().find(|row| row.name == name).cloned();
        row.unwrap_or_else(|| panic!("no {name:?} in {needs:?}"))
    }

    fn start(&mut self) {
        let start = self.new_page().start.clone();
        self.press(&start);
    }

    fn asked(&self) -> Vec<Request> {
        self.laptop.of_sandboxes(|at| at.asked.clone())
    }

    fn task(&self) -> wire::StartTaskRequest {
        let asked = self.asked();
        let mut tasks = asked.iter().rev().filter_map(|asked| match asked {
            Request::StartTask(task) => Some(wire::StartTaskRequest::clone(task)),
            _ => None,
        });
        tasks.next().expect("a sandbox was asked for")
    }

    // --- one sandbox ----------------------------------------------------------

    /// An agent in the sandbox, with its chat open.
    fn in_chat(&mut self) -> AgentKey {
        let agent = self.sandbox.agent("brisk-otter");
        self.w.settle();
        self.go(DeskIntent::OpenChat(self.laptop.chat(&agent)));
        agent
    }

    /// Its daemon says this of it from now on.
    fn sandbox_is(&mut self, change: impl FnOnce(&mut SandboxStatus)) {
        let mut said = SandboxStatus {
            sandbox_id: self.sandbox.host_id(),
            sandbox_provider_id: b"boat".to_vec(),
            repository: SHOP.into(),
            power: SandboxPower::Awake as i32,
            size: Some(SandboxSize {
                cpus: 4,
                memory_gb: 8,
            }),
            ..Default::default()
        };
        change(&mut said);
        self.says(|at| at.said.sandboxes = vec![said]);
    }

    /// Its daemon says this of the shop besides.
    fn repository_is(&mut self, change: impl FnOnce(&mut wire::SandboxRepositoryStatus)) {
        self.says(|at| {
            let mut repositories = at.said.repositories.iter_mut();
            change(
                repositories
                    .find(|at| at.address == SHOP)
                    .expect("the shop"),
            );
        });
    }

    fn chat_says(&self) -> Option<Told> {
        let mut chats = self.app.screen().chats.values();
        chats.next().expect("a chat is open").sandbox.clone()
    }

    fn card(&self) -> Option<AsksView> {
        let mut chats = self.app.screen().chats.values();
        chats.next().expect("a chat is open").asks.clone()
    }

    /// The answers given to what its agents propose, by proposal.
    fn answered(&self) -> Vec<(u32, SetUpAnswer)> {
        let asked = self.asked().into_iter();
        asked
            .filter_map(|asked| match asked {
                Request::AnswerSetUp(answer) => Some((answer.number, answer.answer())),
                _ => None,
            })
            .collect()
    }

    fn at_work(&self) -> Option<ActivityNotice> {
        let mut chats = self.app.screen().chats.values();
        chats.next().expect("a chat is open").feed.activity.clone()
    }

    fn sandbox_in_trouble(&mut self, trouble: SandboxTrouble) -> Told {
        self.sandbox_is(|at| at.trouble = trouble as i32);
        self.chat_says().expect("its chat says so")
    }

    // --- the page about them --------------------------------------------------

    fn page(&mut self) -> &SandboxesPage {
        self.go(DeskIntent::OpenPage(Page::Sandboxes));
        self.its_page()
    }

    fn its_page(&self) -> &SandboxesPage {
        let page = self.app.screen().pages.sandboxes.as_ref();
        page.expect("the page about sandboxes is open")
    }

    /// The row of something sandboxes run on, or could.
    fn runs(&mut self, name: &str) -> ProviderRow {
        let mut rows = self.page().providers.iter().flat_map(|group| &group.rows);
        let row = rows.find(|row| row.name == name).cloned();
        row.unwrap_or_else(|| panic!("no {name} is listed"))
    }

    fn sheet(&self) -> &SandboxSheet {
        let sheet = self.app.screen().pages.sandboxes_around.sheet.as_ref();
        sheet.expect("something is asked")
    }

    fn no_sheet(&self) -> bool {
        self.app.screen().pages.sandboxes_around.sheet.is_none()
    }

    fn notices(&self) -> Vec<String> {
        let pages = &self.app.screen().pages;
        pages.notices.iter().map(|it| it.title.clone()).collect()
    }

    fn press_in_sheet(&mut self, label: &str) {
        let buttons = self.sheet().buttons.clone();
        self.choose(&buttons, label);
    }

    fn opened(&mut self) -> Vec<String> {
        let effects = self.app.effects().into_iter();
        let urls = effects.filter_map(|effect| match effect {
            Effect::OpenUrl(url) => Some(url),
            _ => None,
        });
        urls.collect()
    }
}

fn labels(buttons: &[Button]) -> Vec<&str> {
    buttons.iter().map(|button| &*button.label).collect()
}

// --- where it runs ------------------------------------------------------------

#[test]
fn nothing_of_sandboxes_shows_where_the_daemon_runs_none() {
    let mut desk = desk_with(false, |_| {});
    let places = desk.page_of_new().places.clone();
    let places: Vec<RunsIn> = places.iter().map(|at| at.place).collect();
    assert_eq!(places, [RunsIn::Folder, RunsIn::NewWorktree]);
    let screen = desk.app.screen();
    assert_eq!(screen.frame.menu.sandboxes, app_desk::DeskOffer::Hidden);
    assert_eq!(screen.pages.sandboxes_around, Default::default());
    // Asked for all the same, by a client that kept the choice.
    desk.new_does(NewAgentAct::RunIn(RunsIn::NewSandbox));
    assert_eq!(desk.new_page().place, RunsIn::Folder);
}

#[test]
fn a_sandbox_is_never_among_the_devices() {
    let mut desk = desk();
    let devices = desk.page_of_new().devices.clone();
    let names: Vec<&str> = devices.iter().map(|at| &*at.name).collect();
    assert_eq!(names, ["laptop"]);
    desk.go(DeskIntent::OpenPage(Page::Devices));
    let page = desk.app.screen().pages.devices.clone().expect("it is open");
    assert!(!format!("{page:?}").contains("\"boat\""), "{page:?}");
}

#[test]
fn a_new_sandbox_is_asked_for_with_its_repository_and_opens_its_chat() {
    let mut desk = desk();
    let sandbox = desk.new_sandbox();
    assert_eq!(sandbox.repository.as_deref(), Some("shop"));
    assert_eq!(sandbox.needs, None);
    assert_eq!(desk.new_page().runs_in, "New Sandbox on boat");
    assert_eq!(desk.new_page().notice, None);
    desk.write("fix the totals");
    desk.start();
    let task = desk.task();
    assert_eq!(
        (&*task.sandbox_provider_id, &*task.repository),
        (&b"boat"[..], SHOP)
    );
    assert_eq!(task.start_from, None);
    assert_eq!(task.sandbox_id.len(), 16);
    let agent = task.agent.expect("with its agent");
    assert_eq!((&*agent.provider, &*agent.folder), ("claude", ""));
    let first = agent.initial_prompt.expect("with its first message");
    assert!(format!("{first:?}").contains("fix the totals"));
    assert!(
        desk.app.screen().pages.new_agent.is_none(),
        "its chat is open"
    );
}

#[test]
fn an_agent_in_a_sandbox_asks_nobody_unless_the_person_picks_one_that_does() {
    // The first agent offers nothing between asking and never asking.
    for (agent, usual) in [("claude", "bypassPermissions"), ("codex", "auto")] {
        let mut desk = desk();
        desk.new_sandbox();
        desk.new_does(NewAgentAct::Agent(agent.into()));
        let settings = |desk: &Desk| {
            let agents = desk.new_page().agents.iter();
            let chosen = agents.clone().find(|at| at.chosen).expect("one is chosen");
            chosen.settings.clone().expect("it was said")
        };
        let shown = settings(&desk);
        let shown = shown.permissions.iter().find(|at| at.current);
        assert_eq!(shown.map(|at| &*at.value), Some(usual));
        desk.write("fix the totals");
        desk.start();
        let asked = desk.task().agent.and_then(|agent| agent.settings);
        let permission = asked.expect("with settings").permission;
        assert_eq!(permission.as_deref(), Some(usual));
    }
    let mut desk = desk();
    desk.new_sandbox();
    desk.new_does(NewAgentAct::Pick {
        agent: "claude".into(),
        pick: NewAgentPick::Permission(Some("default".into())),
    });
    desk.write("fix the totals");
    desk.start();
    let asked = desk.task().agent.and_then(|agent| agent.settings);
    assert_eq!(
        asked.expect("with settings").permission.as_deref(),
        Some("default")
    );
}

#[test]
fn a_sandbox_that_was_not_made_brings_the_message_back() {
    let mut desk = desk();
    desk.new_sandbox();
    desk.write("fix the totals");
    desk.says(|at| at.refuses = Some("boat has no such size.".into()));
    desk.start();
    assert_eq!(desk.written(), "fix the totals");
    assert_eq!(desk.new_page().place, RunsIn::NewSandbox);
    let why = desk.new_page().why.clone().expect("it says why");
    assert!(
        format!("{why:?}").contains("boat has no such size."),
        "{why:?}"
    );
}

#[test]
fn a_start_whose_answer_was_lost_is_asked_again_and_makes_one() {
    let mut desk = desk();
    desk.new_sandbox();
    desk.write("fix the totals");
    let at = desk.laptop;
    let held = desk.w.hold_reply(&desk.app, Kind::StartTask, at);
    let start = desk.new_page().start.clone();
    desk.app.press(&start);
    desk.w.until_held(&held);
    desk.w.restart_daemon(desk.laptop);
    desk.w.lose(held);
    desk.w.settle();
    desk.w.advance(60_000);
    let asked = desk.asked();
    let tasks: Vec<_> = asked
        .iter()
        .filter(|it| it.kind() == Kind::StartTask)
        .collect();
    assert_eq!(tasks.len(), 2, "{tasks:?}");
    assert_eq!(tasks[0], tasks[1], "the same one");
}

#[test]
fn what_was_chosen_of_a_sandbox_is_there_after_the_app_was_quit() {
    let mut desk = desk();
    desk.new_sandbox();
    desk.new_does(NewAgentAct::StartFrom(StartPoint::PullRequest(482)));
    desk.write("half a thought");
    desk.app
        .step(app_core::kit::Input::Host(HostNews::Quitting));
    desk.w.settle();
    desk.app = desk.w.relaunch(desk.app);
    desk.w.settle();
    desk.page_of_new();
    assert_eq!(desk.written(), "half a thought");
    assert_eq!(desk.new_page().place, RunsIn::NewSandbox);
    let from = desk
        .new_page()
        .start_from
        .clone()
        .expect("it starts somewhere");
    assert_eq!(from.name, "#482");
}

#[test]
fn a_folder_of_no_repository_anyone_serves_asks_for_one() {
    let mut desk = desk();
    desk.laptop.repo("scratch");
    desk.laptop.agent_in("scratch-first", "~/scratch");
    desk.w.settle();
    desk.new_sandbox();
    let device = ByteKey(desk.laptop.host_id());
    let path = desk.laptop.home().join("scratch");
    let path = path.to_string_lossy().into_owned();
    desk.new_does(NewAgentAct::InFolder {
        device,
        path,
        in_repository: None,
    });
    let sandbox = desk.its_sandbox().clone();
    assert_eq!(sandbox.repository, None);
    desk.write("tidy up");
    assert_eq!(desk.new_page().start, Offer::Disabled(Why::NoRepository));
    let shop = &sandbox.choose.yours[0];
    assert_eq!((&*shop.name, shop.chosen), ("shop", false));
    desk.press(&shop.pick);
    assert_eq!(desk.its_sandbox().repository.as_deref(), Some("shop"));
    desk.start();
    assert_eq!(desk.task().repository, SHOP);
}

// --- what it starts from ------------------------------------------------------

fn start_points() -> wire::ListStartPointsResponse {
    let pull = |number, title: &str, from_outside| wire::StartPullRequest {
        number,
        title: title.into(),
        branch: format!("fix-{number}"),
        from_outside,
        comments: 2,
        checks_failing: number == 482,
        author: if from_outside { "pat-dev" } else { "ada" }.into(),
    };
    wire::ListStartPointsResponse {
        default_branch: "main".into(),
        branches: vec![wire::StartBranch {
            name: "rails-8-1".into(),
            checked_out: true,
            unpushed_commits: 3,
            only_here: false,
        }],
        pull_requests: vec![
            pull(482, "Cart totals", false),
            pull(490, "New theme", true),
        ],
        no_pull_requests: None,
    }
}

#[test]
fn it_starts_from_a_branch_or_a_pull_request_of_the_repository() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.start_points.insert(SHOP.into(), start_points());
    });
    desk.new_sandbox();
    let from = desk.new_page().start_from.clone().expect("there is a menu");
    assert_eq!(
        (&*from.name, from.open, &from.looking),
        ("main", false, &None)
    );
    let names = |rows: &[app_core::new_agent::StartRow]| -> Vec<(String, Option<String>)> {
        let rows = rows.iter();
        rows.map(|row| (row.name.clone(), row.detail.clone()))
            .collect()
    };
    let said = |words: &str| Some(words.to_owned());
    assert_eq!(
        names(&from.branches),
        [
            ("main".into(), said("A new branch from the latest main")),
            (
                "rails-8-1".into(),
                said("Checked out here. Push 3 commits first to include them")
            ),
        ]
    );
    assert_eq!(
        names(&from.pull_requests),
        [
            (
                "#482 Cart totals".into(),
                said("fix-482 · 2 comments · checks failing")
            ),
            (
                "#490 New theme".into(),
                said("fix-490 · 2 comments · from outside")
            ),
        ]
    );
    desk.press(&from.turn);
    let search = FieldId::StartFrom(desk.profile());
    desk.app.type_into(&search, "cart");
    let from = desk.new_page().start_from.clone().expect("it is open");
    assert_eq!((from.open, from.pull_requests.len()), (true, 1));
    assert_eq!(from.enter, from.pull_requests[0].pick, "Return takes it");
    desk.press(&from.enter);
    let from = desk.new_page().start_from.clone().expect("there is a menu");
    assert_eq!((&*from.name, from.open), ("#482", false));
    desk.write("answer the comments");
    desk.start();
    let at = desk.task().start_from.and_then(|from| from.at);
    assert_eq!(at, Some(wire::start_from::At::PullRequest(482)));
}

#[test]
fn a_pull_request_from_outside_is_asked_about_before_its_code_runs() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.start_points.insert(SHOP.into(), start_points());
    });
    desk.new_sandbox();
    desk.write("have a look");
    desk.new_does(NewAgentAct::StartFrom(StartPoint::PullRequest(490)));
    assert_eq!(desk.new_page().start, Offer::Disabled(Why::NotConfirmed));
    let asks = desk.new_page().notice.clone().expect("it asks");
    assert_eq!(
        asks.title,
        "#490 was written by someone who can’t push to this repository. Its code runs beside \
         your sign-ins."
    );
    desk.choose(&asks.buttons, "Use It");
    assert_eq!(desk.new_page().notice, None);
    desk.start();
    let at = desk.task().start_from.and_then(|from| from.at);
    assert_eq!(at, Some(wire::start_from::At::PullRequest(490)));
}

/// A closed one, or any where pull requests cannot be listed: that nothing is
/// known of it is no reason to run it unasked.
#[test]
fn a_pull_request_nothing_is_known_of_is_asked_about_too() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.start_points.insert(SHOP.into(), start_points());
    });
    let at = desk.laptop;
    let held = desk.w.hold_request(&desk.app, Kind::ListStartPoints, at);
    desk.new_sandbox();
    desk.write("have a look");
    desk.new_does(NewAgentAct::StartFrom(StartPoint::PullRequest(7)));
    // Who wrote it is on its way: nothing is asked, and nothing starts.
    assert_eq!(desk.new_page().notice, None);
    assert_eq!(desk.new_page().start, Offer::Disabled(Why::NotConfirmed));
    desk.w.advance(9_000);
    assert_eq!(desk.new_page().start, Offer::Disabled(Why::NotConfirmed));
    let asks = desk.new_page().notice.clone().expect("it asks");
    assert_eq!(
        asks.title,
        "amux can’t tell who wrote #7. Its code runs beside your sign-ins."
    );
    desk.choose(&asks.buttons, "Use It");
    desk.w.lose(held);
    // Said of this one: the seventh of another repository is somebody else's.
    let other = "github.com/acme/other".to_owned();
    desk.new_does(NewAgentAct::Repository(other));
    desk.new_does(NewAgentAct::Repository(SHOP.to_owned()));
    desk.new_does(NewAgentAct::StartFrom(StartPoint::PullRequest(7)));
    desk.w.advance(9_000);
    let asks = desk.new_page().notice.clone().expect("it asks again");
    desk.choose(&asks.buttons, "Use It");
    desk.start();
    let at = desk.task().start_from.and_then(|from| from.at);
    assert_eq!(at, Some(wire::start_from::At::PullRequest(7)));
}

#[test]
fn a_branch_can_be_typed_where_none_are_listed() {
    let mut desk = desk();
    desk.new_sandbox();
    let from = desk.new_page().start_from.clone().expect("there is a menu");
    assert_eq!((&*from.name, from.branches.len()), ("Default Branch", 1));
    assert_eq!(
        from.said.as_deref(),
        Some("Type a branch, or a pull request’s number.")
    );
    desk.press(&from.turn);
    let search = FieldId::StartFrom(desk.profile());
    desk.app.type_into(&search, "ada/totals");
    let from = desk.new_page().start_from.clone().expect("it is open");
    assert_eq!(
        from.typed.as_ref().map(|row| &*row.name),
        Some("ada/totals")
    );
    desk.press(&from.enter);
    assert_eq!(
        desk.new_page().start_from.as_ref().unwrap().name,
        "ada/totals"
    );
}

#[test]
fn branches_that_never_come_leave_the_default_branch() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.start_points.insert(SHOP.into(), start_points());
    });
    let at = desk.laptop;
    let held = desk.w.hold_request(&desk.app, Kind::ListStartPoints, at);
    desk.new_sandbox();
    let from = desk.new_page().start_from.clone().expect("there is a menu");
    assert_eq!(from.looking.as_deref(), Some("Looking for branches…"));
    assert_eq!(from.said, None);
    desk.w.advance(9_000);
    let from = desk.new_page().start_from.clone().expect("there is a menu");
    assert_eq!(from.looking, None);
    assert!(from.said.is_some());
    desk.write("fix the totals");
    desk.start();
    assert_eq!(desk.task().start_from, None);
    desk.w.lose(held);
}

/// What a checkout knows is there to choose while GitHub says nothing.
#[test]
fn a_silent_github_holds_up_no_branch() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.start_points.insert(SHOP.into(), start_points());
        at.github_is_silent = true;
    });
    desk.new_sandbox();
    let from = desk.new_page().start_from.clone().expect("there is a menu");
    assert_eq!(from.branches.len(), 2);
    assert_eq!(from.looking.as_deref(), Some("Looking for pull requests…"));
    desk.press(&from.branches[1].pick);
    desk.write("finish it");
    desk.start();
    let at = desk.task().start_from.and_then(|from| from.at);
    assert_eq!(at, Some(wire::start_from::At::Branch("rails-8-1".into())));

    desk.new_sandbox();
    desk.w.advance(9_000);
    let from = desk.new_page().start_from.clone().expect("there is a menu");
    assert_eq!((from.branches.len(), &from.looking), (2, &None));
    assert!(from.said.is_some());
}

/// A sandbox clones what was pushed; a worktree is made from what is here.
#[test]
fn a_branch_that_was_never_pushed_starts_no_sandbox() {
    let mut points = start_points();
    points.branches[0].only_here = true;
    let folder = |desk: &Desk| desk.new_page().folder.clone().expect("a folder").path;
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.start_points.insert(SHOP.into(), points.clone());
    });
    desk.new_sandbox();
    let from = desk.new_page().start_from.clone().expect("there is a menu");
    let row = &from.branches[1];
    assert_eq!(row.pick, Offer::Disabled(Why::NotPushed));
    assert_eq!(
        row.detail.as_deref(),
        Some("Only on this device. Push it to start from it")
    );
    // Chosen for a worktree, it is no sandbox's either.
    let path = folder(&desk);
    desk.says(|at| drop(at.start_points.insert(path, points)));
    desk.new_does(NewAgentAct::RunIn(RunsIn::NewWorktree));
    let from = desk.new_page().start_from.clone().expect("there is a menu");
    desk.press(&from.branches[2].pick);
    desk.write("finish it");
    assert!(desk.new_page().start.ready().is_some());
    desk.new_does(NewAgentAct::RunIn(RunsIn::NewSandbox));
    assert_eq!(desk.new_page().start, Offer::Disabled(Why::NotPushed));
}

/// Once GitHub said which branches there are, none is started from that isn't.
#[test]
fn a_branch_that_is_not_there_starts_nothing() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.start_points.insert(SHOP.into(), start_points());
    });
    desk.new_sandbox();
    desk.write("finish it");
    desk.new_does(NewAgentAct::StartFrom(StartPoint::Branch("nope".into())));
    assert_eq!(desk.new_page().start, Offer::Disabled(Why::NoSuchBranch));
    let said = desk.new_page().notice.clone().expect("it says so");
    assert_eq!(said.title, "There is no branch nope in shop.");
    desk.press(&said.buttons[0].act);
    let from = desk.new_page().start_from.clone().expect("there is a menu");
    assert!(from.open);
    let field = FieldId::StartFrom(desk.profile());
    desk.app.type_into(&field, "nope");
    let from = desk.new_page().start_from.clone().expect("there is a menu");
    assert_eq!(from.enter, Offer::Disabled(Why::NoSuchBranch));

    // Said by nobody, it may be there.
    desk.says(|at| {
        let found = at.start_points.get_mut(SHOP).unwrap();
        found.no_pull_requests = Some("GitHub didn’t answer".into());
    });
    desk.page_of_new();
    desk.new_does(NewAgentAct::RunIn(RunsIn::Folder));
    desk.new_does(NewAgentAct::RunIn(RunsIn::NewSandbox));
    desk.new_does(NewAgentAct::StartFrom(StartPoint::Branch("nope".into())));
    assert!(desk.new_page().start.ready().is_some());
}

#[test]
fn a_pull_request_from_outside_is_asked_about_in_a_worktree_too() {
    let mut desk = desk_with(false, all_well);
    desk.new_sandbox();
    let path = desk.new_page().folder.clone().expect("a folder").path;
    desk.says(|at| drop(at.start_points.insert(path, start_points())));
    desk.new_does(NewAgentAct::RunIn(RunsIn::NewWorktree));
    desk.write("have a look");
    desk.new_does(NewAgentAct::StartFrom(StartPoint::PullRequest(482)));
    assert_eq!(desk.new_page().notice, None);
    assert!(desk.new_page().start.ready().is_some());
    desk.new_does(NewAgentAct::StartFrom(StartPoint::PullRequest(490)));
    assert_eq!(desk.new_page().start, Offer::Disabled(Why::NotConfirmed));
    let asks = desk.new_page().notice.clone().expect("it asks");
    assert_eq!(
        asks.title,
        "#490 was written by someone who can’t push to this repository. Its code runs beside \
         your own files and sign-ins."
    );
    desk.choose(&asks.buttons, "Use It");
    assert!(desk.new_page().start.ready().is_some());
    // In the folder itself, nothing is started from it.
    desk.new_does(NewAgentAct::StartFrom(StartPoint::PullRequest(490)));
    desk.new_does(NewAgentAct::RunIn(RunsIn::Folder));
    assert_eq!(desk.new_page().notice, None);
    assert!(desk.new_page().start.ready().is_some());
}

// --- connecting ----------------------------------------------------------------

fn key() -> String {
    format!("boat_{}", "a1".repeat(20))
}

#[test]
fn a_key_copied_on_the_providers_page_connects_it_and_the_message_stays() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.said.providers.clear();
        at.keys.insert(key());
    });
    desk.new_sandbox();
    desk.write("fix the totals");
    assert_eq!(desk.new_page().start, Offer::Disabled(Why::NoProvider));
    let nowhere = desk.need("Where should sandboxes run?");
    desk.choose(nowhere.button.as_slice(), "Choose…");
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.title, "Where should sandboxes run?");
    let clouds = sheet.providers.last().expect("there are clouds");
    let names: Vec<&str> = clouds.rows.iter().map(|at| &*at.name).collect();
    assert_eq!(names, ["Fly Sprites", "E2B", "boat"]);
    desk.choose(clouds.rows[2].button.as_slice(), "Connect");
    assert_eq!(desk.opened(), [KEY_PAGE]);
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.title, "Connect boat");
    assert_eq!(
        sheet.words,
        [
            "Your browser is open. Copy a key from its API Keys page. One of the kind “ci” is \
             enough. Choose the longest lifetime it offers. amux picks it up from there."
        ]
    );
    let note = sheet.note.expect("what surprises people is said before");
    assert_eq!(note.title, "Worth knowing");
    assert!(sheet.waits, "nothing is to be pressed here");
    // They go and make a key, and come back with something else first.
    let away = |desk: &mut Desk, copied: &str| {
        desk.app.host(HostNews::Active(false));
        desk.app.host(HostNews::Active(true));
        let effects = desk.app.effects();
        let profile = desk.profile();
        let reads = Effect::ReadClipboard { profile };
        assert_eq!(effects, [reads], "what was copied is asked for");
        desk.does(SandboxesAct::Copied(copied.into()));
    };
    away(&mut desk, "fix the totals in the cart");
    let waits = Some("Waiting for you to copy the key");
    assert_eq!(desk.sheet().working.as_deref(), waits, "that was no key");
    away(&mut desk, &format!("{}ff", key()));
    let refused = desk.sheet().problem.clone();
    assert_eq!(
        refused.as_deref(),
        Some("That key didn’t work: This key isn’t one of ours.")
    );
    away(&mut desk, &format!(" {}\n", key()));
    assert!(desk.no_sheet());
    let id = key().into_bytes();
    desk.says(|at| {
        at.said.providers = vec![wire::SandboxProviderStatus {
            sandbox_provider_id: id,
            ..boat()
        }];
    });
    assert_eq!(desk.written(), "fix the totals");
    desk.start();
    assert_eq!(desk.task().sandbox_provider_id, key().into_bytes());
}

#[test]
fn a_key_never_shows_and_is_never_said_in_a_line_of_debug() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.said.providers.clear();
    });
    desk.does(SandboxesAct::Connect(ProviderKind::Boat));
    let field = desk.sheet().field.clone().expect("a key can be pasted");
    assert!(field.secret);
    let id = FieldId::SandboxKey(desk.profile());
    desk.app.type_into(&id, &key());
    desk.press_in_sheet("Connect");
    let left = desk.sheet().field.clone().expect("it was refused");
    assert_eq!(desk.app.written(&id).text, "");
    assert!(left.secret);
}

// --- the first of a repository ------------------------------------------------

/// Everything the first one needs is on one card, met or not. Once it is all
/// there the files close to a line, and can be opened again.
#[test]
fn the_first_sandbox_of_all_shows_everything_it_needs_on_one_card() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.said.repositories.clear();
        at.said.sign_ins.clear();
        at.checkout(&[(".env", ""), (".env.production", "Looks like production")]);
        at.to_import();
    });
    desk.new_sandbox();
    desk.write("fix the totals");
    let stands = |desk: &Desk| {
        let needs = desk.needs().expect("it is the first");
        let rows = needs.rows.into_iter();
        let rows = rows.map(|row| (row.name, row.line, row.state));
        (needs.title.expect("it says so"), rows.collect::<Vec<_>>())
    };
    let row = |name: &str, line: &str, state| (name.to_owned(), line.to_owned(), state);
    use NeedState::{Done, Open};
    assert_eq!(
        stands(&desk),
        (
            "Your first sandbox".to_owned(),
            vec![
                row("boat", "ada@acme.dev", Done),
                row("Claude", "Sandboxes get a sign-in of their own", Open),
                row("GitHub", "To clone shop and push to it", Open),
                row(
                    "Files that aren’t in Git",
                    "Agents will be able to read them",
                    Open
                ),
                row(
                    "Your instructions and skills",
                    "AGENTS.md and 2 skills, copied from this Mac",
                    Done
                ),
            ]
        )
    );
    assert!(desk.new_page().start.ready().is_none());
    let ticks = |desk: &Desk| -> Vec<FileTick> {
        let files = desk.need("Files that aren’t in Git").files;
        files.expect("there are files to tick").ticks
    };
    let picked: Vec<_> = ticks(&desk)
        .into_iter()
        .map(|at| (at.path, at.on))
        .collect();
    let picked: Vec<_> = picked.iter().map(|(path, on)| (&**path, *on)).collect();
    assert_eq!(picked, [(".env", true), (".env.production", false)]);
    let why = ticks(&desk)[1].said.clone();
    assert_eq!(why.as_deref(), Some("Looks like production"));

    desk.says(|at| at.said.sign_ins = ["claude", "github"].map(|it| sign_in(it, true)).into());
    let (title, rows) = stands(&desk);
    assert_eq!(
        title,
        "Your first sandbox. The next one starts without this"
    );
    assert_eq!(
        rows[1..4],
        [
            row("Claude", "Signed in", Done),
            row("GitHub", "Signed in. Reaches all your repositories", Done),
            row("Files that aren’t in Git", ".env", Done),
        ]
    );
    let opens = desk.need("Files that aren’t in Git").opens;
    desk.press(&opens);
    let production = ticks(&desk)[1].turn.clone();
    desk.press(&production);
    let env = ticks(&desk)[0].turn.clone();
    desk.press(&env);
    desk.start();
    let asked = desk.asked();
    assert_eq!(asked.len(), 3, "the files are shared and it is started");
    let copied = asked.iter().find_map(|asked| match asked {
        Request::ImportPersonal(copied) => Some(copied),
        _ => None,
    });
    let copied = copied.expect("the instructions are copied");
    assert_eq!(copied.text, ".claude/CLAUDE.md");
    assert_eq!(copied.skills, ["handoff", "release"]);
    let share = asked.iter().find_map(|asked| match asked {
        Request::ShareFiles(share) => Some(share),
        _ => None,
    });
    let share = share.expect("the files are shared");
    assert_eq!(
        (&*share.repository, &*share.paths),
        (SHOP, &[".env.production".to_owned()][..])
    );
}

/// The person's instructions and skills are left out where they say so.
#[test]
fn instructions_and_skills_can_be_left_out_of_the_first_sandbox() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.said.repositories.clear();
        at.checkout(&[(".env", "")]);
        at.to_import();
    });
    desk.new_sandbox();
    desk.write("fix the totals");
    let switch = |desk: &Desk| {
        let row = desk.need("Your instructions and skills");
        row.switch.expect("it can be left out")
    };
    let (on, turn) = (switch(&desk).on, switch(&desk).turn);
    assert!(on);
    desk.press(&turn);
    assert!(!switch(&desk).on);
    desk.start();
    let asked = desk.asked();
    let asked = |kind| asked.iter().any(|asked| asked.kind() == kind);
    assert!(asked(Kind::StartTask) && !asked(Kind::ImportPersonal));
}

/// A first sandbox started before its files are found would go without them,
/// and say nothing of it.
#[test]
fn the_first_sandbox_waits_until_what_goes_with_it_is_found() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.said.repositories.clear();
        at.checkout(&[(".env", "")]);
        at.to_import();
    });
    desk.page_of_new();
    desk.write("fix the totals");
    let files = desk.w.hold_reply(&desk.app, Kind::FindFiles, desk.laptop);
    let personal = desk
        .w
        .hold_reply(&desk.app, Kind::FindPersonal, desk.laptop);
    desk.new_does(NewAgentAct::RunIn(RunsIn::NewSandbox));
    let (git, told) = ("Files that aren’t in Git", "Your instructions and skills");
    let looks = |desk: &Desk, name| {
        let row = desk.need(name);
        (row.line == "Looking…").then_some(row.state)
    };
    assert_eq!(looks(&desk, git), Some(NeedState::AtWork));
    assert_eq!(looks(&desk, told), Some(NeedState::AtWork));
    let waits = Offer::Disabled(Why::StillLooking);
    assert_eq!(desk.new_page().start, waits);
    desk.w.release(files);
    desk.w.settle();
    assert_eq!(looks(&desk, git), None);
    assert_eq!(
        desk.new_page().start,
        waits,
        "the other is still looked for"
    );
    desk.w.release(personal);
    desk.w.settle();
    assert_eq!(looks(&desk, told), None);
    desk.start();
    let asked = desk.asked();
    let asked = |kind| asked.iter().any(|asked| asked.kind() == kind);
    assert!(asked(Kind::ShareFiles) && asked(Kind::ImportPersonal));
}

/// What was ticked, added and left out for a message stays for as long as the
/// message does: on another page, and after the app was quit.
#[test]
fn what_goes_with_the_first_sandbox_is_chosen_once_for_a_message() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.said.repositories.clear();
        at.checkout(&[(".env", ""), (".env.local", "")]);
        at.to_import();
    });
    desk.new_sandbox();
    desk.write("fix the totals");
    let ticks = |desk: &Desk| -> Vec<(String, bool)> {
        let files = desk.need("Files that aren’t in Git").files;
        let ticks = files.expect("there are files to tick").ticks;
        ticks.into_iter().map(|at| (at.path, at.on)).collect()
    };
    let turned = |path: &str, on| NewAgentAct::TurnFile {
        path: path.to_owned(),
        on,
    };
    desk.new_does(turned(".env", false));
    desk.new_does(NewAgentAct::AddFiles(vec!["app.json".to_owned()]));
    desk.new_does(NewAgentAct::TakePersonal(false));
    let chosen = [(".env", false), (".env.local", true), ("app.json", true)];
    let chosen = chosen.map(|(path, on)| (path.to_owned(), on));
    assert_eq!(ticks(&desk), chosen);

    desk.go(DeskIntent::OpenPage(Page::Settings));
    desk.page_of_new();
    assert_eq!(ticks(&desk), chosen);

    desk.app
        .step(app_core::kit::Input::Host(HostNews::Quitting));
    desk.w.settle();
    desk.app = desk.w.relaunch(desk.app);
    desk.w.settle();
    desk.page_of_new();
    assert_eq!(ticks(&desk), chosen);
    desk.start();
    let asked = desk.asked();
    let share = asked.iter().find_map(|asked| match asked {
        Request::ShareFiles(share) => Some(&share.paths[..]),
        _ => None,
    });
    let paths = [".env.local", "app.json"].map(str::to_owned);
    assert_eq!(share, Some(&paths[..]));
    assert!(asked.iter().all(|it| it.kind() != Kind::ImportPersonal));
}

/// After a repository's first only what is missing is said, and only of the
/// agent that is picked.
#[test]
fn a_later_sandbox_asks_only_for_what_is_missing() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.said.sign_ins.retain(|at| at.program != "codex");
    });
    desk.new_sandbox();
    assert_eq!(desk.needs(), None);
    desk.new_does(NewAgentAct::Agent("codex".into()));
    let needs = desk.needs().expect("Codex is signed out");
    let names: Vec<&str> = needs.rows.iter().map(|row| &*row.name).collect();
    assert_eq!((needs.title, names), (None, vec!["Codex"]));
    // A second repository's first says whose it is.
    desk.says(|at| {
        at.said.repositories[0].at.clear();
        at.said.repositories[0].sets_up_first = true;
        at.said.sandboxes = vec![shown::one(vec![7; 32])];
        at.checkout(&[(".env", "")]);
    });
    let title = desk.needs().and_then(|needs| needs.title);
    assert_eq!(title.as_deref(), Some("First sandbox for shop"));
}

/// One press takes a sandbox and where it runs. What the daemon says is
/// usual is taken until the person picks another.
#[test]
fn where_a_sandbox_runs_is_picked_with_it() {
    let mut desk = desk();
    shown::computers(&mut desk.w, desk.laptop);
    desk.w.settle();
    let atlas = |desk: &Desk| {
        let places = desk.new_page().sandbox_places.clone();
        let places = places.expect("the daemon runs them");
        let atlas = places.rows.iter().find(|at| at.name == "atlas").cloned();
        (places, atlas.expect("atlas runs them"))
    };
    desk.page_of_new();
    let (places, at) = atlas(&desk);
    assert_eq!(places.title, "New Sandbox");
    assert_eq!(places.more.name, "Add a Provider…");
    assert!(places.rows.iter().all(|at| !at.chosen), "it is the folder");
    desk.press(&at.pick);
    assert_eq!(desk.new_page().place, RunsIn::NewSandbox);
    assert_eq!(desk.new_page().runs_in, "New Sandbox on atlas");
    assert!(atlas(&desk).1.chosen);

    let mut desk = self::desk();
    shown::computers(&mut desk.w, desk.laptop);
    desk.w.settle();
    let usual = atlas_id(&desk);
    desk.says(|at| at.said.usual_sandbox_provider_id = usual);
    desk.new_sandbox();
    assert_eq!(desk.new_page().runs_in, "New Sandbox on atlas");
}

/// A cloud needs Pro, which is said before anything is made at a company; and
/// it goes on to that by itself.
#[test]
fn connecting_a_cloud_begins_with_pro_for_who_has_none() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.said.providers.clear();
    });
    desk.w.at_account(ADA, |account| account.pays = false);
    desk.w.settle();
    desk.does(SandboxesAct::Connect(ProviderKind::Sprites));
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.title, "Connect Fly Sprites");
    assert_eq!(
        sheet.words,
        ["Sandboxes in the cloud need amux Pro. Fly charges you for the machines, separately."]
    );
    assert_eq!(labels(&sheet.buttons), ["Try Pro Free for 7 Days"]);
    assert_eq!(sheet.put_away.label, "Not Now");
    assert_eq!(desk.opened(), Vec::<String>::new());
    desk.w.at_account(ADA, |account| account.pays = true);
    desk.w.settle();
    assert_eq!(desk.opened().len(), 1, "the page the token is made on");
    assert!(desk.sheet().field.is_some());
}

/// The files a project is likely to need are there to tick, one that opens
/// production with why it is not; any other is added by the person.
#[test]
fn a_file_added_by_hand_is_shared_with_those_ticked() {
    let because = "Can open production credentials";
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.checkout(&[(".dev.vars", ""), ("config/master.key", because)]);
    });
    desk.does(SandboxesAct::FindFiles(SHOP.into()));
    let ticks = |desk: &mut Desk| {
        let ticks = desk.sheet().ticks.clone().into_iter();
        ticks
            .map(|at| (at.path, at.on, at.said))
            .collect::<Vec<_>>()
    };
    let offered = [
        (".dev.vars".to_owned(), true, None),
        (
            "config/master.key".to_owned(),
            false,
            Some(because.to_owned()),
        ),
    ];
    assert_eq!(ticks(&mut desk), offered);
    let adds = desk.sheet().adds.clone().expect("it has a checkout");
    desk.does(SandboxesAct::AddFiles(vec![format!(
        "{}/app.json",
        adds.root
    )]));
    let added = ticks(&mut desk).pop();
    assert_eq!(added, Some(("app.json".to_owned(), true, None)));
    desk.does(SandboxesAct::ShareFiles);
    let asked = desk.asked();
    let share = asked.iter().find_map(|asked| match asked {
        Request::ShareFiles(share) => Some(&share.paths),
        _ => None,
    });
    let paths = [".dev.vars".to_owned(), "app.json".to_owned()];
    assert_eq!(share.expect("they are shared"), &paths);
}

#[test]
fn a_program_sandboxes_are_not_signed_in_to_is_signed_in_first() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.said.sign_ins = vec![sign_in("github", true)];
        let page = |said: &str| {
            wire::program_sign_in_card::State::Page(wire::ProgramSignInPage {
                url: "https://claude.ai/oauth".into(),
                wants_answer: true,
                said: said.into(),
                ..Default::default()
            })
        };
        at.sign_ins.insert(
            "claude".into(),
            vec![page(""), page("That code isn’t right.")],
        );
    });
    desk.new_sandbox();
    desk.write("fix the totals");
    assert_eq!(
        desk.new_page().start,
        Offer::Disabled(Why::ProviderInTrouble)
    );
    let claude = desk.need("Claude");
    assert_eq!(claude.line, "Sandboxes get a sign-in of their own");
    desk.choose(claude.button.as_slice(), "Sign In");
    assert_eq!(desk.sheet().title, "Sign In to Claude");
    assert_eq!(desk.opened(), ["https://claude.ai/oauth"]);
    let code = FieldId::SandboxCode(desk.profile());
    desk.app.type_into(&code, "wrong");
    desk.press_in_sheet("Sign In");
    let said = desk.sheet().problem.clone();
    assert_eq!(said.as_deref(), Some("That code isn’t right."));
    assert_eq!(desk.app.written(&code).text, "", "it is typed again");
    desk.app.type_into(&code, "right");
    desk.press_in_sheet("Sign In");
    assert!(desk.no_sheet());
    desk.says(|at| at.said.sign_ins.push(sign_in("claude", true)));
    assert!(matches!(desk.new_page().start, Offer::Ready(_)));
}

// --- in its chat ----------------------------------------------------------------

#[test]
fn a_chat_says_nothing_of_a_sandbox_that_sleeps() {
    let mut desk = desk_with(true, all_well);
    desk.in_chat();
    desk.sandbox_is(|at| at.power = SandboxPower::Asleep as i32);
    assert_eq!((desk.chat_says(), desk.at_work()), (None, None));
    let screen = format!("{:?}", desk.app.screen());
    for word in ["asleep", "wakes", "waking", "Wake"] {
        assert!(!screen.contains(word), "the screen says {word:?}");
    }
}

/// Everything a sandbox tells its person, word for word. The chat has it from
/// here in every app.
#[test]
fn what_a_sandbox_tells_its_person() {
    use SandboxTrouble as Of;
    type Is = fn(&mut SandboxStatus);
    let mut desk = desk();
    desk.in_chat();
    let here = desk.laptop.host_id();
    desk.laptop.says_of_sandboxes(Some(shown::held(|_| {})));
    let fly = wire::SandboxProviderStatus {
        sandbox_provider_id: b"fly".to_vec(),
        kind: wire::SandboxProviderKind::Sprites as i32,
        ..boat()
    };
    desk.says(|at| {
        let mac = wire::SandboxProviderStatus {
            sizes: boat().sizes,
            ..shown::runs_on(here.clone(), "laptop")
        };
        at.said.providers.extend([mac, fly]);
    });
    let tells = |desk: &mut Desk, on: &[u8], is: Is| {
        desk.sandbox_is(|at| {
            at.sandbox_provider_id = on.to_vec();
            is(at);
        });
        let says = desk.chat_says().expect("it says so");
        let says = says.dated(|_| "14:53".to_owned());
        let buttons = says.buttons.into_iter().map(|it| it.label);
        let buttons: Vec<String> = buttons.collect();
        (says.title, says.detail.unwrap_or_default(), buttons)
    };
    let mut says = |on: &[u8], is: Is, title: &str, detail: &str, buttons: &[&str]| {
        let told = tells(&mut desk, on, is);
        let buttons = buttons.iter().map(|it| (*it).to_owned()).collect();
        assert_eq!(told, (title.to_owned(), detail.to_owned(), buttons));
    };

    // On the person's own computer.
    says(
        &here,
        |at| {
            at.trouble = Of::TooManyAwake as i32;
            at.is_unmade = true;
        },
        "This Mac is short of memory. This starts when another sandbox sleeps.",
        "",
        &["Run It in the Cloud", "Sleep “brisk-otter”"],
    );
    says(
        &here,
        |at| at.trouble = Of::TooManyAwake as i32,
        "This Mac is short of memory. This starts when another sandbox sleeps.",
        "",
        &["Sleep “brisk-otter”"],
    );
    says(
        &here,
        |at| at.trouble = Of::Paused as i32,
        "Paused: this Mac is low on memory.",
        "It continues from where it stopped once there’s enough.",
        &[],
    );
    says(
        &here,
        |at| at.trouble = Of::EndedForMemory as i32,
        "This sandbox ran out of memory and started again.",
        "Its files are here. What was running isn’t.",
        &["Use a Bigger Machine"],
    );

    // At a provider.
    says(
        b"boat",
        |at| at.trouble = Of::SignIn as i32,
        "Reconnect boat. Its key ended.",
        "",
        &["Reconnect"],
    );
    says(
        b"boat",
        |at| {
            at.trouble = Of::StartsUsed as i32;
            at.starts_from_ms = Some(53_000);
        },
        "You’ve used all the starts your boat plan includes for now.",
        "This can start from 14:53.",
        &["Open Billing", "Try Now"],
    );
    says(
        b"boat",
        |at| {
            at.trouble = Of::Refused as i32;
            at.size = Some(wire::SandboxSize {
                cpus: 8,
                memory_gb: 16,
            });
            at.plan = Some(wire::SandboxPlan {
                dollars: Some(20),
                ..Default::default()
            });
        },
        "boat’s $20 plan doesn’t have 16 GB machines.",
        "",
        &["Use 8 GB Instead", "Open Billing"],
    );
    says(
        b"fly",
        |at| {
            at.trouble = Of::Refused as i32;
            at.plan = Some(wire::SandboxPlan {
                holds: Some(3),
                ..Default::default()
            });
        },
        "Fly’s Free plan holds 3 sandboxes, counting the one amux prepares.",
        "Its Developer plan has no monthly fee and holds more.",
        &["Open Billing", "Try Now"],
    );
    says(
        b"fly",
        |at| at.trouble = Of::NeedsPro as i32,
        "amux Pro has ended. Sandboxes on Fly Sprites need it.",
        "They’re still in your Fly account.",
        &["Get Pro"],
    );
    says(
        b"boat",
        |at| at.power = SandboxPower::Gone as i32,
        "boat no longer has this sandbox. Anything that wasn’t pushed is lost.",
        "",
        &["Start a New Agent"],
    );
    says(
        b"boat",
        |at| at.trouble = Of::Plan as i32,
        "boat won’t start another sandbox.",
        "",
        &["Open Billing", "Try Now"],
    );
    says(
        b"boat",
        |at| at.trouble = Of::Busy as i32,
        "boat is slow to start sandboxes right now. amux keeps trying.",
        "",
        &["Check Status", "Try Now"],
    );
    says(
        b"boat",
        |at| at.trouble = Of::Refused as i32,
        "boat won’t start this sandbox.",
        "",
        &[],
    );

    // In any of them.
    says(
        b"boat",
        |at| {
            at.trouble = Of::SetUpFailed as i32;
            at.said = "pnpm install ended with an error.".to_owned();
        },
        "shop’s setup failed. The agent is working without it.",
        "pnpm install ended with an error.",
        &["Ask the Agent to Fix It"],
    );
    says(
        b"boat",
        |at| {
            at.trouble = Of::DiskNearlyFull as i32;
            at.nearly_full = Some(wire::DiskUse {
                used_gb: 18,
                total_gb: 20,
            });
        },
        "This sandbox is nearly out of room (18 of 20 GB).",
        "",
        &["Ask the Agent to Clear Space"],
    );
    says(
        b"boat",
        |at| at.trouble = Of::OutOfMemory as i32,
        "This sandbox ran out of memory at 8 GB.",
        "It restarts with 16 GB. Its files stay.",
        &["Use a Bigger Machine", "Not Now"],
    );
    says(
        b"boat",
        |at| at.trouble = Of::NeverAnswered as i32,
        "This sandbox started but didn’t answer, so amux stopped it.",
        "",
        &["Try Again"],
    );

    desk.sandbox_is(|_| {});
    assert_eq!(desk.chat_says(), None);
}

/// One that waits for memory on the person's computer runs at a provider
/// instead: the one they have, or the one they connect for it.
#[test]
fn one_that_waits_for_memory_runs_in_the_cloud_instead() {
    let waits = |desk: &mut Desk| {
        let here = desk.laptop.host_id();
        desk.laptop.says_of_sandboxes(Some(shown::held(|_| {})));
        desk.says(|at| {
            let mac = shown::runs_on(here.clone(), "laptop");
            at.said.providers.push(mac);
        });
        desk.sandbox_is(|at| {
            at.sandbox_provider_id = here;
            at.trouble = SandboxTrouble::TooManyAwake as i32;
            at.is_unmade = true;
        });
        let says = desk.chat_says().expect("it says so");
        desk.choose(&says.buttons, "Run It in the Cloud");
    };
    let moved = |desk: &Desk| {
        let asked = desk.asked().into_iter();
        let mut moved = asked.filter_map(|asked| match asked {
            Request::RunElsewhere(run) => Some((run.sandbox_id, run.sandbox_provider_id)),
            _ => None,
        });
        moved.next()
    };
    let mut has_one = desk();
    let agent = has_one.in_chat();
    waits(&mut has_one);
    assert_eq!(moved(&has_one), Some((agent.host, b"boat".to_vec())));

    let mut has_none = desk();
    let agent = has_none.in_chat();
    has_none.says(|at| {
        at.said.providers.clear();
        at.keys.insert(key());
    });
    waits(&mut has_none);
    let sheet = has_none.sheet().clone();
    assert_eq!(sheet.title, "Where should sandboxes run?");
    let titles: Vec<_> = sheet.providers.iter().map(|it| &*it.title).collect();
    assert_eq!(titles, ["In the Cloud"]);
    assert_eq!(moved(&has_none), None);
    has_none.does(SandboxesAct::Connect(ProviderKind::Boat));
    has_none.does(SandboxesAct::Copied(key()));
    let connected = key().into_bytes();
    assert_eq!(moved(&has_none), Some((agent.host, connected)));
}

/// Its agent is asked in the box, after what the person wrote there, and the
/// chat says no more of it.
#[test]
fn an_agent_is_asked_to_put_right_what_is_wrong_with_its_sandbox() {
    for (trouble, button, asks) in [
        (
            SandboxTrouble::SetUpFailed,
            "Ask the Agent to Fix It",
            "The setup of shop failed in this sandbox. Find out why and fix it.",
        ),
        (
            SandboxTrouble::DiskNearlyFull,
            "Ask the Agent to Clear Space",
            "This sandbox is nearly out of room. Delete what you don’t need here.",
        ),
    ] {
        let mut desk = desk();
        let agent = desk.in_chat();
        let field = FieldId::Message(desk.laptop.chat(&agent));
        desk.app.type_into(&field, "Then go on.");
        let says = desk.sandbox_in_trouble(trouble);
        desk.choose(&says.buttons, button);
        let written = desk.app.written(&field).text;
        assert_eq!(written, format!("Then go on.\n\n{asks}"));
        assert_eq!(desk.chat_says(), None);
    }
}

/// Where its agent had pushed a branch, the next begins there.
#[test]
fn a_lost_sandbox_is_begun_again_from_the_branch_it_pushed() {
    let mut desk = desk();
    let url = format!("https://{SHOP}.git");
    desk.sandbox.repo("shop");
    for args in [
        &["checkout", "--quiet", "-b", "fix-totals"][..],
        &["remote", "add", "origin", &url],
        &["update-ref", "refs/remotes/origin/fix-totals", "HEAD"],
    ] {
        desk.sandbox.git("shop", args);
    }
    let agent = desk.sandbox.agent_in("brisk-otter", "~/shop");
    desk.w.settle();
    desk.go(DeskIntent::OpenChat(desk.laptop.chat(&agent)));
    desk.sandbox_is(|at| at.power = SandboxPower::Gone as i32);
    let gone = desk.chat_says().expect("it says so").buttons;
    desk.choose(&gone, "Start from Its Branch");
    assert_eq!(desk.its_sandbox().repository.as_deref(), Some("shop"));
    desk.write("go on");
    desk.start();
    let Some(Request::StartTask(task)) = desk.asked().pop() else {
        panic!("it is started");
    };
    let from = task.start_from.and_then(|from| from.at);
    assert_eq!(
        from,
        Some(wire::start_from::At::Branch("fix-totals".into()))
    );
}

#[test]
fn each_button_of_a_trouble_does_what_it_says() {
    let mut desk = desk();
    let agent = desk.in_chat();
    let billing = desk.sandbox_in_trouble(SandboxTrouble::Plan).buttons;
    desk.choose(&billing, "Open Billing");
    let status = desk.sandbox_in_trouble(SandboxTrouble::Busy).buttons;
    desk.choose(&status, "Check Status");
    assert_eq!(
        desk.opened(),
        [
            "https://boat.dev/dashboard?tab=billing",
            "https://status.boat.dev"
        ]
    );
    let full = desk.sandbox_in_trouble(SandboxTrouble::OutOfMemory);
    assert_eq!(
        full.detail.as_deref(),
        Some("It restarts with 16 GB. Its files stay.")
    );
    desk.choose(&full.buttons, "Use a Bigger Machine");
    assert_eq!(
        desk.asked().last().map(Request::kind),
        Some(Kind::UseBiggerMachine)
    );
    desk.choose(&full.buttons, "Not Now");
    assert_eq!(desk.chat_says(), None, "it was put aside");
    desk.sandbox_is(|at| {
        at.trouble = SandboxTrouble::Refused as i32;
        at.size = Some(wire::SandboxSize {
            cpus: 8,
            memory_gb: 16,
        });
        at.said = "8 GB is the most.".into();
    });
    let refused = desk.chat_says().expect("it says so");
    assert_eq!(
        refused.detail.as_deref(),
        Some("boat says: “8 GB is the most.”")
    );
    desk.choose(&refused.buttons, "Use 8 GB Instead");
    let Some(Request::SetRepositorySize(set)) = desk.asked().pop() else {
        panic!("its repository's size is changed");
    };
    assert_eq!(set.size.map(|size| size.memory_gb), Some(8));
    // Where its plan is why, that is what they are told, and it is said of
    // this sandbox alone.
    desk.sandbox_is(|at| {
        at.trouble = SandboxTrouble::Refused as i32;
        at.size = Some(wire::SandboxSize {
            cpus: 8,
            memory_gb: 16,
        });
        at.said = "large requires a higher plan".into();
        at.plan = Some(wire::SandboxPlan {
            dollars: Some(20),
            ..Default::default()
        });
    });
    let refused = desk.chat_says().expect("it says so");
    assert_eq!(
        refused.title,
        "boat’s $20 plan doesn’t have 16 GB machines."
    );
    assert_eq!(refused.detail, None);
    let labels: Vec<_> = refused.buttons.iter().map(|it| &*it.label).collect();
    assert_eq!(labels, ["Use 8 GB Instead", "Open Billing"]);
    // The next time it is said again.
    desk.sandbox_is(|_| {});
    let sleep = desk
        .sandbox_in_trouble(SandboxTrouble::TooManyAwake)
        .buttons;
    desk.choose(&sleep, "Sleep “brisk-otter”");
    let Some(Request::SleepNow(slept)) = desk.asked().pop() else {
        panic!("one is put to sleep");
    };
    assert_eq!(slept.sandbox_id, agent.host);
    // One that is gone is begun again as the last was.
    let gone = desk.sandbox_in_trouble(SandboxTrouble::Gone).buttons;
    desk.choose(&gone, "Start a New Agent");
    assert_eq!(desk.new_page().place, RunsIn::NewSandbox);
    assert_eq!(desk.its_sandbox().repository.as_deref(), Some("shop"));
}

#[test]
fn one_that_never_answered_is_wanted_once_more_until_it_is_up() {
    let mut desk = desk();
    let agent = desk.in_chat();
    let awake = |desk: &Desk| desk.laptop.of_sandboxes(|at| at.awake.clone());
    let stopped = |at: &mut SandboxStatus| {
        at.trouble = SandboxTrouble::NeverAnswered as i32;
        at.power = SandboxPower::Asleep as i32;
    };
    let starts = |at: &mut SandboxStatus| at.power = SandboxPower::Starting as i32;
    desk.sandbox_is(stopped);
    let says = desk.chat_says().expect("it says so");
    assert!(awake(&desk).is_empty());
    desk.choose(&says.buttons, "Try Again");
    assert_eq!(awake(&desk), std::slice::from_ref(&agent.host));
    let says = desk.chat_says().expect("nothing came of it yet");
    assert_eq!(says.buttons[0].act, Offer::Disabled(Why::Working));
    desk.sandbox_is(starts);
    assert_eq!(desk.chat_says(), None);
    assert_eq!(awake(&desk).len(), 1, "it is wanted until it is up");
    desk.sandbox_is(|_| {});
    assert!(awake(&desk).is_empty());
    // One that does not answer again can be tried again.
    desk.sandbox_is(stopped);
    let again = desk.chat_says().expect("it says so again").buttons;
    desk.choose(&again, "Try Again");
    desk.sandbox_is(starts);
    desk.sandbox_is(stopped);
    assert!(awake(&desk).is_empty());
    let says = desk.chat_says().expect("it says so again");
    assert!(matches!(says.buttons[0].act, Offer::Ready(_)));
}

#[test]
fn no_sandbox_at_work_is_put_to_sleep_for_another() {
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.sandbox.say(&agent, "start");
    desk.w.settle();
    let says = desk.sandbox_in_trouble(SandboxTrouble::TooManyAwake);
    assert_eq!(says.detail.as_deref(), Some("All of them are working."));
    assert!(says.buttons.is_empty(), "{says:?}");
}

#[test]
fn a_button_that_was_not_done_says_why() {
    let mut desk = desk();
    desk.in_chat();
    let full = desk.sandbox_in_trouble(SandboxTrouble::OutOfMemory);
    desk.says(|at| at.refuses = Some("boat has none left.".into()));
    desk.choose(&full.buttons, "Use a Bigger Machine");
    assert_eq!(desk.notices(), ["The sandbox is as large as it was."]);
    let notices = desk.app.screen().pages.notices.clone();
    let why = notices[0].detail.as_deref();
    assert!(
        why.is_some_and(|why| why.contains("boat has none left.")),
        "{why:?}"
    );
    desk.choose(&notices[0].buttons, "OK");
    assert!(desk.notices().is_empty());
}

#[test]
fn a_setup_an_agent_proposes_is_asked_about_as_a_question_is() {
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.says(Sandboxes::shop_is_not_set_up);
    desk.sandbox_is(|at| shown::proposes(at, &agent.agent));
    let row = desk
        .app
        .screen()
        .agents
        .iter()
        .find(|row| row.row.card.agent == agent);
    let row = row.expect("it is listed").clone();
    assert_eq!(row.row.card.state, RowState::NeedsYou);
    let said = SecondLine::Said(Said::SetUpProposed {
        repository: "shop".into(),
        changes: false,
    });
    assert_eq!(row.row.second_line, said);
    let card = desk.card().expect("it is asked");
    let AskBody::SetUp {
        path,
        patch,
        warning,
        ..
    } = &card.card.body
    else {
        panic!("{:?}", card.card.body);
    };
    assert_eq!(
        (&**path, patch[0].hunks[0].lines.len()),
        (".agents/setup", 6)
    );
    assert!(warning.is_empty());

    desk.press(&card.main.expect("yes is expected").press);
    assert_eq!(desk.answered(), [(1, SetUpAnswer::Use)]);
    assert!(
        desk.sandbox.prompts_of(&agent).is_empty(),
        "it is told nothing"
    );
    let card = desk.card().expect("until its daemon has it");
    assert_eq!(card.card.state, CardState::Sending);
    desk.sandbox_is(|at| {
        at.set_up_ready = Some(wire::SetUpReady {
            agent_id: agent.agent.clone(),
            at_ms: i64::MAX,
        });
    });
    assert_eq!(desk.card(), None);
    let chats = &desk.app.screen().chats;
    let rows = &chats.values().next().expect("a chat is open").rows;
    let ready = RowKind::SetUpReady {
        repository: "shop".into(),
    };
    assert_eq!(rows.last().map(|row| &row.kind), Some(&ready));
}

#[test]
fn a_setup_is_answered_in_every_other_way_too() {
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.says(Sandboxes::shop_is_set_up);
    desk.sandbox_is(|at| shown::proposes_a_change(at, &agent.agent));
    let card = desk.card().expect("it is asked");
    let AskBody::SetUp {
        title,
        added,
        removed,
        patch,
        ..
    } = &card.card.body
    else {
        panic!("{:?}", card.card.body);
    };
    assert_eq!((*added, *removed), (1, 0));
    assert_eq!(title, "Change how sandboxes for shop start?");
    assert_eq!(
        patch[0].hunks[0].lines.len(),
        3,
        "a line around it is shown"
    );

    // Another proposal is another card, though the first was answered.
    desk.press(&card.refusals[0].press);
    desk.says(Sandboxes::shop_is_not_set_up);
    desk.sandbox_is(|at| {
        shown::proposes(at, &agent.agent);
        at.proposal.as_mut().expect("just made").number = 2;
    });
    let card = desk.card().expect("the newer one is asked about");
    assert_eq!(card.card.state, CardState::Open);
    desk.press(&card.others[0].press);
    let told = desk.sandbox.prompts_of(&agent);
    assert!(told[0].contains("open a pull request"), "{told:?}");

    let answers = [(1, SetUpAnswer::DontUse), (2, SetUpAnswer::Use)];
    assert_eq!(desk.answered(), answers);
}

/// Its value stays where it is: the card says whose it is, by its name.
#[test]
fn a_key_an_agent_added_is_offered_by_its_name() {
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.says(Sandboxes::shop_is_set_up);
    desk.sandbox_is(|at| shown::proposes_a_key(at, &agent.agent));
    let card = desk.card().expect("it is asked");
    let AskBody::SetUp {
        title, patch, adds, ..
    } = &card.card.body
    else {
        panic!("{:?}", card.card.body);
    };
    assert_eq!(title, "Change how sandboxes for shop start?");
    assert!(patch.is_empty(), "no script of it changes");
    let said: String = adds[0].said.iter().map(|run| &*run.text).collect();
    assert_eq!(
        (&*adds[0].path, &*said),
        (".env", "Adds STRIPE_KEY, as it is in this sandbox")
    );
    assert!(card.others.is_empty(), "a key goes in no pull request");
    desk.press(&card.main.expect("yes is expected").press);
    assert_eq!(desk.answered(), [(1, SetUpAnswer::Use)]);
}

#[test]
fn a_setup_can_be_replied_to_in_words() {
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.says(Sandboxes::shop_is_not_set_up);
    desk.sandbox_is(|at| shown::proposes(at, &agent.agent));
    desk.press(&desk.card().expect("it is asked").reply.clone());
    let card = desk.card().expect("they write");
    let chat = desk.laptop.chat(&agent);
    let field = FieldId::Ask(chat, card.card.key.clone(), AskField::Reply);
    desk.app.type_into(&field, "Leave Redis out.");
    desk.press(
        &desk
            .card()
            .and_then(|it| it.replying)
            .expect("they do")
            .send,
    );
    let told = desk.sandbox.prompts_of(&agent);
    assert_eq!(told, ["Leave Redis out."]);
    assert_eq!(desk.answered(), [(1, SetUpAnswer::Replied)]);
}

#[test]
fn an_answer_that_is_not_kept_leaves_the_setup_to_be_answered() {
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.says(Sandboxes::shop_is_not_set_up);
    desk.sandbox_is(|at| shown::proposes(at, &agent.agent));
    desk.says(|at| at.refuses = Some("The disk is full.".into()));
    desk.press(&desk.card().expect("it is asked").others[0].press.clone());
    let card = desk.card().expect("it still is");
    let CardState::Rejected(why) = &card.card.state else {
        panic!("{:?}", card.card.state);
    };
    assert!(why.detail.as_ref().is_some_and(|why| why.contains("full")));
    assert!(desk.sandbox.prompts_of(&agent).is_empty());
    desk.press(&card.main.expect("it can be answered again").press);
    assert_eq!(desk.answered().len(), 2);
}

/// Whoever wrote what it works on may have had it write the script.
#[test]
fn a_setup_from_a_strangers_pull_request_says_whose_that_is() {
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.says(Sandboxes::shop_is_not_set_up);
    for (author, says) in [("pat-dev", "by pat-dev, who isn’t"), ("", "can’t tell who")] {
        desk.sandbox_is(|at| {
            shown::proposes(at, &agent.agent);
            at.outside_author = Some(author.to_owned());
        });
        let card = desk.card().expect("it is asked");
        let AskBody::SetUp { warning, .. } = &card.card.body else {
            panic!("{:?}", card.card.body);
        };
        let said: String = warning.iter().map(|run| &*run.text).collect();
        assert!(said.contains(says), "{said}");
    }
}

#[test]
fn the_page_says_who_changed_the_setup_and_why_there_is_none() {
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.sandbox_is(|_| {});
    let chat = wire::AgentRef {
        host_id: agent.host.clone(),
        agent_id: agent.agent.clone(),
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.expect("after 1970").as_millis() as i64;
    let set_up = |saved_at_ms, changed| wire::SharedSetUpScript {
        script: Some(wire::SetUpScript {
            setup: "mise install\n".into(),
            resume: String::new(),
        }),
        chat: Some(chat.clone()),
        saved_at_ms,
        changed,
    };
    desk.repository_is(|at| at.set_up = Some(set_up(now, true)));
    let shop = desk.page().repositories[0].clone();
    let changed = shop.changed.expect("it says who changed it");
    assert_eq!(changed.words, "Setup changed today in");
    assert_eq!((&*changed.chat.label, shop.count), ("brisk-otter", None));
    let menu: Vec<_> = shop.menu.iter().map(|one| one.button.clone()).collect();
    assert_eq!(
        labels(&menu),
        [
            "View Setup Script",
            "Open the Chat That Made It",
            "Build a Clean Copy",
            "Forget This Setup…",
            "Add a File…",
        ]
    );
    desk.choose(&menu, "View Setup Script");
    let sheet = desk.app.screen().pages.sandboxes_around.sheet.clone();
    let files = sheet.expect("it is shown").files;
    assert_eq!(files, [(".agents/setup".into(), "mise install".into())]);

    desk.repository_is(|at| at.set_up = Some(set_up(0, true)));
    let shop = desk.page().repositories[0].clone();
    assert_eq!(
        (shop.changed, shop.count.as_deref()),
        (None, Some("1 sandbox"))
    );

    desk.repository_is(|at| {
        (at.set_up, at.at) = (None, Vec::new());
        at.not_set_up = "The database needs a file only your team has.".into();
        at.not_set_up_chat = Some(chat.clone());
    });
    let shop = desk.page().repositories[0].clone();
    assert_eq!(shop.trouble.as_deref(), Some("Couldn’t be set up."));
    assert_eq!(shop.line, "The database needs a file only your team has.");
    assert_eq!(shop.why.map(|why| why.label), Some("Open Chat".into()));
}

/// The line at the end of a chat with a message that waits, and since when.
fn starting(desk: &Desk) -> (String, i64) {
    match desk.at_work() {
        Some(ActivityNotice::StartingSandbox { since_ms, words }) => (words, since_ms),
        other => panic!("{other:?}"),
    }
}

/// A message is sent, which the sandbox has yet to take. Returns when.
fn sends_one_that_waits(desk: &mut Desk, agent: &AgentKey) -> i64 {
    let _ = desk.w.hold_request(&desk.app, Kind::SendInput, agent);
    let field = FieldId::Message(desk.laptop.chat(agent));
    desk.app.type_into(&field, "go on");
    let mut chats = desk.app.screen().chats.values();
    let send = chats.next().unwrap().composer.send.clone();
    desk.press(&send);
    match desk.at_work() {
        Some(ActivityNotice::Working { since_ms }) => since_ms,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_first_start_names_its_step_and_the_clock_goes_on_from_the_message() {
    use wire::SandboxStep::{Cloning, SettingUp, Updating};
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.sandbox_is(|at| at.power = SandboxPower::Starting as i32);
    let sent = sends_one_that_waits(&mut desk, &agent);
    desk.w.advance(10_500);
    assert_eq!(starting(&desk), ("Starting the sandbox".into(), sent));
    for (step, words) in [
        (Cloning, "Getting shop"),
        (SettingUp, "Setting up shop"),
        (Updating, "Updating shop"),
    ] {
        desk.sandbox_is(|at| at.step = step as i32);
        assert_eq!(starting(&desk), (words.into(), sent));
        assert_eq!(desk.chat_says(), None, "the line says all of it");
        desk.w.advance(80_000);
        assert_eq!(desk.chat_says(), None, "something moves");
    }
}

/// Another device sent the message, and this one looks on.
#[test]
fn a_chat_that_is_set_up_says_so_to_whoever_looks() {
    let mut desk = desk();
    desk.in_chat();
    desk.sandbox_is(|at| at.step = wire::SandboxStep::SettingUp as i32);
    assert_eq!(starting(&desk), ("Setting up shop".into(), 0));
}

#[test]
fn a_start_with_nothing_to_show_for_a_minute_is_said_to_take_long() {
    let mut desk = desk();
    let agent = desk.in_chat();
    let began = sends_one_that_waits(&mut desk, &agent);
    desk.sandbox_is(|at| {
        at.power = SandboxPower::Starting as i32;
        at.starting_since_ms = Some(began);
    });
    desk.w.advance(58_000);
    assert_eq!(desk.chat_says(), None);
    desk.w.advance(3_000);
    let says = desk.chat_says().expect("it takes long");
    assert_eq!(
        says.title,
        "boat is taking longer than usual. amux keeps trying."
    );
    assert!(says.waits);
    desk.choose(&says.buttons, "Check Status");
    assert_eq!(desk.opened(), ["https://status.boat.dev"]);
    assert_eq!(starting(&desk).0, "Starting the sandbox", "the line stays");

    // Why it does not start is said in the place of both.
    let says = desk.sandbox_in_trouble(SandboxTrouble::TooManyAwake);
    assert_eq!(says.title, "Starts when another sandbox sleeps.");
    assert_eq!(desk.at_work(), None);
}

#[test]
fn a_provider_is_quoted_and_starts_used_up_say_from_when() {
    let mut desk = desk();
    desk.in_chat();
    desk.sandbox_is(|at| {
        at.trouble = SandboxTrouble::Busy as i32;
        at.said = "No capacity right now.".into();
    });
    let says = desk.chat_says().unwrap();
    assert_eq!(
        says.detail.as_deref(),
        Some("boat says: “No capacity right now.”")
    );
    let used = |at: &mut SandboxStatus| {
        at.trouble = SandboxTrouble::StartsUsed as i32;
        at.said = "You used all 60 starts.".into();
        at.starts_from_ms = Some(53_000);
    };
    desk.sandbox_is(used);
    let says = desk.chat_says().unwrap();
    assert!(says.waits, "nobody has to do anything");
    let drawn = says.dated(|at| {
        assert_eq!(at, 53_000);
        "14:53".into()
    });
    assert_eq!(drawn.detail.as_deref(), Some("This can start from 14:53."));
}

/// The list says why an agent cannot start, in fewer words than its chat, and
/// never without its chat saying so. What passes by itself is not at work and
/// asks nothing of anybody.
#[test]
fn the_list_says_what_stops_an_agent_whose_sandbox_cannot_start() {
    use SandboxTrouble::*;
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.sandbox.say(&agent, "Fix the cart totals");
    desk.w.settle();
    let row = |desk: &Desk| {
        let mut rows = desk.app.screen().agents.iter();
        let row = rows.find(|row| row.row.card.agent == agent);
        let row = row.expect("it is listed");
        let line = match row.row.second_line.clone() {
            SecondLine::Stopped {
                words,
                starts_from_ms,
            } => Some((words, starts_from_ms)),
            _ => None,
        };
        (row.section, row.row.card.state.clone(), line)
    };
    let is = |desk: &mut Desk, power: SandboxPower, trouble: SandboxTrouble| {
        desk.sandbox_is(|at| {
            at.power = power as i32;
            at.trouble = trouble as i32;
            at.starts_from_ms = (trouble == StartsUsed).then_some(53_000);
        });
    };
    let counts = |desk: &Desk| {
        let list = desk.app.screen().pages.fleet.as_ref().unwrap();
        (list.need_you, list.working)
    };
    is(&mut desk, SandboxPower::Starting, Unspecified);
    assert_eq!(row(&desk), (SectionKind::Working, RowState::Working, None));
    let at_work = counts(&desk);
    let one_less = (at_work.0, at_work.1 - 1);

    let waits = [
        (StartsUsed, "Can start from", Some(53_000)),
        (Busy, "Waiting for boat", None),
        (TooManyAwake, "Waiting for another sandbox", None),
        (Paused, "Paused: boat is low on memory", None),
        (DeviceOffline, "Starts when boat is back", None),
        (DeviceGettingReady, "Starts when boat is ready", None),
    ];
    for (trouble, words, from) in waits {
        is(&mut desk, SandboxPower::Starting, trouble);
        let line = Some((words.to_owned(), from));
        assert_eq!(row(&desk), (SectionKind::Live, RowState::Waiting, line));
        assert_eq!(counts(&desk), one_less);
        assert!(desk.chat_says().is_some_and(|says| says.waits));
    }

    let of_the_person = [
        (SignIn, "Reconnect boat"),
        (Plan, "boat won’t start this"),
        (NeedsPro, "boat needs amux Pro"),
        (NeverAnswered, "Its sandbox didn’t start"),
    ];
    for (trouble, words) in of_the_person {
        is(&mut desk, SandboxPower::Starting, trouble);
        let line = Some((words.to_owned(), None));
        let asks = (SectionKind::NeedsYou, RowState::NeedsYou, line);
        assert_eq!(row(&desk), asks);
        assert_eq!(counts(&desk), (one_less.0 + 1, one_less.1));
        assert!(desk.chat_says().is_some_and(|says| !says.waits));
    }

    is(&mut desk, SandboxPower::Gone, Unspecified);
    let words = "boat no longer has this sandbox".to_owned();
    let failed = RowState::Exited(ExitCause::Failed(words.clone()));
    let line = Some((words, None));
    assert_eq!(row(&desk), (SectionKind::Live, failed, line));
    assert_eq!(counts(&desk), one_less);
    assert!(desk.chat_says().is_some());

    // The agent goes on for all of these.
    for trouble in [OutOfMemory, EndedForMemory, DiskNearlyFull, SetUpFailed] {
        is(&mut desk, SandboxPower::Awake, trouble);
        assert_eq!(row(&desk), (SectionKind::Working, RowState::Working, None));
        assert!(desk.chat_says().is_some());
    }

    // Nobody is held up by an account while the sandbox is not wanted.
    is(&mut desk, SandboxPower::Asleep, SignIn);
    assert_eq!(row(&desk).2, None);
}

/// A sandbox outlasts the account it runs on, and still says whose it was.
#[test]
fn a_sandbox_whose_account_is_disconnected_names_it_and_offers_it_again() {
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.says(|it| it.said.providers.clear());
    desk.sandbox_is(|at| {
        at.power = SandboxPower::Starting as i32;
        at.trouble = SandboxTrouble::SignIn as i32;
    });
    let says = desk.chat_says().unwrap();
    assert_eq!(says.title, "Reconnect boat. Its key ended.");
    assert_eq!(says.buttons[0].label, "Reconnect");
    let mut rows = desk.app.screen().agents.iter();
    let row = rows.find(|row| row.row.card.agent == agent).unwrap();
    let words = "Reconnect boat".to_owned();
    let line = SecondLine::Stopped {
        words,
        starts_from_ms: None,
    };
    assert_eq!(row.row.second_line, line);
}

/// One press is one try. It is held for as long as it has to wait, and can be
/// pressed again.
#[test]
fn what_waits_can_be_tried_now_and_goes_on_waiting() {
    let mut desk = desk();
    let agent = desk.in_chat();
    let awake = |desk: &Desk| desk.laptop.of_sandboxes(|at| at.awake.clone());
    let used = |at: &mut SandboxStatus| {
        at.power = SandboxPower::Starting as i32;
        at.trouble = SandboxTrouble::StartsUsed as i32;
    };
    desk.sandbox_is(used);
    for _ in 0..2 {
        let says = desk.chat_says().unwrap();
        desk.choose(&says.buttons, "Try Now");
        let says = desk.chat_says().unwrap();
        assert_eq!(says.buttons[1].act, Offer::Disabled(Why::Working));
        desk.sandbox_is(|at| at.power = SandboxPower::Starting as i32);
        desk.sandbox_is(used);
        let says = desk.chat_says().unwrap();
        assert!(matches!(says.buttons[1].act, Offer::Ready(_)), "{says:?}");
        assert_eq!(awake(&desk), std::slice::from_ref(&agent.host));
    }
}

#[test]
fn a_message_that_waits_says_it_is_starting_only_after_a_while() {
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.sandbox_is(|_| {});
    let held = desk.w.hold_request(&desk.app, Kind::SendInput, &agent);
    let field = FieldId::Message(desk.laptop.chat(&agent));
    desk.app.type_into(&field, "go on");
    let mut chats = desk.app.screen().chats.values();
    let send = chats.next().unwrap().composer.send.clone();
    desk.press(&send);
    let work = desk.at_work();
    assert!(
        matches!(work, Some(ActivityNotice::Working { .. })),
        "{work:?}"
    );
    desk.w.advance(9_000);
    let work = desk.at_work();
    assert!(
        matches!(work, Some(ActivityNotice::Working { .. })),
        "{work:?}"
    );
    desk.w.advance(1_500);
    let work = desk.at_work();
    assert!(
        matches!(work, Some(ActivityNotice::StartingSandbox { .. })),
        "{work:?}"
    );
    desk.w.release(held);
    desk.w.settle();
    let work = desk.at_work();
    assert!(
        !matches!(work, Some(ActivityNotice::StartingSandbox { .. })),
        "{work:?}"
    );
}

#[test]
fn typing_keeps_its_sandbox_awake_and_stopping_lets_it_sleep() {
    let mut desk = desk();
    let agent = desk.in_chat();
    let awake = |desk: &Desk| desk.laptop.of_sandboxes(|at| at.awake.clone());
    assert_eq!(awake(&desk), Vec::<Vec<u8>>::new(), "looking is not enough");
    let field = FieldId::Message(desk.laptop.chat(&agent));
    desk.app.type_into(&field, "g");
    desk.w.settle();
    assert_eq!(awake(&desk), std::slice::from_ref(&agent.host));
    desk.w.advance(60_000);
    desk.app.type_into(&field, "o");
    desk.w.advance(90_000);
    assert_eq!(
        awake(&desk),
        std::slice::from_ref(&agent.host),
        "one call holds it"
    );
    desk.w.advance(40_000);
    assert_eq!(awake(&desk), Vec::<Vec<u8>>::new());
}

#[test]
fn only_an_agent_in_a_sandbox_says_where_it_runs_beside_one_device() {
    let mut desk = desk();
    let agent = desk.in_chat();
    let rows = desk.app.screen().agents.iter().map(|row| &row.row.card);
    for card in rows {
        let boxed = card.agent == agent;
        assert_eq!(card.place_and_device.ends_with(" · boat"), boxed);
        assert_eq!(card.place_and_device == card.place, !boxed);
    }
}

// --- a lost device --------------------------------------------------------------

#[test]
fn the_only_other_device_once_unpaired_says_what_it_had_to_replace() {
    let mut desk = desk();
    let old = desk.w.machine("old-laptop");
    desk.w.pair(desk.laptop, old);
    desk.says(|at| {
        at.to_replace = vec![
            What::SignIn("claude".into()),
            What::File(wire::RepositoryFile {
                repository: SHOP.into(),
                path: ".env".into(),
            }),
        ];
    });
    desk.go(DeskIntent::OpenPage(Page::Devices));
    let profile = desk.profile();
    let id = ByteKey(old.host_id());
    desk.go(Act::Devices(profile, DevicesAct::Unpair(id)));
    let list = |desk: &Desk| desk.app.screen().pages.devices.clone().expect("the list");
    let asked = list(&desk).unpair.expect("it asks first");
    assert!(asked.others.is_empty(), "a sandbox is not named: {asked:?}");
    desk.press(&asked.unpair);
    let replace = list(&desk).replace.expect("it says what is to replace");
    assert_eq!(replace.title, "Replace What old-laptop Had");
    let things = replace.things.iter();
    let things: Vec<(&str, bool)> = things
        .map(|it| (&*it.name, it.open != Offer::Hidden))
        .collect();
    assert_eq!(things, [("Claude sign-in", true), (".env of shop", false)]);
    desk.press(&replace.things[0].open);
    assert_eq!(desk.opened().len(), 1);
    desk.press(&replace.done);
    assert_eq!(list(&desk).replace, None);
}

// --- deleting -------------------------------------------------------------------

fn goes(desk: &Desk) -> (SandboxGoes, Offer) {
    let around = desk.app.screen().pages.agents.as_ref().expect("a profile");
    let Some(AgentQuestion::Delete {
        sandbox, delete, ..
    }) = &around.question
    else {
        panic!("{:?}", around.question);
    };
    (
        sandbox.clone().expect("it is the last there"),
        delete.clone(),
    )
}

fn asks_to_delete(desk: &mut Desk, agent: &AgentKey) {
    let profile = desk.profile();
    desk.go(Act::Fleet(profile.clone(), FleetAct::Settle(agent.clone())));
    desk.go(Act::Fleet(profile, FleetAct::Delete(agent.clone())));
}

#[test]
fn deleting_a_sandbox_first_says_what_is_not_pushed() {
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.sandbox_is(|_| {});
    let host = agent.host.clone();
    desk.says(|at| {
        let shop = wire::UnpushedWork {
            folder: "/work/shop".into(),
            changed_files: 3,
            stashes: 0,
            branches: vec![wire::UnpushedBranch {
                name: "fix-totals".into(),
                commits: 2,
            }],
            ..Default::default()
        };
        let holds = wire::PreviewDeleteSandboxResponse {
            unpushed: vec![shop],
            unreachable: None,
        };
        at.holds.insert(host, holds);
    });
    let at = desk.laptop;
    let held = desk.w.hold_reply(&desk.app, Kind::PreviewDeleteSandbox, at);
    asks_to_delete(&mut desk, &agent);
    let (going, delete) = goes(&desk);
    assert!(going.checking);
    assert!(matches!(delete, Offer::Disabled(_)), "it is not known yet");
    desk.w.release(held);
    desk.w.settle();
    let (going, delete) = goes(&desk);
    assert_eq!(
        going.words,
        "This isn’t pushed, and will be deleted with the sandbox:"
    );
    assert_eq!(
        going.unpushed,
        ["2 commits on fix-totals", "3 changed files"]
    );
    desk.press(&delete);
    let Some(Request::DeleteSandbox(delete)) = desk.asked().pop() else {
        panic!("the sandbox is deleted, not only its agent");
    };
    assert_eq!(delete.sandbox_id, agent.host);
}

#[test]
fn a_sandbox_nobody_can_look_into_says_there_may_be_work_in_it() {
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.sandbox_is(|_| {});
    let host = agent.host.clone();
    desk.says(|at| {
        let holds = wire::PreviewDeleteSandboxResponse {
            unpushed: Vec::new(),
            unreachable: Some("boat doesn’t answer.".into()),
        };
        at.holds.insert(host, holds);
    });
    asks_to_delete(&mut desk, &agent);
    let (going, delete) = goes(&desk);
    assert_eq!(
        going.words,
        "amux couldn’t look inside, so there may be work in it that isn’t pushed. boat doesn’t \
         answer."
    );
    assert!(matches!(delete, Offer::Ready(_)));
}

#[test]
fn deleting_one_of_two_agents_leaves_their_sandbox() {
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.sandbox.agent("second");
    desk.sandbox_is(|_| {});
    asks_to_delete(&mut desk, &agent);
    let around = desk.app.screen().pages.agents.as_ref().expect("a profile");
    let Some(AgentQuestion::Delete { sandbox, .. }) = &around.question else {
        panic!("{:?}", around.question);
    };
    assert_eq!(*sandbox, None);
}

// --- the page about them ----------------------------------------------------------

#[test]
fn the_page_says_what_sandboxes_run_on_are_of_and_are_signed_in_to() {
    let mut desk = desk();
    desk.says(|at| {
        at.said.sign_ins = vec![sign_in("claude", true), sign_in("codex", false)];
        let file = |path: &str, in_git| wire::SharedFileStatus {
            path: path.into(),
            in_git,
            from_agent: !in_git,
            ..Default::default()
        };
        at.said.repositories[0].files = vec![file(".env", false), file("app.json", true)];
    });
    desk.sandbox_is(|_| {});
    let page = desk.page().clone();
    assert_eq!(page.about, None);
    let [clouds] = &page.providers[..] else {
        panic!("no computer of theirs says that it can");
    };
    assert_eq!(clouds.title, "In the Cloud");
    let rows = clouds.rows.iter().map(|at| (&*at.name, &*at.line));
    assert_eq!(
        rows.collect::<Vec<_>>(),
        [
            (
                "Fly Sprites",
                "Pay for what you use. Quick to wake. In Virginia"
            ),
            ("E2B", "$100 of credit to start. Quick to wake"),
            ("boat", "ada@acme.dev · 1 awake"),
        ]
    );
    let shop = &page.repositories[0];
    assert_eq!((&*shop.name, &*shop.line), ("shop", "Starts ready on boat"));
    assert_eq!(shop.count.as_deref(), Some("1 sandbox"));
    let sizes: Vec<(&str, bool)> = shop.sizes.iter().map(|at| (&*at.name, at.chosen)).collect();
    assert_eq!(sizes, [("8 GB, 4 CPUs", true), ("16 GB, 8 CPUs", false)]);
    desk.press(&shop.sizes[1].pick);
    let Some(Request::SetRepositorySize(set)) = desk.asked().pop() else {
        panic!("its size is set");
    };
    let size = set.size.as_ref().map(MachineSize::from);
    let (memory_gb, cpus) = (16, 8);
    assert_eq!(size, Some(MachineSize { memory_gb, cpus }));
    assert_eq!(shop.files[0].path, ".env");
    let by_whom = shop
        .files
        .iter()
        .map(|it| it.changed.contains("by an agent"));
    assert_eq!(by_whom.collect::<Vec<_>>(), [true, false]);
    let said = shop.files.iter().map(|it| it.said.is_some());
    assert_eq!(said.collect::<Vec<_>>(), [false, true], "one is in Git");
    let rows = page.sign_ins.iter();
    let rows: Vec<(&str, &str, &str)> = rows
        .map(|at| (&*at.name, &*at.line, &*at.sign_in.label))
        .collect();
    assert_eq!(
        rows,
        [
            ("Claude", "Signed in", "Sign In Again"),
            ("Codex", "Signed out", "Sign In"),
            ("Antigravity", "Not signed in", "Sign In"),
            ("Grok", "Not signed in", "Sign In"),
            ("GitHub", "Not signed in", "Sign In"),
        ]
    );
    assert!(page.unknown.is_empty());
    // What stopped is said wherever they are, once.
    assert_eq!(desk.notices(), ["Sandboxes are signed out of Codex."]);
}

impl Desk {
    /// The text that is open to be changed.
    fn text(&self) -> SheetText {
        self.sheet().text.clone().expect("a text is open")
    }

    fn writes(&mut self, text: &str) {
        let field = FieldId::SandboxText(self.profile());
        self.app.write_over(&field, text);
    }

    fn personal(&mut self) -> PersonalPage {
        let page = self.page().personal_page.clone();
        page.expect("it is open")
    }

    /// What the page has the person's instructions as, and what may be done
    /// about how they changed them.
    fn told(&mut self) -> (String, Vec<String>) {
        let page = self.personal();
        let does = page.changed.into_iter().map(|it| it.label);
        (
            page.instructions.unwrap().words.text.clone(),
            does.collect(),
        )
    }

    fn tells(&mut self, text: &str) {
        let field = FieldId::SandboxInstructions(self.profile());
        self.app.write_over(&field, text);
    }

    fn told_anew(&mut self, text: &str) {
        self.says(|at| {
            at.texts[0].1 = text.into();
            let personal = at.said.personal.as_mut();
            personal.expect("it is there").changed_at_ms += 1;
        });
    }
}

#[test]
fn a_file_is_changed_and_taken_away_in_amux() {
    let mut desk = desk();
    desk.says(|at| at.in_use());
    let env = desk.page().repositories[0].files[0].clone();
    assert_eq!(env.changed, "Changed 2 hours ago, by an agent");
    desk.press(&env.edit.act);
    let text = desk.text();
    assert_eq!(&*text.given.words.text, shown::ENV);
    assert!(text.hides_keys && text.note.is_some());
    assert_eq!(desk.sheet().title, "shop’s .env");

    // Nothing to keep is no change of the person's.
    desk.press_in_sheet("Save");
    assert!(desk.no_sheet() && desk.asked().is_empty());

    desk.press(&env.edit.act);
    desk.writes("PORT=4000\n");
    desk.press_in_sheet("Save");
    let Some(Request::SaveSharedFile(saved)) = desk.asked().pop() else {
        panic!("it is kept");
    };
    assert_eq!(saved.contents, b"PORT=4000\n");
    assert!(desk.no_sheet());

    desk.press(&env.edit.act);
    let remove = desk.sheet().aside.clone().expect("it can go");
    desk.press(&remove.act);
    assert_eq!(desk.sheet().title, "Remove shop’s .env?");
    desk.press_in_sheet("Remove");
    let Some(Request::ForgetSharedFile(gone)) = desk.asked().pop() else {
        panic!("it is taken away");
    };
    assert_eq!(gone.name, saved.name);
}

#[test]
fn a_text_that_could_not_be_kept_stays_as_it_was_typed() {
    let mut desk = desk();
    desk.says(|at| at.in_use());
    let env = desk.page().repositories[0].files[0].clone();
    desk.press(&env.edit.act);
    desk.writes("PORT=4000\n");
    desk.says(|at| at.refuses = Some("It is larger than 64 KB.".into()));
    desk.press_in_sheet("Save");
    let sheet = desk.sheet();
    assert!(
        sheet
            .problem
            .as_ref()
            .is_some_and(|it| it.contains("64 KB"))
    );
    let written = desk.app.written(&FieldId::SandboxText(desk.profile())).text;
    assert_eq!(written, "PORT=4000\n");
}

#[test]
fn instructions_and_skills_have_a_page_of_their_own() {
    let mut desk = desk();
    desk.says(|at| at.told());
    let row = desk.page().personal.clone();
    assert_eq!(row.line, "AGENTS.md and 3 skills");
    desk.press(&row.edit.act);
    let page = desk.personal();
    assert_eq!(desk.told().0, shown::TOLD);
    let release = &page.skills[1];
    assert_eq!(
        (&*release.name, &*release.line),
        (
            "release",
            "Cuts a release and says what is in it · 2 scripts"
        )
    );
    desk.press(&release.edit.act);
    assert!(desk.text().given.words.text.contains("scripts/check"));
    assert!(!desk.text().hides_keys, "it holds none");
    desk.press_in_sheet("Save");

    desk.press(&release.remove.act);
    desk.press_in_sheet("Remove");
    let Some(Request::ForgetSharedFile(gone)) = desk.asked().pop() else {
        panic!("the skill goes");
    };
    let all_of_it = wire::SkillFile {
        skill: "release".into(),
        path: String::new(),
    };
    let gone = gone.name.and_then(|it| it.name);
    assert_eq!(gone, Some(wire::shared_file_name::Name::Skill(all_of_it)));

    // Changed on another device, it is read again.
    desk.told_anew("Be brief.");
    assert_eq!(desk.told().0, "Be brief.");
    desk.press(&page.back.act);
    assert_eq!(desk.page().personal_page, None);
}

#[test]
fn instructions_are_changed_where_they_stand() {
    let mut desk = desk();
    desk.says(|at| at.told());
    let open = desk.page().personal.edit.clone();
    desk.press(&open.act);
    let both = || vec!["Save".to_owned(), "Cancel".to_owned()];
    assert_eq!(desk.told(), (shown::TOLD.to_owned(), vec![]));
    desk.tells("Never force-push.");
    assert_eq!(desk.told(), ("Never force-push.".to_owned(), both()));
    let cancel = desk.personal().changed.pop().unwrap();
    desk.press(&cancel.act);
    assert_eq!(desk.told(), (shown::TOLD.to_owned(), vec![]));

    // Neither a change from another device nor a look at another page goes
    // over what is being written.
    desk.tells("Never force-push.");
    desk.told_anew("Be brief.");
    let back = desk.personal().back;
    desk.press(&back.act);
    desk.press(&open.act);
    assert_eq!(desk.told(), ("Never force-push.".to_owned(), both()));

    desk.says(|at| at.refuses = Some("It is larger than 64 KB.".into()));
    let save = desk.personal().changed.remove(0);
    desk.press(&save.act);
    let problem = desk.personal().problem.expect("it is said");
    assert!(problem.contains("64 KB"));
    assert_eq!(desk.told(), ("Never force-push.".to_owned(), both()));

    desk.says(|at| at.refuses = None);
    desk.press(&save.act);
    let Some(Request::SaveSharedFile(saved)) = desk.asked().pop() else {
        panic!("it is kept");
    };
    assert_eq!(saved.contents, b"Never force-push.");
    assert_eq!(desk.told(), ("Never force-push.".to_owned(), vec![]));
}

#[test]
fn what_is_on_this_computer_is_copied_as_the_person_picks_it() {
    let mut desk = desk();
    desk.says(|at| at.to_import());
    let edit = desk.page().personal.edit.clone();
    desk.press(&edit.act);
    let import = desk.personal().import.expect("it has some");
    desk.press(&import.act);
    let sheet = desk.sheet().clone();
    let texts = &sheet.amounts[0].choices;
    let texts: Vec<(&str, bool)> = texts.iter().map(|it| (&*it.name, it.chosen)).collect();
    assert_eq!(
        texts,
        [("CLAUDE.md", true), ("AGENTS.md", false), ("None", false)]
    );
    let ticks: Vec<(&str, bool)> = sheet.ticks.iter().map(|it| (&*it.path, it.on)).collect();
    assert_eq!(
        ticks,
        [("handoff", true), ("release", true), ("screenshots", false)]
    );
    assert!(
        matches!(sheet.ticks[2].turn, Offer::Disabled(_)),
        "too large"
    );
    desk.press(&sheet.amounts[0].choices[1].pick);
    desk.press(&sheet.ticks[0].turn);
    desk.press_in_sheet("Import");
    let Some(Request::ImportPersonal(copied)) = desk.asked().pop() else {
        panic!("they are copied");
    };
    assert_eq!(
        (&*copied.text, &copied.skills[..]),
        (".codex/AGENTS.md", &["release".to_owned()][..])
    );
    assert!(desk.no_sheet());
}

#[test]
fn disconnecting_says_what_stays_and_asks_first() {
    let mut desk = desk();
    desk.in_chat();
    desk.sandbox_is(|_| {});
    let boat = desk.runs("boat");
    desk.choose(&boat.menu, "Disconnect…");
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.title, "Disconnect boat?");
    assert_eq!(
        sheet.words,
        [
            "1 sandbox stays in your boat account. You may still be paying boat for it, and amux \
             can’t reach it until you connect again."
        ]
    );
    assert!(desk.asked().is_empty());
    desk.press_in_sheet("Disconnect");
    let asked = desk.asked().pop().map(|asked| asked.kind());
    assert_eq!(asked, Some(Kind::DisconnectSandboxProvider));
    assert!(desk.no_sheet());
}

/// Those of one repository, by how they stand, each with the way to delete it.
#[test]
fn a_repositorys_sandboxes_are_on_a_page_of_their_own() {
    let mut w = World::new(1);
    let mac = w.machine("laptop");
    shown::sandboxes_of_shop(&mut w, mac, mac);
    let app = w.attach::<DeskCore>(mac);
    let mut desk = Desk {
        w,
        laptop: mac,
        sandbox: mac,
        app,
    };
    desk.go(DeskIntent::OpenPage(Page::Sandboxes));
    let shop = desk.page().repositories[0].clone();
    assert_eq!(shop.count.as_deref(), Some("6 sandboxes"));
    desk.press(&shop.open.expect("there is a page of them"));
    let page = desk.page().repository_page.clone().expect("it is open");
    assert_eq!(
        (&*page.name, &*page.line),
        ("shop", "6 sandboxes, 15 GB on this Mac")
    );
    let lines = |group: &SandboxGroup| -> Vec<(String, String)> {
        let rows = group.rows.iter();
        rows.map(|row| (row.name.clone(), row.line.clone()))
            .collect()
    };
    let shown: Vec<_> = page
        .groups
        .iter()
        .map(|it| (&*it.title, lines(it)))
        .collect();
    let says = |of: &[(&str, &str)]| -> Vec<(String, String)> {
        of.iter()
            .map(|(name, line)| (name.to_string(), line.to_string()))
            .collect()
    };
    assert_eq!(
        shown,
        [
            (
                "Awake",
                says(&[
                    ("Fix the refund rounding", "This Mac · 2.1 GB of memory"),
                    ("Try the new checkout", "Fly Sprites"),
                ])
            ),
            (
                "Asleep",
                says(&[
                    ("Resize the product photos", "This Mac · since yesterday"),
                    ("Upgrade to Next 17", "This Mac · 3 weeks"),
                ])
            ),
            (
                "Settled",
                says(&[
                    ("Find the slow query", "This Mac · goes in 5 days"),
                    (
                        "Tax rules for Norway",
                        "This Mac · 9 weeks · 3 commits aren’t pushed, so it stays"
                    ),
                ])
            ),
            (
                "Prepared",
                says(&[("For the next sandbox", "This Mac · 2 days old · 4.2 GB")])
            ),
        ]
    );
    desk.press(&page.groups[3].rows[0].button.act);
    let Some(Request::BuildCleanCopy(build)) = desk.asked().pop() else {
        panic!("another is built");
    };
    assert_eq!(
        (build.repository, build.sandbox_provider_id),
        (SHOP.to_owned(), mac.host_id())
    );
    // What would be lost is asked of the sandbox first.
    let tax = page.groups[2].rows[1].clone();
    desk.press(&tax.button.act);
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.title, "Delete “Tax rules for Norway”?");
    assert_eq!(
        sheet.losses,
        [(
            tax.name.clone(),
            "2 commits on cart-totals, 3 changed files".to_owned()
        )]
    );
    desk.press_in_sheet("Delete");
    let Some(Request::DeleteSandbox(gone)) = desk.asked().pop() else {
        panic!("it is deleted");
    };
    assert_eq!(gone.sandbox_id, tax.id.0);
    desk.press(&page.back.act);
    assert_eq!(desk.page().repository_page, None);
}

/// Each is asked what would be lost, one after another, and the way goes on to
/// what they stood in.
#[test]
fn a_providers_sandboxes_can_all_go_before_it_is_disconnected() {
    let mut desk = desk();
    desk.in_chat();
    let ids = [vec![1; 32], vec![2; 32], vec![3; 32]];
    let all = ids.clone().map(shown::one);
    desk.says(|at| {
        at.said.sandboxes = all.into();
        at.holds_work(ids[1].clone());
        let silent = wire::PreviewDeleteSandboxResponse {
            unpushed: Vec::new(),
            unreachable: Some("boat doesn’t answer.".into()),
        };
        at.holds.insert(ids[2].clone(), silent);
    });
    let boat = desk.runs("boat");
    desk.choose(&boat.menu, "Disconnect…");
    let first = desk.sheet().aside.clone().expect("they can go first");
    assert_eq!(first.label, "Delete Them First…");
    let at = desk.laptop;
    let held = desk.w.hold_reply(&desk.app, Kind::PreviewDeleteSandbox, at);
    desk.press(&first.act);
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.title, "Delete 3 Sandboxes on boat?");
    assert_eq!(sheet.buttons[0].act, Offer::Disabled(Why::Working));
    desk.w.release(held);
    desk.w.settle();
    let sheet = desk.sheet().clone();
    let loses: Vec<_> = sheet.losses.iter().map(|(_, loses)| &**loses).collect();
    assert_eq!(
        loses,
        [
            "2 commits on cart-totals, 3 changed files",
            "amux couldn’t look inside, so there may be work in it that isn’t pushed. boat \
             doesn’t answer.",
        ]
    );
    desk.press_in_sheet("Delete");
    let asked = desk.asked();
    let gone = asked.iter().filter(|it| it.kind() == Kind::DeleteSandbox);
    assert_eq!(gone.count(), 3);
    assert_eq!(desk.sheet().title, "Disconnect boat?");
}

#[test]
fn how_a_repository_is_set_up_is_forgotten_after_asking() {
    let mut desk = desk();
    desk.does(SandboxesAct::ForgetSetUp(SHOP.to_owned()));
    assert_eq!(desk.sheet().title, "Forget How shop Is Set Up?");
    assert!(desk.asked().is_empty());
    desk.press_in_sheet("Forget It");
    let Some(Request::ForgetSetUp(forget)) = desk.asked().pop() else {
        panic!("it is forgotten");
    };
    assert_eq!(forget.repository, SHOP);
}

#[test]
fn machines_no_device_knows_are_recovered_or_deleted_after_asking() {
    let mut desk = desk();
    desk.says(|at| at.left_over());
    let [boat] = &*desk.page().unknown.clone() else {
        panic!("they are all at boat");
    };
    assert_eq!(
        boat.title,
        "3 sandboxes on boat that none of your devices recognise"
    );
    let rows: Vec<_> = boat.rows.iter().map(|it| (&*it.name, &*it.line)).collect();
    assert_eq!(
        rows,
        [
            ("shop", "3 weeks old"),
            ("website", "1 day old"),
            ("amux-9d", "")
        ]
    );
    desk.press(&boat.rows[0].recover.act);
    assert_eq!(
        desk.asked().pop().map(|it| it.kind()),
        Some(Kind::RecoverUnknownMachine)
    );
    desk.press(&boat.rows[1].delete.act);
    assert!(desk.sheet().loses);
    assert_eq!(desk.asked().len(), 1, "it asks first");
    desk.press_in_sheet("Delete");
    let Some(Request::DeleteUnknownMachine(gone)) = desk.asked().pop() else {
        panic!("it is deleted");
    };
    assert_eq!(gone.name, "amux-2c");
}

#[test]
fn a_paired_device_is_asked_about_before_it_is_given_anything() {
    let mut desk = desk_with(false, all_well);
    let studio = desk.w.machine("studio");
    desk.w.pair(desk.laptop, studio);
    let id = studio.host_id();
    desk.w.nobody_said_whose(desk.laptop, studio);
    assert_eq!(desk.notices(), ["Is studio yours?"]);
    let [yes, no] = &*desk.page().yours[0].buttons.clone() else {
        panic!("it has two answers");
    };
    assert_eq!((&*yes.label, &*no.label), ("It’s Mine", "Not Mine"));
    desk.press(&no.act);
    let Some(Request::SetDeviceYours(set)) = desk.asked().pop() else {
        panic!("the answer is kept");
    };
    assert_eq!((&set.host_id, set.yours), (&id, false));
}

/// A device without `gh` signs in to GitHub on a sandbox, which needs
/// somewhere to start.
#[test]
fn a_sign_in_waits_for_somewhere_to_sign_in() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.said.sign_ins = vec![sign_in("claude", true)];
        at.said.providers.clear();
    });
    desk.new_sandbox();
    let github = |desk: &Desk| {
        let need = desk.need("GitHub");
        (need.line, need.button.expect("it can be pressed").act)
    };
    let stands = |desk: &mut Desk, trouble: Option<SandboxTrouble>| {
        desk.says(|at| {
            let boat = trouble.map(|trouble| wire::SandboxProviderStatus {
                trouble: trouble as i32,
                ..boat()
            });
            at.said.providers = boat.into_iter().collect();
        });
        github(desk)
    };
    for (trouble, line, why) in [
        (
            None,
            "You can sign in once sandboxes have somewhere to run",
            Why::NoProvider,
        ),
        (
            Some(SandboxTrouble::DeviceGettingReady),
            "You can sign in once sandboxes are ready",
            Why::GettingReady,
        ),
        (
            Some(SandboxTrouble::Plan),
            "You can sign in once a sandbox can start again",
            Why::ProviderInTrouble,
        ),
    ] {
        let expected = (line.to_owned(), Offer::Disabled(why));
        assert_eq!(stands(&mut desk, trouble), expected);
    }
    let (line, act) = stands(&mut desk, Some(SandboxTrouble::Busy));
    assert_eq!(line, "To clone shop and push to it");
    assert!(act.ready().is_some());

    // Signed in to GitHub itself, the computer needs nowhere else.
    desk.laptop.says_of_github(wire::GitHubOnHost {
        installed: true,
        signed_in: true,
        ..Default::default()
    });
    desk.w.settle();
    let (line, act) = stands(&mut desk, None);
    assert_eq!(
        line,
        "To clone shop and push to it, with this Mac’s sign-in"
    );
    assert!(act.ready().is_some());
}

#[test]
fn with_nothing_connected_the_page_says_what_a_sandbox_is() {
    let mut desk = desk_with(false, |at| at.on = true);
    let page = desk.page().clone();
    assert!(
        page.about
            .is_some_and(|about| about.contains("on your computer or in the cloud"))
    );
    let rows = page.providers.iter().flat_map(|group| &group.rows);
    let buttons = rows.map(|row| row.button.as_ref().map(|it| &*it.label));
    assert_eq!(buttons.collect::<Vec<_>>(), [Some("Connect"); 3]);
    let line = |at: usize| page.sign_ins[at].line.as_str();
    assert_eq!(
        [line(0), line(1), line(2)],
        [
            "Not signed in",
            "Not signed in. Sign In shares this Mac’s own",
            "Not signed in. You can sign in once sandboxes have somewhere to run",
        ]
    );
    assert!(
        desk.notices().is_empty(),
        "nothing is asked for before it is needed"
    );
}

// --- an answer that comes too late --------------------------------------------------

/// A question asked before its machine lost its memory, answered in the
/// person's own words. `what` is what the machine's daemon does before the
/// answer reaches it.
fn answered_late(what: impl FnOnce(&mut Desk, &AgentKey)) -> Desk {
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.sandbox.say(&agent, "start");
    desk.w.settle();
    let asks = wire::QuestionAsk {
        questions: vec![wire::Question {
            question: "Which tax rule applies?".into(),
            options: vec![wire::QuestionOption {
                label: "The shop’s".into(),
                ..Default::default()
            }],
            allow_other: true,
            ..Default::default()
        }],
    };
    let asks = wire::claude_ask::Body::Question(asks);
    desk.sandbox.agent_asks(&agent, "one", asks);
    desk.w.settle();
    let chat = desk.laptop.chat(&agent);
    let other = FieldId::Ask(chat.clone(), "one".into(), AskField::Other(0));
    desk.app.type_into(&other, "the customer’s own country");
    let held = desk.w.hold_request(&desk.app, Kind::SendInput, &agent);
    let asks = desk.app.screen().chats[&chat].asks.clone();
    let send = asks.and_then(|asks| asks.questions).expect("it asks").send;
    desk.app.press(&send);
    desk.w.until_held(&held);
    what(&mut desk, &agent);
    desk.w.settle();
    desk.w.release(held);
    desk.w.advance(5_000);
    let pane = &desk.app.screen().chats[&chat];
    assert_eq!(pane.composer.notice, Some(Notice::AnswerTooLate));
    let message = FieldId::Message(chat);
    let written = desk.app.written(&message).text;
    assert_eq!(written, "the customer’s own country");
    desk
}

#[test]
fn an_answer_to_a_question_its_machine_lost_says_so_and_its_words_stay() {
    answered_late(|desk, agent| desk.sandbox.agent_stops_asking(agent, "one"));
}

#[test]
fn an_answer_that_finds_the_agent_not_back_yet_does_not_say_it_has_exited() {
    answered_late(|desk, agent| {
        let exit = [Step::Exit { code: 0 }];
        desk.sandbox.agent_does(agent, &exit);
    });
}

// --- the person's own computers ---------------------------------------------------------

/// A computer of theirs, `atlas`, that says this of itself.
fn with_computer(says: wire::SandboxesOnHost) -> (Desk, Machine) {
    beside_a_computer(desk(), says)
}

fn beside_a_computer(mut desk: Desk, says: wire::SandboxesOnHost) -> (Desk, Machine) {
    let atlas = desk.w.server("atlas");
    desk.w.pair(desk.laptop, atlas);
    atlas.sandboxes(|at| at.sudo = "open sesame".to_owned());
    atlas.says_of_sandboxes(Some(says));
    desk.w.settle();
    (desk, atlas)
}

fn asks_a_password() -> wire::SandboxesOnHost {
    shown::offered("ada", wire::RootAccess::Password, "")
}

impl Desk {
    fn set_up(&mut self, computer: Machine) -> &SandboxSheet {
        self.does(SandboxesAct::SetUpOnDevice(ByteKey(computer.host_id())));
        self.sheet()
    }

    fn gives_password(&mut self, text: &str) {
        let field = FieldId::SandboxKey(self.profile());
        self.app.type_into(&field, text);
        self.press_in_sheet("Set Up");
    }

    /// Whom they said is theirs, by host.
    fn yours(&self) -> Vec<Vec<u8>> {
        let asked = self.asked().into_iter();
        let yours = asked.filter_map(|asked| match asked {
            Request::SetDeviceYours(set) if set.yours => Some(set.host_id.clone()),
            _ => None,
        });
        yours.collect()
    }

    /// The computer is one of theirs that sandboxes run on.
    fn runs_on(&mut self, computer: Machine) {
        let at = shown::runs_on(computer.host_id(), "atlas");
        self.says(|it| it.said.providers.push(at));
    }

    /// What is chosen of the memory and the disk, and what is said of each.
    fn amounts(&self) -> Vec<(String, String)> {
        let amounts = self.sheet().amounts.iter();
        amounts
            .map(|it| (it.chosen().to_owned(), it.said.clone()))
            .collect()
    }
}

/// What atlas goes by as something sandboxes run on.
fn atlas_id(desk: &Desk) -> Vec<u8> {
    let places = desk.laptop.of_sandboxes(|at| at.said.providers.clone());
    let atlas = places.into_iter().find(|at| at.label == "atlas");
    atlas.expect("atlas runs them").sandbox_provider_id
}

fn of_computer(computer: Machine) -> Vec<Request> {
    computer.of_sandboxes(|at| at.asked.clone())
}

/// Every row of the group with that title: its name, its line, and what there
/// is to press.
fn listed(page: &SandboxesPage, title: &str) -> Vec<(String, String, String)> {
    let group = page.providers.iter().find(|group| group.title == title);
    let rows = group.into_iter().flat_map(|group| &group.rows);
    rows.map(|it| {
        let does = it.button.iter().chain(&it.menu);
        let does: Vec<&str> = does.map(|it| &*it.label).collect();
        (it.name.clone(), it.line.clone(), does.join(", "))
    })
    .collect()
}

fn rows<const N: usize>(rows: [(&str, &str, &str); N]) -> Vec<(String, String, String)> {
    let owned = |(name, line, does): (&str, &str, &str)| (name.into(), line.into(), does.into());
    rows.map(owned).into()
}

#[test]
fn each_computer_says_how_it_stands_and_what_there_is_to_do() {
    let mut desk = desk();
    shown::computers(&mut desk.w, desk.laptop);
    let laptop = shown::offered("ada", wire::RootAccess::Free, "");
    desk.laptop.says_of_sandboxes(Some(laptop));
    desk.w.settle();
    let page = desk.page().clone();
    let change = "Change Memory or Disk…, Turn Off…";
    assert_eq!(
        listed(&page, "On Your Devices"),
        rows([
            ("This Mac", "Free. Works while this Mac is awake", "Set Up"),
            ("atlas", "9 of 40 GB in use · 2 awake", change),
            (
                "lyra",
                "Couldn’t be set up: the disk filled up while it was downloading",
                "Try Again"
            ),
            ("nova", "Free. Works while nova is on", "Set Up"),
            ("vega", "Getting ready · 40% downloaded", change),
            (
                "orion",
                "Runs sandboxes for sam already, and can’t for two accounts",
                ""
            ),
            ("pi", "It needs an x86-64 processor for now", ""),
        ])
    );
    // Where a new agent runs, what can't isn't said at all.
    desk.page_of_new();
    let places = desk.new_page().sandbox_places.clone();
    let places = places.expect("the daemon runs them").rows;
    let names = places.iter().map(|at| (&*at.name, at.first.as_deref()));
    assert_eq!(
        names.collect::<Vec<_>>(),
        [
            ("This Mac", Some("Set Up")),
            ("atlas", None),
            ("lyra", Some("Try Again")),
            ("nova", Some("Set Up")),
            ("vega", None),
            ("boat", None),
        ]
    );
}

// --- the computer in front ------------------------------------------------------------

/// The computer in front, which says this of itself, with nothing connected.
fn at_a(computer: fn(&mut World, &str) -> Machine, says: Option<wire::SandboxesOnHost>) -> Desk {
    let mut desk = desk_on(computer, false, |at| {
        all_well(at);
        at.said.providers.clear();
        at.sudo = "open sesame".to_owned();
    });
    desk.laptop.says_of_sandboxes(says);
    desk.w.settle();
    desk
}

#[test]
fn a_devices_own_page_sets_sandboxes_up_there_while_it_has_none() {
    let mut desk = desk();
    shown::computers(&mut desk.w, desk.laptop);
    desk.w.settle();
    desk.go(DeskIntent::OpenPage(Page::Devices));
    let devices = desk.app.screen().pages.devices.clone();
    let devices = devices.expect("they are listed").rows;
    let offers = |name: &str| {
        let row = devices.iter().find(|row| row.name == name);
        row.expect("it is listed").sandboxes.clone()
    };
    assert_eq!(offers("atlas"), None, "it runs them");
    assert_eq!(offers("orion"), None, "it can't");
    let nova = offers("nova").expect("it can");
    assert_eq!(nova.title, "nova can run sandboxes");
    assert_eq!(nova.detail, "Free. Works while nova is on");
    desk.choose(std::slice::from_ref(&nova.set_up), "Set Up");
    assert_eq!(desk.sheet().title, "Set Up nova");
}

#[test]
fn this_mac_is_set_up_without_a_password_and_goes_by_that_name() {
    let says = shown::offered("ada", wire::RootAccess::Free, "");
    let mut desk = at_a(World::machine, Some(says));
    let mac = desk.runs("This Mac");
    desk.choose(mac.button.as_slice(), "Set Up");
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.title, "Set Up This Mac");
    assert_eq!(
        sheet.words,
        [
            "Each sandbox is a Linux machine of its own on this Mac. It can’t reach your files, \
             your other programs or your home network."
        ]
    );
    assert_eq!(sheet.foot.as_deref(), Some("Downloads about 1 GB, once."));
    assert!(sheet.field.is_none(), "nothing there runs as root");
    desk.press_in_sheet("Set Up");
    let asked = of_computer(desk.laptop);
    assert_eq!(asked.last().map(Request::kind), Some(Kind::SetUpSandboxes));
    assert!(desk.yours().is_empty(), "it was never anybody else's");

    let id = desk.laptop.host_id();
    let held = shown::held(|held| (held.used_disk_gb, held.disk_gb) = (38, 100));
    desk.laptop.says_of_sandboxes(Some(held));
    desk.says(|it| it.said.providers.push(shown::runs_on(id, "laptop")));
    assert!(desk.no_sheet());
    desk.in_chat();
    let id = desk.laptop.host_id();
    desk.sandbox_is(|at| at.sandbox_provider_id = id);
    let agents = &desk.app.screen().agents;
    assert_eq!(agents[0].row.card.host, "This Mac");

    let mac = desk.runs("This Mac");
    assert_eq!(mac.line, "9 of 40 GB in use · 2 awake");
    desk.choose(&mac.menu, "Change Memory or Disk…");
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.title, "Sandboxes on This Mac");
    assert!(sheet.words.is_empty() && sheet.foot.is_none());
    let off = sheet.aside.expect("it can be turned off from there");
    assert_eq!(off.label, "Turn Off…");
    desk.press(&off.act);
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.title, "Turn Off Sandboxes on This Mac?");
    assert_eq!(
        sheet.words,
        [
            "This deletes its sandbox and its chats, and frees 38 GB. Unpushed work in it is deleted too."
        ]
    );
}

#[test]
fn this_linux_computer_asks_for_the_password_there() {
    let mut desk = at_a(World::server, Some(asks_a_password()));
    let here = desk.runs("This Computer");
    assert_eq!(here.line, "Free. Works while this computer is on");
    desk.choose(here.button.as_slice(), "Set Up");
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.title, "Set Up This Computer");
    assert_eq!(
        sheet.words,
        [
            "Each sandbox is a machine of its own on this computer. It can’t reach your files or \
             the network this computer is on."
        ]
    );
    let field = sheet.field.expect("it asks for a password");
    assert_eq!(field.label, "ada’s password on this computer");
    desk.gives_password("open sesame");
    let asked = of_computer(desk.laptop);
    assert_eq!(asked.last().map(Request::kind), Some(Kind::SetUpSandboxes));
}

#[test]
fn a_computer_that_cannot_run_them_stays_and_says_why() {
    let old = shown::computer(
        "ada",
        wire::sandboxes_on_host::Standing::Cannot("It needs macOS 15 or later".into()),
    );
    let mut desk = at_a(World::machine, Some(old));
    let mac = desk.runs("This Mac");
    assert_eq!(
        (&*mac.line, mac.cannot),
        ("It needs macOS 15 or later", true)
    );
    assert!(mac.button.is_none());
    let mut desk = at_a(World::windows, None);
    let pc = desk.runs("This PC");
    assert_eq!(
        (&*pc.line, pc.cannot),
        ("Windows can’t run sandboxes yet", true)
    );
}

#[test]
fn a_computer_is_set_up_with_its_password_and_the_new_agent_runs_there() {
    let (mut desk, atlas) = with_computer(asks_a_password());
    desk.new_sandbox();
    desk.write("Round the totals");
    assert_eq!(desk.set_up(atlas).title, "Set Up atlas");
    assert_eq!(
        desk.amounts(),
        [
            (
                "40 GB".into(),
                "Sandboxes take what they use, up to this between them".into()
            ),
            (
                "150 GB".into(),
                "Used only as they fill. 310 GB free".into()
            ),
        ]
    );
    let sizes = desk.sheet().amounts[0].choices.clone();
    let names: Vec<&str> = sizes.iter().map(|it| &*it.name).collect();
    let all = [
        "2 GB", "3 GB", "4 GB", "6 GB", "8 GB", "12 GB", "16 GB", "24 GB", "32 GB", "40 GB",
        "48 GB",
    ];
    assert_eq!(names, all);
    desk.press(&sizes[7].pick);
    // Nothing is sent without a password.
    let set_up = desk.sheet().buttons[0].act.clone();
    assert_eq!(set_up, Offer::Disabled(Why::NothingWritten));

    desk.gives_password("open says me");
    let wrong = desk.sheet().problem.clone();
    assert_eq!(wrong.as_deref(), Some("That password isn’t right."));
    assert!(desk.yours().is_empty());
    assert_eq!(desk.amounts()[0].0, "24 GB", "what was picked stays");

    desk.gives_password("open sesame");
    let Some(Request::SetUpSandboxes(asked)) = of_computer(atlas).pop() else {
        panic!("the computer is asked");
    };
    assert_eq!((asked.memory_gb, asked.disk_gb), (24, 150));
    assert_eq!(asked.password.as_deref(), Some("open sesame"));
    assert_eq!(desk.yours(), [atlas.host_id()]);
    assert_eq!(desk.sheet().working.as_deref(), Some("Setting up…"));
    assert!(desk.sheet().field.is_none());

    atlas.says_of_sandboxes(Some(shown::held(|held| held.getting_ready = true)));
    desk.runs_on(atlas);
    assert!(desk.no_sheet());
    assert_eq!(desk.new_page().runs_in, "New Sandbox on atlas");
    assert_eq!(desk.written(), "Round the totals");
}

#[test]
fn a_password_never_shows_in_a_line_of_debug() {
    let (mut desk, atlas) = with_computer(asks_a_password());
    desk.set_up(atlas);
    desk.gives_password("open sesame");
    let Some(asked) = of_computer(atlas).pop() else {
        panic!("the computer is asked");
    };
    for said in [format!("{:?}", desk.sheet()), format!("{asked:?}")] {
        assert!(!said.contains("sesame"), "{said}");
    }
}

#[test]
fn a_computer_that_could_not_be_set_up_says_why_on_the_sheet_and_is_tried_again() {
    let old = shown::offered("ada", wire::RootAccess::Free, "it stopped halfway");
    let (mut desk, atlas) = with_computer(old);
    desk.set_up(atlas);
    assert!(desk.sheet().field.is_none(), "it asks no password");
    desk.press_in_sheet("Set Up");
    // What it said before is no news of this time.
    assert_eq!(desk.sheet().problem, None);
    atlas.says_of_sandboxes(Some(shown::held(|held| held.getting_ready = true)));
    desk.w.settle();
    let again = shown::offered("ada", wire::RootAccess::Free, "it stopped halfway");
    atlas.says_of_sandboxes(Some(again));
    desk.w.settle();
    let why = desk.sheet().problem.clone();
    assert_eq!(
        why.as_deref(),
        Some("Couldn’t be set up: it stopped halfway")
    );
    desk.press_in_sheet("Set Up");
    assert_eq!(of_computer(atlas).len(), 2);
}

#[test]
fn an_administrator_is_given_a_command_with_the_amounts_in_it() {
    let nobody = shown::offered("jlw", wire::RootAccess::Administrator, "");
    let (mut desk, atlas) = with_computer(nobody);
    let sheet = desk.set_up(atlas).clone();
    assert_eq!(
        sheet.command_words.as_deref(),
        Some(
            "jlw isn’t an administrator on atlas. Somebody who is runs this there, once. Copying \
             it says atlas is yours, and gives it your sandboxes’ sign-ins and keys."
        )
    );
    assert!(sheet.field.is_none());
    assert_eq!(labels(&sheet.buttons), ["Copy Command"]);
    assert_eq!(sheet.put_away.label, "Close");
    desk.does(SandboxesAct::GiveDisk(200));
    desk.app.effects();
    desk.press_in_sheet("Copy Command");
    let command = "curl -fsSL https://amux.sh/install | sudo sh -s -- sandboxes --for jlw \
                   --memory 40 --disk 200";
    let copied = desk.app.effects();
    assert!(
        copied.contains(&Effect::Copy(command.to_owned())),
        "{copied:?}"
    );
    assert_eq!(desk.yours(), [atlas.host_id()]);

    let theirs = shown::held(|held| held.by_administrator = true);
    atlas.says_of_sandboxes(Some(theirs));
    desk.runs_on(atlas);
    assert!(desk.no_sheet());
    let row = desk.runs("atlas");
    assert!(row.menu.is_empty() && row.button.is_none());
    assert_eq!(
        row.note.as_deref(),
        Some("Set up by an administrator of atlas, who can change it or turn it off.")
    );
}

/// What waits for a computer of the person's says what it is short of, and
/// that nobody has to do anything.
#[test]
fn a_computer_says_what_it_is_short_of() {
    let (mut desk, atlas) = with_computer(shown::held(|_| {}));
    desk.in_chat();
    desk.runs_on(atlas);
    let here = desk.laptop.host_id();
    desk.says(|it| {
        it.said
            .providers
            .push(shown::runs_on(here.clone(), "laptop"))
    });
    let says = |desk: &mut Desk, on: &[u8], trouble: SandboxTrouble| {
        desk.sandbox_is(|at| {
            at.sandbox_provider_id = on.to_vec();
            at.trouble = trouble as i32;
        });
        let says = desk.chat_says().expect("it says so");
        assert!(says.waits);
        let buttons: Vec<String> = says.buttons.iter().map(|it| it.label.clone()).collect();
        (says.title, says.detail.unwrap_or_default(), buttons)
    };
    let on_atlas = atlas.host_id();
    let memory = says(&mut desk, &on_atlas, SandboxTrouble::TooManyAwake);
    assert_eq!(
        memory.0,
        "atlas is short of memory. This starts when another sandbox sleeps."
    );
    assert_eq!(memory.2, ["Sleep “brisk-otter”"]);
    let paused = says(&mut desk, &on_atlas, SandboxTrouble::Paused);
    assert_eq!(paused.0, "Paused: atlas is low on memory.");
    assert_eq!(
        paused.1,
        "It continues from where it stopped once there’s enough."
    );
    assert!(paused.2.is_empty());

    atlas.says_of_sandboxes(Some(shown::held(|held| held.short_disk_gb = 5)));
    let given = says(&mut desk, &on_atlas, SandboxTrouble::TooManyAwake);
    assert_eq!(given.0, "Sandboxes have used all 150 GB you allow.");
    assert_eq!(given.2, ["Raise the Limit"]);

    let nearly_full = shown::held(|held| {
        (held.short_disk_gb, held.wanted_free_gb, held.used_disk_gb) = (5, 8, 38);
    });
    desk.laptop.says_of_sandboxes(Some(nearly_full));
    let full = says(&mut desk, &here, SandboxTrouble::TooManyAwake);
    assert_eq!(full.0, "This Mac’s disk is nearly full.");
    assert_eq!(
        full.1,
        "Sandboxes stay asleep until 8 GB is free. They’re using 38 GB."
    );
    assert_eq!(full.2, ["Show Sandboxes"]);
    let paused = says(&mut desk, &here, SandboxTrouble::Paused);
    assert_eq!(paused.0, "Paused: this Mac is low on memory.");
}

#[test]
fn an_account_sudo_turns_away_is_told_who_can() {
    let (mut desk, atlas) = with_computer(asks_a_password());
    desk.set_up(atlas);
    // `sudo` turned it away meanwhile.
    let nobody = shown::offered("ada", wire::RootAccess::Administrator, "");
    atlas.says_of_sandboxes(Some(nobody));
    desk.w.settle();
    assert!(desk.sheet().command.is_some() && desk.sheet().field.is_none());
}

#[test]
fn a_computers_amounts_are_changed_and_sandboxes_turned_off_there() {
    let (mut desk, atlas) = with_computer(shown::held(|_| {}));
    let host = || ByteKey(atlas.host_id());
    desk.says(|at| at.on_a_computer(atlas.host_id(), "atlas"));
    desk.does(SandboxesAct::ChangeOnDevice(host()));
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.title, "Sandboxes on atlas");
    assert!(sheet.field.is_none());
    assert_eq!(
        desk.amounts(),
        [
            ("40 GB".into(), "9 GB in use by 2 that are awake".into()),
            ("150 GB".into(), "96 GB in use. 160 GB free".into()),
        ]
    );
    let disk: Vec<&str> = (sheet.amounts[1].choices.iter())
        .map(|it| &*it.name)
        .collect();
    let from_what_they_use = ["100 GB", "150 GB", "200 GB"];
    assert_eq!(disk, from_what_they_use);
    let change = sheet.buttons[0].act.clone();
    assert_eq!(change, Offer::Disabled(Why::NothingWritten));
    desk.does(SandboxesAct::GiveMemory(48));
    atlas.sandboxes(|at| at.refuses = Some("This computer has 40 GB of memory.".into()));
    desk.press_in_sheet("Change");
    let refused = desk.sheet().problem.clone();
    assert_eq!(
        refused.as_deref(),
        Some("This computer has 40 GB of memory.")
    );
    desk.press_in_sheet("Change");
    assert!(desk.no_sheet());
    let Some(Request::ChangeSandboxes(asked)) = of_computer(atlas).pop() else {
        panic!("the computer is asked");
    };
    assert_eq!((asked.memory_gb, asked.disk_gb), (48, 150));

    desk.does(SandboxesAct::TurnOffOnDevice(host()));
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.title, "Turn Off Sandboxes on atlas?");
    assert!(sheet.loses);
    assert_eq!(
        sheet.words,
        [
            "This deletes its 3 sandboxes and their chats, and frees 96 GB. Unpushed work in them is deleted too."
        ]
    );
    // Each that said it has some is named, by its chat where it is known.
    desk.says(|at| {
        at.said.sandboxes[1].unpushed = vec![wire::UnpushedCount {
            changed_files: 2,
            commits: 3,
            ..Default::default()
        }];
    });
    let sheet = desk.sheet().clone();
    assert!(sheet.words[0].ends_with("Work in 1 of them isn’t pushed:"));
    let loses = ("shop".to_owned(), "3 commits, 2 changed files".to_owned());
    assert_eq!(sheet.losses, [loses]);
    desk.press_in_sheet("Turn Off");
    let asked = of_computer(atlas).pop().map(|asked| asked.kind());
    assert_eq!(asked, Some(Kind::TurnOffSandboxes));
}

/// A task sent to a computer still getting ready waits, and says for what and
/// how far that is, wherever it would otherwise look slow. Another can be
/// sent there all the while.
#[test]
fn a_task_waits_for_its_computer_to_get_ready() {
    let halfway = |held: &mut wire::SandboxesHeld| {
        held.getting_ready = true;
        held.downloaded_percent = Some(40);
    };
    let (mut desk, atlas) = with_computer(shown::held(halfway));
    desk.runs_on(atlas);
    desk.says(|it| {
        let at = it.said.providers.last_mut().unwrap();
        at.trouble = SandboxTrouble::DeviceGettingReady as i32;
    });
    let agent = desk.in_chat();
    desk.sandbox_is(|at| {
        at.sandbox_provider_id = atlas.host_id();
        at.power = SandboxPower::Starting as i32;
        at.trouble = SandboxTrouble::DeviceGettingReady as i32;
    });
    let says = desk.chat_says().unwrap();
    assert_eq!(says.title, "Starts when atlas is ready.");
    let meanwhile = Some("40% downloaded. You can close this window.");
    assert_eq!(says.detail.as_deref(), meanwhile);
    assert!(says.waits && says.buttons.is_empty());
    let line = |desk: &Desk| {
        let mut rows = desk.app.screen().agents.iter();
        let row = rows.find(|row| row.row.card.agent == agent);
        row.expect("it is listed").row.second_line.clone()
    };
    let waits = SecondLine::Stopped {
        words: "Starts when atlas is ready".to_owned(),
        starts_from_ms: None,
    };
    assert_eq!(line(&desk), waits);
    let row = desk.runs("atlas");
    assert_eq!(row.line, "Getting ready · 40% downloaded");
    assert_eq!(row.notice, None, "its line says so");

    let unpacks = |held: &mut wire::SandboxesHeld| {
        held.getting_ready = true;
        held.downloaded_percent = Some(100);
    };
    atlas.says_of_sandboxes(Some(shown::held(unpacks)));
    desk.w.settle();
    let step = "Getting ready · unpacking, adding the agents";
    assert_eq!(desk.runs("atlas").line, step);

    // It doesn't say how far it is.
    atlas.says_of_sandboxes(Some(shown::held(|held| held.getting_ready = true)));
    desk.w.settle();
    desk.go(DeskIntent::OpenChat(desk.laptop.chat(&agent)));
    let says = desk.chat_says().unwrap();
    let meanwhile = Some("You can close this window.");
    assert_eq!(says.detail.as_deref(), meanwhile);

    desk.sandbox_is(|at| at.sandbox_provider_id = atlas.host_id());
    assert_eq!(desk.chat_says(), None);
    assert_ne!(line(&desk), waits);
}

#[test]
fn a_computer_out_of_reach_is_not_asked_for_anything() {
    let (mut desk, atlas) = with_computer(asks_a_password());
    desk.w.cut(desk.laptop, atlas);
    desk.w.settle();
    let set_up = desk.runs("atlas").button;
    let act = set_up.expect("it still says what it can").act;
    assert_eq!(act, Offer::Disabled(Why::OutOfReach));
}

// --- a message to a sandbox that is not up --------------------------------------------

/// A chat whose sandbox sleeps.
fn asleep() -> (Desk, AgentKey) {
    let mut desk = desk();
    let agent = desk.in_chat();
    desk.sandbox_is(|at| at.power = SandboxPower::Asleep as i32);
    (desk, agent)
}

impl Desk {
    /// Types this and presses Send, and lets nothing more happen.
    fn sends(&mut self, agent: &AgentKey, words: &str) {
        let field = FieldId::Message(self.laptop.chat(agent));
        self.app.type_into(&field, words);
        let mut chats = self.app.screen().chats.values();
        let send = chats.next().unwrap().composer.send.clone();
        self.app.press(&send);
    }

    /// What is in the message box, and what is on its way in the chat.
    fn boxed_and_sent(&self, agent: &AgentKey) -> (String, Vec<String>) {
        let chat = self.laptop.chat(agent);
        let words = self.app.written(&FieldId::Message(chat.clone())).text;
        let underway = &self.app.screen().chats[&chat].composer.underway;
        (words, underway.iter().map(UnderwayView::words).collect())
    }

    /// Ends the app as it stands, without a word to it, and opens it and the
    /// chat again.
    fn killed(mut self, agent: &AgentKey) -> Self {
        self.app = self.w.relaunch(self.app);
        self.w.settle();
        self.go(DeskIntent::OpenChat(self.laptop.chat(agent)));
        self
    }

    fn wanted(&self) -> usize {
        self.laptop.of_sandboxes(|at| at.awake.len())
    }
}

fn sent(words: &str) -> (String, Vec<String>) {
    (String::new(), vec![words.to_owned()])
}

fn boxed(words: &str) -> (String, Vec<String>) {
    (words.to_owned(), Vec::new())
}

#[test]
fn a_message_waits_in_the_app_until_its_sandbox_is_up() {
    let (mut desk, agent) = asleep();
    desk.sends(&agent, "go on");
    // Long after it stopped wanting it for the typing.
    desk.w.advance(10 * 60_000);
    assert_eq!(desk.boxed_and_sent(&agent), sent("go on"));
    assert_eq!(desk.wanted(), 1, "it is wanted for as long as one waits");
    assert_eq!(desk.sandbox.prompts_of(&agent), [""; 0]);

    desk.sandbox_is(|at| at.power = SandboxPower::Starting as i32);
    assert_eq!(desk.sandbox.prompts_of(&agent), [""; 0]);
    desk.sandbox_is(|_| {});
    assert_eq!(desk.sandbox.prompts_of(&agent), ["go on"]);
    assert_eq!(desk.boxed_and_sent(&agent), boxed(""));
    assert_eq!(desk.wanted(), 0);
}

#[test]
fn messages_that_wait_go_in_order_whatever_chat_is_in_front() {
    let (mut desk, agent) = asleep();
    desk.sends(&agent, "first");
    desk.sends(&agent, "second");
    desk.go(DeskIntent::OpenPage(Page::NewAgent));
    desk.w.advance(10 * 60_000);
    assert_eq!(desk.wanted(), 1);
    // The words are in one place, however often the chat is opened.
    desk.go(DeskIntent::OpenChat(desk.laptop.chat(&agent)));
    let (written, waits) = desk.boxed_and_sent(&agent);
    assert_eq!(
        (&*written, &waits[..]),
        ("", &["first", "second"].map(str::to_owned)[..])
    );
    desk.go(DeskIntent::OpenPage(Page::NewAgent));
    desk.w.advance(10 * 60_000);
    desk.sandbox_is(|_| {});
    // Its agent has both by now, and gets to the second after the first.
    desk.sandbox.agent_does(&agent, &[Step::TurnEnd]);
    desk.w.settle();
    assert_eq!(desk.sandbox.prompts_of(&agent), ["first", "second"]);
}

/// As when a terminal's window is closed: nothing is said to the app, which
/// may not even have heard yet that its daemon keeps the words.
#[test]
fn a_killed_app_leaves_what_waited_in_the_box() {
    for after in [None, Some(0), Some(400), Some(60_000)] {
        let (mut desk, agent) = asleep();
        let keeps = desk.w.hold_reply(&desk.app, Kind::UpdateDraft, &agent);
        desk.sends(&agent, "go on");
        desk.w.until_held(&keeps);
        if let Some(after) = after {
            desk.w.release(keeps);
            desk.w.advance(after);
        }
        let mut desk = desk.killed(&agent);
        assert_eq!(desk.boxed_and_sent(&agent), boxed("go on"), "{after:?}");
        desk.sandbox_is(|_| {});
        desk.w.advance(60_000);
        assert_eq!(desk.sandbox.prompts_of(&agent), [""; 0], "{after:?}");
    }
}

#[test]
fn a_message_that_went_is_not_in_the_box_again() {
    let (mut desk, agent) = asleep();
    desk.sends(&agent, "go on");
    desk.w.settle();
    desk.sandbox_is(|_| {});
    assert_eq!(desk.sandbox.prompts_of(&agent), ["go on"]);
    let desk = desk.killed(&agent);
    assert_eq!(desk.boxed_and_sent(&agent), boxed(""));
}

#[test]
fn quitting_or_suspending_puts_what_waits_back_in_the_box() {
    for news in [HostNews::Quitting, HostNews::Suspending] {
        let (mut desk, agent) = asleep();
        desk.sends(&agent, "first");
        desk.sends(&agent, "second");
        let field = FieldId::Message(desk.laptop.chat(&agent));
        desk.app.type_into(&field, "third");
        desk.app.host(HostNews::Foreground(false));
        desk.app.host(news.clone());
        assert_eq!(desk.boxed_and_sent(&agent), boxed("first\nsecond\nthird"));
        desk.w.settle();
        assert!(desk.app.saved(), "{news:?}");
        desk.sandbox_is(|_| {});
        desk.w.advance(60_000);
        assert_eq!(desk.sandbox.prompts_of(&agent), [""; 0], "{news:?}");
        let desk = desk.killed(&agent);
        assert_eq!(desk.boxed_and_sent(&agent), boxed("first\nsecond\nthird"));
    }
}

/// The daemon refuses at once what no waiting would help, and the words come
/// back beside what there is to do.
#[test]
fn a_message_to_a_sandbox_that_cannot_wake_does_not_wait() {
    let (mut desk, agent) = asleep();
    desk.sends(&agent, "go on");
    desk.w.settle();
    let held = desk.w.hold_request(&desk.app, Kind::SendInput, &agent);
    desk.sandbox_is(|at| {
        at.power = SandboxPower::Asleep as i32;
        at.trouble = SandboxTrouble::SignIn as i32;
    });
    desk.w.until_held(&held);
}

/// A repository on GitHub is found beside those the person's devices know,
/// and GitHub is asked again only where it has more than it named.
#[test]
fn a_repository_is_chosen_from_github_or_typed() {
    let mut desk = desk_with(true, |at| {
        all_well(at);
        let one = |number: i64| wire::GitHubRepository {
            address: format!("github.com/acme/part-{number}"),
            pushed_at_ms: Some(0),
            is_private: false,
        };
        at.on_github = (0..150).map(one).collect();
        at.on_github[0].address = SHOP.into();
    });
    desk.new_sandbox();
    desk.new_does(NewAgentAct::ChoosingRepository(true));
    let choose = desk.its_sandbox().choose.clone();
    let yours: Vec<_> = choose.yours.iter().map(|one| &*one.address).collect();
    assert!(yours.contains(&SHOP));
    assert_eq!(choose.on_github.len(), 99, "the shop is among theirs");
    let search = FieldId::FindRepository(desk.profile());
    desk.app.type_into(&search, "part-149");
    desk.w.settle();
    let choose = desk.its_sandbox().choose.clone();
    let found: Vec<_> = choose.on_github.iter().map(|one| &*one.name).collect();
    assert_eq!(found, ["acme/part-149"], "it was not among the first");
    desk.press(&choose.enter);
    let chosen = desk.its_sandbox();
    assert_eq!(chosen.repository.as_deref(), Some("part-149"));
    assert!(!chosen.choose.open);

    desk.says(|at| at.github_trouble = wire::GitHubTrouble::TooOften);
    desk.new_does(NewAgentAct::ChoosingRepository(true));
    let said = desk.its_sandbox().choose.said.clone().unwrap();
    assert!(said.starts_with("GitHub was asked too often"), "{said}");
    desk.says(|at| at.said.sign_ins.retain(|at| at.program != "github"));
    let choose = &desk.its_sandbox().choose;
    assert_eq!(choose.sign_in.as_ref().unwrap().label, "Sign In");
}

/// What amux could not bring is said while the first sandbox of a repository
/// is set up, and leads to where it is added.
#[test]
fn a_chat_says_that_there_is_no_env_while_nothing_is_set_up() {
    let mut desk = desk_with(true, all_well);
    let agent = desk.in_chat();
    let lacks = |desk: &Desk| {
        let chat = &desk.app.screen().chats[&desk.laptop.chat(&agent)];
        chat.sandbox_lacks.clone()
    };
    let other = "github.com/lin/notes";
    let is = |desk: &mut Desk, repository: &str, step: SandboxStep| {
        desk.sandbox_is(|at| {
            at.repository = repository.to_owned();
            at.step = step as i32;
        });
    };
    is(&mut desk, other, SandboxStep::SettingUp);
    let said = lacks(&desk).expect("it is said");
    assert_eq!(
        said.whole(),
        "amux has no `.env` for notes. If it needs one, add it."
    );
    is(&mut desk, other, SandboxStep::Unspecified);
    assert_eq!(lacks(&desk), None, "nothing goes on there");
    desk.sandbox.say(&agent, "go on");
    desk.w.settle();
    assert_eq!(lacks(&desk), Some(said.clone()), "its agent is at work");
    desk.press(&said.add.act);
    let sheet = desk.app.screen().pages.sandboxes_around.sheet.clone();
    assert!(sheet.is_some_and(|sheet| sheet.text.is_some()));
    // One that was set up before did without.
    is(&mut desk, SHOP, SandboxStep::SettingUp);
    assert_eq!(lacks(&desk), None);
}

/// Nothing is sent to a computer that is offline, as to any other agent's: the
/// words stay in the box, and no chat can start there.
#[test]
fn nothing_is_sent_to_a_sandbox_whose_computer_is_offline() {
    let asleep = desk_with(true, all_well);
    let (mut desk, atlas) = beside_a_computer(asleep, shown::held(|_| {}));
    desk.runs_on(atlas);
    let agent = desk.in_chat();
    let is = |desk: &mut Desk, trouble: SandboxTrouble| {
        desk.says(|it| it.said.providers.last_mut().unwrap().trouble = trouble as i32);
        desk.sandbox_is(|at| {
            at.sandbox_provider_id = atlas.host_id();
            at.power = SandboxPower::Asleep as i32;
        });
    };
    is(&mut desk, SandboxTrouble::DeviceOffline);
    let field = FieldId::Message(desk.laptop.chat(&agent));
    desk.app.type_into(&field, "go on");
    desk.w.settle();
    assert_eq!(desk.boxed_and_sent(&agent), boxed("go on"));
    let chat = &desk.app.screen().chats[&desk.laptop.chat(&agent)];
    assert!(matches!(chat.composer.send, Offer::Disabled(_)));
    let away = Some(app_core::ComposerWait::HostAway {
        host: Some("atlas".to_owned()),
        away: app_core::AwayReason::Offline,
    });
    assert_eq!(chat.composer.wait, away);
    assert_eq!(chat.sandbox, None, "it is said as of any other agent");

    desk.new_sandbox();
    desk.write("fix the totals");
    desk.new_does(NewAgentAct::RunOn(atlas.host_id().into()));
    let start = desk.new_page().start.clone();
    assert_eq!(start, Offer::Disabled(Why::OutOfReach));

    // Asleep, it takes one that waits.
    is(&mut desk, SandboxTrouble::Unspecified);
    desk.go(DeskIntent::OpenChat(desk.laptop.chat(&agent)));
    desk.sends(&agent, " now");
    assert_eq!(desk.boxed_and_sent(&agent), sent("go on now"));
}

/// What its agent asks isn't answered there either, until it is back.
#[test]
fn an_agent_whose_computer_is_offline_is_not_answered() {
    let to_act: fn(&mut Desk, &AgentKey) = |desk, agent| {
        desk.sandbox.say(agent, "go on");
        let asks = crate::support::asks_first();
        desk.sandbox.agent_does(agent, &[asks]);
    };
    let for_a_key: fn(&mut Desk, &AgentKey) = |desk, agent| {
        let waiting = vec![app_world::asked::servers(1)];
        desk.sandbox
            .approvals(agent, |asked| asked.waiting = waiting);
    };
    for asks in [to_act, for_a_key] {
        let asleep = desk_with(true, all_well);
        let (mut desk, atlas) = beside_a_computer(asleep, shown::held(|_| {}));
        desk.runs_on(atlas);
        let agent = desk.in_chat();
        asks(&mut desk, &agent);
        desk.w.settle();
        let mut refuses = |trouble: SandboxTrouble| {
            desk.says(|it| it.said.providers.last_mut().unwrap().trouble = trouble as i32);
            desk.sandbox_is(|at| {
                at.sandbox_provider_id = atlas.host_id();
                at.power = SandboxPower::Asleep as i32;
            });
            let card = desk.card().expect("it asks");
            card.refusals[0].press.clone()
        };
        let shut = Offer::Disabled(Why::NotCurrent(ui_state::Waiting::Detached));
        assert_eq!(refuses(SandboxTrouble::DeviceOffline), shut);
        assert!(matches!(
            refuses(SandboxTrouble::Unspecified),
            Offer::Ready(_)
        ));
    }
}

// --- a tool opened in a sandbox that is not up --------------------------------------

impl Desk {
    /// Opens a tool beside the chat, where a terminal has a size.
    fn opens(&mut self, chat: &ChatId, how: DeskIntent) -> Tool {
        self.go(how);
        let tools = self.app.screen().frame.tools.as_ref().unwrap();
        let front = tools.tabs.iter().find(|tab| tab.front).unwrap();
        let tool = front.shows.tool().expect("a tool is in front");
        if let Tool::Terminal(view) = tool {
            let (cols, rows) = (80, 24);
            let sized = TerminalsAct::Sized { view, cols, rows };
            self.go(DeskIntent::from(Act::Terminals(chat.clone(), sized)));
        }
        tool
    }

    /// What is drawn in the tool's place.
    fn stands_for(&self, chat: &ChatId, tool: &Tool) -> Option<SandboxWait> {
        let screen = self.app.screen();
        let files = screen.files.get(&FilesOf::Agent(chat.clone()));
        screen.chats[chat].instead_of(tool, files).cloned()
    }
}

/// The same, with an agent that has changed something in its repository.
fn asleep_with_changes() -> (Desk, AgentKey) {
    let mut desk = desk();
    desk.sandbox.repo("shop");
    desk.sandbox.write("shop/cart.txt", "one\n");
    let agent = desk.sandbox.agent_in("brisk-otter", "~/shop");
    desk.w.settle();
    desk.go(DeskIntent::OpenChat(desk.laptop.chat(&agent)));
    desk.sandbox_is(|at| at.power = SandboxPower::Asleep as i32);
    (desk, agent)
}

/// Whichever it is, it says what a message that waits would, and only where it
/// has nothing to show.
#[test]
fn every_tool_says_what_its_sleeping_sandbox_waits_for() {
    let link = |url: &str| PreviewsAct::Link { url: url.into() };
    let open = |tool| Err(ToolsAct::Open(tool));
    let tools = [
        (open(Shows::Files), Some(Kind::ListFolder)),
        (open(Shows::Review), Some(Kind::OpenReview)),
        (Err(ToolsAct::Terminal), Some(Kind::CreateTerminal)),
        (Ok(link("http://localhost:3000/")), None),
    ];
    for (opens, asks) in tools {
        let (mut desk, agent) = asleep_with_changes();
        let chat = desk.laptop.chat(&agent);
        let held = asks.map(|kind| desk.w.hold_request(&desk.app, kind, desk.sandbox));
        let how = match opens {
            Ok(link) => Act::Previews(chat.clone(), link).into(),
            Err(tool) => DeskIntent::Tools(chat.clone(), tool),
        };
        let tool = desk.opens(&chat, how);
        let says = |desk: &Desk| desk.stands_for(&chat, &tool);
        assert_eq!(desk.wanted(), 1, "{tool:?}");
        assert_eq!(says(&desk), None, "{tool:?} opens as it always does");
        let began = desk.app.now();
        desk.w.advance(10_000);
        let starting = ActivityNotice::StartingSandbox {
            since_ms: began,
            words: "Starting the sandbox".into(),
        };
        let wait = says(&desk).unwrap_or_else(|| panic!("{tool:?} says nothing"));
        assert_eq!(wait.starting, Some(starting), "{tool:?}");
        assert_eq!(wait.notice, None);

        desk.sandbox_is(|at| {
            at.power = SandboxPower::Asleep as i32;
            at.trouble = SandboxTrouble::TooManyAwake as i32;
        });
        let wait = says(&desk).unwrap();
        assert_eq!(wait.starting, None);
        assert_eq!(wait.notice, desk.chat_says(), "as its chat says it");
        assert!(wait.notice.unwrap().waits);

        desk.sandbox_is(|_| {});
        assert_eq!(says(&desk), None, "{tool:?} is on its way now");
        if let Some(held) = held {
            desk.w.until_held(&held);
            desk.w.release(held);
        }
        desk.w.settle();
        desk.sandbox_is(|at| at.power = SandboxPower::Asleep as i32);
        desk.w.advance(60_000);
        if asks.is_some() {
            assert_eq!(says(&desk), None, "{tool:?} has something to show");
        }
    }
}

#[test]
fn a_tool_refused_for_an_ended_key_opens_by_itself_after_a_new_one() {
    for opens in [ToolsAct::Open(Shows::Review), ToolsAct::Terminal] {
        let (mut desk, agent) = asleep_with_changes();
        let chat = desk.laptop.chat(&agent);
        desk.sandbox_is(|at| {
            at.power = SandboxPower::Asleep as i32;
            at.trouble = SandboxTrouble::SignIn as i32;
        });
        let why = "the sandbox cannot be woken: the key is not valid".to_owned();
        desk.sandbox.sandboxes(|at| at.cannot_wake = Some(why));
        let tool = desk.opens(&chat, DeskIntent::Tools(chat.clone(), opens));
        let wait = desk.stands_for(&chat, &tool).unwrap();
        assert_eq!(wait.starting, None);
        assert_eq!(wait.notice, desk.chat_says(), "{tool:?}");

        desk.sandbox.sandboxes(|at| at.cannot_wake = None);
        desk.sandbox_is(|_| {});
        assert_eq!(desk.stands_for(&chat, &tool), None);
        let pane = &desk.app.screen().chats[&chat];
        match tool {
            Tool::Review => {
                let review = pane.parts.review.as_ref().unwrap();
                let page = review.page.as_ref().unwrap();
                assert!(page.header.is_some(), "{:?}", page.banners);
            }
            _ => {
                let screen = pane.terminals.as_ref().unwrap().screen.as_ref();
                assert_eq!(screen.unwrap().state, TerminalState::Live);
            }
        }
    }
}
