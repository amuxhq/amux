//! Chat screens on the phone: loading, not opened, working, conversation,
//! asking, subagents, subagent, plan, queued, away, exited, signed out,
//! overviews, settings, delete, rename, large text, question large text,
//! plus files/terminal/browser extras.

use app_core::card::{AgentSetting, CardAct};
use app_core::feed::FeedAct;
use app_core::files::{FilesAct, FilesOf};
use app_core::fleet::{AgentQuestion, FleetAct};
use app_core::kit::{Input, Kind, ProxySaid};
use app_core::terminals::TerminalsAct;
use app_core::{Act, ActivityNotice, ChatPane, ChatProblem, FieldId, Offer, RowKind, Tool};
use app_phone::{PhoneConfig, PhoneIntent, PhonePage};
use app_world::{Step, World, experiments};
use ui_format::FileLink;
use wire::{
    AgentCapabilities, AgentSettings, BackgroundJob, BackgroundJobs, BackgroundKind, Catalogue,
    OfferedMode, OfferedModel, OfferedPermission, PlanAsk, PlanChoice, Snapshot, TaskListStatus,
    ToolServer, ToolServerStatus,
};

use crate::pocket::{
    ADA, ChatPocket, MINUTE, PHONE, Pocket, Screens, encode_claude_tasks, ran_tool, running, said,
};

const STARTED_MS: i64 = 1_700_000_000_000 + 30_000;

pub fn write(screens: &Screens) {
    loading_and_not_opened(screens);
    working(screens);
    conversation_and_overviews(screens);
    asks_and_plan(screens);
    subagents(screens);
    queued(screens);
    away_and_exited(screens);
    signed_out(screens);
    settings_delete_rename(screens);
    tools_extras(screens);
}

fn pane(cp: &ChatPocket) -> &ChatPane {
    &cp.p.app.screen().chats[&cp.chat]
}

const RELAY_ASKED: &str =
    "The relay test fails about one run in twenty on CI. Can you find out why?";

const RELAY_ANSWER: &str = "Found it. The test cuts the link **before the relay has acknowledged the hello**, so on a slow runner the reconnect races the first handshake.

- `reconnect_after_cut` sleeps 50 ms instead of waiting for the link to settle
- on CI the hello takes up to 80 ms

The fix is to wait on the settled event:

```rust
link.settled().await;
relay.cut(&link);
```";

const RECONNECT_BEFORE: &str = "#[tokio::test]
async fn reconnect_after_cut() {
    let (relay, link) = relay::pair().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    relay.cut(&link);
    assert!(link.reconnected().await);
}
";

const RECONNECT_AFTER: &str = "#[tokio::test]
async fn reconnect_after_cut() {
    let (relay, link) = relay::pair().await;
    link.settled().await;
    relay.cut(&link);
    assert!(link.reconnected().await);
}
";

fn relay_pocket() -> ChatPocket {
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    let phone = w.phone(PHONE);
    phone.sign_in(ADA);
    w.at_account(ADA, |a| a.pays = true);
    w.pair(phone, studio);
    studio.write("src/relay/tests/reconnect.rs", RECONNECT_BEFORE);
    studio.write(
        "src/relay/src/link.rs",
        "pub struct Link;\n\nimpl Link {\n    pub async fn settled(&self) {}\n}\n",
    );
    studio.repo("src/relay");
    studio.git("src/relay", &["checkout", "--quiet", "-b", "relay-flake"]);
    let agent = studio.agent_in("relay-flake", "~/src/relay");
    let mut cp = ChatPocket::with(w, studio, phone, agent);
    cp.go(PhoneIntent::Open(PhonePage::Chat(cp.chat.clone())));
    cp
}

fn relay_conversation() -> ChatPocket {
    let mut cp = relay_pocket();
    cp.say(RELAY_ASKED);
    cp.agent_does(&[
        said("I’ll start with the test and the last few CI logs."),
        ran_tool("Bash"),
        ran_tool("Read"),
        ran_tool("Grep"),
        ran_tool("Edit"),
    ]);
    cp.studio
        .write("src/relay/tests/reconnect.rs", RECONNECT_AFTER);
    cp.agent_does(&[ran_tool("Bash"), said(RELAY_ANSWER), Step::TurnEnd]);
    cp.p.w.advance(MINUTE);
    cp.say("Does the phone’s link have the same race?");
    cp.p.w.advance(9_000);
    cp.agent_does(&[
        said("No. The phone waits for `settled()` before it cuts, so only the test raced."),
        Step::TurnEnd,
    ]);
    cp.p.w.advance(MINUTE);
    cp.say("Run it a hundred times to be sure.");
    cp.agent_does(&[
        ran_tool("Bash"),
        said("All 100 runs passed with the fix in place."),
        Step::TurnEnd,
    ]);
    cp
}

fn loading_and_not_opened(screens: &Screens) {
    const ASKED: &str = "Draft the release notes for 0.9.0 from the changelog.";

    // chat.loading: relaunch phone, hold Session request before settling, open chat, advance 400ms
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    let phone = w.phone(PHONE);
    w.pair(phone, studio);
    let agent = studio.agent("release-notes");
    studio.say(&agent, ASKED);
    studio.agent_says(&agent, "Drafted the notes in `docs/RELEASE.md`.");
    w.settle();
    let mut p = Pocket::at(w, phone, PhoneConfig::android());
    let chat = phone.chat(&agent);
    p.app = p.w.relaunch_with(p.app, PhoneConfig::android());
    let opening = p.w.hold_request(&p.app, Kind::Session, &agent);
    p.go(PhoneIntent::Open(PhonePage::Chat(chat.clone())));
    p.w.advance(400);
    assert!(p.app.screen().chats[&chat].feed.loading);
    p.write(screens, "chat.loading");
    p.w.release(opening);

    // chat.not-opened: relaunch phone, cut host before opening chat
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    let phone = w.phone(PHONE);
    w.pair(phone, studio);
    let agent = studio.agent("release-notes");
    studio.say(&agent, ASKED);
    studio.agent_says(&agent, "Drafted the notes in `docs/RELEASE.md`.");
    w.settle();
    let mut p = Pocket::at(w, phone, PhoneConfig::android());
    let chat = phone.chat(&agent);
    p.app = p.w.relaunch_with(p.app, PhoneConfig::android());
    let opening = p.w.hold_request(&p.app, Kind::Session, &agent);
    p.w.cut(phone, studio);
    p.w.lose(opening);
    p.w.advance(MINUTE);
    p.go(PhoneIntent::Open(PhonePage::Chat(chat.clone())));
    p.w.advance(500);
    assert!(matches!(
        p.app.screen().chats[&chat].feed.problem,
        Some(ChatProblem::HostAway { .. })
    ));
    p.write(screens, "chat.not-opened");
}

fn working(screens: &Screens) {
    let mut cp = ChatPocket::open("release-notes");
    cp.say("Draft the release notes for 0.9.0 from the changelog.");
    cp.agent_does(&[
        said("I’ll start with the changelog, then what changed since 0.8.7."),
        running(),
    ]);
    assert!(matches!(
        pane(&cp).feed.activity,
        Some(ActivityNotice::Running { .. })
    ));
    cp.write(screens, "chat.working");
}

fn overview_snapshot() -> Snapshot {
    let body = encode_claude_tasks(&[
        ("1", "Reproduce the flake", TaskListStatus::Completed),
        ("2", "Wait on the settled event", TaskListStatus::Completed),
        ("3", "Stress the test on CI", TaskListStatus::InProgress),
        (
            "4",
            "Note the race in docs/RELAY.md",
            TaskListStatus::Pending,
        ),
    ]);
    let job = BackgroundJob {
        key: "stress".to_owned(),
        command: "cargo nextest run -p relay --stress-count 1000".to_owned(),
        kind: BackgroundKind::Shell as i32,
        started_at_ms: STARTED_MS,
        ..Default::default()
    };
    let server = |name: &str, status: ToolServerStatus, error: &str| ToolServer {
        name: name.to_owned(),
        status: status as i32,
        error: error.to_owned(),
    };
    Snapshot {
        body,
        jobs: Some(BackgroundJobs {
            known: true,
            jobs: vec![job],
        }),
        capabilities: Some(Box::new(AgentCapabilities {
            stops_job: true,
            ..Default::default()
        })),
        tool_servers: vec![
            server("sentry", ToolServerStatus::Failed, "connection refused"),
            server("linear", ToolServerStatus::NeedsAuth, ""),
        ],
        ..Default::default()
    }
}

fn conversation_and_overviews(screens: &Screens) {
    let mut cp = relay_conversation();
    assert!(
        pane(&cp)
            .rows
            .iter()
            .any(|row| matches!(row.kind, RowKind::TurnLine(_)))
    );
    cp.write(screens, "chat.conversation");
    cp.write(screens, "chat.large-text");

    // chat.overview: tasks + background job + tool servers + git changes, card open
    cp.studio.agent_stands(&cp.agent, &overview_snapshot());
    cp.p.w.settle();
    let chat = cp.chat.clone();
    cp.go(Act::Card(chat.clone(), CardAct::Open));
    let card = pane(&cp).card.as_ref().expect("card is open");
    assert!(card.open && card.tasks.is_some() && !card.jobs.is_empty() && !card.servers.is_empty());
    cp.write(screens, "chat.overview");

    // chat.overview-stop: asking before stopping the background job
    cp.go(Act::Card(chat, CardAct::AskToStop("stress".to_owned())));
    let card = pane(&cp).card.as_ref().expect("card is open");
    assert!(card.stopping.is_some(), "stopping question is shown");
    cp.write(screens, "chat.overview-stop");

    // chat.overview-family: overview with subagents (one waiting, one running, one finished)
    let mut cp = relay_pocket();
    cp.say("Split the pairing audit into subagents and report back.");
    cp.agent_does(&[said("Starting subagents for each part.")]);
    cp.studio.starts_inside(&cp.agent, "tidy-wren");
    cp.studio.asks_inside(&cp.agent, "tidy-wren", "leave");
    let heron = cp.studio.starts(&cp.agent, cp.studio, "quiet-heron");
    cp.studio
        .say(&heron, "Read how the store keeps review drafts.");
    cp.studio.starts_inside(&cp.agent, "read-pairing-spec");
    cp.studio.ends_inside(&cp.agent, "read-pairing-spec");
    cp.studio.agent_stands(
        &cp.agent,
        &Snapshot {
            body: encode_claude_tasks(&[
                ("1", "Audit the handshake", TaskListStatus::Completed),
                ("2", "Check the retry path", TaskListStatus::InProgress),
            ]),
            ..Default::default()
        },
    );
    cp.p.w.settle();
    let chat = cp.chat.clone();
    cp.go(Act::Card(chat, CardAct::Open));
    let card = pane(&cp).card.as_ref().expect("card is open");
    assert!(card.open && !card.subagents.is_empty());
    cp.write(screens, "chat.overview-family");

    // chat.overview-quiet: folder outside git, nothing running, no changes
    let mut cp = ChatPocket::open("sort-notes");
    cp.say("Check today’s notes.");
    cp.agent_does(&[said("Nothing urgent in today’s notes."), Step::TurnEnd]);
    let chat = cp.chat.clone();
    cp.go(Act::Card(chat, CardAct::Open));
    let card = pane(&cp).card.as_ref().expect("card is open");
    assert!(card.open && card.sections.is_empty());
    cp.write(screens, "chat.overview-quiet");
}

fn asks_and_plan(screens: &Screens) {
    // chat.asking: permission ask in the composer's place
    let mut cp = relay_pocket();
    cp.say(RELAY_ASKED);
    cp.agent_does(&[
        said("I’ll start with the test and the last few CI logs."),
        ran_tool("Read"),
    ]);
    let command = "cargo test -p relay -- --test-threads 1";
    let shell = wire::ShellInput {
        description: "Run the relay tests one at a time to rule out cross-test interference"
            .to_owned(),
    };
    let ask = wire::ClaudePermissionAsk {
        tool_name: "Bash".to_owned(),
        input: Some(wire::ClaudeToolInput {
            subject: command.to_owned(),
            of: Some(wire::claude_tool_input::Of::Shell(shell)),
        }),
        scopes: vec![wire::ClaudeGrant {
            rules: vec!["Bash(cargo test:*)".to_owned()],
            destination: wire::ScopeDestination::LocalSettings as i32,
            destination_word: "localSettings".to_owned(),
            ..Default::default()
        }],
        ..Default::default()
    };
    cp.studio.agent_asks(
        &cp.agent,
        "run-serial",
        wire::claude_ask::Body::Permission(ask),
    );
    cp.p.w.settle();
    assert!(pane(&cp).asks.is_some());
    cp.write(screens, "chat.asking");

    // ask.question-large-text: question ask with long body & described options
    let mut cp = relay_pocket();
    cp.say(RELAY_ASKED);
    cp.agent_does(&[said(
        "Hit a Watchman file-handle limit before I could run the build.",
    )]);
    let option = |label: &str, description: &str, recommended: bool| wire::QuestionOption {
        label: label.to_owned(),
        description: description.to_owned(),
        recommended,
        ..Default::default()
    };
    let question = wire::Question {
        header: "Watchman".to_owned(),
        question: "Watchman, which every worktree’s Buck2 shares, has run out of file handles: it holds about 39,000 open files, roughly 5,000 per tree. Buck2 in this tree can’t start until that’s fixed. May I restart Watchman? Each tree’s Buck2 reconnects and re-crawls once, and a build running right now in another tree could fail.".to_owned(),
        options: vec![
            option(
                "Restart it",
                "I run `watchman shutdown-server` now and carry on building.",
                true,
            ),
            option(
                "I’ll handle it",
                "I wait. You restart Watchman, or close some trees, and tell me when it’s done.",
                false,
            ),
        ],
        allow_other: true,
        ..Default::default()
    };
    cp.studio.agent_asks(
        &cp.agent,
        "watchman",
        wire::claude_ask::Body::Question(wire::QuestionAsk {
            questions: vec![question],
        }),
    );
    cp.p.w.settle();
    let asks = pane(&cp).asks.as_ref().expect("it asks");
    assert!(asks.questions.is_some());
    cp.write(screens, "ask.question-large-text");

    // chat.plan: a proposed plan read whole and waiting for approval
    let mut cp = relay_pocket();
    cp.say("Plan the fix for the flaky relay test before editing any files.");
    cp.agent_does(&[said(
        "## Plan\n\n\
         1. Add `Link::settled()` waiting on the relay’s hello acknowledgement.\n\
         2. Replace the 50 ms sleep in `tests/reconnect.rs` with `link.settled().await`.\n\
         3. Stress-test `reconnect_after_cut` 100 times with `--retries 0`.",
    )]);
    cp.studio.agent_asks(
        &cp.agent,
        "plan-1",
        wire::claude_ask::Body::Plan(PlanAsk {
            choices: vec![
                PlanChoice::Start as i32,
                PlanChoice::StartSwitching as i32,
                PlanChoice::KeepPlanning as i32,
            ],
            switch_permission: "acceptEdits".to_owned(),
        }),
    );
    cp.p.w.settle();
    assert!(pane(&cp).asks.is_some());
    cp.write(screens, "chat.plan");
}

fn subagents(screens: &Screens) {
    let mut cp = ChatPocket::open("pairing-audit");
    cp.say("Audit the pairing code four ways at once and report back.");
    cp.agent_does(&[said("Starting four subagents, one per area.")]);
    let first = cp
        .studio
        .calls_inside(&cp.agent, "Survey the relay’s retry path");
    cp.studio.calls_inside(&cp.agent, "Check the Windows build");
    cp.studio
        .asks_inside(&cp.agent, "Check the Windows build", "windows");
    cp.studio
        .calls_inside(&cp.agent, "Find every INVALID_PIN reader");
    cp.studio
        .ends_inside(&cp.agent, "Find every INVALID_PIN reader");
    cp.studio.calls_inside(&cp.agent, "Read the pairing spec");
    cp.p.w.settle();
    assert!(
        matches!(
            pane(&cp).feed.activity,
            Some(ActivityNotice::SubagentsWaiting { .. } | ActivityNotice::SubagentsWorking { .. })
        ),
        "{:?}",
        pane(&cp).feed.activity
    );
    cp.write(screens, "chat.subagents");

    // chat.subagent: the first subagent's own chat with Stop in composer's place
    let own = BackgroundJob {
        key: "Survey the relay’s retry path".to_owned(),
        command: "Survey the relay’s retry path".to_owned(),
        kind: BackgroundKind::Subagent as i32,
        started_at_ms: STARTED_MS,
        ..Default::default()
    };
    let stands = Snapshot {
        jobs: Some(BackgroundJobs {
            known: true,
            jobs: vec![own],
        }),
        capabilities: Some(Box::new(AgentCapabilities {
            stops_job: true,
            ..Default::default()
        })),
        ..Default::default()
    };
    cp.studio
        .stands_inside(&cp.agent, "Survey the relay’s retry path", &stands);
    let sub_chat = cp.p.phone.chat(&first);
    cp.chat = sub_chat.clone();
    cp.go(PhoneIntent::Open(PhonePage::Chat(sub_chat)));
    let p = pane(&cp);
    assert_eq!(p.composer.field, None, "subagent takes no messages");
    let card = p.card.as_ref().expect("subagent has card");
    assert!(matches!(card.stop_agent, Offer::Ready(_)));
    cp.write(screens, "chat.subagent");
}

fn queued(screens: &Screens) {
    let mut cp = ChatPocket::open("release-notes");
    cp.say("Draft the release notes for 0.9.0 from the changelog.");
    cp.agent_does(&[said("Reading the commits since 0.8.7."), running()]);
    cp.say("Mention the store reset too.");
    cp.say("Keep the list to six bullets.");
    assert_eq!(pane(&cp).composer.queue.len(), 2);
    cp.write(screens, "chat.queued");
}

fn away_and_exited(screens: &Screens) {
    // chat.away: host goes away, draft kept in composer
    let mut cp = relay_conversation();
    cp.p.w.cut(cp.p.phone, cp.studio);
    cp.p.w.advance(MINUTE);
    cp.type_words("Now run the Windows check.");
    cp.p.w.settle();
    assert!(matches!(
        pane(&cp).feed.problem,
        Some(ChatProblem::HostAway { .. })
    ));
    cp.write(screens, "chat.away");

    // chat.exited: agent exited cleanly, ready to resume
    let mut cp = relay_conversation();
    cp.agent_does(&[Step::Exit { code: 0 }]);
    assert!(matches!(
        pane(&cp).feed.problem,
        Some(ChatProblem::Exited(_))
    ));
    cp.write(screens, "chat.exited");
}

fn signed_out(screens: &Screens) {
    let mut cp = relay_conversation();
    cp.studio.agent_stands(
        &cp.agent,
        &Snapshot {
            sign_in: Some(wire::SignIn {
                state: wire::SignInState::Failed as i32,
                account: ADA.to_owned(),
                message: "OAuth token expired".to_owned(),
            }),
            ..Default::default()
        },
    );
    cp.p.w.settle();
    assert!(pane(&cp).composer.sign_in.is_some());
    cp.write(screens, "chat.signed-out");
}

fn claude_offers() -> Catalogue {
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
        models: vec![
            model("claude-opus-5-5", "Opus"),
            model("claude-sonnet-5-5", "Sonnet"),
            model("claude-haiku-5-5", "Haiku"),
        ],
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

fn settings_delete_rename(screens: &Screens) {
    // chat.settings: model/effort/permission/mode picker open over chat
    let mut cp = relay_conversation();
    cp.studio.agent_offers(&cp.agent, &claude_offers());
    let mut stands = Snapshot::default();
    stands.status_mut().settings = Some(AgentSettings {
        model: Some("claude-opus-5-5".to_owned()),
        effort: Some("high".to_owned()),
        permission: Some("default".to_owned()),
        mode: Some("default".to_owned()),
    });
    cp.studio.agent_stands(&cp.agent, &stands);
    cp.p.w.settle();
    let chat = cp.chat.clone();
    cp.go(Act::Card(chat, CardAct::PickFrom(AgentSetting::Model)));
    assert_eq!(
        pane(&cp).card.as_ref().and_then(|c| c.picking),
        Some(AgentSetting::Model)
    );
    cp.write(screens, "chat.settings");

    // chat.rename: rename dialog open over chat
    let mut cp = relay_conversation();
    let profile = cp.p.profile();
    let agent = cp.agent.clone();
    cp.go(Act::Fleet(profile.clone(), FleetAct::Rename(agent.clone())));
    let field = FieldId::AgentName(cp.chat.clone());
    cp.p.app.write_over(&field, "relay-handshake");
    cp.p.w.settle();
    assert!(matches!(
        cp.p.app
            .screen()
            .pages
            .agents
            .as_ref()
            .and_then(|a| a.question.as_ref()),
        Some(AgentQuestion::Rename { .. })
    ));
    cp.write(screens, "chat.rename");

    // chat.delete: settled agent, delete confirmation dialog open over chat
    let mut cp = relay_conversation();
    let profile = cp.p.profile();
    let agent = cp.agent.clone();
    cp.go(Act::Fleet(profile.clone(), FleetAct::Settle(agent.clone())));
    cp.go(Act::Fleet(profile, FleetAct::Delete(agent)));
    assert!(matches!(
        cp.p.app
            .screen()
            .pages
            .agents
            .as_ref()
            .and_then(|a| a.question.as_ref()),
        Some(AgentQuestion::Delete { .. })
    ));
    cp.write(screens, "chat.delete");
}

fn tools_extras(screens: &Screens) {
    let mut w = World::new(1);
    let running = [
        &experiments::TERMINALS,
        &experiments::WORKSPACES,
        &experiments::TUNNELS,
    ];
    let studio = w.machine_running("Studio", &running);
    let phone = w.phone(PHONE);
    w.pair(phone, studio);
    studio.write("code/README.md", "# Code\n\nRelay handshake helpers.\n");
    studio.write(
        "code/src/login.rs",
        "pub fn sign_in(user: &str) -> bool {\n    !user.is_empty()\n}\n",
    );
    studio.repo("code");
    let agent = studio.agent_in("fix-login", "~/code/src");
    let mut cp = ChatPocket::with(w, studio, phone, agent);
    let chat = cp.chat.clone();
    cp.go(PhoneIntent::Open(PhonePage::Chat(chat.clone())));

    // files.folder
    let folder = pane(&cp)
        .agent
        .card
        .as_ref()
        .expect("agent is listed")
        .folder
        .clone();
    cp.go(PhoneIntent::Open(PhonePage::Tool(
        chat.clone(),
        Tool::Folder(folder),
    )));
    cp.write(screens, "files.folder");

    // files.file (writes .held with file text/code/prose/scopes!)
    let of = FilesOf::Agent(chat.clone());
    let login = cp.studio.home().join("code/src/login.rs");
    let link = FileLink::whole(login.to_str().expect("text path"));
    cp.go(Act::Files(of, FilesAct::Open { link, aside: false }));
    cp.write(screens, "files.file");
    cp.p.back();
    cp.p.back();

    // terminal.live
    let open = pane(&cp)
        .terminals
        .as_ref()
        .expect("terminals offered")
        .open
        .clone();
    cp.p.press(&open);
    let view = pane(&cp)
        .terminals
        .as_ref()
        .and_then(|t| t.screen.as_ref())
        .expect("terminal on screen")
        .view;
    cp.go(Act::Terminals(
        chat.clone(),
        TerminalsAct::Sized {
            view,
            cols: 40,
            rows: 12,
        },
    ));
    cp.studio.terminals()[0]
        .prints("cargo test -p relay\r\nrunning 4 tests\r\ntest result: ok. 4 passed\r\n");
    cp.p.w.settle();
    cp.p.w.advance(20);
    cp.write(screens, "terminal.live");
    cp.p.back();

    // browser.live
    cp.go(Act::Feed(
        chat,
        FeedAct::Link("http://localhost:5173/".to_owned()),
    ));
    cp.p.app.step(Input::Proxy {
        proxy: 1,
        said: ProxySaid::Listening(49152),
    });
    cp.p.w.settle();
    cp.write(screens, "browser.live");
}
