//! A chat open in the middle of the window: its rows as an agent's turns
//! leave them, what it asks in the composer's place, and its subagents.
//!
//! The agents here run on the in-memory devices' test provider, which
//! says each step as a fact. A step it is still running carries what it
//! runs; once it returns it carries only its output, so finished steps
//! draw by their tool's name.

use app_core::card::LiveWork;
use app_core::composer::ComposerAct;
use app_core::feed::FeedAct;
use app_core::kit::Kind;
use app_core::message::MessageAct;
use app_core::{Act, ActivityNotice, ChatPane, Offer, RowKind, SecondLine, TurnEnding};
use app_desk::{DeskIntent, Shows, ToolsAct};
use app_world::{Machine, Step, World};
use prost::Message;
use serde_json::{Value, json};
use ui_format::{AttachmentView, ProsePart};
use wire::ByteKey;

use crate::desk::{Desk, PICTURE, Scene, Screens};

pub const SCENES: &[Scene] = &[
    release_notes,
    relay_flake,
    attachments,
    asks,
    subagents,
    tour,
    survey,
    signed_out,
];

/// A chat while it opens, while its agent works and between its steps.
fn release_notes(screens: &Screens) {
    const ASKED: &str = "Draft the release notes for 0.9.0 from the changelog.";

    let mut desk = Desk::begin("release-notes");
    desk.studio.say(&desk.agent, ASKED);
    desk.studio
        .agent_says(&desk.agent, "Drafted the notes in `docs/RELEASE.md`.");
    desk.w.settle();
    desk.app = desk.w.relaunch(desk.app);
    let opening = desk.w.hold_request(&desk.app, Kind::Session, &desk.agent);
    desk.go(DeskIntent::OpenChat(desk.chat.clone()));
    desk.w.advance(400);
    assert!(pane(&desk).feed.loading, "it says it is loading");
    desk.show(screens, "chat.loading");
    desk.w.release(opening);

    let mut desk = Desk::open("release-notes");
    desk.say(ASKED);
    desk.agent_does(&[text(
        "I'll start with the changelog, then what changed since 0.8.7.",
    )]);
    runs(
        &mut desk,
        "r5",
        "Bash",
        json!({"command": "git log --oneline v0.8.7..HEAD", "description": "List the changes since 0.8.7"}),
    );
    assert!(matches!(
        pane(&desk).feed.activity,
        Some(ActivityNotice::Running { .. })
    ));
    desk.show(screens, "chat.working");

    let mut desk = Desk::open("release-notes");
    desk.say(ASKED);
    step(
        &mut desk,
        "r2",
        "Read",
        json!({"file_path": "CHANGELOG.md"}),
        "",
        400,
    );
    step(
        &mut desk,
        "r3",
        "Grep",
        json!({"pattern": "BREAKING"}),
        "CHANGELOG.md:14: BREAKING: profiles are stored per account",
        300,
    );
    step(
        &mut desk,
        "r4",
        "Bash",
        json!({"command": "git log --oneline v0.8.7..HEAD", "description": "List the changes since 0.8.7"}),
        "9f1c2ab Fold finished turns on every client\n3b7d0e4 Page chats by outline entries",
        900,
    );
    assert!(matches!(
        pane(&desk).feed.activity,
        Some(ActivityNotice::Working { .. })
    ));
    desk.show(screens, "chat.between-steps");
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

/// An agent working in the relay's repository.
fn relay_desk() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    relay_on(w, studio, studio)
}

/// The same with the person at another device.
fn relay_from_afar() -> Desk {
    let mut w = World::new(1);
    let (studio, laptop) = (w.machine("Studio"), w.machine("Laptop"));
    w.pair(studio, laptop);
    relay_on(w, studio, laptop)
}

fn relay_on(w: World, studio: Machine, here: Machine) -> Desk {
    studio.write("src/relay/tests/reconnect.rs", RECONNECT_BEFORE);
    studio.write(
        "src/relay/src/link.rs",
        "pub struct Link;\n\nimpl Link {\n    pub async fn settled(&self) {}\n}\n",
    );
    studio.repo("src/relay");
    let agent = studio.agent_in("relay-flake", "~/src/relay");
    let mut desk = Desk::with(w, studio, here, agent);
    desk.go(DeskIntent::OpenChat(desk.chat.clone()));
    desk
}

/// The relay turn up to the step it asks about: it read the test and
/// looked for its sleeps.
fn relay_looked(desk: &mut Desk) {
    desk.say(RELAY_ASKED);
    desk.agent_does(&[text("I'll start with the test and the last few CI logs.")]);
    step(
        desk,
        "r3",
        "Bash",
        json!({"command": "cargo nextest run -p relay reconnect", "description": "Run the reconnect test"}),
        "        PASS [   0.398s] relay::reconnect reconnect_after_cut",
        2_100,
    );
    step(
        desk,
        "r4",
        "Read",
        json!({"file_path": "tests/reconnect.rs"}),
        "",
        300,
    );
    step(
        desk,
        "r5",
        "Grep",
        json!({"pattern": "sleep("}),
        "tests/reconnect.rs:4:    tokio::time::sleep(Duration::from_millis(50)).await;",
        300,
    );
}

/// A finished conversation, a reply under a quote, a gallery of markdown
/// and the agent's overview.
fn relay_flake(screens: &Screens) {
    let mut desk = relay_conversation();
    desk.show(screens, "chat.conversation");

    desk.act(ComposerAct::Write(MessageAct::Quote {
        words: "The test cuts the link before the relay has acknowledged the hello".to_owned(),
        at: None,
    }));
    desk.type_words(
        "Yes, but keep **each wait** short, and rename `reconnect_after_cut` to *match*.",
    );
    desk.show(screens, "chat.reply");

    // The agent's overview: what it changed, its task list, a job it left
    // running and the tool servers it is without.
    let mut desk = relay_conversation();
    desk.studio.agent_stands(&desk.agent, &overview());
    desk.w.settle();
    let chat = desk.chat.clone();
    desk.go(DeskIntent::Tools(chat, ToolsAct::Open(Shows::Review)));
    let card = pane(&desk)
        .card
        .as_ref()
        .expect("the chat has its overview");
    assert!(card.works_in.repository, "{:?}", card.works_in);
    assert!(card.tasks.is_some() && !card.jobs.is_empty() && !card.servers.is_empty());
    desk.show(screens, "chat.overview");

    let mut desk = Desk::open("relay-flake");
    desk.say("Show me every form of markdown.");
    for (_, source) in ui_format::GALLERY {
        desk.w.advance(4_000);
        desk.agent_does(&[text(source)]);
    }
    desk.agent_does(&[Step::TurnEnd]);
    let turn = lines(&desk)[0];
    feed(&mut desk, FeedAct::Turn(turn));
    let prose = pane(&desk).rows.iter();
    let replies = prose.filter(|row| matches!(row.kind, RowKind::Prose { .. }));
    assert_eq!(replies.count(), ui_format::GALLERY.len());
    desk.show(screens, "chat.markdown");
}

/// The relay investigation and two short turns after it, each folded.
fn relay_conversation() -> Desk {
    let mut desk = relay_desk();
    relay_looked(&mut desk);
    let edit = json!({
        "file_path": "tests/reconnect.rs",
        "old_string": "    tokio::time::sleep(Duration::from_millis(50)).await;",
        "new_string": "    link.settled().await;",
    });
    runs(&mut desk, "r7", "Edit", edit);
    desk.studio
        .write("src/relay/tests/reconnect.rs", RECONNECT_AFTER);
    ran(
        &mut desk,
        "r7",
        "The file tests/reconnect.rs has been updated.",
        200,
    );
    step(
        &mut desk,
        "r8",
        "Bash",
        json!({"command": "cargo nextest run -p relay reconnect --retries 0", "description": "Run it again without retries"}),
        "        PASS [   0.412s] relay::reconnect\n     Summary [   1.204s] 4 tests run: 4 passed",
        3_400,
    );
    desk.agent_does(&[text(RELAY_ANSWER), Step::TurnEnd]);
    desk.w.advance(60_000);
    desk.say("Does the phone's link have the same race?");
    desk.w.advance(9_000);
    desk.agent_does(&[
        text("No. The phone waits for `settled()` before it cuts, so only the test raced."),
        Step::TurnEnd,
    ]);
    desk.w.advance(60_000);
    desk.say("Run it a hundred times to be sure.");
    step(
        &mut desk,
        "r12",
        "Bash",
        json!({"command": "cargo nextest run -p relay reconnect --stress-count 100", "description": "Run the test a hundred times"}),
        "     Summary [  41.870s] 100 tests run: 100 passed",
        41_900,
    );
    desk.agent_does(&[
        text("All 100 runs passed with the fix in place."),
        Step::TurnEnd,
    ]);
    assert_eq!(lines(&desk).len(), 3, "three turns, each folded");
    desk
}

/// When the jobs here started: half a minute after the world began.
const STARTED_MS: i64 = 1_700_000_000_000 + 30_000;

/// The chat of an agent whose provider lost its sign-in.
fn signed_out(screens: &Screens) {
    let mut desk = relay_conversation();
    let stands = wire::Snapshot {
        sign_in: Some(wire::SignIn {
            state: wire::SignInState::Failed as i32,
            account: "ada@example.com".to_owned(),
            message: "OAuth token expired".to_owned(),
        }),
        ..wire::Snapshot::default()
    };
    desk.studio.agent_stands(&desk.agent, &stands);
    desk.w.settle();
    desk.show(screens, "chat.signed-out");
}

/// What the agent works with in the overview.
fn overview() -> wire::Snapshot {
    let task = |id: &str, subject: &str, status: wire::TaskListStatus| wire::TaskListEntry {
        id: id.to_owned(),
        subject: subject.to_owned(),
        status: status as i32,
        ..Default::default()
    };
    let tasks = wire::ClaudeSnapshot {
        tasks: Some(wire::TaskList {
            known: true,
            entries: vec![
                task("1", "Reproduce the flake", wire::TaskListStatus::Completed),
                task(
                    "2",
                    "Wait on the settled event",
                    wire::TaskListStatus::Completed,
                ),
                task(
                    "3",
                    "Stress the test on CI",
                    wire::TaskListStatus::InProgress,
                ),
                task(
                    "4",
                    "Note the race in docs/RELAY.md",
                    wire::TaskListStatus::Pending,
                ),
            ],
        }),
        ..Default::default()
    };
    let job = wire::BackgroundJob {
        key: "stress".to_owned(),
        command: "cargo nextest run -p relay --stress-count 1000".to_owned(),
        kind: wire::BackgroundKind::Shell as i32,
        started_at_ms: STARTED_MS,
        ..Default::default()
    };
    let server = |name: &str, status: wire::ToolServerStatus, error: &str| wire::ToolServer {
        name: name.to_owned(),
        status: status as i32,
        error: error.to_owned(),
    };
    wire::Snapshot {
        body: tasks.encode_to_vec(),
        jobs: Some(wire::BackgroundJobs {
            known: true,
            jobs: vec![job],
        }),
        capabilities: Some(Box::new(wire::AgentCapabilities {
            stops_job: true,
            ..Default::default()
        })),
        tool_servers: vec![
            server(
                "sentry",
                wire::ToolServerStatus::Failed,
                "connection refused",
            ),
            server("linear", wire::ToolServerStatus::NeedsAuth, ""),
        ],
        ..Default::default()
    }
}

/// Pictures, a file and a long paste among the words of messages sent and
/// of one being written; a message that is one picture.
fn attachments(screens: &Screens) {
    const RUNBOOK: &[u8] = b"%PDF-1.7\n% The relay's runbook: how to roll a deploy back.\n";
    let log: String = (1..=34)
        .map(|run| {
            format!("2026-12-07T09:14:{run:02} relay::link  hello {run} sent, waiting for the acknowledgement\n")
        })
        .collect();

    let mut desk = Desk::open("relay-flake");
    desk.type_words("The dashboard looks like ");
    picture(&mut desk, 1, "dashboard-before.png");
    desk.type_words(" since the deploy, but it should look like ");
    picture(&mut desk, 2, "dashboard-after.png");
    desk.type_words(". The steps to roll back are in ");
    desk.pick_of(
        3,
        "relay-runbook.pdf",
        "application/pdf",
        RUNBOOK.len() as u64,
    );
    desk.file_is(3, RUNBOOK);
    desk.type_words(".");
    desk.act(ComposerAct::Send);
    desk.w.advance(14_000);
    desk.agent_does(&[
        text("The spacing changed with the new grid. I'll read the runbook before I touch the deploy."),
        Step::TurnEnd,
    ]);
    desk.type_words("And this is what the relay logged:\n");
    paste(&mut desk, &log);
    desk.type_words("\nIs the hello being retried?");
    desk.act(ComposerAct::Send);
    desk.w.advance(9_000);
    desk.agent_does(&[
        text("No: every hello is sent once and never acknowledged, so the link drops."),
        Step::TurnEnd,
    ]);
    desk.type_words("Make ");
    picture(&mut desk, 4, "dashboard-before.png");
    desk.type_words(" match the spacing in ");
    picture(&mut desk, 5, "dashboard-after.png");
    desk.type_words(", and check the names against ");
    paste(&mut desk, &log);
    desk.type_words(" before you commit.");
    fetch_pictures(&mut desk);
    assert_eq!(
        pane(&desk).composer.chips.len(),
        3,
        "the draft holds its chips"
    );
    desk.show(screens, "chat.attachments");

    // The agent's answer is words alone: the test provider's replies carry
    // no attachments.
    let mut desk = Desk::open("relay-flake");
    picture(&mut desk, 1, "relay-dashboard.png");
    desk.act(ComposerAct::Send);
    desk.w.advance(11_000);
    desk.agent_does(&[
        text("The hello is never acknowledged, so the link drops; after the fix the same minute shows every link settled."),
        Step::TurnEnd,
    ]);
    fetch_pictures(&mut desk);
    desk.show(screens, "chat.picture-answer");

    // A video by itself, and two in one line of words.
    let mut desk = Desk::open("relay-flake");
    video(&mut desk, 1);
    desk.act(ComposerAct::Send);
    desk.w.advance(11_000);
    desk.agent_does(&[
        text("The list jumps as the second row lands."),
        Step::TurnEnd,
    ]);
    desk.type_words("It went from ");
    video(&mut desk, 2);
    desk.type_words(" to ");
    video(&mut desk, 3);
    desk.type_words(" since then.");
    desk.act(ComposerAct::Send);
    desk.type_words("And here ");
    video(&mut desk, 4);
    fetch_pictures(&mut desk);
    desk.show(screens, "chat.videos");
}

/// The start of a video's file, by which it is known for one.
fn video(desk: &mut Desk, source: u64) {
    const START: &[u8] = b"\0\0\0\x14ftypisom\0\0\0\0isom";
    desk.pick_of(source, "jump.mp4", "video/mp4", START.len() as u64);
    desk.file_is(source, START);
}

fn picture(desk: &mut Desk, source: u64, name: &str) {
    desk.pick_of(source, name, "image/png", PICTURE.len() as u64);
    desk.file_is(source, PICTURE);
}

fn paste(desk: &mut Desk, text: &str) {
    desk.act(ComposerAct::Write(MessageAct::AttachText {
        text: text.to_owned(),
        at: None,
        over: 0,
    }));
}

/// Every picture the messages show is drawn, so its bytes are asked for.
fn fetch_pictures(desk: &mut Desk) {
    let mut wanted = Vec::new();
    for row in pane(desk).rows.iter() {
        let RowKind::Prompt { text, .. } = &row.kind else {
            continue;
        };
        for part in text {
            if let ProsePart::Attachment(
                AttachmentView::Image(blob) | AttachmentView::Video(blob),
            ) = part
            {
                wanted.push(ByteKey(blob.hash.clone()));
            }
        }
    }
    assert!(!wanted.is_empty(), "a message holds a picture");
    for key in wanted {
        feed(desk, FeedAct::Fetch(key));
    }
}

/// The relay agent asks leave to run a command, and asks a question.
fn asks(screens: &Screens) {
    let mut desk = relay_desk();
    relay_looked(&mut desk);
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
    desk.studio.agent_asks(
        &desk.agent,
        "run-serial",
        wire::claude_ask::Body::Permission(ask),
    );
    desk.w.settle();
    assert!(pane(&desk).asks.is_some(), "it asks");
    desk.show(screens, "chat.asking");
    let more = wire::ClaudePermissionAsk {
        tool_name: "WebFetch".to_owned(),
        input: Some(wire::ClaudeToolInput {
            subject: "https://docs.rs/tokio".to_owned(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let more = wire::claude_ask::Body::Permission(more);
    desk.studio.agent_asks(&desk.agent, "read-docs", more);
    desk.w.settle();
    desk.show(screens, "chat.asking-more");

    let mut desk = relay_desk();
    relay_looked(&mut desk);
    let link = wire::LinkAsk {
        server: "linear".to_owned(),
        message: "Sign in to Linear to read the issue this test is about.".to_owned(),
        url: "https://linear.app/oauth/authorize?client_id=12345678901234567890&redirect_uri=http%3A%2F%2Flocalhost%3A1234%2Fcallback&scope=read,write&state=abcdefghijklmnop".to_owned(),
    };
    let link = wire::claude_ask::Body::Link(link);
    desk.studio.agent_asks(&desk.agent, "sign-in", link);
    desk.w.settle();
    desk.show(screens, "chat.link");

    let mut desk = relay_from_afar();
    relay_looked(&mut desk);
    let option = |label: &str, description: &str, recommended: bool| wire::QuestionOption {
        label: label.to_owned(),
        description: description.to_owned(),
        recommended,
        ..Default::default()
    };
    let question = wire::Question {
        header: "Watchman".to_owned(),
        question: "Watchman, which every worktree's Buck2 shares, has run out of file handles: it holds about 39,000 open files, roughly 5,000 per tree. Buck2 in this tree can't start until that's fixed. May I restart Watchman? Each tree's Buck2 reconnects and re-crawls once, and a build running right now in another tree could fail.".to_owned(),
        options: vec![
            option(
                "Restart it",
                "I run `watchman shutdown-server` now and carry on building.",
                true,
            ),
            option(
                "I'll handle it",
                "I wait. You restart Watchman, or close some trees, and tell me when it's done.",
                false,
            ),
        ],
        allow_other: true,
        ..Default::default()
    };
    desk.studio.agent_asks(
        &desk.agent,
        "watchman",
        wire::claude_ask::Body::Question(wire::QuestionAsk {
            questions: vec![question],
        }),
    );
    desk.w.settle();
    let asks = pane(&desk).asks.as_ref().expect("it asks");
    assert!(asks.questions.is_some(), "it is a question");
    desk.show(screens, "chat.question");

    let questions = |desk: &Desk| {
        let asks = pane(desk).asks.clone().expect("it asks");
        asks.questions.expect("it is a question")
    };
    let pick = questions(&desk).each[0].options[0].pick.clone();
    desk.app.press(&pick);
    desk.w.settle();
    // What carries the answer breaks, and nobody knows whether it got there.
    let agent = desk.agent.clone();
    let held = desk.w.hold_request(&desk.app, Kind::SendInput, &agent);
    desk.app.press(&questions(&desk).send);
    desk.w.until_held(&held);
    desk.w.lose(held);
    desk.w.settle();
    desk.show(screens, "chat.answer-unsure");
    let asks = pane(&desk).asks.clone().expect("it asks");
    desk.app.press(&asks.discard);
    desk.w.cut(desk.studio, desk.here);
    desk.w.advance(60_000);
    desk.app.press(&questions(&desk).send);
    desk.w.settle();
    desk.show(screens, "chat.answer-refused");
}

/// An agent that handed its audit to four subagents at once, and the
/// first of them in its own chat.
fn subagents(screens: &Screens) {
    let mut desk = Desk::open("pairing-audit");
    desk.say("Audit the pairing code four ways at once and report back.");
    desk.agent_does(&[text("Starting four subagents, one per area.")]);
    let calls = [
        (
            "d4",
            "Survey the relay's retry path",
            "Survey the relay's retry path: where a dropped link is retried, and what bounds it.",
        ),
        (
            "d5",
            "Check the Windows build",
            "Check that the pairing crates build for Windows.",
        ),
        (
            "d6",
            "Find every INVALID_PIN reader",
            "Find every reader of INVALID_PIN and what it shows.",
        ),
        (
            "d7",
            "Read the pairing spec",
            "Read docs/PAIRING.md and list where the code departs from it.",
        ),
    ];
    let mut started = Vec::new();
    for (id, title, task) in calls {
        let before = desk.studio.agents();
        let input =
            json!({"description": title, "prompt": task, "subagent_type": "general-purpose"});
        says(
            &desk,
            json!({"type": "tool", "id": id, "name": "Agent", "input": input}),
        );
        says(
            &desk,
            json!({"type": "subagent_start", "agent": id, "title": title}),
        );
        desk.w.settle();
        let mut now = desk.studio.agents().into_iter();
        let child = now.find(|agent| !before.contains(agent));
        started.push(child.expect("it has a chat of its own"));
    }
    let survey = [
        "The retry lives in the link layer; starting at the dialler.",
        "The dialler retries a dropped link with backoff capped at 30 s and gives up at the link's deadline. The cap is `MAX_BACKOFF` in dial.rs.",
    ];
    for (at, words) in survey.into_iter().enumerate() {
        let id = format!("u{at}");
        says(
            &desk,
            json!({"type": "subagent_text", "agent": "d4", "id": id, "text": words}),
        );
    }
    // The second waits on the person.
    says(
        &desk,
        json!({"type": "sub_ask", "child": "d5", "id": "windows", "tool_name": "Bash"}),
    );
    says(
        &desk,
        json!({"type": "subagent_text", "agent": "d6", "id": "u9", "text": "Three readers, all on the same string."}),
    );
    // The third is done, and its call has returned.
    says(&desk, json!({"type": "subagent_end", "agent": "d6"}));
    says(
        &desk,
        json!({"type": "tool_result", "id": "d6", "output": "Three readers, all on the same string."}),
    );
    desk.w.settle();
    let notice = pane(&desk).feed.activity.clone();
    assert!(
        matches!(notice, Some(ActivityNotice::SubagentsWorking { .. })),
        "{notice:?}"
    );
    desk.show(screens, "chat.subagents");

    // The first one's own chat, with Stop where the composer would be: its
    // parent says it runs as a job of its own.
    let own = wire::BackgroundJob {
        key: "d4".to_owned(),
        command: "Survey the relay's retry path".to_owned(),
        kind: wire::BackgroundKind::Subagent as i32,
        started_at_ms: STARTED_MS,
        ..Default::default()
    };
    let stands = wire::Snapshot {
        jobs: Some(wire::BackgroundJobs {
            known: true,
            jobs: vec![own],
        }),
        capabilities: Some(Box::new(wire::AgentCapabilities {
            stops_job: true,
            ..Default::default()
        })),
        ..Default::default()
    };
    desk.studio.stands_inside(&desk.agent, "d4", &stands);
    let first = desk.studio.chat(&started[0]);
    desk.chat = first.clone();
    desk.go(DeskIntent::OpenChat(first));
    let pane = pane(&desk);
    assert_eq!(pane.composer.field, None, "it takes no messages");
    let card = pane.card.as_ref().expect("it has its overview");
    assert!(
        matches!(card.stop_agent, Offer::Ready(_)),
        "it can be stopped"
    );
    let stop = card.stop_agent.clone();
    desk.show(screens, "chat.subagent");
    press(&mut desk, &stop);
    desk.show(screens, "chat.subagent-stopping");
}

/// The ways a turn ends, one turn after another, on one agent. The test
/// provider ends no turn as stopped or failed, so those two are not among
/// them.
fn tour(screens: &Screens) {
    let mut desk = Desk::begin("turns-tour");
    desk.studio.agent("readme-check");
    desk.w.settle();
    desk.go(DeskIntent::OpenChat(desk.chat.clone()));

    desk.say("How does the journal rotate its files?");
    desk.agent_does(&[text("I'll start at the journal crate's entry point.")]);
    step(
        &mut desk,
        "t12",
        "Read",
        json!({"file_path": "crates/journal/src/lib.rs"}),
        "",
        2_000,
    );
    step(
        &mut desk,
        "t13",
        "Grep",
        json!({"pattern": "ROTATE_AT"}),
        "crates/journal/src/writer.rs:18:const ROTATE_AT: u64 = 64 << 20;",
        1_000,
    );
    desk.agent_does(&[text("Rotation lives in the writer; reading that next.")]);
    step(
        &mut desk,
        "t15",
        "Read",
        json!({"file_path": "crates/journal/src/writer.rs"}),
        "",
        30_000,
    );
    desk.w.advance(8_000);
    desk.agent_does(&[
        text("The journal rotates when a file passes 64 MB: the writer syncs it, moves on to the next sequence number and opens a fresh file. Readers follow the sequence, so nothing is lost across a rotation."),
        Step::TurnEnd,
    ]);

    desk.w.advance(60_000);
    desk.say("Run the store's checks.");
    let tests: String = (1..=48)
        .map(|n| format!("test sqlite::case_{n:02} ... ok\n"))
        .chain(["\ntest result: ok. 48 passed; 0 failed; 0 ignored\n".to_owned()])
        .collect();
    step(
        &mut desk,
        "t21",
        "Bash",
        json!({"command": "cargo test -p store", "description": "Run the store's tests"}),
        &tests,
        51_000,
    );
    runs(
        &mut desk,
        "t22",
        "Bash",
        json!({"command": "cargo clippy -p store -- -D warnings", "description": "Lint the store crate"}),
    );
    assert!(
        format!("{:?}", tour_row(&desk)).contains("Lint the store crate"),
        "the fleet row names the running command"
    );
    desk.show(screens, "chat.turns-live-run");
    desk.show(screens, "chat.turns-fleet-row-command");
    ran(
        &mut desk,
        "t22",
        "    Checking store v0.11.0\n    Finished `dev` profile in 4.2s",
        4_200,
    );
    step(
        &mut desk,
        "t23",
        "Bash",
        json!({"command": "git status --short", "description": "Check the working tree"}),
        "",
        40,
    );
    desk.w.advance(2_000);
    desk.agent_does(&[
        text("The store's 48 tests pass, the lint is clean and the working tree has no changes."),
        Step::TurnEnd,
    ]);

    let turns = lines(&desk);
    assert_eq!(turns.len(), 2);
    feed(&mut desk, FeedAct::Turn(turns[0]));
    desk.show(screens, "chat.turns-turn-opened");
    feed(&mut desk, FeedAct::Turn(turns[0]));
    feed(&mut desk, FeedAct::Turn(turns[1]));
    feed(&mut desk, FeedAct::Run("t23".to_owned()));
    feed(&mut desk, FeedAct::Detail("t21".to_owned()));
    desk.show(screens, "chat.turns-run-opened");
    feed(&mut desk, FeedAct::Detail("t21".to_owned()));
    feed(&mut desk, FeedAct::Run("t23".to_owned()));
    feed(&mut desk, FeedAct::Turn(turns[1]));

    desk.w.advance(60_000);
    desk.say("Draft the release notes for 0.11.");
    desk.agent_does(&[text("Reading what changed since 0.10.2.")]);
    desk.say("Mention the store reset too.");
    let queued = pane(&desk).composer.queue.first().cloned();
    let send_now = queued.expect("it waits behind the turn").send_now;
    press(&mut desk, &send_now);
    step(
        &mut desk,
        "t33",
        "Bash",
        json!({"command": "git log --oneline v0.10.2..HEAD", "description": "List the changes since 0.10.2"}),
        "9f1c2ab Fold finished turns on every client\n3b7d0e4 Page chats by outline entries\n51aa6c9 Reset every store",
        900,
    );
    desk.w.advance(35_000);
    desk.agent_does(&[
        text("Drafted the notes: folded turns, paging by entries, and the store reset each get a paragraph."),
        Step::TurnEnd,
    ]);
    // The steer folds with its turn, a bubble of its own above the line.
    let rows = pane(&desk).rows.iter();
    let steered = rows.filter(|row| row.id.starts_with("steered:")).count();
    assert_eq!(steered, 1, "the steer is in the turn");
    desk.show(screens, "chat.turns-steer");

    desk.w.advance(60_000);
    desk.say("Start the nightly build in the background.");
    step(
        &mut desk,
        "t61",
        "Bash",
        json!({"command": "scripts/nightly", "description": "Run the nightly build", "run_in_background": true}),
        "Command running in background with ID: nightly",
        300,
    );
    says(&desk, json!({"type": "job_started", "id": "nightly"}));
    // What the job runs, as the provider lists it.
    let nightly = wire::BackgroundJob {
        key: "nightly".to_owned(),
        item_key: "t61".to_owned(),
        command: "scripts/nightly".to_owned(),
        kind: wire::BackgroundKind::Shell as i32,
        started_at_ms: STARTED_MS + 280_000,
        ..Default::default()
    };
    let stands = wire::Snapshot {
        jobs: Some(wire::BackgroundJobs {
            known: true,
            jobs: vec![nightly],
        }),
        ..Default::default()
    };
    desk.studio.agent_stands(&desk.agent, &stands);
    desk.w.advance(2_700);
    desk.agent_does(&[
        text("The nightly build is running in the background; I'll say when it finishes."),
        Step::TurnEnd,
    ]);
    let card = pane(&desk)
        .card
        .as_ref()
        .expect("the chat has its overview");
    assert_eq!(card.live, Some(LiveWork::Background(1)), "one job runs");
    desk.show(screens, "chat.turns-background-running");

    desk.w.advance(5 * 60_000);
    says(
        &desk,
        json!({"type": "job_ended", "id": "nightly", "reported": true}),
    );
    desk.agent_does(&[text("The nightly build finished: all 214 tests passed.")]);
    desk.w.advance(2_000);
    desk.agent_does(&[Step::TurnEnd]);
    desk.show(screens, "chat.turns-background-turn");

    desk.w.advance(60_000);
    desk.say("Tidy the stale fixtures.");
    step(
        &mut desk,
        "t82",
        "Grep",
        json!({"pattern": "recorded_old_prompt"}),
        "",
        1_000,
    );
    desk.agent_does(&[text("Looking for fixtures nothing reads.")]);
    desk.w.advance(3_000);
    desk.agent_does(&[Step::Exit { code: 1 }]);
    assert_eq!(ending(&desk), Some(TurnEnding::Exited));
    desk.show(screens, "chat.turns-folded");
}

/// An agent nobody has prompted, and then half way through a long turn.
fn survey(screens: &Screens) {
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    let tour = studio.agent("turns-tour");
    studio.say(&tour, "How does the journal rotate its files?");
    studio.agent_says(&tour, "The journal rotates when a file passes 64 MB.");
    let quiet = studio.agent("readme-check");
    let mut desk = Desk::with(w, studio, studio, quiet);
    desk.go(DeskIntent::OpenChat(desk.chat.clone()));
    assert!(pane(&desk).rows.is_empty(), "nobody has prompted it");
    desk.show(screens, "chat.turns-empty");

    // The turn goes on while the app is away, so it opens on its newest
    // work with what came before folded.
    desk.app = desk.w.relaunch(desk.app);
    long_turn(&mut desk);
    desk.go(DeskIntent::OpenChat(desk.chat.clone()));
    let earlier = pane(&desk).rows.iter().find_map(|row| match row.kind {
        RowKind::EarlierWork { turn, .. } => Some(turn),
        _ => None,
    });
    let earlier = earlier.expect("its earlier work is folded to a row");
    desk.show(screens, "chat.turns-live-mid-way");
    feed(&mut desk, FeedAct::Turn(earlier));
    desk.show(screens, "chat.turns-earlier-opened");
}

/// Words between groups of README reads, a crate's name each, then the
/// links checked.
const SURVEY: &[&str] = &[
    "> Starting with the journal and the store.",
    "journal",
    "store",
    "wire",
    "interpret",
    "settings",
    "> Now the views every client shares.",
    "ui-state",
    "ui-view",
    "ui-runtime",
    "app-runtime",
    "app-ffi",
    "> Next, the daemon and what it runs.",
    "daemon-core",
    "node",
    "relay",
    "supervise",
    "provider-fakes",
    "> Then the clients.",
    "tui",
    "shot",
    "app-jni",
    "ios-tools",
    "browser",
    "> The test harnesses come last.",
    "testnet",
    "net-harness",
    "models",
    "fixtures",
    "bench",
    "> And the odds and ends.",
    "credentials",
    "telemetry",
    "platform",
    "dump",
    "repro",
    "> Every README is read; checking their links now.",
];

/// The quiet agent's long turn, which is still checking the links.
fn long_turn(desk: &mut Desk) {
    let asked = "Read every crate's README and check their links.";
    desk.studio.say(&desk.agent, asked);
    for (at, item) in SURVEY.iter().enumerate() {
        desk.w.advance(5_000);
        match item.strip_prefix("> ") {
            Some(words) => desk.agent_does(&[text(words)]),
            None => {
                let input = json!({"file_path": format!("crates/{item}/README.md")});
                step(desk, &format!("s{at:02}"), "Read", input, "", 400);
            }
        }
    }
    runs(
        desk,
        "s38",
        "Bash",
        json!({"command": "scripts/check-links crates/*/README.md", "description": "Check every README's links"}),
    );
}

fn feed(desk: &mut Desk, act: FeedAct) {
    let chat = desk.chat.clone();
    desk.go(Act::Feed(chat, act));
}

fn pane(desk: &Desk) -> &ChatPane {
    &desk.app.screen().chats[&desk.chat]
}

fn press(desk: &mut Desk, offer: &Offer) {
    desk.app.press(offer);
    desk.w.settle();
}

/// The turns its finished turns' lines name, oldest first.
fn lines(desk: &Desk) -> Vec<u64> {
    let rows = pane(desk).rows.iter();
    rows.filter_map(|row| match &row.kind {
        RowKind::TurnLine(line) => Some(line.turn),
        _ => None,
    })
    .collect()
}

/// How the newest finished turn ended.
fn ending(desk: &Desk) -> Option<TurnEnding> {
    let rows = pane(desk).rows.iter();
    let mut ended = rows.filter_map(|row| match &row.kind {
        RowKind::TurnLine(line) => Some(line.outcome),
        _ => None,
    });
    ended.next_back()
}

/// What the list of agents says of the tour's agent.
fn tour_row(desk: &Desk) -> &SecondLine {
    let mut rows = desk.app.screen().agents.iter();
    let row = rows.find(|row| row.row.card.agent == desk.agent);
    &row.expect("the agent is listed").row.second_line
}

/// The agent says this, as one message of its turn.
fn text(words: &str) -> Step {
    Step::Text {
        chunks: vec![words.to_owned()],
    }
}

/// The agent's provider says this fact, between the steps it plays. The
/// ids given here are the story's own, apart from the provider's
/// (`tool:3`, `text:4`).
fn says(desk: &Desk, fact: Value) {
    desk.studio.says(&desk.agent, fact);
}

/// The agent starts a tool and it runs until it is said to have returned.
fn runs(desk: &mut Desk, id: &str, name: &str, input: Value) {
    says(
        desk,
        json!({"type": "tool", "id": id, "name": name, "input": input}),
    );
    desk.w.settle();
}

/// The tool returns after `ms`, having printed `output`.
fn ran(desk: &mut Desk, id: &str, output: &str, ms: i64) {
    desk.w.advance(ms);
    says(
        desk,
        json!({"type": "tool_result", "id": id, "output": output}),
    );
    desk.w.settle();
}

/// A tool that runs for `ms` and returns.
fn step(desk: &mut Desk, id: &str, name: &str, input: Value, output: &str, ms: i64) {
    runs(desk, id, name, input);
    ran(desk, id, output, ms);
}
