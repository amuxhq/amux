//! An agent's chat, and the review and files beside it.

use app_core::files::{FilesAct, FilesOf, FindAct, Finder, Listing};
use app_core::kit::{ChatId, Kind};
use app_core::review::ReviewAct;
use app_core::{Act, FieldId, ReviewRowOf};
use app_world::{Machine, Step, Tool, ToolClass, World};
use crossterm::event::KeyCode;
use serde_json::json;
use tui::Theme;
use ui_format::LineKind;
use ui_state::AgentKey;
use wire::claude_ask::Body as Ask;
use wire::{
    AgentCapabilities, AgentSettings, BackgroundJob, BackgroundJobs, BackgroundKind, Catalogue,
    ClaudePermissionAsk, ClaudeSnapshot, ClaudeToolInput, OfferedCommand, OfferedModel,
    OfferedPermission, Question, QuestionAsk, QuestionOption, SignIn, SignInState, Snapshot,
    TaskList, TaskListEntry, TaskListStatus,
};

use super::Shown;
use super::world::{command, edit, lonely, read, term, text};
use crate::seen::Seen;

const ASKED: &str = "Make the relay retry after a dropped link, a few times with a backoff.";

/// The relay's code as it was committed, then as the agent left it: a
/// retry loop in the middle of a long file, a test changed, a file added.
fn relay(here: Machine) {
    here.write("relay/src/link.rs", &link(false));
    here.write(
        "relay/tests/link.rs",
        "#[test]\nfn dials_once() {\n    assert!(dial().is_ok());\n}\n",
    );
    here.write(
        "relay/README.md",
        "# relay\n\nForwards packets between paired devices.\n",
    );
    here.repo("relay");
    agent_changes(here);
}

fn agent_changes(here: Machine) {
    here.write("relay/src/link.rs", &link(true));
    here.write(
        "relay/tests/link.rs",
        "#[test]\nfn dials_again_after_a_drop() {\n    assert!(dial_with_retries(3).is_ok());\n}\n",
    );
    here.write(
        "relay/src/backoff.rs",
        "/// How long to wait before the next dial.\npub fn backoff(attempt: u32) -> Duration {\n    Duration::from_millis(100 << attempt.min(6))\n}\n",
    );
}

/// The relay's link: forty lines of a struct, then its dial.
fn link(retries: bool) -> String {
    let mut out = String::from("use std::time::Duration;\n\npub struct Link {\n");
    for n in 0..20 {
        out.push_str(&format!("    field_{n}: u32,\n"));
    }
    out.push_str("}\n\nimpl Link {\n");
    for n in 0..12 {
        out.push_str(&format!(
            "    pub fn field_{n}(&self) -> u32 {{\n        self.field_{n}\n    }}\n"
        ));
    }
    out.push_str("    pub fn connect(&mut self) -> Result<(), Error> {\n");
    if retries {
        out.push_str(
            "        for attempt in 0..self.retries {\n            if self.dial().is_ok() {\n                return Ok(());\n            }\n            sleep(backoff(attempt));\n        }\n        Err(Error::Unreachable)\n",
        );
    } else {
        out.push_str("        self.dial()?;\n        Ok(())\n");
    }
    out.push_str("    }\n}\n");
    out
}

/// A world with the relay on the studio and an agent working in it, its
/// chat open at the terminal.
fn in_relay(theme: Theme) -> (Seen, AgentKey) {
    let mut w = World::new(1);
    let here = w.machine("studio");
    relay(here);
    let agent = here.agent_in("fix-relay", "~/relay");
    let mut seen = term(w, here, theme);
    seen.open(&agent);
    (seen, agent)
}

/// An agent at the terminal's own device, its chat open, the relay its
/// folder but nothing changed in it yet.
fn before_changes(theme: Theme) -> (Seen, AgentKey) {
    let mut w = World::new(1);
    let here = w.machine("studio");
    here.write("relay/src/link.rs", &link(false));
    here.write("relay/README.md", "# relay\n");
    here.repo("relay");
    let agent = here.agent_in("fix-relay", "~/relay");
    let mut seen = term(w, here, theme);
    seen.open(&agent);
    (seen, agent)
}

/// A turn that read, ran and changed things, and said what it did.
fn a_turn(seen: &mut Seen, agent: &AgentKey) {
    seen.here.say(agent, ASKED);
    seen.here.agent_does(
        agent,
        &[
            text("I'll start with where the link dials."),
            read("relay/src/link.rs"),
            edit("relay/src/link.rs", "        self.dial()?;\n", "        for attempt in 0..self.retries {\n"),
            command("cargo test -p relay", "test result: ok. 12 passed; 0 failed"),
            text("The link now dials up to `retries` times, waiting longer after each failure. The relay's tests pass."),
            Step::TurnEnd,
        ],
    );
    seen.w.settle();
}

/// A step that runs until something lets it go, which nothing here does.
fn running(name: &str, input: serde_json::Value) -> Step {
    Step::Tool(Tool {
        name: Some(name.to_owned()),
        class: ToolClass::Consequential,
        input: Some(input),
        outcome: provider_script::Outcome::default(),
        wait_for: Some("never".into()),
    })
}

fn stands(seen: &Seen, agent: &AgentKey, snapshot: &Snapshot) {
    seen.here.agent_stands(agent, snapshot);
}

/// What Claude offers to be set to, and the commands it takes.
fn offers() -> Catalogue {
    let model = |value: &str, name: &str, efforts: &[&str]| OfferedModel {
        value: value.to_owned(),
        display_name: name.to_owned(),
        efforts: efforts.iter().map(|one| (*one).to_owned()).collect(),
        ..Default::default()
    };
    let permission = |value: &str, name: &str, never_asks: bool| OfferedPermission {
        value: value.to_owned(),
        display_name: name.to_owned(),
        normal: value == "default",
        never_asks,
        ..Default::default()
    };
    let command = |name: &str, hint: &str, description: &str, source: &str| OfferedCommand {
        name: name.to_owned(),
        argument_hint: hint.to_owned(),
        description: description.to_owned(),
        source: source.to_owned(),
    };
    Catalogue {
        models: vec![
            model("opus", "Opus", &["low", "medium", "high"]),
            model("sonnet", "Sonnet", &["low", "medium", "high"]),
            model("haiku", "Haiku", &[]),
        ],
        permissions: vec![
            permission("default", "Ask first", false),
            permission("acceptEdits", "Accept edits", false),
            permission("bypassPermissions", "Full access", true),
        ],
        commands: vec![
            command("clear", "", "Clear the conversation and start afresh", ""),
            command(
                "compact",
                "[instructions]",
                "Summarise the conversation to free context",
                "",
            ),
            command("context", "", "Show what fills the context window", ""),
            command("cost", "", "Show what this session has cost", ""),
            command("init", "", "Write a CLAUDE.md for this repository", ""),
            command("release-notes", "", "Show what changed in this version", ""),
            command(
                "resume",
                "[conversation]",
                "Go back to an earlier conversation",
                "",
            ),
            command("review", "[pr]", "Review a pull request", ""),
            command(
                "ship:release",
                "<version>",
                "Tag, build and publish a release",
                "ship",
            ),
            command(
                "ship:revert",
                "<sha>",
                "Revert a landed change and say why",
                "ship",
            ),
        ],
        ..Default::default()
    }
}

/// The agent runs on these settings.
fn runs_on(seen: &Seen, agent: &AgentKey, model: &str, effort: &str, permission: &str) {
    let settings = AgentSettings {
        model: Some(model.to_owned()),
        effort: Some(effort.to_owned()),
        permission: Some(permission.to_owned()),
        mode: None,
    };
    let mut snapshot = Snapshot::default();
    snapshot.status_mut().settings = Some(settings);
    stands(seen, agent, &snapshot);
}

fn with_offers(seen: &mut Seen, agent: &AgentKey, permission: &str) {
    seen.here.agent_offers(agent, &offers());
    runs_on(seen, agent, "opus", "high", permission);
    seen.w.settle();
}

// --- chats ------------------------------------------------------------------

/// The terminal follows every listed agent's session from when it is
/// listed: holding the first one back is what leaves the chat with
/// nothing of it held.
pub fn loading(theme: Theme) -> Shown {
    let mut seen = lonely(theme);
    let here = seen.here;
    let held = seen.w.hold_request(&seen.app, Kind::Session, here);
    let agent = seen.agent("fix-relay");
    seen.here.say(&agent, ASKED);
    seen.here.agent_says(&agent, "Done.");
    seen.open(&agent);
    Shown::from(seen).keeping(held)
}

pub fn working(theme: Theme) -> Shown {
    let (mut seen, agent) = in_relay(theme);
    seen.here.say(&agent, ASKED);
    seen.here.agent_does(
        &agent,
        &[
            text("I'll start with where the link dials, then run the relay's tests."),
            read("relay/src/link.rs"),
            edit("relay/src/link.rs", "        self.dial()?;\n", "        for attempt in 0..self.retries {\n"),
            running("Bash", json!({ "command": "cargo test -p relay", "description": "Runs the relay's tests" })),
        ],
    );
    seen.w.advance(12_000);
    seen.into()
}

pub fn conversation(theme: Theme) -> Shown {
    let (mut seen, agent) = in_relay(theme);
    a_turn(&mut seen, &agent);
    seen.here
        .say(&agent, "How long does it wait in all, at most?");
    seen.here.agent_does(
        &agent,
        &[
            read("relay/src/backoff.rs"),
            text("With three retries it waits 100, 200 and 400 ms: 700 ms at most before it gives up."),
            Step::TurnEnd,
        ],
    );
    seen.w.settle();
    seen.into()
}

/// Every form of markdown, as the shared gallery lists them.
const MARKDOWN: &str = "Here is every form a reply can take.\n\n\
**Bold**, *italic*, ***both***, ~~struck~~, `inline code` and a [link](https://amux.sh).\n\n\
---\n\n\
# A heading\n\n## A smaller heading\n\n### Smaller still\n\n\
- a list\n- of points\n  - one inside another\n\n\
1. numbered\n2. in order\n\n\
- [x] a task done\n- [ ] a task to do\n\n\
> A quote, which can run on over more than one line when it has a great deal to say about something.\n\n\
| Retry | Wait | Total |\n|---:|:---|---|\n| 1 | 100 ms | 100 ms |\n| 2 | 200 ms | 300 ms |\n| 3 | 400 ms | 700 ms |\n\n\
```rust\nfn backoff(attempt: u32) -> Duration {\n    Duration::from_millis(100 << attempt.min(6))\n}\n```\n\n\
```\nrelay/src/link.rs:41: for attempt in 0..self.retries {\nrelay/src/link.rs:42:     if self.dial().is_ok() {\n```\n\n\
A hard-wrapped file\nkeeps its lines\nas they were written.";

pub fn markdown(theme: Theme) -> Shown {
    let (mut seen, agent) = chatting(theme);
    seen.here
        .say(&agent, "Show me every form of markdown you can write.");
    seen.here.agent_says(&agent, MARKDOWN);
    seen.w.settle();
    seen.into()
}

pub fn formatted(theme: Theme) -> Shown {
    let (mut seen, agent) = chatting(theme);
    with_offers(&mut seen, &agent, "bypassPermissions");
    seen.here
        .say(&agent, "Show me every form of markdown you can write.");
    seen.here.agent_says(&agent, MARKDOWN);
    seen.w.settle();
    seen.into()
}

fn chatting(theme: Theme) -> (Seen, AgentKey) {
    let mut seen = lonely(theme);
    let agent = seen.agent("fix-relay");
    seen.open(&agent);
    (seen, agent)
}

fn option(label: &str, description: &str) -> QuestionOption {
    QuestionOption {
        label: label.to_owned(),
        description: description.to_owned(),
        ..Default::default()
    }
}

pub fn asking(theme: Theme) -> Shown {
    let (mut seen, agent) = in_relay(theme);
    seen.here.say(&agent, ASKED);
    seen.here.agent_does(&agent, &[read("relay/src/link.rs")]);
    let mut sqlite = option("SQLite", "One file beside the daemon; what the tests use.");
    sqlite.recommended = true;
    let question = Question {
        header: "Store".to_owned(),
        question: "Where should the relay keep its retry budget?".to_owned(),
        options: vec![
            sqlite,
            option("Postgres", "The shared database the cloud runs."),
        ],
        allow_other: true,
        ..Default::default()
    };
    let ask = Ask::Question(QuestionAsk {
        questions: vec![question],
    });
    seen.here.agent_asks(&agent, "store", ask);
    seen.w.advance(600);
    seen.into()
}

/// A parent at work with four subagents inside it: two running, one
/// asking and one done.
fn parent(theme: Theme) -> (Seen, AgentKey, Vec<AgentKey>) {
    let (mut seen, agent) = in_relay(theme);
    seen.here.say(
        &agent,
        "Find every place the relay dials, and check each retries.",
    );
    seen.here
        .agent_does(&agent, &[text("I'll split this four ways.")]);
    let mut children = Vec::new();
    for child in ["link-dial", "relay-accept", "phone-wake", "cloud-connect"] {
        children.push(seen.here.starts_inside(&agent, child));
    }
    let say = |seen: &Seen, child: &str, words: &str| {
        seen.here.says(&agent, json!({ "type": "sub_text", "child": child, "id": format!("{child}-said"), "delta": words }));
        seen.here.says(
            &agent,
            json!({ "type": "sub_text_done", "child": child, "id": format!("{child}-said") }),
        );
    };
    say(&seen, "link-dial", "Reading relay/src/link.rs.");
    say(&seen, "relay-accept", "Reading relay/src/accept.rs.");
    seen.here.asks_inside(&agent, "phone-wake", "wake-ask");
    say(
        &seen,
        "cloud-connect",
        "cloud/src/connect.rs dials once and gives up; it needs the same loop.",
    );
    seen.here.ends_inside(&agent, "cloud-connect");
    seen.w.settle();
    (seen, agent, children)
}

/// The world's agents name no subagent on the call that started it, so
/// no row folds the calls together: the nearest is the parent with its
/// overview open, listing the four.
pub fn subagents(theme: Theme) -> Shown {
    let (mut seen, _, _) = parent(theme);
    seen.ctrl('o');
    seen.into()
}

pub fn subagent(theme: Theme) -> Shown {
    let (mut seen, _, children) = parent(theme);
    seen.fleet(app_core::fleet::FleetAct::Open(children[0].clone()));
    seen.into()
}

const PLAN: &str = "## Plan: retries on the relay's link\n\n\
1. **Dial in a loop.** `Link::connect` tries `retries` times (three by default) instead of once.\n\
2. **Back off.** A new `backoff(attempt)` waits 100 ms, doubling each time, at most 6.4 s.\n\
3. **Give up plainly.** After the last try it returns `Error::Unreachable`, which the phone already words.\n\
4. **Test it.** `dials_again_after_a_drop` drops the first two dials and expects the third to hold.\n\n\
Nothing outside `relay/` changes.";

pub fn plan(theme: Theme) -> Shown {
    let (mut seen, agent) = in_relay(theme);
    seen.here.say(&agent, ASKED);
    seen.here
        .agent_does(&agent, &[read("relay/src/link.rs"), text(PLAN)]);
    let ask = Ask::Plan(wire::PlanAsk {
        choices: vec![
            wire::PlanChoice::Start as i32,
            wire::PlanChoice::StartSwitching as i32,
            wire::PlanChoice::KeepPlanning as i32,
        ],
        switch_permission: "acceptEdits".to_owned(),
    });
    seen.here.agent_asks(&agent, "plan", ask);
    seen.w.advance(600);
    seen.into()
}

/// A turn at work, and two more prompts typed behind it.
fn queued_behind(theme: Theme) -> Seen {
    let (mut seen, agent) = in_relay(theme);
    seen.here.say(&agent, ASKED);
    seen.here.agent_does(
        &agent,
        &[
            text("I'll start with where the link dials."),
            running("Bash", json!({ "command": "cargo test -p relay", "description": "Runs the relay's tests" })),
        ],
    );
    seen.typed("And log each retry at debug level.");
    seen.code(KeyCode::Enter);
    seen.typed("Then update the README.");
    seen.code(KeyCode::Enter);
    seen
}

pub fn queued(theme: Theme) -> Shown {
    queued_behind(theme).into()
}

/// The world runs Claude and Codex, not ACP agents: these are the nearest
/// a Claude agent comes.
pub fn acp(theme: Theme) -> Shown {
    let (mut seen, agent) = in_relay(theme);
    a_turn(&mut seen, &agent);
    seen.into()
}

pub fn acp_permission(theme: Theme) -> Shown {
    let (mut seen, agent) = in_relay(theme);
    seen.here.say(&agent, ASKED);
    let ask = ClaudePermissionAsk {
        tool_name: "Edit".to_owned(),
        input: Some(ClaudeToolInput {
            subject: "relay/src/link.rs".to_owned(),
            of: Some(wire::claude_tool_input::Of::Edit(wire::EditInput {
                replacements: vec![wire::Replacement {
                    old: "        self.dial()?;\n".to_owned(),
                    new: "        for attempt in 0..self.retries {\n            if self.dial().is_ok() {\n                return Ok(());\n            }\n            sleep(backoff(attempt));\n        }\n".to_owned(),
                }],
                ..Default::default()
            })),
        }),
        ..Default::default()
    };
    seen.here.agent_asks(&agent, "edit", Ask::Permission(ask));
    seen.w.advance(600);
    seen.into()
}

/// A form of the agent's own, as a tool server's form is drawn.
pub fn acp_form(theme: Theme) -> Shown {
    let (mut seen, agent) = in_relay(theme);
    seen.here.say(&agent, ASKED);
    let schema = r#"{"type":"object","required":["retries"],"properties":{
        "retries":{"type":"integer","default":3,"maximum":10,"title":"Retries"},
        "backoff":{"enum":["doubling","fixed"],"title":"Backoff"},
        "log":{"type":"boolean","default":true,"title":"Log each retry"}}}"#;
    let ask = Ask::Form(wire::FormAsk {
        server: "relay-tools".to_owned(),
        message: "How should the relay retry?".to_owned(),
        schema_json: schema.as_bytes().to_vec(),
    });
    seen.here.agent_asks(&agent, "form", ask);
    seen.w.advance(600);
    seen.into()
}

pub fn acp_queued(theme: Theme) -> Shown {
    queued_behind(theme).into()
}

pub fn acp_ended(theme: Theme) -> Shown {
    exited(theme)
}

pub fn away(theme: Theme) -> Shown {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    w.pair(studio, laptop);
    relay(studio);
    let agent = studio.agent_in("fix-relay", "~/relay");
    let mut seen = term(w, laptop, theme);
    seen.w.settle();
    seen.open(&agent);
    studio.say(&agent, ASKED);
    studio.agent_says(
        &agent,
        "The link now dials up to three times. The relay's tests pass.",
    );
    seen.w.settle();
    seen.w.cut(studio, laptop);
    seen.w.advance(60_000);
    seen.typed("Now make the phone say when it is retrying.");
    seen.code(KeyCode::Enter);
    seen.into()
}

pub fn exited(theme: Theme) -> Shown {
    let (mut seen, agent) = in_relay(theme);
    a_turn(&mut seen, &agent);
    seen.here.say(&agent, "That's all, thanks.");
    seen.here
        .agent_does(&agent, &[text("You're welcome."), Step::Exit { code: 0 }]);
    seen.w.advance(5_000);
    seen.into()
}

pub fn signed_out(theme: Theme) -> Shown {
    let (mut seen, agent) = in_relay(theme);
    seen.here.say(&agent, ASKED);
    let snapshot = Snapshot {
        sign_in: Some(SignIn {
            state: SignInState::Failed as i32,
            account: String::new(),
            message: "OAuth token has expired".to_owned(),
        }),
        ..Default::default()
    };
    stands(&seen, &agent, &snapshot);
    seen.here.agent_does(&agent, &[Step::TurnEnd]);
    seen.w.settle();
    seen.into()
}

/// An agent with tasks, background jobs and a subagent, its overview open.
fn overview_open(theme: Theme) -> Seen {
    let (mut seen, agent) = in_relay(theme);
    seen.here.say(&agent, ASKED);
    seen.here.agent_does(
        &agent,
        &[text("Three things to do; the relay is serving meanwhile.")],
    );
    let job = |key: &str, command: &str, started: i64| BackgroundJob {
        key: key.to_owned(),
        command: command.to_owned(),
        kind: BackgroundKind::Shell as i32,
        started_at_ms: started,
        ..Default::default()
    };
    let now = seen.now();
    let task = |n: u32, subject: &str, status: TaskListStatus| TaskListEntry {
        id: n.to_string(),
        subject: subject.to_owned(),
        status: status as i32,
        ..Default::default()
    };
    let body = ClaudeSnapshot {
        tasks: Some(TaskList {
            known: true,
            entries: vec![
                task(1, "Dial in a loop", TaskListStatus::Completed),
                task(2, "Back off between dials", TaskListStatus::InProgress),
                task(3, "Test a dropped link", TaskListStatus::Pending),
            ],
        }),
        ..Default::default()
    };
    let snapshot = Snapshot {
        jobs: Some(BackgroundJobs {
            known: true,
            jobs: vec![
                job("serve", "cargo run -p relay -- serve", now - 300_000),
                job("watch", "cargo watch -x 'test -p relay'", now - 120_000),
            ],
        }),
        capabilities: Some(Box::new(AgentCapabilities {
            stops_job: true,
            ..Default::default()
        })),
        body: prost::Message::encode_to_vec(&body),
        ..Default::default()
    };
    stands(&seen, &agent, &snapshot);
    seen.here.starts_inside(&agent, "check-phone");
    seen.w.settle();
    seen.ctrl('o');
    seen
}

pub fn overview(theme: Theme) -> Shown {
    overview_open(theme).into()
}

pub fn overview_stop(theme: Theme) -> Shown {
    let mut seen = overview_open(theme);
    if seen.find("cargo watch").is_some() {
        seen.click_on("cargo watch");
    }
    seen.into()
}

/// The terminal has no picker for the model, effort or permission: the
/// composer's edge says them, and Shift+Tab steps the permission on.
pub fn settings(theme: Theme) -> Shown {
    let (mut seen, agent) = in_relay(theme);
    a_turn(&mut seen, &agent);
    with_offers(&mut seen, &agent, "default");
    seen.code(KeyCode::BackTab);
    seen.into()
}

fn with_commands(theme: Theme) -> Seen {
    let (mut seen, agent) = in_relay(theme);
    a_turn(&mut seen, &agent);
    with_offers(&mut seen, &agent, "default");
    seen
}

pub fn commands(theme: Theme) -> Shown {
    let mut seen = with_commands(theme);
    seen.typed("/");
    seen.into()
}

pub fn commands_typed(theme: Theme) -> Shown {
    let mut seen = with_commands(theme);
    seen.typed("/re");
    seen.into()
}

pub fn permissions(theme: Theme) -> Shown {
    let (mut seen, agent) = in_relay(theme);
    a_turn(&mut seen, &agent);
    with_offers(&mut seen, &agent, "bypassPermissions");
    seen.into()
}

// --- review -----------------------------------------------------------------

fn review(seen: &mut Seen, act: ReviewAct) {
    let chat = seen.chat().expect("a chat is open");
    seen.send(Act::Review(chat, act));
}

/// The key of the review's first line that reads so, `+` added, `-`
/// removed.
fn line(seen: &Seen, chat: &ChatId, reads: &str) -> String {
    let rows = seen.app.screen().chats[chat].review.iter();
    let mut found = rows.filter_map(|row| match &row.of {
        ReviewRowOf::Line(line) => {
            let sign = match line.kind {
                LineKind::Added => '+',
                LineKind::Removed => '-',
                LineKind::Context => ' ',
            };
            (format!("{sign}{}", line.text) == reads).then(|| row.key.clone())
        }
        _ => None,
    });
    found
        .next()
        .unwrap_or_else(|| panic!("{reads:?} is not on the review"))
}

/// Writes a comment on the line that reads so, and saves it.
fn comment(seen: &mut Seen, reads: &str, words: &str) {
    let chat = seen.chat().expect("a chat is open");
    let row = line(seen, &chat, reads);
    review(seen, ReviewAct::CommentOn(row));
    seen.app
        .type_into(&FieldId::ReviewComment(chat.clone()), words);
    let shown = seen.app.screen().chats[&chat].parts.review.clone();
    let page = shown.and_then(|shown| shown.page);
    let save = page
        .and_then(|page| page.writing)
        .map(|writing| writing.save);
    if let Some(save) = save {
        seen.app.press(&save);
    }
    seen.w.settle();
}

/// The review open with the window to itself.
fn reviewing(theme: Theme) -> (Seen, AgentKey) {
    let (mut seen, agent) = in_relay(theme);
    a_turn(&mut seen, &agent);
    seen.chord('r');
    seen.w.settle();
    seen.press('f');
    (seen, agent)
}

pub fn review_page(theme: Theme) -> Shown {
    let (mut seen, _) = reviewing(theme);
    comment(
        &mut seen,
        "+    Duration::from_millis(100 << attempt.min(6))",
        "Cap the wait: 6.4 s is long for a phone.",
    );
    seen.into()
}

/// The review with the window to itself: the change's files beside the
/// diff, each with the functions and types changed in it.
pub fn review_full(theme: Theme) -> Shown {
    let (mut seen, _) = reviewing(theme);
    comment(
        &mut seen,
        "+    Duration::from_millis(100 << attempt.min(6))",
        "Cap the wait: 6.4 s is long for a phone.",
    );
    seen.press('f');
    seen.into()
}

pub fn review_since_last(theme: Theme) -> Shown {
    let (mut seen, agent) = reviewing(theme);
    comment(
        &mut seen,
        "+    Duration::from_millis(100 << attempt.min(6))",
        "Cap the wait: 6.4 s is long for a phone.",
    );
    seen.code(KeyCode::Esc);
    seen.code(KeyCode::Esc);
    seen.code(KeyCode::Enter);
    seen.w.settle();
    seen.here.write(
        "relay/src/backoff.rs",
        "/// How long to wait before the next dial, at most 1.6 s.\npub fn backoff(attempt: u32) -> Duration {\n    Duration::from_millis(100 << attempt.min(4))\n}\n",
    );
    seen.here.agent_says(&agent, "Capped at 1.6 s.");
    seen.chord('r');
    seen.w.settle();
    seen.press('f');
    comment(
        &mut seen,
        "+    Duration::from_millis(100 << attempt.min(4))",
        "Good.",
    );
    seen.into()
}

pub fn review_drafts_stale(theme: Theme) -> Shown {
    let (mut seen, agent) = reviewing(theme);
    comment(
        &mut seen,
        "+    Duration::from_millis(100 << attempt.min(6))",
        "Cap the wait: 6.4 s is long for a phone.",
    );
    seen.here.write(
        "relay/README.md",
        "# relay\n\nForwards packets between paired devices, retrying a dropped link.\n",
    );
    seen.here.agent_says(&agent, "README updated too.");
    seen.w.advance(2_000);
    seen.into()
}

pub fn review_empty(theme: Theme) -> Shown {
    let (mut seen, agent) = before_changes(theme);
    seen.here.say(&agent, "Is there anything left to change?");
    seen.here.agent_says(&agent, "No: everything is committed.");
    seen.chord('r');
    seen.w.settle();
    seen.press('f');
    seen.into()
}

/// The terminal opens no review round from the chat: what the chat shows
/// of the review sent is the nearest.
pub fn review_round(theme: Theme) -> Shown {
    let (mut seen, agent) = reviewing(theme);
    comment(
        &mut seen,
        "+    Duration::from_millis(100 << attempt.min(6))",
        "Cap the wait: 6.4 s is long for a phone.",
    );
    seen.code(KeyCode::Esc);
    seen.code(KeyCode::Esc);
    seen.code(KeyCode::Enter);
    seen.w.settle();
    seen.here.agent_says(
        &agent,
        "Capped at 1.6 s: the wait stops doubling after the fourth try.",
    );
    seen.w.settle();
    seen.into()
}

pub fn review_offer(theme: Theme) -> Shown {
    let (mut seen, _) = reviewing(theme);
    let chat = seen.chat().expect("a chat is open");
    let row = line(&seen, &chat, "-        self.dial()?;");
    review(
        &mut seen,
        ReviewAct::Reading {
            at: Some(app_core::review::ReviewSpot { row, below: 8 }),
            files: vec!["src/link.rs".to_owned()],
            jump: 0,
        },
    );
    seen.into()
}

/// A search of the change, from `/`: the review takes the window, and the
/// column beside the diff lists the files, functions and lines found.
pub fn review_search(theme: Theme) -> Shown {
    let (mut seen, _) = reviewing(theme);
    seen.press('/');
    seen.typed("backoff");
    seen.w.settle();
    seen.into()
}

pub fn review_beside(theme: Theme) -> Shown {
    let (mut seen, agent) = in_relay(theme);
    a_turn(&mut seen, &agent);
    seen.chord('r');
    seen.w.settle();
    seen.into()
}

// --- files ------------------------------------------------------------------

fn files(seen: &mut Seen, act: FilesAct) {
    let chat = seen.chat().expect("a chat is open");
    seen.send(Act::Files(FilesOf::Agent(chat), act));
}

pub fn files_tree(theme: Theme) -> Shown {
    let (mut seen, agent) = in_relay(theme);
    a_turn(&mut seen, &agent);
    seen.chord('f');
    seen.w.settle();
    seen.click_on("▸ src/");
    seen.into()
}

pub fn files_full(theme: Theme) -> Shown {
    let (mut seen, agent) = in_relay(theme);
    a_turn(&mut seen, &agent);
    seen.chord('f');
    seen.w.settle();
    seen.press('f');
    let finder = Finder::In(Listing::Tree);
    files(&mut seen, FilesAct::Find(finder.clone(), FindAct::Open));
    let chat = seen.chat().expect("a chat is open");
    let of = FilesOf::Agent(chat);
    seen.app.write_over(&FieldId::FindFiles(of, finder), "link");
    seen.w.settle();
    seen.into()
}

pub fn files_offline(theme: Theme) -> Shown {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    w.pair(studio, laptop);
    relay(studio);
    let agent = studio.agent_in("fix-relay", "~/relay");
    let mut seen = term(w, laptop, theme);
    seen.w.settle();
    seen.open(&agent);
    seen.w.cut(studio, laptop);
    seen.w.advance(60_000);
    seen.chord('f');
    seen.w.settle();
    seen.into()
}

/// The world's home folders hold nothing amux cannot read: the nearest
/// is a home folder's tree with a folder open and one empty.
pub fn files_refused(theme: Theme) -> Shown {
    let mut w = World::new(1);
    let here = w.machine("studio");
    here.write("Documents/notes.md", "# notes\n");
    here.write("Projects/relay/README.md", "# relay\n");
    std::fs::create_dir_all(here.home().join("Music")).expect("a folder is made");
    let agent = here.agent("tidy-home");
    let mut seen = term(w, here, theme);
    seen.open(&agent);
    seen.chord('f');
    seen.w.settle();
    seen.click_on("▸ Projects/");
    seen.click_on("▸ Music/");
    seen.into()
}

pub fn file_page(theme: Theme) -> Shown {
    let (mut seen, agent) = in_relay(theme);
    a_turn(&mut seen, &agent);
    seen.chord('f');
    seen.w.settle();
    let link = ui_format::FileLink {
        path: "src/link.rs".to_owned(),
        line: Some(68),
        last_line: None,
    };
    files(&mut seen, FilesAct::Open { link, aside: true });
    seen.into()
}

// --- benchmark ----------------------------------------------------------------

/// A review of `files` files of `lines` changed lines each, open at full
/// size in a terminal `size` big: the review benchmark's world. Each file
/// keeps an unchanged head, then rewrites every other line, so the page
/// has hunks, gaps and code to walk.
pub fn big_review(files: usize, lines: usize, size: (u16, u16)) -> Seen {
    let mut w = World::new(1);
    let here = w.machine("studio");
    let body = |changed: bool| {
        let mut out = String::new();
        for n in 0..lines {
            let edited = changed && n % 2 == 1;
            let call = if edited { "dial_with_retries" } else { "dial" };
            out.push_str(&format!(
                "    let value_{n} = link.{call}(attempt_{n}, Duration::from_millis({n}));\n"
            ));
        }
        out
    };
    for f in 0..files {
        here.write(&format!("relay/src/part_{f}.rs"), &body(false));
    }
    here.repo("relay");
    for f in 0..files {
        here.write(&format!("relay/src/part_{f}.rs"), &body(true));
    }
    let agent = here.agent_in("fix-relay", "~/relay");
    let mut seen = term(w, here, Theme::default());
    seen.resize(size.0, size.1);
    seen.open(&agent);
    a_turn(&mut seen, &agent);
    seen
}
