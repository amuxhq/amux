//! Sandboxes as a person meets them: starting one, what is said when one is
//! not at work, and the page about them.

use std::time::{SystemTime, UNIX_EPOCH};

use app_core::asks::{AskField, AsksView};
use app_core::composer::Notice;
use app_core::devices::DevicesAct;
use app_core::fleet::{AgentQuestion, FleetAct, SandboxGoes};
use app_core::kit::{Effect, HostNews, Kind, Request};
use app_core::new_agent::{NewAgentAct, NewAgentView, NewSandboxView, RunsIn, StartPoint};
use app_core::sandboxes::{
    MachineSize, ProviderKind, SandboxButton, SandboxNotice, SandboxSheet, SandboxesAct,
    SandboxesPage,
};
use app_core::{
    Act, ActivityNotice, AskBody, CardState, FieldId, NewAgentPick, Offer, Page, RowKind, RowState,
    SecondLine, Why,
};
use app_desk::{DeskCore, DeskIntent, Rail};
use app_test::TestApp;
use app_world::{KEY_PAGE, Machine, Sandboxes, Step, World, shown};
use ui_state::AgentKey;
use wire::{ByteKey, Said, SandboxPower, SandboxSize, SandboxStatus, SandboxTrouble, SetUpAnswer};

const SHOP: &str = "github.com/acme/shop";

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
        provider_id: b"boat".to_vec(),
        kind: wire::SandboxProviderKind::Boat as i32,
        label: "ada@acme.dev".into(),
        sizes: vec![size(8, 4), size(16, 8)],
        default_size: Some(size(8, 4)),
        resizes: true,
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
        copies: vec![wire::PreparedCopy::default()],
        ..Default::default()
    }];
}

/// The laptop has `shop` checked out, and `change` says what it says of
/// sandboxes. One of them is asleep or awake with no agent yet.
fn desk_with(asleep: bool, change: impl FnOnce(&mut Sandboxes)) -> Desk {
    let mut w = World::new(1);
    let (laptop, sandbox) = (w.machine("laptop"), w.machine("boat"));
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
    fn choose(&mut self, buttons: &[SandboxButton], label: &str) {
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
            provider_id: b"boat".to_vec(),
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

    fn chat_says(&self) -> Option<SandboxNotice> {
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

    fn sandbox_in_trouble(&mut self, trouble: SandboxTrouble) -> SandboxNotice {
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

    fn sheet(&self) -> &SandboxSheet {
        let sheet = self.app.screen().pages.sandboxes_around.sheet.as_ref();
        sheet.expect("something is asked")
    }

    fn no_sheet(&self) -> bool {
        self.app.screen().pages.sandboxes_around.sheet.is_none()
    }

    fn notices(&self) -> Vec<String> {
        let around = &self.app.screen().pages.sandboxes_around;
        around.notices.iter().map(|it| it.title.clone()).collect()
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

fn labels(buttons: &[SandboxButton]) -> Vec<&str> {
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
    assert_eq!(sandbox.runs_on.as_deref(), Some("boat"));
    assert_eq!(sandbox.first, None);
    assert_eq!(desk.new_page().notice, None);
    desk.write("fix the totals");
    desk.start();
    let task = desk.task();
    assert_eq!(
        (&*task.provider_id, &*task.repository),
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
    let shop = &sandbox.repositories[0];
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
    let asks = desk.its_sandbox().asks.clone();
    assert_eq!(asks.as_deref(), Some("Where should sandboxes run?"));
    let offers = desk.its_sandbox().offers.clone();
    let named: Vec<(&str, &str)> = offers.iter().map(|at| (&*at.name, &*at.about)).collect();
    assert_eq!(named[0], ("boat", "$20 a month covers about 1,100 hours"));
    desk.press(&offers[0].connect.act);
    assert_eq!(desk.opened(), [KEY_PAGE]);
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.title, "Connect boat");
    assert!(
        sheet.words[0].contains("API Keys page"),
        "{:?}",
        sheet.words
    );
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
    assert!(desk.sheet().working.is_none(), "that was no key");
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
            provider_id: id,
            ..boat()
        }];
    });
    assert_eq!(desk.written(), "fix the totals");
    desk.start();
    assert_eq!(desk.task().provider_id, key().into_bytes());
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

#[test]
fn a_server_is_offered_before_one_is_paired_and_by_its_name_after() {
    let mut desk = desk();
    let offered = |desk: &mut Desk| -> Vec<String> {
        let offers = desk.page().offers.iter();
        offers.map(|at| at.name.clone()).collect()
    };
    assert_eq!(offered(&mut desk), ["Fly Sprites", "E2B", "Your Server"]);
    let last = desk.its_page().offers[2].clone();
    assert_eq!(last.about, "A Linux server you own");
    desk.press(&last.connect.act);
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.title, "Connect Your Server");
    assert_eq!(sheet.command.as_deref(), Some("amux setup sandboxes"));
    assert_eq!(labels(&sheet.buttons), ["Add a Device", "Copy Command"]);
    desk.press_in_sheet("Add a Device");
    assert!(desk.no_sheet());
    assert_eq!(desk.app.screen().frame.rail, Rail::Devices);
    let server = desk.w.server("vps");
    desk.w.pair(desk.laptop, server);
    desk.w.settle();
    assert_eq!(offered(&mut desk), ["Fly Sprites", "E2B", "vps"]);
}

#[test]
fn a_server_that_runs_none_says_the_command_that_changes_it() {
    let mut desk = desk();
    let server = ByteKey(desk.laptop.host_id());
    desk.says(|at| at.refuses = Some("laptop isn’t set up for sandboxes.".into()));
    desk.does(SandboxesAct::ConnectServer(server));
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.command.as_deref(), Some("amux setup sandboxes"));
    assert_eq!(
        sheet.problem.as_deref(),
        Some("laptop isn’t set up for sandboxes.")
    );
    assert_eq!(labels(&sheet.buttons), ["Try Again", "Copy Command"]);
    desk.app.effects();
    desk.press_in_sheet("Copy Command");
    let copied = Effect::Copy("amux setup sandboxes".into());
    assert_eq!(desk.app.effects(), [copied]);
    desk.press_in_sheet("Try Again");
    assert!(desk.no_sheet());
}

// --- the first of a repository ------------------------------------------------

#[test]
fn the_first_sandbox_of_a_repository_says_what_happens_and_shares_its_env_files() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.said.repositories.clear();
        let file = |path: &str, picked| wire::FoundEnvFile {
            path: path.into(),
            picked,
        };
        let found = wire::FindEnvFilesResponse {
            files: vec![file(".env", true), file(".env.production", false)],
            has_script: false,
        };
        at.env.insert(SHOP.into(), found);
    });
    let first = desk.new_sandbox().first.clone().expect("it is the first");
    assert_eq!(first.title, "First sandbox for shop.");
    assert_eq!(
        first.words,
        "Your agent sets shop up before it starts on your task. It takes a few minutes, once: \
         later sandboxes start ready."
    );
    let ticks: Vec<(&str, bool)> = first.env.iter().map(|at| (&*at.path, at.on)).collect();
    assert_eq!(ticks, [(".env", true), (".env.production", false)]);
    assert!(
        first.env[1]
            .said
            .as_ref()
            .is_some_and(|it| it.contains("production"))
    );
    desk.write("fix the totals");
    desk.start();
    let asked = desk.asked();
    assert_eq!(asked.len(), 2, "the files are shared and it is started");
    let share = asked.iter().find_map(|asked| match asked {
        Request::ShareEnvFiles(share) => Some(share),
        _ => None,
    });
    let share = share.expect("the files are shared");
    assert_eq!(
        (&*share.repository, &*share.paths),
        (SHOP, &[".env".to_owned()][..])
    );
}

#[test]
fn a_program_sandboxes_are_not_signed_in_to_is_signed_in_first() {
    let mut desk = desk_with(false, |at| {
        all_well(at);
        at.said.sign_ins = vec![sign_in("github", true)];
        let page = |said: &str| wire::ProgramSignInPage {
            url: "https://claude.ai/oauth".into(),
            code: String::new(),
            wants_answer: true,
            said: said.into(),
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
    let says = desk.new_page().notice.clone().expect("it says so");
    assert_eq!(says.title, "Sandboxes aren’t signed in to Claude yet.");
    desk.choose(&says.buttons, "Sign In");
    assert_eq!(desk.sheet().title, "Sign In to Claude for Sandboxes");
    desk.press_in_sheet("Open Claude’s Page");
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

#[test]
fn what_is_wrong_says_so_once_with_what_to_do() {
    let mut desk = desk();
    desk.in_chat();
    use SandboxTrouble as Of;
    for (trouble, title, buttons) in [
        (
            Of::SignIn,
            "amux can’t use your boat account any more.",
            &["Reconnect"][..],
        ),
        (
            Of::Plan,
            "boat won’t start another sandbox.",
            &["Open Billing"],
        ),
        (
            Of::Busy,
            "boat is slow to start sandboxes right now. amux keeps trying.",
            &["Check Status"],
        ),
        (
            Of::NeedsPro,
            "Sandboxes on boat need amux Pro. They’re still in your boat account.",
            &["See Pro"],
        ),
        (
            Of::TooManyAwake,
            "Starts when another sandbox sleeps.",
            &["Sleep One Now"],
        ),
        (
            Of::Gone,
            "boat no longer has this sandbox.",
            &["Start a New Agent"],
        ),
        (
            Of::OutOfMemory,
            "This sandbox ran out of memory at 8 GB.",
            &["Use a Bigger Machine", "Not Now"],
        ),
        (
            Of::DiskNearlyFull,
            "This sandbox is nearly out of room.",
            &["Not Now"],
        ),
        (
            Of::NeverAnswered,
            "This sandbox started but didn’t answer, so amux stopped it.",
            &["Try Again"],
        ),
        (Of::SetUpFailed, "shop isn’t fully set up.", &["Not Now"]),
    ] {
        let says = desk.sandbox_in_trouble(trouble);
        assert_eq!(says.title, title, "{trouble:?}");
        assert_eq!(labels(&says.buttons), buttons, "{trouble:?}");
    }
    desk.sandbox_is(|_| {});
    assert_eq!(desk.chat_says(), None);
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
    // The next time it is said again.
    desk.sandbox_is(|_| {});
    let sleep = desk
        .sandbox_in_trouble(SandboxTrouble::TooManyAwake)
        .buttons;
    desk.choose(&sleep, "Sleep One Now");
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
    let around = desk.app.screen().pages.sandboxes_around.clone();
    let why = around.notices[0].detail.as_deref();
    assert!(
        why.is_some_and(|why| why.contains("boat has none left.")),
        "{why:?}"
    );
    desk.choose(&around.notices[0].buttons, "OK");
    assert!(desk.notices().is_empty());
}

#[test]
fn a_setup_an_agent_proposes_is_asked_about_as_a_question_is() {
    let mut desk = desk();
    let agent = desk.in_chat();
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
    desk.sandbox_is(|at| shown::proposes_a_change(at, &agent.agent));
    let card = desk.card().expect("it is asked");
    let AskBody::SetUp {
        added,
        removed,
        patch,
        changes,
        ..
    } = &card.card.body
    else {
        panic!("{:?}", card.card.body);
    };
    assert_eq!((*added, *removed, *changes), (1, 0, true));
    assert_eq!(
        patch[0].hunks[0].lines.len(),
        3,
        "a line around it is shown"
    );

    // Another proposal is another card, though the first was answered.
    desk.press(&card.refusals[0].press);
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

#[test]
fn a_setup_can_be_replied_to_in_words() {
    let mut desk = desk();
    let agent = desk.in_chat();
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
    assert_eq!(labels(&shop.buttons)[..2], ["View Script", "Open Its Chat"]);
    desk.choose(&shop.buttons, "View Script");
    let sheet = desk.app.screen().pages.sandboxes_around.sheet.clone();
    let files = sheet.expect("it is shown").files;
    assert_eq!(files, [(".agents/setup".into(), "mise install".into())]);

    desk.repository_is(|at| at.set_up = Some(set_up(0, true)));
    let shop = desk.page().repositories[0].clone();
    assert_eq!(
        (shop.changed, shop.count.as_deref()),
        (None, Some("1 awake"))
    );

    desk.repository_is(|at| {
        (at.set_up, at.copies) = (None, Vec::new());
        at.not_set_up = "The database needs a file only your team has.".into();
        at.not_set_up_chat = Some(chat.clone());
    });
    let shop = desk.page().repositories[0].clone();
    assert_eq!(shop.trouble.as_deref(), Some("Couldn’t be set up."));
    assert_eq!(shop.line, "The database needs a file only your team has.");
    assert_eq!(shop.why.map(|why| why.label), Some("Open Chat".into()));
}

#[test]
fn a_task_says_when_it_sets_up_what_has_changed() {
    let mut desk = desk();
    desk.in_chat();
    desk.sandbox_is(|at| at.step = wire::SandboxStep::Updating as i32);
    let says = desk.chat_says().expect("it is updated");
    assert_eq!((&*says.title, says.waits), ("Updating shop.", true));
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
            "sign-in/claude".into(),
            format!("env/{SHOP}/.env"),
            "sign-in-of-a-newer-amux".into(),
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
    assert_eq!(going.words, "This isn’t pushed, and goes with the sandbox:");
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
        at.said.repositories[0].env_paths = vec![".env".into()];
    });
    desk.sandbox_is(|_| {});
    let page = desk.page().clone();
    assert_eq!(page.about, None);
    let boat = &page.providers[0];
    assert_eq!((&*boat.name, &*boat.account), ("boat", "ada@acme.dev"));
    let offers: Vec<&str> = page.offers.iter().map(|at| &*at.name).collect();
    assert_eq!(&offers[..2], ["Fly Sprites", "E2B"]);
    let shop = &page.repositories[0];
    assert_eq!(
        (&*shop.name, &*shop.line),
        ("shop", "Sandboxes start ready")
    );
    assert_eq!(shop.count.as_deref(), Some("1 awake"));
    let sizes: Vec<(&str, bool)> = shop.sizes.iter().map(|at| (&*at.name, at.chosen)).collect();
    assert_eq!(sizes, [("8 GB, 4 CPUs", true), ("16 GB, 8 CPUs", false)]);
    desk.press(&shop.sizes[1].pick);
    let Some(Request::SetRepositorySize(set)) = desk.asked().pop() else {
        panic!("its size is set");
    };
    let size = set.size.as_ref().map(MachineSize::from);
    let (memory_gb, cpus) = (16, 8);
    assert_eq!(size, Some(MachineSize { memory_gb, cpus }));
    assert_eq!(shop.env[0].0, ".env");
    desk.press(&shop.env[0].1.act);
    let Some(Request::SetEnvFile(gone)) = desk.asked().pop() else {
        panic!("the file is taken away");
    };
    assert_eq!((&*gone.path, &gone.contents), (".env", &None));
    let rows = page.sign_ins.iter();
    let rows: Vec<(&str, &str, &str)> = rows
        .map(|at| (&*at.name, &*at.line, &*at.sign_in.label))
        .collect();
    assert_eq!(
        rows,
        [
            ("Claude", "Signed in", "Sign In Again"),
            ("Codex", "Signed out", "Sign In"),
            ("GitHub", "Not signed in", "Sign In"),
        ]
    );
    assert!(page.unknown.is_empty() && page.unknown_title.is_none());
    // What stopped is said wherever they are, once.
    assert_eq!(desk.notices(), ["Sandboxes are signed out of Codex."]);
}

#[test]
fn disconnecting_says_what_stays_and_asks_first() {
    let mut desk = desk();
    desk.in_chat();
    desk.sandbox_is(|_| {});
    let boat = desk.page().providers[0].clone();
    desk.press(&boat.disconnect.act);
    let sheet = desk.sheet().clone();
    assert_eq!(sheet.title, "Disconnect boat?");
    assert_eq!(
        sheet.words,
        ["The sandbox there stays, and can’t be used until you connect again."]
    );
    assert!(desk.asked().is_empty());
    desk.press_in_sheet("Disconnect");
    let asked = desk.asked().pop().map(|asked| asked.kind());
    assert_eq!(asked, Some(Kind::DisconnectSandboxProvider));
    assert!(desk.no_sheet());
}

#[test]
fn machines_no_device_knows_are_recovered_or_deleted_after_asking() {
    let mut desk = desk();
    desk.says(|at| {
        let machine = |name: &str| wire::UnknownMachine {
            provider_id: b"boat".to_vec(),
            name: name.into(),
        };
        at.said.unknown_machines = vec![machine("amux-1f"), machine("amux-2c")];
    });
    let page = desk.page().clone();
    assert_eq!(
        page.unknown_title.as_deref(),
        Some("2 sandboxes from another setup of amux.")
    );
    desk.press(&page.unknown[0].recover.act);
    assert_eq!(
        desk.asked().pop().map(|it| it.kind()),
        Some(Kind::RecoverMachine)
    );
    desk.press(&page.unknown[1].delete.act);
    assert!(desk.sheet().loses);
    assert_eq!(desk.asked().len(), 1, "it asks first");
    desk.press_in_sheet("Delete");
    let Some(Request::DeleteMachine(gone)) = desk.asked().pop() else {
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
    desk.says(|at| at.said.ask_about_host_ids = vec![id.clone()]);
    assert_eq!(desk.notices(), ["Is studio yours?"]);
    let row = desk.page().yours[0].clone();
    assert_eq!(
        (&*row.yes.label, &*row.no.label),
        ("It’s Mine", "It’s Someone Else’s")
    );
    desk.press(&row.no.act);
    let Some(Request::SetDeviceYours(set)) = desk.asked().pop() else {
        panic!("the answer is kept");
    };
    assert_eq!((&set.host_id, set.yours), (&id, false));
}

#[test]
fn with_nothing_connected_the_page_says_what_a_sandbox_is() {
    let mut desk = desk_with(false, |at| at.on = true);
    let page = desk.page().clone();
    assert!(
        page.about
            .is_some_and(|about| about.contains("with your devices off"))
    );
    assert_eq!(page.providers.len(), 0);
    let line = |at: usize| page.sign_ins[at].line.as_str();
    assert_eq!([line(0), line(1), line(2)], ["Not signed in"; 3]);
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
