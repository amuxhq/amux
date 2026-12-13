//! The Android app's fold of finished turns: one chat that ends a turn every
//! way a turn ends (`journeys/scripts/turns-tour.json`), drawn folded, with
//! one turn and one run opened, and the scenes on the way; then a chat
//! opened while a long turn runs (`journeys/scripts/turns-long.json`), its
//! earlier work one row until it is opened.
//!
//! The app names each row by its feed id, so a turn's line is
//! `chat.row.turn-line:<turn>`; the line itself is `chat.row.turn-line`.

use net_harness::door::Control;
use serde_json::json;

use super::android::AndroidJourney;
use super::common::*;
use super::driver::{Driver, Tab};
use super::phone::{Drawn, at_work, labelled};
use super::phone_stories::{back_to_row, photograph_running, queued, reopen, send};
use super::{Proved, negative_control, phase, quoted, reflected_once};

/// The overview's tab on the chat's edge, drawn while something is live.
const TAB: &str = "chat.tab";
/// What the tab says as it arrives, before it keeps only its handle.
const TAB_WORDS: &str = "chat.tab.words";
/// The first background job in the overview.
const JOB: &str = "chat.overview.job.0";
/// How long that job has run.
const JOB_AGE: &str = "chat.overview.job.0.age.volatile";
const ROTATE: &str = "How does the journal rotate its files?";
const ROTATED: &str = "Readers follow the sequence";
const FIRST_SAID: &str = "I'll start at the journal crate's entry point.";
const CHECKS: &str = "Run the store's checks.";
const LINTING: &str = "Lint the store crate";
const CHECKED: &str = "the working tree has no changes";
const NOTES: &str = "Draft the release notes for 0.11.";
const LOGGING: &str = "List the changes since 0.10.2";
const STEER: &str = "Mention the store reset too.";
const DRAFTED: &str = "the store reset each get a paragraph";
const SOAK: &str = "Soak the relay for an hour.";
const PUBLISH: &str = "Publish the notes.";
const REFUSED: &str = "Invalid API key";
const NIGHTLY: &str = "Start the nightly build in the background.";
const STARTED: &str = "running in the background";
const NIGHTLY_DONE: &str = "all 214 tests passed";
const TIDY: &str = "Tidy the stale fixtures.";
const TIDYING: &str = "Looking for fixtures nothing reads.";
const SURVEY: &str = "Read every crate's README and check their links.";
const SURVEY_FIRST: &str = "Starting with the journal and the store.";
const SURVEY_NEWEST: &str = "Every README is read; checking their links now.";
const SURVEYED: &str =
    "Thirty READMEs, every link sound; three say too little about what their crate is for.";
/// The running turn's earlier-work row, by its own tag.
const EARLIER: &str = "chat.row.earlier-work";

/// The chat at rest, showing every one of `words`.
fn at_rest(drawn: &Drawn, words: &[&str]) -> bool {
    !at_work(drawn) && words.iter().all(|said| labelled(drawn, said))
}

/// The row of turn `turn`'s line.
fn line(turn: u64) -> String {
    format!("chat.row.turn-line:{turn}")
}

/// Scrolls the feed from its top until the row `name` is drawn.
fn scroll_to(journey: &mut AndroidJourney, name: &str) -> Result<(), String> {
    journey.app(json!({"kind": "scroll", "identifier": "chat.feed", "direction": "top"}))?;
    for _ in 0..12 {
        if journey.elements()?.has(name) {
            return Ok(());
        }
        journey.app(json!({"kind": "scroll", "identifier": "chat.feed", "direction": "down"}))?;
    }
    Err(format!("{name} never came into view"))
}

pub(crate) fn fold_turns(journey: &mut AndroidJourney) -> Proved {
    journey.launch(super::phone::Launch::plain())?;
    super::phone_stories::pair_by_asking(journey, "desk")?;
    let tour = super::phone_stories::open_agent(journey, "tour")?;

    // A turn of reads between messages.
    send(journey, ROTATE)?;
    journey.wait(
        |drawn| at_rest(drawn, &[ROTATED]) && drawn.has(&line(1)),
        "the first turn folded",
    )?;

    // A run of described commands, live: its newest step by its
    // description, the command faint under it; the fleet row names it.
    send(journey, CHECKS)?;
    journey.wait(
        |drawn| {
            at_work(drawn)
                && labelled(drawn, LINTING)
                && labelled(drawn, "$ cargo clippy -p store -- -D warnings")
        },
        "the lint running",
    )?;
    reopen(journey, &tour, |drawn| {
        at_work(drawn) && labelled(drawn, LINTING)
    })?;
    photograph_running(journey, "live-run")?;
    journey.back()?;
    back_to_row(journey, &tour, |drawn| {
        !drawn.has("chat.field") && labelled(drawn, LINTING)
    })?;
    journey.reduce_motion(true)?;
    journey.screen("fleet-row-command", &[])?;
    journey.reduce_motion(false)?;
    journey.tap(&format!("home.row.{tour}"))?;
    journey.wait_for(&["chat.field"])?;
    journey.request(open_gate("lint-done"), None)?;
    journey.wait(
        |drawn| at_rest(drawn, &[CHECKED]) && drawn.has(&line(2)),
        "the checks turn folded",
    )?;

    // A steer: written while the turn works, sent into it.
    send(journey, NOTES)?;
    journey.wait(
        |drawn| at_work(drawn) && labelled(drawn, LOGGING),
        "the log running",
    )?;
    send(journey, STEER)?;
    journey.wait(
        |drawn| queued(drawn) == [(STEER.to_owned(), "queued".to_owned())],
        "the steer queued",
    )?;
    journey.tap("chat.queued.0.sendNow")?;
    journey.wait(
        |drawn| queued(drawn) == [(STEER.to_owned(), "steered".to_owned())],
        "the steer sent into the turn",
    )?;
    journey.request(open_gate("notes-steer"), None)?;
    reopen(journey, &tour, |drawn| {
        at_rest(drawn, &[DRAFTED, STEER]) && drawn.has(&line(3))
    })?;
    journey.screen("steer", &["chat.row.turn-line"])?;

    // Stopped by the person.
    send(journey, SOAK)?;
    journey.wait(
        |drawn| at_work(drawn) && labelled(drawn, "Soak the relay"),
        "the soak running",
    )?;
    journey.tap("chat.stop")?;
    reopen(journey, &tour, |drawn| at_rest(drawn, &["Stopped after"]))?;
    journey.screen("stopped", &["chat.row.turn-line"])?;

    // Failed, with Claude's words for why under it.
    send(journey, PUBLISH)?;
    reopen(journey, &tour, |drawn| {
        at_rest(drawn, &["Failed after", REFUSED]) && drawn.has("chat.row.turn-detail")
    })?;
    journey.screen("failed", &["chat.row.turn-line"])?;

    // A background shell outlives its turn. The agent is at rest, so no
    // line says it works; the overview's tab says so in words, then keeps
    // only its handle, and the overview lists the job. The job's end opens
    // the next turn, and the tab goes with it.
    send(journey, NIGHTLY)?;
    journey.wait(
        |drawn| at_rest(drawn, &[STARTED]) && drawn.has(TAB),
        "the shell running past its turn",
    )?;
    reopen(journey, &tour, |drawn| {
        drawn.has(TAB) && !drawn.has(TAB_WORDS)
    })?;
    journey.screen("background-running", &["chat.row.turn-line"])?;
    journey.tap(TAB)?;
    journey.wait_for(&[JOB])?;
    journey.screen("background-job", &[JOB_AGE])?;
    journey.back()?;
    journey.wait(|drawn| !drawn.has(JOB), "the overview closed")?;
    journey.request(open_gate("nightly-done"), None)?;
    reopen(journey, &tour, |drawn| {
        at_rest(drawn, &[NIGHTLY_DONE]) && !drawn.has(TAB)
    })?;
    journey.screen("background-turn", &["chat.row.turn-line"])?;

    // Claude exits under a turn.
    send(journey, TIDY)?;
    reopen(journey, &tour, |drawn| {
        at_rest(drawn, &["Ended after", "Claude exited"])
    })?;
    journey.screen("exited", &["chat.row.turn-line"])?;

    // The first turn opened: its messages and its reads' run between its
    // line and its answer.
    scroll_to(journey, &line(1))?;
    journey.tap(&line(1))?;
    journey.wait(
        |drawn| labelled(drawn, FIRST_SAID) && labelled(drawn, "Rotation lives in the writer"),
        "the first turn opened",
    )?;
    journey.screen("turn-opened", &["chat.row.turn-line"])?;
    journey.tap(&line(1))?;
    journey.wait(
        |drawn| !labelled(drawn, "Rotation lives in the writer"),
        "the first turn folded again",
    )?;

    // The run of commands opened: each step its description over its
    // command, no output.
    scroll_to(journey, &line(2))?;
    journey.tap(&line(2))?;
    journey.wait(
        |drawn| labelled(drawn, "Ran 3 commands"),
        "the checks turn opened",
    )?;
    journey.tap("chat.row.run")?;
    let opened = journey.wait(
        |drawn| {
            labelled(drawn, "Run the store's tests")
                && labelled(drawn, "$ cargo test -p store")
                && labelled(drawn, "Check the working tree")
        },
        "the run opened",
    )?;
    if labelled(&opened, "test result: ok") {
        return Err("an opened run showed a step's output".to_owned());
    }
    journey.screen("run-opened", &["chat.row.turn-line"])?;
    journey.tap(&line(2))?;
    journey.wait(
        |drawn| !labelled(drawn, "Run the store's tests"),
        "the checks turn folded again",
    )?;

    // Everything folded, the newest on screen.
    journey.app(json!({"kind": "scroll", "identifier": "chat.feed", "direction": "bottom"}))?;
    journey.wait(
        |drawn| at_rest(drawn, &["Claude exited"]),
        "every turn folded at the newest",
    )?;
    journey.screen("folded", &["chat.row.turn-line"])?;

    // A second agent, never prompted, opens on an empty chat.
    let quiet = journey.agent_id("quiet");
    journey.back()?;
    back_to_row(journey, &quiet, |drawn| !drawn.has("chat.field"))?;
    journey.tap(&format!("home.row.{quiet}"))?;
    journey.wait(
        |drawn| drawn.has("chat.field") && !drawn.names().any(|name| name.starts_with("chat.row.")),
        "the empty chat",
    )?;
    journey.screen("empty", &[])?;

    // A long turn, read from a chat opened while it runs: its prompt, one
    // row for the work the opening left out, and its newest work. Opened,
    // that work is read in under the row. The fleet streams every live
    // agent while the app is open, so the prompt is sent on the desk with
    // the app closed: opened again, it reads the turn mid-way rather than
    // having watched it.
    journey.quit()?;
    journey.request(
        Control::Send {
            agent: "quiet".to_owned(),
            text: SURVEY.to_owned(),
        },
        None,
    )?;
    journey.wait_chat(
        "desk",
        "quiet",
        |chat| super::holds(chat, SURVEY_NEWEST),
        "the links being checked",
    )?;
    journey.relaunch(super::phone::Launch::plain())?;
    journey.tab(Tab::Agents)?;
    let row = format!("home.row.{quiet}");
    back_to_row(journey, &quiet, |_| true)?;
    journey.tap(&row)?;
    journey.wait(
        |drawn| drawn.has("chat.field") && labelled(drawn, SURVEY_NEWEST),
        "the long turn opened mid-way",
    )?;
    scroll_to(journey, EARLIER)?;
    journey.wait(
        |drawn| drawn.has(EARLIER) && labelled(drawn, SURVEY) && !labelled(drawn, SURVEY_FIRST),
        "the earlier work as one row",
    )?;
    photograph_running(journey, "earlier-work")?;
    journey.tap(EARLIER)?;
    journey.wait(
        |drawn| labelled(drawn, SURVEY_FIRST),
        "the earlier work read in",
    )?;
    photograph_running(journey, "earlier-work-opened")?;
    // The reader is reading the opened work, so the turn's end is read at
    // the newest row.
    journey.request(open_gate("survey-done"), None)?;
    journey.wait(|drawn| !at_work(drawn), "the long turn ended")?;
    journey.app(json!({"kind": "scroll", "identifier": "chat.feed", "direction": "bottom"}))?;
    journey.wait(|drawn| labelled(drawn, SURVEYED), "the long turn's answer")?;

    let chat = journey.wait_chat(
        "desk",
        "tour",
        |chat| phase(chat) != "WORKING" && super::holds(chat, TIDYING),
        "the tour at its end",
    )?;
    for prompt in [ROTATE, CHECKS, NOTES, STEER, SOAK, PUBLISH, NIGHTLY, TIDY] {
        reflected_once(&chat, prompt)?;
    }
    let control = negative_control(reflected_once(&chat, "Never sent."))?;
    Ok(vec![
        "the turn of reads, the run of described commands and the steered turn each folded to their prompt, line and answer".to_owned(),
        "while the commands ran the chat showed the lint by its description over its command, and the fleet row named it".to_owned(),
        "the stopped, failed and exited turns read Stopped after, Failed after with Claude's words under it, and Ended after with Claude exited".to_owned(),
        "the background shell was counted over the composer while it ran, and its end opened a turn of its own".to_owned(),
        "opened, the first turn showed its messages and its run of reads; the commands' run opened to its steps with no output".to_owned(),
        "the agent never prompted opened on an empty chat".to_owned(),
        "opened while its long turn ran, the chat showed the prompt, Earlier work and the newest work; tapped, the earlier work came in under the row".to_owned(),
        format!(
            "the desk holds each prompt once, the steer {} among them",
            quoted(STEER)
        ),
        control,
    ])
}
