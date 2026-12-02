//! The terminal's fold of finished turns: one chat that ends a turn every
//! way a turn ends (`journeys/scripts/turns-tour.json`), drawn folded, with
//! one turn and one run opened, and the scenes on the way; then a chat
//! opened while a long turn runs (`journeys/scripts/turns-long.json`), its
//! earlier work one row until it is opened.

use super::common::*;
use super::terminal::{TerminalJourney, agent_row, at_rest, timed, working};
use super::{Proved, holds, negative_control, phase, quoted, reflected_once};

const ROTATE: &str = "How does the journal rotate its files?";
const ROTATED: &str = "Readers follow the sequence";
const CHECKS: &str = "Run the store's checks.";
const CHECKED: &str = "the working tree has no changes";
const NOTES: &str = "Draft the release notes for 0.11.";
const STEER: &str = "Mention the store reset too.";
const DRAFTED: &str = "the store reset each get a paragraph";
const SOAK: &str = "Soak the relay for an hour.";
const PUBLISH: &str = "Publish the notes.";
const REFUSED: &str = "Invalid API key";
const NIGHTLY: &str = "Start the nightly build in the background.";
const STARTED: &str = "running in the background";
const NIGHTLY_DONE: &str = "all 214 tests passed";
const TIDY: &str = "Tidy the stale fixtures.";
const SURVEY: &str = "Read every crate's README and check their links.";
const SURVEY_FIRST: &str = "Starting with the journal and the store.";
const SURVEY_NEWEST: &str = "checking their links now";
const SURVEYED: &str = "every link sound";

/// Types a prompt into the open chat and sends it.
fn send(journey: &mut TerminalJourney, pane: &str, words: &str) -> Result<(), String> {
    journey.type_text(pane, words)?;
    journey.keys(pane, &["Enter"])
}

/// Scrolls the feed to its oldest row and moves the focus up from the
/// newest row on screen until it is on the first line reading `words`.
fn focus_line(journey: &mut TerminalJourney, pane: &str, words: &str) -> Result<(), String> {
    journey.keys(pane, &["C-Home"])?;
    journey.keys(pane, &["C-a", "k"])?;
    for _ in 0..30 {
        let frame = journey.capture(pane)?;
        if frame
            .lines()
            .find(|line| line.contains(words))
            .is_some_and(|line| line.contains('▌'))
        {
            return Ok(());
        }
        journey.keys(pane, &["C-a", "k"])?;
    }
    Err(format!(
        "could not focus the line {words:?}; final frame:\n{}",
        journey.capture(pane)?
    ))
}

/// Moves the feed's focus down a row at a time until it is on a line
/// reading `words` other than the one it is on.
fn focus_next(journey: &mut TerminalJourney, pane: &str, words: &str) -> Result<(), String> {
    for _ in 0..30 {
        journey.keys(pane, &["C-a", "j"])?;
        let frame = journey.capture(pane)?;
        if frame
            .lines()
            .any(|line| line.contains('▌') && line.contains(words))
        {
            return Ok(());
        }
    }
    Err(format!(
        "could not focus the next {words:?}; final frame:\n{}",
        journey.capture(pane)?
    ))
}

pub(crate) fn fold_turns(journey: &mut TerminalJourney) -> Proved {
    let pane = journey.launch("terminal", "laptop", &[])?;
    journey.open_chat(&pane, "tour")?;

    // A turn of reads between messages.
    send(journey, &pane, ROTATE)?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &[ROTATED, "Worked for"]),
        "the first turn folded",
    )?;

    // A run of described commands, live: its newest step by its
    // description, the command faint under it; the fleet row names it.
    send(journey, &pane, CHECKS)?;
    journey.wait(
        &pane,
        |frame| {
            timed(frame)
                && frame.contains("Lint the store crate")
                && frame.contains("$ cargo clippy -p store -- -D warnings")
        },
        "the lint running",
    )?;
    journey.frame(&pane, "live-run")?;
    journey.home(&pane)?;
    journey.wait(
        &pane,
        |frame| {
            agent_row(frame, "tour").is_some_and(|at| {
                frame
                    .lines()
                    .skip(at)
                    .take(2)
                    .any(|line| line.contains("Lint the store crate"))
            })
        },
        "the fleet row naming the running command",
    )?;
    journey.frame(&pane, "fleet-row-command")?;
    journey.open_chat(&pane, "tour")?;
    journey.request(open_gate("lint-done"), None)?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &[CHECKED]),
        "the checks turn folded",
    )?;

    // A steer: written while the turn works, sent into it.
    send(journey, &pane, NOTES)?;
    journey.wait(
        &pane,
        |frame| working(frame) && frame.contains("List the changes since 0.10.2"),
        "the log running",
    )?;
    send(journey, &pane, STEER)?;
    journey.wait(
        &pane,
        |frame| super::terminal_stories::spaced(frame, STEER, "queued"),
        "the steer queued",
    )?;
    journey.keys(&pane, &["Up"])?;
    journey.wait_terms(&pane, &["[Send Now] [Withdraw]"])?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait_terms(&pane, &["sending into this turn"])?;
    journey.request(open_gate("notes-steer"), None)?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &[DRAFTED, STEER]),
        "the steered turn folded",
    )?;
    journey.frame(&pane, "steer")?;

    // Stopped by the person.
    send(journey, &pane, SOAK)?;
    journey.wait(
        &pane,
        |frame| working(frame) && frame.contains("Soak the relay"),
        "the soak running",
    )?;
    journey.keys(&pane, &["C-x"])?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["Stopped after"]),
        "the soak stopped",
    )?;
    journey.frame(&pane, "stopped")?;

    // Failed, with Claude's words for why.
    send(journey, &pane, PUBLISH)?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["Failed after", REFUSED]),
        "the failed turn",
    )?;
    journey.frame(&pane, "failed")?;

    // A background shell outlives its turn; the chat's state line counts
    // it, and its end opens the next turn.
    send(journey, &pane, NIGHTLY)?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &[STARTED]) && frame.contains("1 background"),
        "the shell running past its turn",
    )?;
    journey.frame(&pane, "background-running")?;
    journey.request(open_gate("nightly-done"), None)?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &[NIGHTLY_DONE]) && !frame.contains("1 background"),
        "the notification's turn",
    )?;
    journey.frame(&pane, "background-turn")?;

    // Claude exits under a turn. The turn's end and the agent's own exit
    // reach the client separately, so the frame waits for both: the turn's
    // line and the composer that offers to resume.
    send(journey, &pane, TIDY)?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["Ended after", "Claude exited", "Enter resumes"]),
        "the turn Claude exited under",
    )?;
    journey.frame(&pane, "exited")?;

    // The first turn opened: its messages and its reads' run between its
    // line and its answer.
    focus_line(journey, &pane, "Worked for")?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait_terms(
        &pane,
        &[
            "I'll start at the journal crate's entry point.",
            "Rotation lives in the writer",
        ],
    )?;
    journey.frame(&pane, "turn-opened")?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| !frame.contains("Rotation lives in the writer"),
        "the first turn folded again",
    )?;

    // The run of commands opened: each step its description over its
    // command, no output.
    focus_next(journey, &pane, "Worked for")?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait_terms(&pane, &["Ran 3 commands"])?;
    focus_next(journey, &pane, "Ran 3 commands")?;
    journey.keys(&pane, &["C-a", "o"])?;
    journey.wait_terms(
        &pane,
        &[
            "Run the store's tests",
            "$ cargo test -p store",
            "Check the working tree",
        ],
    )?;
    let opened = journey.capture(&pane)?;
    if opened.contains("test result: ok") {
        return Err(format!("an opened run showed a step's output:\n{opened}"));
    }
    journey.frame(&pane, "run-opened")?;

    // Opened again, the chat has every turn folded, the newest at the
    // bottom: what is opened lasts while the chat is.
    journey.home(&pane)?;
    journey.open_chat(&pane, "tour")?;
    journey.wait(
        &pane,
        |frame| !frame.contains("Run the store's tests") && frame.contains("Claude exited"),
        "every turn folded",
    )?;
    journey.frame(&pane, "folded")?;

    // A second agent, never prompted, opens on an empty chat.
    journey.home(&pane)?;
    journey.open_chat(&pane, "quiet")?;
    journey.wait_terms(&pane, &["Nothing here yet."])?;
    journey.frame(&pane, "empty")?;

    // A long turn, read from a chat opened while it runs: its prompt, one
    // row for the work the opening left out, and its newest work. Opened,
    // that work is read in under the row.
    send(journey, &pane, SURVEY)?;
    journey.wait(
        &pane,
        |frame| working(frame) && frame.contains("Check every README's links"),
        "the links being checked",
    )?;
    journey.home(&pane)?;
    journey.open_chat(&pane, "quiet")?;
    journey.wait(
        &pane,
        |frame| {
            // The activity line says how long only once a second has
            // passed, which a fast machine gets here before.
            timed(frame)
                && frame.contains("Earlier work ›")
                && frame.contains(SURVEY_NEWEST)
                && !frame.contains(SURVEY_FIRST)
        },
        "the long turn opened mid-way",
    )?;
    journey.frame(&pane, "earlier-work")?;
    focus_line(journey, &pane, "Earlier work")?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait_terms(&pane, &["Earlier work ⌄", SURVEY_FIRST])?;
    journey.frame(&pane, "earlier-work-opened")?;
    // The reader is reading the opened work, so the turn's end waits below
    // until they go to the newest row.
    journey.request(open_gate("survey-done"), None)?;
    journey.wait(&pane, |frame| !working(frame), "the long turn ended")?;
    journey.keys(&pane, &["C-End"])?;
    journey.wait_terms(&pane, &[SURVEYED])?;

    let chat = journey.wait_chat(
        "desk",
        "tour",
        |chat| phase(chat) != "WORKING" && holds(chat, "Looking for fixtures"),
        "the tour at its end",
    )?;
    for prompt in [ROTATE, CHECKS, NOTES, STEER, SOAK, PUBLISH, NIGHTLY, TIDY] {
        reflected_once(&chat, prompt)?;
    }
    let control = negative_control(reflected_once(&chat, "Never sent."))?;
    journey.quit_client(&pane)?;
    Ok(vec![
        "the turn of reads, the run of described commands and the steered turn each folded to their prompt, line and answer".to_owned(),
        "while the commands ran the chat showed the lint by its description over its command, and the fleet row named it".to_owned(),
        "the stopped, failed and exited turns read Stopped after, Failed after with Claude's words, and Ended after with Claude exited".to_owned(),
        "the background shell was counted in the chat's state line while it ran, and its end opened a turn of its own".to_owned(),
        "opened, the first turn showed its messages and its run of reads; the commands' run opened to its steps with no output".to_owned(),
        "the agent never prompted opened on an empty chat".to_owned(),
        "opened while its long turn ran, the chat showed the prompt, Earlier work and the newest work; opened, the earlier work came in under the row".to_owned(),
        format!(
            "the desk holds each prompt once, the steer {} among them",
            quoted(STEER)
        ),
        control,
        "the client exited 0".to_owned(),
    ])
}
