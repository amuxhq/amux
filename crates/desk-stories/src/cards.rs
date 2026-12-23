//! The card beside a chat: where its agent works, and what it has under
//! way, in each state that changes how it is drawn.

use app_core::card::{CardAct, CardView, Section, SectionLine, Urgent};
use app_core::{Act, ChildStanding};
use app_desk::DeskIntent;
use app_world::{Machine, Step, World};
use ui_state::AgentKey;
use wire::{
    AgentCapabilities, AgentSettings, BackgroundJob, BackgroundJobs, BackgroundKind, Catalogue,
    ClaudeSnapshot, OfferedMode, OfferedModel, OfferedPermission, Snapshot, TaskList,
    TaskListEntry, TaskListStatus, ToolServer, ToolServerStatus,
};

use crate::desk::{Desk, Screens};

pub fn write(screens: &Screens) {
    full(screens);
    trouble(screens);
    same_command(screens);
    subagent(screens);
    plain(screens);
    elsewhere(screens);
}

/// Every section in it, then folded. The four window sizes draw the same
/// card, which only the window's width changes.
fn full(screens: &Screens) {
    let mut desk = building("grand-falcon", true);
    desk.say(
        "Can the card list the subagents too, and the commands the agent leaves running? \
         Maybe make each part collapsible.",
    );
    desk.agent_does(&[text(
        "Yes. Both already exist in data every app shares, along with the agent's task list, \
         and each background job can be stopped on its own.\n\nThe phone's overview shows both; \
         the Mac shows neither yet, so the card becomes the Mac's overview.",
    )]);
    let (studio, agent) = (desk.studio, desk.agent.clone());
    let tidy = studio.starts_inside(&agent, "tidy-wren");
    studio.asks_inside(&agent, "tidy-wren", "leave");
    let heron = studio.starts(&agent, studio, "quiet-heron");
    studio.say(&heron, "Read how the store keeps review drafts.");
    studio.starts_inside(&agent, "Explore the store code");
    let mut stands = Stands::new();
    stands.tasks = todo(2, CARD_TASKS, "Writing the card view");
    stands.jobs = vec![
        job("a", "just test //crates/ui-view:", 4, BackgroundKind::Shell),
        job("b", "Watching CI on #812", 12, BackgroundKind::Monitor),
    ];
    stands.say(studio, &agent);
    desk.w.settle();

    let card = card_of(&desk);
    let sections: Vec<Section> = card.sections.iter().map(|line| line.section).collect();
    assert_eq!(
        sections,
        [Section::Tasks, Section::Background, Section::Subagents]
    );
    assert_eq!(card.subagents.len(), 3, "{:?}", card.subagents);
    assert_eq!(card.subagents[0].card.agent, tidy, "the one waiting first");
    assert_eq!(card.works_in.branch.as_deref(), Some("grand-falcon"));
    for name in [
        "card.wide",
        "card.laptop",
        "card.first-size",
        "card.no-room",
    ] {
        desk.write(screens, name);
    }

    fold(&mut desk, Section::Tasks);
    fold(&mut desk, Section::Subagents);
    let subagents = section(&card_of(&desk), Section::Subagents);
    assert!(subagents.folded && subagents.urgent == Some(Urgent::Waiting));
    desk.write(screens, "card.folded");

    // The tool servers are listed with what runs in the background, so a
    // failed one marks that heading.
    stands.servers = vec![server(
        "linear-server",
        ToolServerStatus::Failed,
        "connection refused",
    )];
    stands.say(studio, &agent);
    desk.w.settle();
    fold(&mut desk, Section::Background);
    let card = card_of(&desk);
    assert!(card.sections.iter().all(|line| line.folded));
    let background = section(&card, Section::Background);
    assert_eq!(background.urgent, Some(Urgent::Server));
    desk.write(screens, "card.folded-all");
}

/// Each section with something wrong or finished in it.
fn trouble(screens: &Screens) {
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    let build_box = w.machine("build-box");
    w.pair(studio, build_box);
    repository(studio, "grand-falcon", false);
    let mut desk = open_in_amux(w, studio, studio, "grand-falcon");
    desk.say("Move the review drafts onto the host, so every client sees the same comments.");
    let agent = desk.agent.clone();

    let failed = studio.starts(&agent, studio, "payment-tests");
    studio.say(&failed, "Run the payment tests against the new store.");
    let failing = [text("The build failed."), Step::Exit { code: 1 }];
    studio.agent_does(&failed, &failing);
    let away = studio.starts(&agent, build_box, "check-windows");
    build_box.say(&away, "Check the Windows build still links.");
    let heron = studio.starts(&agent, studio, "quiet-heron");
    studio.say(&heron, "Read how the store keeps review drafts.");
    // Finished, so it has left the list.
    let over = studio.starts(&agent, studio, "read-pairing-spec");
    studio.say(&over, "Read the pairing spec.");
    let done = [text("Read it."), Step::TurnEnd, Step::Exit { code: 0 }];
    studio.agent_does(&over, &done);

    let mut stands = Stands::new();
    stands.tasks = todo(
        1,
        &[
            "Read the store schema",
            "Move the review drafts onto the host",
            "Re-record the goldens",
        ],
        "Moving the review drafts onto the host so every client sees the same comments",
    );
    let stopping = BackgroundJob {
        stopping: true,
        ..job("a", "just test //crates/ui-view:", 4, BackgroundKind::Shell)
    };
    let build = job("b", "cargo build --release", 1, BackgroundKind::Shell);
    stands.jobs = vec![stopping, build];
    stands.servers = vec![
        server("claude.ai Google Drive", ToolServerStatus::NeedsAuth, ""),
        server(
            "linear-server",
            ToolServerStatus::Failed,
            "connection refused",
        ),
    ];
    stands.say(studio, &agent);
    desk.w.settle();
    desk.w.cut(studio, build_box);
    desk.w.advance(60_000);

    let card = card_of(&desk);
    let standing: Vec<_> = card.subagents.iter().map(|line| line.standing).collect();
    assert!(
        standing.contains(&Some(ChildStanding::Failed)),
        "{standing:?}"
    );
    assert!(
        standing.contains(&Some(ChildStanding::Away)),
        "{standing:?}"
    );
    let lines = card.subagents.iter().chain(&card.over);
    assert!(lines.clone().all(|line| line.card.agent != over));
    assert_eq!(lines.count(), 3);
    assert!(card.jobs[0].stopping);
    assert!(!card.servers[0].needs_auth, "the failed server first");
    desk.write(screens, "card.trouble");
}

/// A command the agent leaves running in the background.
fn same_command(screens: &Screens) {
    let mut desk = building("grand-falcon", true);
    desk.say("Keep the ui-view tests running while you change the card.");
    let (studio, agent) = (desk.studio, desk.agent.clone());
    let heron = studio.starts(&agent, studio, "quiet-heron");
    studio.say(&heron, "Read how the store keeps review drafts.");
    let mut stands = Stands::new();
    let test = job("a", "just test //crates/ui-view:", 4, BackgroundKind::Shell);
    stands.jobs = vec![test];
    stands.say(studio, &agent);
    desk.w.settle();
    assert_eq!(card_of(&desk).jobs[0].words, "just test //crates/ui-view:");
    desk.write(screens, "card.same-command");
}

/// A subagent's own card: made on a branch of its parent's, every task
/// done, and a subagent of its own.
fn subagent(screens: &Screens) {
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    // An agent starts its subagents in the person's home, so the home is
    // the repository here, with the subagent's branch made from its
    // parent's. What else is kept there is no part of it.
    studio.write(".gitignore", ".*\n!.gitignore\n");
    write_source(studio, "");
    studio.repo("");
    studio.git("", &["branch", "--move", "main", "grand-falcon"]);
    studio.git("", &["config", "init.defaultBranch", "grand-falcon"]);
    studio.git("", &["checkout", "--quiet", "-b", "quiet-heron"]);
    let view = CARD_VIEW.replace(
        "    pub open: bool,\n",
        "    pub open: bool,\n    /// The agent that started this one.\n    \
         pub parent: Option<RelatedAgent>,\n",
    );
    studio.write("crates/app-core/src/card/view.rs", &view);
    let parent = studio.agent("paper-cuts");
    studio.say(&parent, "Fix the paper cuts in the apps.");
    let heron = studio.starts(&parent, studio, "quiet-heron");
    let mut desk = Desk::with(w, studio, studio, heron.clone());
    desk.go(DeskIntent::OpenChat(desk.chat.clone()));
    desk.say("Show the agent that started this one at the top of its card.");
    let tidy = studio.starts(&heron, studio, "tidy-wren");
    studio.say(&tidy, "Check the card reads well in Dark Mode.");
    let mut stands = Stands::new();
    stands.tasks = todo(CARD_TASKS.len(), CARD_TASKS, "");
    stands.say(studio, &heron);
    desk.w.settle();

    let card = card_of(&desk);
    assert_eq!(card.works_in.base.as_deref(), Some("grand-falcon"));
    let parent_line = card.parent.as_ref().expect("it was started by another");
    assert_eq!(parent_line.card.agent, parent);
    assert_eq!(card.subagents[0].card.agent, tidy);
    let tasks = card.tasks.as_ref().expect("it has tasks");
    assert_eq!(tasks.done, tasks.total);
    desk.write(screens, "card.subagent");
}

/// Agents with nothing under way, where only where they work differs.
fn plain(screens: &Screens) {
    let mut desk = building("swift-otter", false);
    let card = card_of(&desk);
    assert!(card.sections.is_empty());
    assert_eq!(card.works_in.base.as_deref(), Some("main"));
    desk.write(screens, "card.empty");

    let mut w = World::new(1);
    let studio = w.machine("Studio");
    repository(studio, "main", false);
    let mut desk = open_in_amux(w, studio, studio, "tidy-docs");
    let card = card_of(&desk);
    assert_eq!(card.works_in.branch.as_deref(), Some("main"));
    assert_eq!(card.works_in.base, None, "it is the base itself");
    desk.write(screens, "card.base-branch");

    let mut w = World::new(1);
    let studio = w.machine("Studio");
    studio.write(
        "scratch/notes.md",
        "# Ideas\n\n- A card beside every chat\n",
    );
    let mut desk = outside_git(w, studio, studio, "~/scratch");
    let card = card_of(&desk);
    assert!(!card.works_in.repository && card.works_in.here);
    desk.write(screens, "card.outside-git");
}

/// Agents on another device, which this one has no editor for.
fn elsewhere(screens: &Screens) {
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    let laptop = w.machine("Ada's MacBook Pro");
    w.pair(studio, laptop);
    repository(studio, "grand-falcon", true);
    let mut desk = open_in_amux(w, studio, laptop, "grand-falcon");
    let card = card_of(&desk);
    assert!(!card.works_in.here && card.works_in.repository);
    desk.write(screens, "card.elsewhere");

    let mut w = World::new(1);
    let studio = w.machine("Studio");
    let laptop = w.machine("Ada's MacBook Pro");
    w.pair(studio, laptop);
    studio.write("notes/today.md", "# Today\n\n- Pairing over the relay\n");
    let mut desk = outside_git(w, studio, laptop, "~/notes");
    let card = card_of(&desk);
    assert!(!card.works_in.here && !card.works_in.repository);
    assert!(card.sections.is_empty());
    desk.write(screens, "card.elsewhere-outside-git");

    let agent = desk.agent.clone();
    desk.say("Sort today's notes by project.");
    let tidy = studio.starts(&agent, studio, "tidy-wren");
    studio.say(&tidy, "Find the notes about pairing.");
    desk.w.settle();
    assert_eq!(section(&card_of(&desk), Section::Subagents).count, 1);
    desk.write(screens, "card.elsewhere-section");
}

const CARD_TASKS: &[&str] = &[
    "Read the Mac chat surface",
    "Find what the overview already carries",
    "Write the card view",
    "Fold sections and remember the fold",
    "Move the counts out of the title bar",
];

/// In a world of its own, the agent called `name` at work on the card in
/// `~/amux`, on a branch named after it, with its chat open on the same
/// device.
fn building(name: &str, changed: bool) -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    repository(studio, name, changed);
    open_in_amux(w, studio, studio, name)
}

/// The card's code in `~/amux`, on `branch`, with the agent's work on it
/// not committed yet where it has `changed` it.
fn repository(studio: Machine, branch: &str, changed: bool) {
    write_source(studio, "amux/");
    studio.repo("amux");
    if branch != "main" {
        studio.git("amux", &["checkout", "--quiet", "-b", branch]);
    }
    if changed {
        write_changes(studio, "amux/");
    }
}

/// An agent called `name` in `~/amux`, which runs on what the card offers
/// to set, with its chat open on `here`.
fn open_in_amux(w: World, studio: Machine, here: Machine, name: &str) -> Desk {
    let agent = studio.agent_in(name, "~/amux");
    studio.agent_offers(&agent, &offers());
    Stands::new().say(studio, &agent);
    let mut desk = Desk::with(w, studio, here, agent);
    desk.go(DeskIntent::OpenChat(desk.chat.clone()));
    desk
}

/// An agent in `folder`, which is in no repository, with its chat open
/// on `here`.
fn outside_git(w: World, studio: Machine, here: Machine, folder: &str) -> Desk {
    let agent = studio.agent_in("sort-notes", folder);
    let mut desk = Desk::with(w, studio, here, agent);
    desk.go(DeskIntent::OpenChat(desk.chat.clone()));
    desk
}

/// The card's code as it is on main, under `at`.
fn write_source(studio: Machine, at: &str) {
    studio.write(&format!("{at}crates/app-core/src/card/view.rs"), CARD_VIEW);
    studio.write(
        &format!("{at}apps/apple/Mac/Sources/ChatCard.swift"),
        CHAT_CARD,
    );
    studio.write(&format!("{at}docs/guide/chat.md"), GUIDE);
}

/// The agent's work on it, not committed yet.
fn write_changes(studio: Machine, at: &str) {
    let view = CARD_VIEW.replace(
        "    pub open: bool,\n",
        "    pub open: bool,\n    pub tasks: Option<TasksView>,\n    pub jobs: Vec<JobLine>,\n    \
         pub subagents: Vec<RelatedAgent>,\n    pub sections: Vec<SectionLine>,\n",
    );
    studio.write(&format!("{at}crates/app-core/src/card/view.rs"), &view);
    let swift = CHAT_CARD.replace(
        "            WorksInRow(card.worksIn)\n",
        "            WorksInRow(card.worksIn)\n            ForEach(card.sections) { section in\n                \
         SectionView(section, folded: folded.contains(section.section))\n            }\n",
    );
    studio.write(
        &format!("{at}apps/apple/Mac/Sources/ChatCard.swift"),
        &swift,
    );
    let sections = format!("{at}apps/apple/Mac/Sources/CardSections.swift");
    studio.write(&sections, CARD_SECTIONS);
    let guide = format!(
        "{GUIDE}\n## What goes on around a chat\n\nBeside the chat, the card lists the agent's \
         tasks, what it runs in the background and the subagents it started. Fold a part \
         you do not need; it stays folded.\n"
    );
    studio.write(&format!("{at}docs/guide/chat.md"), &guide);
}

const CARD_VIEW: &str = "\
use app_core::{FleetCard, TasksView};

/// What stands beside a chat.
#[derive(Clone, Debug, PartialEq)]
pub struct CardView {
    /// Whether it is open, where it is opened.
    pub open: bool,
    pub works_in: WorksIn,
}

/// Where the agent works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorksIn {
    pub folder: String,
    pub branch: Option<String>,
}
";

const CHAT_CARD: &str = "\
import SwiftUI

/// What goes on around the chat, beside it.
struct ChatCard: View {
    let card: CardView

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            WorksInRow(card.worksIn)
        }
        .padding(16)
    }
}
";

const CARD_SECTIONS: &str = "\
import SwiftUI

/// A part of the card under a heading, folded as the person left it.
struct SectionView: View {
    let section: SectionLine
    let folded: Bool

    init(_ section: SectionLine, folded: Bool) {
        self.section = section
        self.folded = folded
    }

    var body: some View {
        DisclosureGroup(isExpanded: .constant(!folded)) {
            EmptyView()
        } label: {
            Text(section.title)
        }
    }
}
";

const GUIDE: &str = "\
# Chatting with an agent

Write to an agent in the box at the bottom of its chat. Its answers come in as it works.
";

fn card_of(desk: &Desk) -> CardView {
    let pane = &desk.app.screen().chats[&desk.chat];
    pane.card.clone().expect("the chat has a card")
}

fn section(card: &CardView, section: Section) -> SectionLine {
    let mut lines = card.sections.iter();
    let line = lines.find(|line| line.section == section);
    line.expect("the section has something in it").clone()
}

fn fold(desk: &mut Desk, section: Section) {
    desk.go(Act::Card(desk.chat.clone(), CardAct::Fold(section)));
}

fn text(words: &str) -> Step {
    Step::Text {
        chunks: vec![words.to_owned()],
    }
}

/// What an agent says of itself: what it runs on, its tasks, what it runs
/// in the background, which it can stop, and the tool servers it is
/// without. It says all of it each time.
struct Stands {
    tasks: Vec<TaskListEntry>,
    jobs: Vec<BackgroundJob>,
    servers: Vec<ToolServer>,
}

impl Stands {
    fn new() -> Self {
        Self {
            tasks: Vec::new(),
            jobs: Vec::new(),
            servers: Vec::new(),
        }
    }

    fn say(&self, studio: Machine, agent: &AgentKey) {
        let said = ClaudeSnapshot {
            tasks: (!self.tasks.is_empty()).then(|| TaskList {
                known: true,
                entries: self.tasks.clone(),
            }),
            ..Default::default()
        };
        let mut stands = Snapshot {
            body: prost::Message::encode_to_vec(&said),
            jobs: Some(BackgroundJobs {
                known: true,
                jobs: self.jobs.clone(),
            }),
            tool_servers: self.servers.clone(),
            capabilities: Some(Box::new(AgentCapabilities {
                stops_job: true,
                ..Default::default()
            })),
            ..Default::default()
        };
        stands.status_mut().settings = Some(AgentSettings {
            model: Some("opus".to_owned()),
            effort: Some("high".to_owned()),
            permission: Some("default".to_owned()),
            mode: Some("default".to_owned()),
        });
        studio.agent_stands(agent, &stands);
    }
}

/// `done` of `subjects` done, and the next under way as `doing` says,
/// unless it says nothing.
fn todo(done: usize, subjects: &[&str], doing: &str) -> Vec<TaskListEntry> {
    let entry = |(at, subject): (usize, &&str)| {
        let status = match at {
            at if at < done => TaskListStatus::Completed,
            at if at == done && !doing.is_empty() => TaskListStatus::InProgress,
            _ => TaskListStatus::Pending,
        };
        TaskListEntry {
            id: (at + 1).to_string(),
            subject: (*subject).to_owned(),
            status: status as i32,
            active_form: match status {
                TaskListStatus::InProgress => doing.to_owned(),
                _ => String::new(),
            },
        }
    };
    subjects.iter().enumerate().map(entry).collect()
}

/// A job started `minutes` before the world's clock began.
fn job(key: &str, command: &str, minutes: i64, kind: BackgroundKind) -> BackgroundJob {
    BackgroundJob {
        key: key.to_owned(),
        command: command.to_owned(),
        kind: kind as i32,
        started_at_ms: app_test::START - minutes * 60_000 - 5_000,
        ..Default::default()
    }
}

fn server(name: &str, status: ToolServerStatus, error: &str) -> ToolServer {
    ToolServer {
        name: name.to_owned(),
        status: status as i32,
        error: error.to_owned(),
    }
}

/// What Claude offers to be set to.
fn offers() -> Catalogue {
    let model = |value: &str, name: &str| OfferedModel {
        value: value.to_owned(),
        display_name: name.to_owned(),
        efforts: ["low", "medium", "high"].map(str::to_owned).to_vec(),
        ..Default::default()
    };
    let permission = |value: &str, name: &str, never_asks: bool| OfferedPermission {
        value: value.to_owned(),
        display_name: name.to_owned(),
        normal: value == "default",
        never_asks,
        ..Default::default()
    };
    let mode = |value: &str, name: &str, plans: bool| OfferedMode {
        value: value.to_owned(),
        display_name: name.to_owned(),
        normal: !plans,
        plans,
        holds_permission: plans,
        ..Default::default()
    };
    Catalogue {
        models: vec![model("opus", "Opus"), model("sonnet", "Sonnet")],
        permissions: vec![
            permission("default", "Ask before edits", false),
            permission("acceptEdits", "Edit automatically", false),
            permission("bypassPermissions", "Never ask", true),
        ],
        modes: vec![
            mode("default", "Default", false),
            mode("plan", "Plan", true),
        ],
        ..Default::default()
    }
}
