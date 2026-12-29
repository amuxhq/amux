//! The phone's stories about agents a host runs over the Agent Client
//! Protocol: created from New Agent by the name the host gives the agent,
//! and driven as a person drives Claude or Codex, except where the agent
//! cannot do something (reopen a conversation, take a prompt into a
//! running turn), which the phone must not offer.
//!
//! Every host in `journeys/topologies/phone-acp.json` runs the fake ACP
//! agent, which the net offers as an agent a person added in config, under
//! the name "Fake ACP Agent"; each host's script plays one story.

use net_harness::FAKE_ACP_AGENT;
use serde_json::Value;

use super::common::*;
use super::driver::{Driver, Tab};
use super::phone::{Drawn, Launch, at_work};
use super::phone_stories::{
    can_send, clear_draft, composes, draft, ended, new_agent, open_settled, pair_by_asking,
    photograph_running, queued, reopen, replies, send, take_back,
};
use super::{Proved, negative_control, never_sent, phase, quoted, reflected_once};

/// The name the net's hosts give the fake ACP agent, as a person who added
/// it to their config would.
const AGENT_NAME: &str = "Fake ACP Agent";

const HELLO_ACP: &str = "Say hello.";
const HELLO_REPLY: &str = "Hello from the fake agent.";
const RUN_SUITE: &str = "Run the tests.";
const SUITE_PASSED: &str = "The suite passed.";
const CLEAN: &str = "Clean the build folder.";
const LEFT_ALONE: &str = "I left the build folder alone.";

const LONG_JOB: &str = "Start the long job.";
const LONG_STARTED: &str = "Starting the long job.";
const NEVER_SAID: &str = "This is never said.";
const SOAK: &str = "Run the soak.";
const SOAK_RUNNING: &str = "Running the soak.";
const SOAK_DONE: &str = "The soak finished.";
const CHECK_LOGS: &str = "Then check the logs.";
const WITHDRAWN_ACP: &str = "And email me.";
const NOTED: &str = "Noted, checking the logs next.";

const ONE_THING: &str = "Do one thing.";
const DONE_HERE: &str = "Done here.";

const ARE_YOU_THERE: &str = "Are you there?";
const SIGNED_IN_REPLY: &str = "Signed in and ready.";

/// New Agent on `host`, the fake ACP agent picked by its name, started in
/// the directory the sheet offers under the name `name` (left unnamed, the
/// host would pick a random one, which no reviewed screen could hold): the
/// agent the host lists that it did not before, with its chat open.
fn create<D: Driver>(journey: &mut D, host: &str, name: &str) -> Result<String, String> {
    let before = ids(&journey.wait_inventory(host, |_| true, "inventory-before")?);
    journey.tab(Tab::Agents)?;
    journey.tap("New Agent")?;
    new_agent(journey, host, AGENT_NAME)?;
    journey.type_text("Name", name)?;
    journey.wait(|drawn| drawn.value("Name") == name, "the name typed")?;
    journey.tap(&format!("Start on {host}"))?;
    let created = journey.wait_inventory(
        host,
        |agents| ids(agents).difference(&before).count() == 1,
        "created",
    )?;
    let id = ids(&created)
        .difference(&before)
        .next()
        .cloned()
        .unwrap_or_default();
    let agent = listed(&created, &id).cloned().unwrap_or_default();
    if agent["kind"] != "ACP" || agent["provider"] != FAKE_ACP_AGENT || agent["name"] != name {
        return Err(format!(
            "New Agent made something other than the fake ACP agent: {agent}"
        ));
    }
    journey.wait(composes, "the chat")?;
    Ok(id)
}

/// The permission card for the command `subject`, once it offers exactly
/// `labels`: the agent's options, each as a button or a row, with its
/// one-time refusal behind Deny…, where the person may say why instead.
fn permission_card<D: Driver>(
    journey: &mut D,
    subject: &str,
    labels: &[&str],
) -> Result<(), String> {
    let offered = |drawn: &Drawn| -> Vec<String> {
        let answers = ["Allow", "Always allow", "Deny"];
        let mut choices: Vec<String> = drawn
            .iter()
            .filter(|element| element["role"] == "button")
            .filter_map(|element| element["name"].as_str())
            .filter(|name| answers.iter().any(|answer| name.starts_with(answer)))
            .map(str::to_owned)
            .collect();
        choices.sort();
        choices
    };
    let card = journey.wait(
        |drawn| drawn.says(subject) && drawn.enabled("Allow"),
        "the permission card",
    )?;
    let got = offered(&card);
    let mut wanted: Vec<String> = labels.iter().map(|label| (*label).to_owned()).collect();
    wanted.sort();
    if got != wanted {
        return Err(format!(
            "the card for {subject:?} offers {got:?}, not the agent's {wanted:?}"
        ));
    }
    Ok(())
}

/// The answers the agent read to its permission requests, by the option
/// each picked, in order.
fn permission_answers<D: Driver>(journey: &mut D, host: &str) -> Result<Vec<String>, String> {
    let lines = journey.provider_input(host, "agent-input")?;
    Ok(lines
        .iter()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|frame| frame.get("method").is_none())
        .filter_map(|frame| {
            let outcome = &frame["result"]["outcome"];
            match outcome["outcome"].as_str()? {
                "selected" => outcome["optionId"].as_str().map(str::to_owned),
                other => Some(other.to_owned()),
            }
        })
        .collect())
}

/// The methods the agent was sent, in order.
fn methods<D: Driver>(journey: &mut D, host: &str) -> Result<Vec<String>, String> {
    let lines = journey.provider_input(host, "agent-methods")?;
    Ok(lines
        .iter()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|frame| frame["method"].as_str().map(str::to_owned))
        .collect())
}

pub(super) fn conversation<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    let name = "tester";
    let id = create(journey, "desk", name)?;

    send(journey, HELLO_ACP)?;
    journey.wait(
        |drawn| replies(drawn, HELLO_REPLY) == 1 && ended(drawn),
        "the first reply",
    )?;
    reopen(journey, name, |drawn| replies(drawn, HELLO_REPLY) == 1)?;
    journey.screen("replied")?;

    // Antigravity's two choices: allow once or deny.
    send(journey, RUN_SUITE)?;
    permission_card(journey, "cargo test", &["Allow", "Deny…"])?;
    journey.screen("asked-once")?;
    journey.tap("Allow")?;
    journey.wait(
        |drawn| composes(drawn) && drawn.says(SUITE_PASSED),
        "the turn after Allow",
    )?;

    // OpenCode's three: allow once, always allow, or reject.
    send(journey, CLEAN)?;
    permission_card(journey, "rm -rf build", &["Allow", "Always allow", "Deny…"])?;
    journey.screen("asked-three")?;
    // Denied with nothing said: the agent's own refusal.
    journey.tap("Deny…")?;
    journey.tap("Deny")?;
    journey.wait(
        |drawn| composes(drawn) && drawn.says(LEFT_ALONE),
        "the turn after Reject",
    )?;

    let settled = journey.wait_chat(
        "desk",
        &id,
        |chat| phase(chat) == "IDLE" && super::holds(chat, LEFT_ALONE),
        "settled",
    )?;
    for prompt in [HELLO_ACP, RUN_SUITE, CLEAN] {
        reflected_once(&settled, prompt)?;
    }
    for reply in [HELLO_REPLY, SUITE_PASSED, LEFT_ALONE] {
        if !super::holds(&settled, reply) {
            return Err(format!("the desk does not hold {reply:?}: {settled}"));
        }
    }
    let control = negative_control(reflected_once(&settled, "A prompt nobody sent."))?;
    let answers = permission_answers(journey, "desk")?;
    if answers != ["allow", "reject"] {
        return Err(format!(
            "the agent was told {answers:?}, not allow then reject"
        ));
    }
    reopen(journey, name, |drawn| {
        drawn.says(LEFT_ALONE) && ended(drawn)
    })?;
    journey.screen("answered")?;
    Ok(vec![
        format!("New Agent listed the host's added agent as {AGENT_NAME:?}; picked by that name, it made an ACP agent the desk lists, and its chat opened"),
        format!("{} was answered {}", quoted(HELLO_ACP), quoted(HELLO_REPLY)),
        "the first permission card offered the agent's two choices, Allow and Deny; Allow reached the agent as allow and the turn went on".to_owned(),
        "the second offered its three, Allow (once), Always allow and Deny; Deny with nothing said reached the agent as its reject option and the turn went on without the command".to_owned(),
        "the desk holds each prompt once and each reply".to_owned(),
        control,
    ])
}

pub(super) fn interrupt_and_queue<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "cabin")?;
    let name = "soaker";
    let id = create(journey, "cabin", name)?;

    // Interrupted: the turn ends, and what it would have said next never
    // comes.
    send(journey, LONG_JOB)?;
    journey.wait(
        |drawn| drawn.says(LONG_STARTED) && drawn.has("Interrupt"),
        "the long job under way",
    )?;
    journey.tap("Interrupt")?;
    journey.wait(
        |drawn| drawn.says("Stopped after") && !at_work(drawn),
        "the turn stopped",
    )?;
    let stopped = journey.wait_chat("cabin", &id, |chat| phase(chat) == "IDLE", "stopped")?;
    if super::holds(&stopped, NEVER_SAID) {
        return Err("the interrupted turn went on".to_owned());
    }
    if !methods(journey, "cabin")?.contains(&"session/cancel".to_owned()) {
        return Err("the agent was never sent session/cancel".to_owned());
    }
    reopen(journey, name, |drawn| drawn.says("Stopped after"))?;
    journey.screen("interrupted")?;

    // Queued while it works: Withdraw, and no Send now, since this agent
    // cannot take a prompt into a running turn.
    send(journey, SOAK)?;
    journey.wait(
        |drawn| drawn.says(SOAK_RUNNING) && at_work(drawn),
        "the soak under way",
    )?;
    send(journey, CHECK_LOGS)?;
    send(journey, WITHDRAWN_ACP)?;
    // Each can be taken back once the host has it, a moment after it shows.
    let both = |drawn: &Drawn| {
        queued(drawn)
            == [
                (CHECK_LOGS.to_owned(), "queued".to_owned()),
                (WITHDRAWN_ACP.to_owned(), "queued".to_owned()),
            ]
            && drawn.all("Take Back").count() == 2
    };
    let drawn = journey.wait(both, "two queued, each to be taken back")?;
    if drawn.has("Send Now") {
        return Err(format!(
            "the queued prompts offer Send Now:\n{}",
            drawn.record()
        ));
    }
    reopen(journey, name, both)?;
    photograph_running(journey, "queued")?;
    take_back(journey, 1)?;
    journey.wait(
        |drawn| {
            draft(drawn) == WITHDRAWN_ACP
                && queued(drawn) == [(CHECK_LOGS.to_owned(), "queued".to_owned())]
        },
        "the withdrawn prompt back in the composer",
    )?;
    clear_draft(journey)?;
    journey.request(open_gate("soak-done"), None)?;
    journey.wait(
        |drawn| {
            queued(drawn).is_empty()
                && drawn.says(SOAK_DONE)
                && drawn.says(NOTED)
                && !at_work(drawn)
        },
        "both turns' ends",
    )?;
    let settled = journey.wait_chat(
        "cabin",
        &id,
        |chat| phase(chat) == "IDLE" && super::holds(chat, NOTED),
        "settled",
    )?;
    reflected_once(&settled, SOAK)?;
    reflected_once(&settled, CHECK_LOGS)?;
    never_sent(&settled, WITHDRAWN_ACP)?;
    let control = negative_control(never_sent(&settled, CHECK_LOGS))?;
    // amux holds a queued prompt until the turn ends, so the agent read it
    // only after the soak's turn was answered.
    let prompts_sent = methods(journey, "cabin")?
        .iter()
        .filter(|method| *method == "session/prompt")
        .count();
    if prompts_sent != 3 {
        return Err(format!(
            "the agent was sent {prompts_sent} prompts, not the long job, the soak and the queued one"
        ));
    }
    reopen(journey, name, |drawn| drawn.says(NOTED) && ended(drawn))?;
    journey.screen("finished")?;
    Ok(vec![
        "Interrupt ended the running turn: the agent was sent session/cancel, the chat shows it stopped and the host never holds what came after".to_owned(),
        "two prompts sent while the agent worked queued under the feed with Withdraw and without Send now".to_owned(),
        "withdrawn, the newest came back to the composer as a draft and was cleared; the host never received it".to_owned(),
        format!(
            "{} was sent once the soak's turn ended, and answered {}",
            quoted(CHECK_LOGS),
            quoted(NOTED)
        ),
        control,
    ])
}

/// What the chat says of settling an agent that cannot reopen its
/// conversation, and where its composer stood once it has.
const ENDS_FOR_GOOD: &str =
    "Fake ACP Agent can’t reopen this conversation, so settling ends it for good.";
const ENDED: &str = "Ended · Fake ACP Agent can’t reopen this conversation";

pub(super) fn unresumable<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "shed")?;
    let name = "oneshot";
    let id = create(journey, "shed", name)?;
    send(journey, ONE_THING)?;
    journey.wait(
        |drawn| replies(drawn, DONE_HERE) == 1 && ended(drawn),
        "the reply",
    )?;
    // Settling it ends the conversation for good, so the chat asks first,
    // in those words, even with nothing under way to cut short.
    journey.tap("More")?;
    journey.choose("Settle")?;
    journey.wait(
        |drawn| drawn.says(ENDS_FOR_GOOD),
        "being asked, since it ends for good",
    )?;
    journey.screen("settle-asked")?;
    journey.tap("Settle")?;
    journey.wait(|drawn| !drawn.on("conversation"), "the chat closed")?;
    let settled = journey.wait_inventory(
        "shed",
        |agents| {
            listed(agents, &id)
                .is_some_and(|agent| agent["lifecycle"] == EXITED && agent["filing"] == SETTLED)
        },
        "settled",
    )?;
    lifecycle(&settled, &id, name, EXITED)?;
    let control = negative_control(lifecycle(&settled, &id, name, LIVE))?;
    open_settled(journey, name)?;
    journey.tap(name)?;
    let drawn = journey.wait(
        |drawn| drawn.says(ENDED) && replies(drawn, DONE_HERE) == 1,
        "the ended chat",
    )?;
    if composes(&drawn) || can_send(&drawn) {
        return Err("the ended chat still offers a composer".to_owned());
    }
    let kept = journey.chat("shed", &id, "history-kept")?;
    reflected_once(&kept, ONE_THING)?;
    journey.screen("ended")?;
    leave_chat_from_settled(journey)?;
    Ok(vec![
        format!("an agent that cannot reopen a conversation answered {}", quoted(ONE_THING)),
        "settled from its menu after the chat asked first, saying it can't reopen the conversation and settling ends it for good, the host lists it exited and settled".to_owned(),
        control,
        format!("its chat on the Settled page keeps the conversation and offers no composer and no Resume, only {}", quoted(ENDED)),
    ])
}

/// Back from a chat opened on the Settled page.
fn leave_chat_from_settled<D: Driver>(journey: &mut D) -> Result<(), String> {
    journey.back()?;
    journey.wait(|drawn| !drawn.on("conversation"), "the Settled page")?;
    Ok(())
}

pub(super) fn signed_out<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "attic")?;
    let name = "signer";
    let id = create(journey, "attic", name)?;
    // Its conversation could not open: the chat says why, in the agent's
    // words for signing in, on the computer it runs on.
    let hint = "fake-acp login";
    journey.wait(
        |drawn| drawn.says("isn’t signed in on attic.") && drawn.says(hint),
        "the sign-in notice",
    )?;
    reopen(journey, name, |drawn| drawn.says(hint))?;
    journey.screen("signed-out")?;
    let inventory = journey.wait_inventory("attic", |_| true, "signed-out")?;
    let agent = listed(&inventory, &id).cloned().unwrap_or_default();

    // Signed in at the machine, the next message opens it.
    journey.request(open_gate("attic-signed-in"), None)?;
    send(journey, ARE_YOU_THERE)?;
    journey.wait(
        |drawn| replies(drawn, SIGNED_IN_REPLY) == 1 && !drawn.says("isn’t signed in on attic."),
        "the reply once signed in",
    )?;
    let answered = journey.wait_chat(
        "attic",
        &id,
        |chat| phase(chat) == "IDLE" && super::holds(chat, SIGNED_IN_REPLY),
        "answered",
    )?;
    reflected_once(&answered, ARE_YOU_THERE)?;
    let opened = methods(journey, "attic")?
        .iter()
        .filter(|method| *method == "session/new")
        .count();
    if opened < 2 {
        return Err(format!(
            "the agent was asked to open a session {opened} times, not once signed out and again signed in"
        ));
    }
    reopen(journey, name, |drawn| replies(drawn, SIGNED_IN_REPLY) == 1)?;
    journey.screen("signed-in")?;
    Ok(vec![
        format!(
            "created signed out, the chat said {AGENT_NAME} needs signing in, with its own words {:?}, and the host kept it {}",
            hint, agent["lifecycle_name"]
        ),
        format!(
            "signed in at the machine, {} from the same chat opened the conversation and was answered once",
            quoted(ARE_YOU_THERE)
        ),
    ])
}
