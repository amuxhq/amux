//! The list of agents, the question before one is deleted, and the New
//! Agent page.

use std::path::PathBuf;

use app_core::accounts::AccountsAct;
use app_core::fleet::{AgentQuestion, FleetAct, NoAgents};
use app_core::kit::{FileBytes, Input, Kind};
use app_core::message::{MessageAct, Picked};
use app_core::new_agent::NewAgentAct;
use app_core::settings::SettingsAct;
use app_core::{Act, FieldId, Offer, Page, RowState, SectionKind};
use app_desk::{DeskConfig, DeskCore, DeskIntent, SidebarAct};
use app_test::TestApp;
use app_world::{Ask, Machine, Step, Tool, ToolClass, World};
use serde_json::json;
use ui_state::{AgentKey, DeleteWarning};
use wire::ByteKey;

use crate::desk::{PICTURE, Scene, Screens};

pub(crate) const MINUTE: i64 = 60_000;
pub(crate) const HOUR: i64 = 60 * MINUTE;

/// The Mac the person sits at, as every story here names it.
pub(crate) const MAC: &str = "Ada's MacBook Pro";

/// One person at one device with the main window open in its profile,
/// whatever runs where.
pub(crate) struct Window {
    pub w: World,
    pub here: Machine,
    pub app: TestApp<DeskCore>,
}

impl Window {
    /// With the list of agents in front.
    pub fn at(w: World, here: Machine) -> Self {
        Self::at_with(w, here, DeskConfig::default())
    }

    pub fn at_with(mut w: World, here: Machine, config: DeskConfig) -> Self {
        let mut app = w.attach_with::<DeskCore>(here, config);
        let profile = ByteKey(here.profile());
        app.press_stale(Act::Accounts(AccountsAct::Switch(profile)));
        app.press_stale(DeskIntent::OpenPage(Page::Fleet));
        w.settle();
        Self { w, here, app }
    }

    pub fn go(&mut self, intent: impl Into<DeskIntent>) {
        self.app.press_stale(intent.into());
        self.w.settle();
    }

    pub fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    pub fn profile(&self) -> ByteKey {
        ByteKey(self.here.profile())
    }

    pub fn show(&mut self, screens: &Screens, name: &str) {
        screens.show(name, &mut self.w, &mut self.app);
    }

    fn fleet(&mut self, act: FleetAct) {
        let profile = self.profile();
        self.go(Act::Fleet(profile, act));
    }

    fn new_agent(&mut self, act: NewAgentAct) {
        let profile = self.profile();
        self.go(Act::NewAgent(profile, act));
    }

    /// The settled agents listed, in order.
    fn settled(&self) -> Vec<String> {
        let rows = self.app.screen().agents.iter();
        let settled = rows.filter(|row| row.section == SectionKind::Closed);
        settled.map(|row| row.row.card.name.clone()).collect()
    }

    /// The agent its provider gave this title.
    fn titled(&self, title: &str) -> AgentKey {
        let mut rows = self.app.screen().agents.iter();
        let row = rows.find(|row| row.row.card.name == title);
        row.expect("the agent is listed").row.card.agent.clone()
    }

    fn state(&self, agent: &AgentKey) -> RowState {
        let mut rows = self.app.screen().agents.iter();
        let row = rows.find(|row| row.row.card.agent == *agent);
        row.expect("the agent is listed").row.card.state.clone()
    }

    fn delete_warning(&self) -> Option<DeleteWarning> {
        let around = self.app.screen().pages.agents.as_ref();
        let question = around.and_then(|around| around.question.as_ref());
        match question {
            Some(AgentQuestion::Delete { warning, .. }) => warning.clone(),
            other => panic!("it asks before deleting: {other:?}"),
        }
    }
}

/// An agent nobody named in `folder` under the person's home, which its
/// provider titled as the list shows it.
pub(crate) fn titled(at: Machine, provider: &str, folder: &str, title: &str) -> AgentKey {
    let agent = at.start_agent(wire::CreateAgentRequest {
        folder: format!("~/{folder}"),
        provider: provider.to_owned(),
        ..Default::default()
    });
    at.agent_titles(&agent, title);
    agent
}

/// A shell command the agent runs, still running as the screen is made.
fn running(command: &str) -> Step {
    Step::Tool(Tool {
        name: Some("Bash".to_owned()),
        class: ToolClass::Consequential,
        input: Some(json!({ "command": command })),
        outcome: Default::default(),
        // Nobody ever writes it, so the command never ends.
        wait_for: Some(PathBuf::from("never")),
    })
}

/// The agent asks before it runs `command`.
fn asks_to_run(command: &str) -> Step {
    Step::Ask(Ask::Permission(Tool {
        name: Some("Bash".to_owned()),
        class: ToolClass::Consequential,
        input: Some(json!({ "command": command })),
        outcome: Default::default(),
        wait_for: None,
    }))
}

pub(crate) fn said(words: &str) -> Step {
    Step::Text {
        chunks: vec![words.to_owned()],
    }
}

/// The agent is asked for `task` and is at it, `command` running.
fn works(at: Machine, agent: &AgentKey, task: &str, command: &str) {
    at.say(agent, task);
    at.agent_does(agent, &[running(command)]);
}

/// The agent is asked for `task`, and says this once it is done.
pub(crate) fn finishes(at: Machine, agent: &AgentKey, task: &str, saying: &str) {
    at.say(agent, task);
    at.agent_does(agent, &[said(saying), Step::TurnEnd]);
}

/// Repositories at these folders under the person's home.
pub(crate) fn repositories(at: Machine, folders: &[&str]) {
    for folder in folders {
        at.write(&format!("{folder}/README.md"), "# Read me\n");
        at.repo(folder);
    }
}

/// The day's agents on a Mac with a build box and a studio paired with it,
/// the studio out of reach: one pinned, one that asks, finished ones, one
/// whose device is away, one that failed, those at work with a family among
/// them, `more` at work besides, and the settled.
fn busy(more: &[(&str, &str)]) -> Window {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    let build_box = w.machine("build-box");
    let studio = w.machine("studio");
    w.pair(mac, build_box);
    w.pair(mac, studio);
    let ours = [
        "src/amux",
        "src/website",
        "src/console",
        "src/amuxcloud",
        "src/skills",
    ];
    repositories(mac, &ours);
    repositories(build_box, &["src/amuxcloud", "src/console"]);
    repositories(studio, &["src/amux"]);
    let mut window = Window::at(w, mac);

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
        window.w.advance(MINUTE);
        window.fleet(FleetAct::Settle(agent));
    }

    let failed = titled(mac, "claude", "src/amux", "Bump the toolchain");
    mac.say(&failed, "Bump the toolchain to the newest stable.");
    mac.agent_does(
        &failed,
        &[said("rustup was not found."), Step::Exit { code: 1 }],
    );
    window.w.advance(MINUTE);

    let pinned = titled(mac, "claude", "src/amux", "Ship 0.9.0");
    let list = "Go through the release list for 0.9.0.";
    finishes(
        mac,
        &pinned,
        list,
        "Everything on the list is done but the App Store build.",
    );
    window.fleet(FleetAct::Pin(pinned));
    window.w.advance(MINUTE);

    let review = titled(
        build_box,
        "claude",
        "src/amuxcloud",
        "Review the store migration",
    );
    let safe = "The migration is safe; two nits inside.";
    finishes(build_box, &review, "Review the store migration.", safe);
    window.w.advance(HOUR);

    let away = titled(studio, "claude", "src/amux", "Profile the phone build");
    let trace = "xcrun xctrace record --template 'Time Profiler'";
    works(
        studio,
        &away,
        "Profile the phone build's first frame.",
        trace,
    );
    window.w.advance(MINUTE);

    let settings = titled(build_box, "claude", "src/console", "Tidy the settings page");
    works(
        build_box,
        &settings,
        "Tidy the settings page.",
        "cargo build -p amux-ui",
    );
    for helper in ["settings-copy", "settings-layout"] {
        let helper = build_box.starts(&settings, build_box, helper);
        works(
            build_box,
            &helper,
            "Take your part of the settings page.",
            "cargo check",
        );
    }
    window.w.advance(MINUTE);

    let first_frame = titled(mac, "codex", "src/amux", "Speed up the first frame");
    works(
        mac,
        &first_frame,
        "Find where the first frame's time goes.",
        "rg FontLoader",
    );
    window.w.advance(MINUTE);

    let explorer = titled(mac, "claude", "src/amux", "Tidy the file explorer");
    let done = "Both sizes are in and the tests pass.";
    finishes(mac, &explorer, "Tidy the file explorer.", done);
    window.w.advance(MINUTE);

    let notes = titled(mac, "claude", "src/website", "Write the release notes");
    let task = "Draft the release notes for 0.9.0 from the changelog.";
    works(mac, &notes, task, "git log --oneline v0.8.7..HEAD");
    for (title, folder) in more {
        window.w.advance(MINUTE);
        let agent = titled(mac, "claude", folder, title);
        works(mac, &agent, title, "cargo check");
    }
    window.w.advance(MINUTE);

    let flaky = titled(mac, "claude", "src/amux", "Fix the flaky relay test");
    mac.say(&flaky, "The relay test fails one run in ten. Find out why.");
    let race = said("It looks like a race on reconnect.");
    mac.agent_does(&flaky, &[race, asks_to_run("cargo test -p relay")]);
    window.w.settle();

    window.w.cut(mac, studio);
    window.w.advance(MINUTE);
    assert_eq!(window.state(&flaky), RowState::NeedsYou);
    assert_eq!(window.state(&away), RowState::HostOffline);
    assert!(matches!(window.state(&failed), RowState::Exited(_)));
    window
}

pub const SCENES: &[Scene] = &[
    no_agents,
    a_busy_day,
    unsent,
    at_work,
    finish_setup,
    deleting,
    new_agent,
    new_agent_attachments,
];

fn a_busy_day(screens: &Screens) {
    let mut window = busy(&[]);
    window.show(screens, "fleet.busy");
    window.go(DeskIntent::Sidebar(SidebarAct::Settled(true)));
    assert!(window.app.screen().frame.sidebar.settled);
    let settled = [
        "Measure cold start",
        "Draft the launch post",
        "Rename the crates",
    ];
    assert_eq!(window.settled(), settled);
    window.show(screens, "fleet.settled");
}

/// Messages begun to three agents and left there for a fourth's chat. The
/// one that failed says so rather than that something waits for it.
fn unsent(screens: &Screens) {
    let mut window = busy(&[]);
    let begun = [
        ("Ship 0.9.0", "Hold the App Store build until"),
        ("Tidy the file explorer", "Now do the same for"),
        ("Bump the toolchain", "Try it with"),
    ];
    for (title, words) in begun {
        let agent = window.titled(title);
        let chat = window.here.chat(&agent);
        window.go(DeskIntent::OpenChat(chat.clone()));
        window.app.type_into(&FieldId::Message(chat), words);
        window.w.advance(2_000);
    }
    let read = window.titled("Review the store migration");
    window.go(DeskIntent::OpenChat(window.here.chat(&read)));
    let rows = window.app.screen().agents.iter();
    let drafts = rows.filter(|row| row.row.card.draft).count();
    assert_eq!(drafts, begun.len());
    window.show(screens, "fleet.unsent");
}

/// A Mac paired with a build box, neither running anything.
fn no_agents(screens: &Screens) {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    let build_box = w.machine("build-box");
    w.pair(mac, build_box);
    let mut window = Window::at(w, mac);
    let list = window.app.screen().pages.fleet.as_ref();
    let list = list.expect("the list is on screen");
    assert_eq!(list.nothing, Some(NoAgents::None { paired: true }));
    window.show(screens, "fleet.no-agents");
}

/// Nearly everyone at work, more of them than the section's share of the
/// sidebar holds.
fn at_work(screens: &Screens) {
    let more = [
        ("Add a usage export", "src/amuxcloud"),
        ("Check the Windows build", "src/amux"),
        ("Trim the relay's logs", "src/amux"),
        ("Audit the paywall copy", "src/console"),
        ("Rewrite the install page", "src/website"),
        ("Sweep the stale fixtures", "src/amux"),
        ("Name the pairing errors", "src/amux"),
        ("Pin the nightly toolchain", "src/skills"),
    ];
    let mut window = busy(&more);
    let list = window.app.screen().pages.fleet.as_ref();
    let sections = &list.expect("the list is on screen").sections;
    let working = sections
        .iter()
        .find(|section| section.kind == SectionKind::Working);
    assert!(working.expect("some are at work").count >= 11);
    window.show(screens, "fleet.working");
}

/// The list after setting up was gone through putting every step off, with
/// an agent that asks and one at work.
fn finish_setup(screens: &Screens) {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    mac.first_run();
    repositories(mac, &["src/amux", "src/website"]);
    let app = w.attach::<DeskCore>(mac);
    w.settle();
    let mut window = Window { w, here: mac, app };
    let step = |window: &Window| {
        let setup = window.app.screen().pages.setup.as_ref();
        setup.and_then(|setup| setup.step.clone())
    };
    // Each step is put off, or gone on from where it cannot be.
    while let Some(step) = step(&window) {
        let past = match step.later {
            Offer::Ready(_) => step.later,
            _ => step.next,
        };
        window.press(&past);
    }

    let flaky = titled(mac, "claude", "src/amux", "Fix the flaky relay test");
    mac.say(&flaky, "The relay test fails one run in ten. Find out why.");
    mac.agent_does(&flaky, &[asks_to_run("cargo test -p relay")]);
    window.w.advance(MINUTE);
    let notes = titled(mac, "claude", "src/website", "Write the release notes");
    let task = "Draft the release notes for 0.9.0 from the changelog.";
    works(mac, &notes, task, "git log --oneline v0.8.7..HEAD");
    window.go(DeskIntent::OpenPage(Page::Fleet));
    let setup = window.app.screen().pages.setup.as_ref();
    let finish = setup.and_then(|setup| setup.home.finish.as_ref());
    assert_eq!(finish.expect("it offers to finish").steps.len(), 3);
    window.show(screens, "fleet.finish-setup");
}

/// The code an agent was fixing, as its repository has it.
const SCROLL: &str = "\
pub struct Scroll {
    pub offset: f64,
    pub height: f64,
    pub content: f64,
}

impl Scroll {
    pub fn at_end(&self) -> bool {
        self.offset + self.height >= self.content
    }

    pub fn jump_to_end(&mut self) {
        self.offset = self.content - self.height;
    }

    pub fn grew(&mut self, by: f64) {
        self.content += by;
        self.jump_to_end();
    }
}
";

const GREW: &str = "    pub fn grew(&mut self, by: f64) {
        self.content += by;
        self.jump_to_end();
    }
";

const GREW_FIXED: &str = "    /// A row grew by `by`: the reader stays where they are unless they
    /// were at the end, and then they follow it.
    pub fn grew(&mut self, by: f64, above: bool) {
        let followed = self.at_end();
        self.content += by;
        if followed {
            self.jump_to_end();
        } else if above {
            self.offset += by;
        }
    }
";

const ANCHOR: &str = "pub struct Anchor {
    pub row: u64,
    pub offset: f64,
}
";

const FOLLOW: &str = "pub fn following(at_end: bool) -> bool {
    at_end
}
";

const TEST: &str = "#[test]
fn a_row_growing_above_moves_nothing() {}
";

/// Settled agents listed on a Mac whose agents run in workspaces of their
/// own, `fix-scroll` among them in a workspace of the amux repository.
fn settled_in_a_workspace() -> (Window, AgentKey, String) {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    mac.write("src/amux/src/scroll.rs", SCROLL);
    mac.write("src/amux/.gitignore", ".env\n");
    repositories(mac, &["src/amux", "src/website"]);
    mac.write("src/amux/.env", "PORT=3000\n");
    let mut window = Window::at(w, mac);
    let others = [
        (
            "src/website",
            "Draft the launch post",
            "The draft is in notes/launch.md.",
        ),
        (
            "src/amux",
            "Rename the crates",
            "Renamed all twelve; the build is green.",
        ),
    ];
    for (folder, title, saying) in others {
        let agent = titled(mac, "claude", folder, title);
        finishes(mac, &agent, title, saying);
        window.w.advance(MINUTE);
        window.fleet(FleetAct::Settle(agent));
    }
    let agent = mac.start_agent(wire::CreateAgentRequest {
        name: Some("fix-scroll".to_owned()),
        folder: "~/src/amux".to_owned(),
        provider: "claude".to_owned(),
        new_worktree: Some(wire::NewWorktree::default()),
        ..Default::default()
    });
    let done = "The feed no longer jumps when a row grows above it.";
    finishes(mac, &agent, "Fix the scroll jump in the feed.", done);
    window.w.advance(MINUTE);
    window.fleet(FleetAct::Settle(agent.clone()));
    window.go(DeskIntent::Sidebar(SidebarAct::Settled(true)));
    let folder = mac.row_of(&agent).folder;
    (window, agent, folder)
}

/// Asking before an agent is deleted: its workspace with changes and
/// commits of its own, clean, and while its device looks.
fn deleting(screens: &Screens) {
    let (mut window, agent, folder) = settled_in_a_workspace();
    let mac = window.here;
    let put = |path: &str, text: &str| {
        let file = PathBuf::from(&folder).join(path);
        std::fs::create_dir_all(file.parent().expect("a file is in a folder")).expect("made");
        std::fs::write(file, text).expect("written");
    };
    let commits = [
        (
            "src/anchor.rs",
            ANCHOR,
            "Keep the row under the reader in place",
        ),
        (
            "src/follow.rs",
            FOLLOW,
            "Follow the newest row only from the end",
        ),
        (
            "tests/scroll.rs",
            TEST,
            "Test a row growing above the reader",
        ),
    ];
    for (path, text, message) in commits {
        put(path, text);
        mac.git(&folder, &["add", "--all"]);
        mac.git(
            &folder,
            &["commit", "--quiet", &format!("--message={message}")],
        );
    }
    // Uncommitted: the fix itself, and its notes.
    put("src/scroll.rs", &SCROLL.replace(GREW, GREW_FIXED));
    put(
        "SCROLL.md",
        "# Scroll\n\nA row that grows above the reader moves the reader with it.\n",
    );
    mac.git(&folder, &["add", "SCROLL.md"]);
    put(".env", "PORT=3001\n");
    window.fleet(FleetAct::Delete(agent));
    let Some(DeleteWarning::Goes(goes)) = window.delete_warning() else {
        panic!("it says what goes: {:?}", window.delete_warning());
    };
    assert!(goes.uncommitted.is_some() && goes.branch_commits == Some(3));
    window.show(screens, "fleet.delete-changes");

    let (mut window, agent, _) = settled_in_a_workspace();
    window.fleet(FleetAct::Delete(agent));
    let Some(DeleteWarning::Goes(goes)) = window.delete_warning() else {
        panic!("it says what goes: {:?}", window.delete_warning());
    };
    assert!(goes.uncommitted.is_none() && goes.branch_commits == Some(0));
    window.show(screens, "fleet.delete-clean");

    let (mut window, agent, _) = settled_in_a_workspace();
    let _looking = window
        .w
        .hold_request(&window.app, Kind::PreviewDelete, &agent);
    window.fleet(FleetAct::Delete(agent));
    assert_eq!(window.delete_warning(), Some(DeleteWarning::Checking));
    window.show(screens, "fleet.delete-checking");
}

/// The New Agent page on the Mac, a build box beside it and a studio out
/// of reach, each with folders agents worked in; and an agent of the Mac's
/// whose chat has been read, which it returns.
fn starting() -> (Window, AgentKey) {
    let mut w = World::new(1);
    let mac = w.machine(MAC);
    let build_box = w.machine("build-box");
    let studio = w.machine("studio");
    w.pair(mac, build_box);
    w.pair(mac, studio);
    repositories(
        mac,
        &["src/amux", "src/website", "src/skills", "src/dotfiles"],
    );
    repositories(build_box, &["srv/amux", "srv/amuxcloud"]);
    repositories(studio, &["src/amux", "src/film"]);
    let mut window = Window::at(w, mac);
    let home = mac.home();
    let kept = ["src/amux", "src/website", "src/skills"];
    let kept = kept.map(|folder| home.join(folder).to_string_lossy().into_owned());
    window.go(Act::Settings(SettingsAct::AddFolders(kept.to_vec())));
    for (at, folder) in [
        (mac, "src/amux-a2a"),
        (mac, "Desktop/notes"),
        (build_box, "data/models"),
    ] {
        at.write(&format!("{folder}/notes.md"), "# Notes\n");
        at.used_outside(folder);
    }
    window.w.advance(HOUR);
    let fix = titled(build_box, "claude", "srv/amux", "Retry the relay handshake");
    finishes(
        build_box,
        &fix,
        "Retry the relay handshake.",
        "It retries three times now.",
    );
    window.w.advance(HOUR);
    let flaky = titled(mac, "claude", "src/amux", "Fix the flaky relay test");
    let found = "It was a race on reconnect: the second hello could beat the first.";
    finishes(
        mac,
        &flaky,
        "The relay test fails one run in ten. Find out why.",
        found,
    );
    window.w.cut(mac, studio);
    window.w.advance(MINUTE);
    window.go(DeskIntent::OpenPage(Page::NewAgent));
    let page = window
        .app
        .screen()
        .pages
        .new_agent
        .as_ref()
        .expect("the page is open");
    let device = page.devices.iter().find(|device| device.name == MAC);
    let pick = device.expect("the Mac is listed").pick.clone();
    window.press(&pick);
    let page = window
        .app
        .screen()
        .pages
        .new_agent
        .as_ref()
        .expect("the page is open");
    let claude = page.agents.iter().find(|agent| agent.name == "Claude");
    let pick = claude.expect("Claude is offered").pick.clone();
    window.press(&pick);
    (window, flaky)
}

/// Starting a Claude agent, its folder chosen from every device's and
/// typed, and its message waiting while another chat is open.
fn new_agent(screens: &Screens) {
    let (mut window, flaky) = starting();
    let profile = window.profile();
    let words = "The relay drops the first frame after a reconnect. Find out why.";
    window
        .app
        .type_into(&FieldId::NewAgent(profile.clone()), words);
    window
        .app
        .type_into(&FieldId::NewAgentName(profile.clone()), "first-frame");
    window.w.settle();
    let page = window
        .app
        .screen()
        .pages
        .new_agent
        .as_ref()
        .expect("the page is open");
    let chosen = page.agents.iter().find(|agent| agent.chosen);
    let chosen = chosen.expect("an agent is chosen");
    assert!(chosen.name == "Claude" && chosen.settings.is_some());
    assert_eq!(
        page.folder.as_ref().map(|folder| folder.name.as_str()),
        Some("amux")
    );
    let anywhere = page.choose_folder_anywhere.clone();
    window.show(screens, "new-agent.claude");
    window.show(screens, "new-agent.picker");

    window.press(&anywhere);
    let page = window
        .app
        .screen()
        .pages
        .new_agent
        .as_ref()
        .expect("the page is open");
    assert!(page.folders.is_some(), "the chooser is open");
    let here = page.choose_folder.clone();
    window.show(screens, "new-agent.browsing");

    window.press(&here);
    let typed = FieldId::NewAgentFolder(profile);
    window.app.write_over(&typed, "~/src/");
    window.w.settle();
    let page = window
        .app
        .screen()
        .pages
        .new_agent
        .as_ref()
        .expect("the page is open");
    let folders = page.folders.as_ref().expect("the chooser is open");
    assert!(folders.groups.iter().any(|group| !group.rows.is_empty()));
    window.show(screens, "new-agent.path");

    let chat = window.here.chat(&flaky);
    window.go(DeskIntent::OpenChat(chat.clone()));
    let frame = &window.app.screen().frame;
    assert_eq!(frame.chat, Some(chat));
    assert!(
        frame
            .waiting
            .as_deref()
            .is_some_and(|waiting| waiting.starts_with("The relay"))
    );
    window.show(screens, "new-agent.draft");
}

/// A first message with two pictures and a long paste among its words.
fn new_agent_attachments(screens: &Screens) {
    let (mut window, _) = starting();
    let field = FieldId::NewAgent(window.profile());
    let log: String = (1..=60)
        .map(|n| {
            let ms = 40 + n % 7;
            format!("09:14:{n:02} relay: hello {n} from build-box answered in {ms} ms\n")
        })
        .collect();
    let picture = |window: &mut Window, source: u64, name: &str| {
        let file = Picked {
            source,
            name: name.to_owned(),
            mime: "image/png".to_owned(),
            size: PICTURE.len() as u64,
        };
        let files = vec![file];
        window.new_agent(NewAgentAct::Write(MessageAct::Attach {
            files,
            at: None,
            over: 0,
        }));
        let read = Ok(FileBytes::of(PICTURE.to_vec()));
        window.app.step(Input::FileRead { source, read });
        window.w.settle();
    };
    window.app.type_into(&field, "Make ");
    picture(&mut window, 1, "before.png");
    window.app.type_into(&field, " match the spacing in ");
    picture(&mut window, 2, "after.png");
    window
        .app
        .type_into(&field, ", and check the names against ");
    window.new_agent(NewAgentAct::Write(MessageAct::AttachText {
        text: log,
        at: None,
        over: 0,
    }));
    window.app.type_into(&field, " before you commit.");
    window.w.settle();
    let page = window
        .app
        .screen()
        .pages
        .new_agent
        .as_ref()
        .expect("the page is open");
    assert_eq!(page.chips.len(), 3);
    window.show(screens, "new-agent.attachments");
}
