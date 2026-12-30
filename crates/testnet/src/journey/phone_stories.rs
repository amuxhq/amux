//! The phone stories. The shared ones run on either phone through the
//! [`Driver`] it is driven by: the iPhone app on its simulator and the
//! Android app on its emulator say the same words, so each story is told
//! once. The iPhone's own (buying, the local-network
//! permission, a push, resuming links) drive what only it has. Each is
//! compared with its reviewed screens and proved by what the hosts recorded.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use net_harness::TierDecl;
use net_harness::door::Control;
use serde_json::{Value, json};

use super::common::*;
use super::driver::{Client, Driver, Tab};
use super::phone::{
    ACCOUNTS, AppError, BUNDLE_ID, Drawn, Launch, PhoneJourney, Target, at_work, golden_udid,
    simctl,
};
use super::{
    Proved, items, negative_control, never_sent, phase, phone_acp, prompts, quoted, reflected_once,
    root,
};

pub(crate) type Tell<D> = fn(&mut D) -> Proved;

/// The stories either phone tells, in the order a whole run tells them.
///
/// The iPhone's own stay off Android:
/// buying and restoring (`purchase-restore`) needs Google Play Billing,
/// which the Android app does not have yet; the local-network permission
/// (`local-network`) is iOS's own, as Android browses with `NsdManager`
/// behind no permission; a push that wakes the app (`push-wake`) needs a
/// push delivered to it, which the Android app does not take yet; the
/// link log `resume` reads is the simulator's, read from its app container;
/// and a crash (`crash`) is the one MetricKit describes, which Android has
/// not.
pub(crate) fn shared<D: Driver>() -> Vec<(&'static str, Tell<D>)> {
    vec![
        ("reach-host", reach_host),
        ("conversation-decision-claude", conversation_decision),
        ("decide-plan-claude", decide_plan),
        ("decide-plan-codex", decide_plan_codex),
        ("answer-questions", answer_questions),
        ("tool-server-asks", tool_server_asks),
        ("queue-and-steer", queue_and_steer),
        ("send-while-away", send_while_away),
        ("composer-limits", composer_limits),
        ("keep-authority", keep_authority),
        ("manage-agent", manage_agent),
        ("attachment-or-review", attachment_or_review),
        ("leave-and-recover", leave_and_recover),
        ("account-sign-in", account_sign_in),
        ("one-tap-sign-in", one_tap_sign_in),
        ("report", report),
        ("terminal", terminal),
        ("accessibility", accessibility),
        ("preview-localhost", preview_localhost),
        ("preview-vite", preview_vite),
        ("acp-conversation", phone_acp::conversation),
        ("acp-interrupt-and-queue", phone_acp::interrupt_and_queue),
        ("acp-unresumable", phone_acp::unresumable),
        ("acp-signed-out", phone_acp::signed_out),
        ("fold-turns", fold_turns),
    ]
}

/// Every story the iPhone tells: the shared ones, then its own.
fn stories() -> Vec<(&'static str, Tell<PhoneJourney>)> {
    let mut stories = shared::<PhoneJourney>();
    stories.extend([
        ("purchase-restore", purchase_restore as Tell<PhoneJourney>),
        ("local-network", local_network),
        ("push-wake", push_wake),
        ("resume", resume),
        ("crash", crash),
    ]);
    stories
}

/// Curated fast iPhone smoke subset for the daily `iphone` platform gate:
/// covers LAN pairing, live chat + permission decision, Local Network
/// permission + URL link handoff, APNs background wake, and QUIC/TLS 0-RTT
/// session resumption.
pub(crate) const SMOKE: [&str; 5] = [
    "reach-host",
    "conversation-decision-claude",
    "local-network",
    "push-wake",
    "resume",
];

/// Runs the named stories, the phone's own with `native`, the fast smoke
/// subset with `smoke`, or every story written here, one after another on
/// the leased golden simulator, or with `device` on the phone plugged into
/// this Mac.
pub(crate) fn run(native: bool, smoke: bool, device: bool, named: Vec<String>) -> ExitCode {
    let wanted = match selected(native, smoke, named) {
        Ok(wanted) => wanted,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let target = if device {
        super::device::connected().map(Target::Phone)
    } else {
        golden_udid().map(Target::Simulator)
    };
    let target = match target {
        Ok(target) => target,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let mut failed = 0;
    for name in &wanted {
        let (_, tell) = stories()
            .into_iter()
            .find(|(id, _)| id == name)
            .expect("known");
        let began = Instant::now();
        let mut journey = match super::story(name, "phone")
            .and_then(|story| PhoneJourney::start(&story, &target))
        {
            Ok(journey) => journey,
            Err(error) => {
                eprintln!("FAIL {name}: {error}");
                failed += 1;
                continue;
            }
        };
        let told = tell(&mut journey);
        match &told {
            Ok(proved) => journey.finish(proved),
            Err(error) => journey.fail(error),
        }
        let closed = journey.close();
        match (told, closed) {
            (Ok(proved), Ok(())) => {
                for line in proved {
                    println!("- {line}");
                }
                println!("{name}: journey took {:.1}s", began.elapsed().as_secs_f64());
                // The verifier recognizes this exact final line as a pass.
                println!("{name}: passed");
            }
            (Err(error), _) | (Ok(_), Err(error)) => {
                eprintln!("FAIL {name}: {error}");
                failed += 1;
            }
        }
    }
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The stories a run tells: the phone's own with `native` (those the
/// manifest declares for the phone and no other client), the fast smoke
/// subset with `smoke`, else those named, else every story written here.
fn selected(native: bool, smoke: bool, named: Vec<String>) -> Result<Vec<String>, String> {
    let include_quarantined = super::run_quarantined();
    let quarantined: std::collections::HashSet<String> = if include_quarantined || !named.is_empty()
    {
        Default::default()
    } else {
        super::manifest()?
            .into_iter()
            .filter(|story| story.quarantine.is_some())
            .map(|story| story.id)
            .collect()
    };
    let wanted: Vec<String> = if native {
        super::manifest()?
            .into_iter()
            .filter(|story| story.clients == ["phone"])
            .map(|story| story.id)
            .collect()
    } else if smoke {
        SMOKE.iter().map(|id| (*id).to_owned()).collect()
    } else if named.is_empty() {
        stories().iter().map(|(id, _)| (*id).to_owned()).collect()
    } else {
        named
    };
    let wanted: Vec<String> = wanted
        .into_iter()
        .filter(|id| {
            if quarantined.contains(id) {
                println!("SKIP {id} (quarantined)");
                return false;
            }
            true
        })
        .collect();
    let unknown: Vec<&str> = wanted
        .iter()
        .filter(|name| !stories().iter().any(|(id, _)| id == name))
        .map(String::as_str)
        .collect();
    if unknown.is_empty() {
        Ok(wanted)
    } else {
        let known: Vec<&str> = stories().iter().map(|(id, _)| *id).collect();
        Err(format!(
            "no phone story written for {}; one of {}",
            unknown.join(", "),
            known.join(", ")
        ))
    }
}

// --- reading the phone ---------------------------------------------------

/// Where a device the phone could pair with was found. An account says more
/// than being near, so it is what is said where both are so.
const FOUND: [&str; 2] = ["Nearby", "On your account"];

fn only_found(row: &str, name: &str) -> bool {
    FOUND.iter().any(|by| row == format!("{name}, {by}"))
}

/// The phone lists `name` as a device it is paired with, rather than one it
/// has only found.
fn trusted_as(drawn: &Drawn, name: &str) -> Result<(), String> {
    let row = drawn.get(name).and_then(|row| row["name"].as_str());
    if drawn.on("hosts") && row.is_some_and(|row| !only_found(row, name)) {
        Ok(())
    } else {
        Err(format!("the phone does not list {name} as paired: {row:?}"))
    }
}

/// The box a message is written in, which is called what writing in it would
/// do ("Reply", "Queue a message") or why it waits. An ask stands where it
/// was, so there is none while one is open.
fn composer(drawn: &Drawn) -> Option<&Value> {
    let written_in = drawn.on("conversation") && drawn.has("Attach");
    let mut fields = drawn.iter().filter(|element| element["role"] == "field");
    fields.next().filter(|_| written_in)
}

/// A chat is open with somewhere to write in it.
pub(super) fn composes(drawn: &Drawn) -> bool {
    composer(drawn).is_some()
}

fn composer_says(drawn: &Drawn) -> &str {
    composer(drawn).map_or("", |field| field["name"].as_str().unwrap_or_default())
}

/// What is written and not sent.
pub(super) fn draft(drawn: &Drawn) -> &str {
    composer(drawn).map_or("", |field| field["value"].as_str().unwrap_or_default())
}

pub(super) fn can_send(drawn: &Drawn) -> bool {
    drawn.enabled("Send") || drawn.enabled("Queue")
}

/// `text` waits in the composer, unsent, with Send off: what a chat that is
/// not current does with a message, which nothing sends until the person
/// does once it is current.
fn kept_unsent(drawn: &Drawn, text: &str) -> bool {
    draft(drawn) == text && !can_send(drawn)
}

/// The open chat says `host` is out of reach: its own field and header.
/// The header says "<host> · out of reach" instead while the chat is detached
/// from a machine still listed as reachable.
fn out_of_reach(drawn: &Drawn, host: &str) -> bool {
    composer_says(drawn) == format!("{host} is out of reach · your draft is kept")
        && titled(drawn, &format!("{host} · away"))
}

/// The bar over the page says `under` under the page's name.
fn titled(drawn: &Drawn, under: &str) -> bool {
    let under = format!(", {under}");
    drawn.names().any(|name| name.ends_with(&under))
}

/// The chat is current: its header says where the agent works rather than why
/// it cannot be reached there, and the composer sends. A chat still dialling
/// its machine reads "Reply" too, but its header says it is out of reach.
fn current(drawn: &Drawn) -> bool {
    matches!(composer_says(drawn), "Reply" | "Queue a message")
        && !drawn.says("· out of reach")
        && !drawn.says("· away")
}

/// The prompts waiting over the composer, oldest first: each one's words and
/// how it waits.
pub(super) fn queued(drawn: &Drawn) -> Vec<(String, String)> {
    let waiting = drawn.names().skip_while(|name| *name != "Waiting messages");
    let names: Vec<&str> = waiting.skip(1).collect();
    names
        .windows(2)
        .filter(|pair| matches!(pair[1], "queued" | "steered"))
        .map(|pair| (pair[0].to_owned(), pair[1].to_owned()))
        .collect()
}

/// How many times the chat says `text`.
pub(super) fn replies(drawn: &Drawn, text: &str) -> usize {
    match drawn.on("conversation") {
        true => drawn.count(text),
        false => 0,
    }
}

/// The lines saying how each turn ended, oldest first.
fn turn_lines(drawn: &Drawn) -> impl Iterator<Item = &Value> {
    let ended = [
        "Worked for ",
        "Stopped after ",
        "Failed after ",
        "Ended after ",
    ];
    drawn.iter().filter(move |element| {
        let name = element["name"].as_str().unwrap_or_default();
        drawn.on("conversation") && ended.iter().any(|ended| name.starts_with(ended))
    })
}

/// The chat shows a turn that has ended.
pub(super) fn ended(drawn: &Drawn) -> bool {
    turn_lines(drawn).next().is_some()
}

/// Opens or folds the turn whose line is the `at`th on the screen, or the
/// last with None.
fn turn_over<D: Driver>(journey: &mut D, at: Option<usize>) -> Result<(), String> {
    journey.act("a turn's line", json!({"kind": "tap"}), |drawn| match at {
        Some(at) => turn_lines(drawn).nth(at),
        None => turn_lines(drawn).last(),
    })
}

fn plan_card(drawn: &Drawn) -> bool {
    drawn.has("Approve")
}

/// Nothing on the phone is a step writing the plan file.
fn no_plan_file(drawn: Drawn) -> Result<Drawn, String> {
    match ["/.claude/plans/", "move-the-journal.md"]
        .iter()
        .find(|part| drawn.says(part))
    {
        None => Ok(drawn),
        Some(part) => Err(format!("the plan file shows as a step, naming {part}")),
    }
}

/// The chat's overview is open over it.
fn overview(drawn: &Drawn) -> bool {
    drawn.on("conversation") && drawn.has("Files")
}

/// The chat's overview names the branch the agent's folder is on.
fn on_branch(drawn: &Drawn, branch: &str) -> Result<(), String> {
    match overview(drawn) && drawn.has(branch) {
        true => Ok(()),
        false => Err(format!(
            "the overview does not say it is on {branch:?}:\n{}",
            drawn.record()
        )),
    }
}

/// The server's tool allowed, then its link answered done, with no content.
fn link_done(results: &[Value]) -> Result<(), String> {
    let actions: Vec<&Value> = results.iter().map(|result| &result["action"]).collect();
    if actions == [&json!("accept"), &json!("accept")] && results[1]["content"].is_null() {
        Ok(())
    } else {
        Err(format!("Codex was answered {results:?}"))
    }
}

/// The one prompt carrying the paste and the review, as the desk holds it.
/// The phone's composer keeps a paste and a review as chips after the text,
/// so they follow it in the order they were added.
fn reviewed(chat: &Value, comment: &str) -> Result<(Value, String), String> {
    let sent: Vec<&Value> = items(chat)
        .iter()
        .filter(|item| {
            item["attachments"]
                .as_array()
                .is_some_and(|attached| !attached.is_empty())
        })
        .collect();
    let [item] = sent.as_slice() else {
        return Err(format!(
            "the desk holds {} prompts with attachments",
            sent.len()
        ));
    };
    let attachments = item["attachments"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let kinds: Vec<&Value> = attachments
        .iter()
        .map(|attachment| &attachment["kind"])
        .collect();
    let words: Vec<String> = text(&item["text"])
        .replace('\u{fffc}', " ")
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    if words != ["Please", "check", "against"]
        || kinds != [&json!("text"), &json!("text")]
        || !attachments[1]["review"].is_object()
    {
        return Err(format!(
            "the prompt is not the text, then the paste, then the review: {item}"
        ));
    }
    if attachments[0]["text"] != pasted() || attachments[0]["review"].is_object() {
        return Err("the pasted text arrived changed".to_owned());
    }
    let snapshot = sent_review(&attachments[1], comment)?;
    Ok(((*item).clone(), snapshot))
}

// --- acts ----------------------------------------------------------------

/// Writes `text` in the open chat's composer, after what it holds.
pub(super) fn write<D: Driver>(journey: &mut D, text: &str) -> Result<(), String> {
    journey.act(
        "the composer",
        json!({"kind": "type", "text": text}),
        composer,
    )
}

/// Sends what is written: into the queue where the agent is at work.
pub(super) fn press_send<D: Driver>(journey: &mut D) -> Result<(), String> {
    journey.act("Send", json!({"kind": "tap"}), |drawn| {
        let mut buttons = ["Send", "Queue"].into_iter();
        buttons.find_map(|name| drawn.get(name).filter(|_| drawn.enabled(name)))
    })
}

pub(super) fn send<D: Driver>(journey: &mut D, text: &str) -> Result<(), String> {
    write(journey, text)?;
    press_send(journey)
}

/// The draft cleared.
pub(super) fn clear_draft<D: Driver>(journey: &mut D) -> Result<(), String> {
    journey.act("the composer", json!({"kind": "clear"}), composer)?;
    journey.wait(
        |drawn| composes(drawn) && draft(drawn).is_empty(),
        "the draft cleared",
    )?;
    Ok(())
}

/// The phone's browser finds `host` and lists it as ready to pair; its Pair
/// asks `host`, and the phone shows the number to compare.
pub(super) fn compare_with<D: Driver>(journey: &mut D, host: &str) -> Result<(), String> {
    journey.tab(Tab::Devices)?;
    journey.found(host)?;
    journey.wait(
        |drawn| drawn.on("hosts") && drawn.names().any(|name| only_found(name, host)),
        &format!("{host} found"),
    )?;
    journey.perform(host, "Pair")?;
    journey.wait(
        |drawn| drawn.has("They Match") && drawn.has(&format!("Pairing with {host}")),
        &format!("the number to compare with {host}"),
    )?;
    Ok(())
}

/// Digits alone, as a person compares them.
fn digits(said: &str) -> String {
    said.chars().filter(char::is_ascii_digit).collect()
}

/// The person at the phone says the numbers match, and so does the one at
/// `host`, whose own number is the phone's; the two are then paired.
pub(super) fn agree_with<D: Driver>(journey: &mut D, host: &str) -> Result<(), String> {
    let drawn = journey.wait_for(&["Number", "They Match"])?;
    let number = drawn
        .get("Number")
        .and_then(|number| number["name"].as_str());
    let shown = digits(number.unwrap_or_default());
    journey.tap("They Match")?;
    let asked = journey.request(
        Control::AnswerAsk {
            host: host.to_owned(),
            pair: true,
        },
        None,
    )?;
    if shown.is_empty() || digits(asked["number"].as_str().unwrap_or_default()) != shown {
        return Err(format!(
            "{host} showed another number than {shown}: {asked}"
        ));
    }
    paired_with(journey, host)?;
    journey.tab(Tab::Devices)?;
    journey.wait(
        |drawn| trusted_as(drawn, host).is_ok(),
        &format!("{host} paired"),
    )?;
    Ok(())
}

/// The phone says it paired with `host`, which is put away.
fn paired_with<D: Driver>(journey: &mut D, host: &str) -> Result<(), String> {
    journey.wait_for(&[&format!("Paired with {host}"), "Done"])?;
    journey.tap("Done")?;
    journey.wait(|drawn| !drawn.on("pair"), "the pairing put away")?;
    Ok(())
}

/// Pairs with `host` by asking it.
pub(super) fn pair_by_asking<D: Driver>(journey: &mut D, host: &str) -> Result<(), String> {
    compare_with(journey, host)?;
    agree_with(journey, host)
}

pub(super) fn open_agent<D: Driver>(journey: &mut D, name: &str) -> Result<(), String> {
    journey.tab(Tab::Agents)?;
    back_to_row(journey, name)?;
    journey.tap(name)?;
    journey.wait(composes, &format!("the chat with {name}"))?;
    Ok(())
}

/// The fleet with the agent's row in sight, which is looked for from the top
/// of the list down: it keeps the place it was left at. An agent at work
/// stands at the list's end.
pub(super) fn back_to_row<D: Driver>(journey: &mut D, agent: &str) -> Result<(), String> {
    journey.wait(|drawn| drawn.on("agents"), "the fleet")?;
    let deadline = Instant::now() + Duration::from_secs(60);
    for direction in ["top", "down", "down", "down", "bottom"].iter().cycle() {
        journey.app(json!({"kind": "settle"}))?;
        let drawn = journey.elements()?;
        if drawn.has(agent) {
            break;
        }
        if Instant::now() > deadline {
            return Err(format!("{agent} is not in the fleet:\n{}", drawn.record()));
        }
        journey.app(json!({"kind": "scroll", "direction": direction}))?;
    }
    Ok(())
}

/// Leaves the chat for the fleet and opens it again, so it is read with the
/// keyboard down.
pub(super) fn reopen<D: Driver>(
    journey: &mut D,
    agent: &str,
    ready: impl Fn(&Drawn) -> bool,
) -> Result<Drawn, String> {
    journey.back()?;
    back_to_row(journey, agent)?;
    journey.tap(agent)?;
    journey.wait(
        |drawn| drawn.on("conversation") && ready(drawn),
        "the chat again",
    )
}

/// Back from a chat to the fleet, once the page has finished leaving.
fn leave_chat<D: Driver>(journey: &mut D) -> Result<(), String> {
    journey.back()?;
    journey.wait(|drawn| drawn.on("agents"), "the fleet")?;
    journey.app(json!({"kind": "settle"}))?;
    Ok(())
}

/// Send Back… opens the note the plan goes back with; the send-back under
/// it is offered only once something is written.
fn send_back<D: Driver>(journey: &mut D, note: &str) -> Result<(), String> {
    journey.tap("Send Back…")?;
    journey.type_text("What should change", note)?;
    journey.tap("Send Back")
}

/// Plan picked as Codex's mode on the settings card the model chip opens;
/// the card closed once the agent reports it.
fn plan_mode<D: Driver>(journey: &mut D) -> Result<(), String> {
    let planning = |drawn: &Drawn| drawn.names().any(|name| name.ends_with(", Plan"));
    let chip = |drawn: &Drawn| -> bool { composes(drawn) && planning(drawn) };
    journey.act("the model chip", json!({"kind": "tap"}), model_chip)?;
    journey.wait(|drawn| !composes(drawn), "the agent's settings")?;
    // The mode is the last thing on the settings, which may hold more than
    // fits; they are swiped once they have finished rising.
    journey.app(json!({"kind": "settle"}))?;
    if !journey.elements()?.has("Plan") {
        journey.app(json!({"kind": "scroll", "direction": "bottom"}))?;
    }
    journey.tap("Plan")?;
    // Settings that close once one is picked need no closing.
    let drawn = journey.wait(
        |drawn| chip(drawn) || drawn.selected("Plan"),
        "plan mode current",
    )?;
    if !composes(&drawn) {
        journey.tap("Close")?;
    }
    journey.wait(
        chip,
        "the settings closed and the model chip naming the mode",
    )?;
    Ok(())
}

/// What the agent runs on, between Attach and Send.
fn model_chip(drawn: &Drawn) -> Option<&Value> {
    let under = drawn
        .iter()
        .skip_while(|element| element["name"] != "Attach");
    under.skip(1).find(|element| element["role"] == "button")
}

/// The activity bar slides while the turn runs; under reduced motion it
/// stands still, so the screen can be photographed. Its elapsed time is
/// masked.
pub(super) fn photograph_running<D: Driver>(journey: &mut D, label: &str) -> Result<(), String> {
    journey.reduce_motion(true)?;
    journey.screen(label)?;
    journey.reduce_motion(false)?;
    Ok(())
}

// --- the shared stories --------------------------------------------------

fn reach_host<D: Driver>(journey: &mut D) -> Proved {
    let prompt = "Hello from the phone.";
    let reply = "The desk is reachable.";
    let mut proved = Vec::new();
    journey.launch(Launch {
        first_run: true,
        ..Launch::plain()
    })?;
    // A first run on an iPhone: the fleet says why iOS is about to ask for
    // the local network before anything browses. Android browses with no
    // permission to ask for, so it has nothing to explain.
    if D::CLIENT == Client::Iphone {
        journey.wait_for(&["Look for Devices"])?;
        journey.screen("first-run")?;
        journey.tap("Look for Devices")?;
        proved.push("a first run explained the local network before browsing".to_owned());
    }
    proved.extend(journey.self_checks()?);

    // Unpaired: the phone's own browser finds the desk, and a phone paired
    // with nothing lists it on home, ready to pair.
    journey.found("desk")?;
    journey.wait(
        |drawn| drawn.on("agents") && drawn.has("desk, Nearby"),
        "the desk offered on home",
    )?;
    journey.screen("found-not-paired")?;

    // Pair asks the desk, and the phone shows the number to compare. Saying
    // yes here waits for the person at the desk, whose own yes pairs them.
    compare_with(journey, "desk")?;
    journey.screen("pair-compare")?;
    agree_with(journey, "desk")?;
    let drawn = journey.elements()?;
    trusted_as(&drawn, "desk")?;
    let control = negative_control(trusted_as(&drawn, "laptop"))?;
    journey.screen("paired")?;

    // The desk's agent is in the fleet; the phone opens it, writes, and the
    // desk holds the prompt once and answers.
    open_agent(journey, "desk-work")?;
    send(journey, prompt)?;
    let heard = journey.wait_chat(
        "desk",
        "desk-work",
        |chat| phase(chat) == "IDLE" && prompts(chat, prompt).len() == 1,
        "desk-heard",
    )?;
    reflected_once(&heard, prompt)?;
    journey.wait(|drawn| drawn.says(reply), "the desk's reply on the phone")?;

    // Leaving the chat comes back to the fleet; opened again, the chat holds
    // the prompt and the reply.
    reopen(journey, "desk-work", |drawn| {
        ended(drawn) && drawn.says(reply)
    })?;
    journey.screen("usable-chat")?;
    leave_chat(journey)?;
    proved.extend([
        "the phone's own browser found the desk in the net's scope and listed it as ready to pair".to_owned(),
        "the phone and the desk showed one number, and both people said yes before either trusted the other".to_owned(),
        control,
        "the phone lists desk as its device after pairing".to_owned(),
        format!(
            "the desk's agent opened on the phone; the desk holds {} once and answered",
            quoted(prompt)
        ),
        "leaving the chat came back to the fleet, and the chat opened again held the prompt and the reply".to_owned(),
    ]);
    Ok(proved)
}

fn conversation_decision<D: Driver>(journey: &mut D) -> Proved {
    let agent = "decision-claude";
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    open_agent(journey, agent)?;
    send(journey, PROMPT)?;
    journey.wait(
        |drawn| drawn.says("deploy --check") && drawn.has("Allow"),
        "the permission card",
    )?;
    let sent = journey.wait_chat(
        "desk",
        agent,
        |chat| !prompts(chat, PROMPT).is_empty(),
        "prompt-reflected",
    )?;
    reflected_once(&sent, PROMPT)?;
    let control = negative_control(reflected_once(&sent, &format!("{PROMPT} (a wrong prompt)")))?;
    journey.screen("permission")?;
    journey.tap("Allow")?;
    journey.wait(
        |drawn| composes(drawn) && drawn.says(REPLY),
        "the settled turn",
    )?;
    let settled = journey.wait_chat(
        "desk",
        agent,
        |chat| phase(chat) == "IDLE" && super::holds(chat, REPLY),
        "turn-settled",
    )?;
    reflected_once(&settled, PROMPT)?;
    let mut proved = vec![
        format!("{} reflected once in the desk's chat", quoted(PROMPT)),
        control,
        "the permission card offered its outcomes and Allow was tapped".to_owned(),
        format!("the reply {} arrived and the desk says idle", quoted(REPLY)),
    ];
    let lines = journey.provider_input(agent, "provider-input")?;
    let answers = lines
        .iter()
        .filter(|line| {
            let line = line.to_lowercase();
            line.contains("allow") || line.contains("accept")
        })
        .count();
    if answers != 1 {
        return Err(format!("the provider did not receive one allow: {lines:?}"));
    }
    proved.push("the provider received exactly one allow".to_owned());
    reopen(journey, agent, |drawn| ended(drawn) && drawn.says(REPLY))?;
    journey.screen("settled")?;
    Ok(proved)
}

fn decide_plan<D: Driver>(journey: &mut D) -> Proved {
    let agent = "planner";
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    open_agent(journey, agent)?;
    send(journey, PLAN_PROMPT)?;
    no_plan_file(journey.wait(
        |drawn| plan_card(drawn) && drawn.says("Delete the old journal."),
        "the plan and its decision",
    )?)?;
    journey.screen("plan")?;
    send_back(journey, PLAN_NOTE)?;
    no_plan_file(journey.wait(
        |drawn| {
            plan_card(drawn)
                && drawn.says("Plan sent back")
                && drawn.says(PLAN_NOTE)
                && drawn.says("Keep the old journal for a week.")
        },
        "the revised plan",
    )?)?;
    journey.screen("revised")?;
    journey.tap("Approve")?;
    journey.wait(
        |drawn| composes(drawn) && drawn.says(PLAN_DONE),
        "the approved plan's work",
    )?;
    let settled = journey.wait_chat(
        "desk",
        agent,
        |chat| phase(chat) == "IDLE" && super::holds(chat, PLAN_DONE),
        "plan-settled",
    )?;
    reflected_once(&settled, PLAN_PROMPT)?;
    plans_only(&settled)?;
    let mut extra = items(&settled).to_vec();
    extra.push(json!({"key": "toolu_write", "text": ""}));
    let mut proved = vec![
        format!("{} reflected once in the desk's chat", quoted(PLAN_PROMPT)),
        "the plan read whole in the chat with its decision where the composer was".to_owned(),
        "sent back with a note, the revised plan arrived under the plan sent back; approved, the work ran".to_owned(),
        "the plan file Claude wrote before each plan showed as no step, on the phone or on the desk".to_owned(),
        negative_control(plans_only(&json!({ "items": extra })))?,
    ];
    let decisions = control_responses(&journey.provider_input(agent, "plan-decisions")?)?;
    sent_back_then_approved(&decisions, PLAN_NOTE)?;
    proved.push("Claude received the plan sent back with the note, then one approval".to_owned());
    proved.push(negative_control(sent_back_then_approved(
        &decisions,
        "a note never written",
    ))?);
    no_plan_file(reopen(journey, agent, |drawn| {
        drawn.says(PLAN_DONE) && ended(drawn)
    })?)?;
    journey.screen("approved")?;
    Ok(proved)
}

fn decide_plan_codex<D: Driver>(journey: &mut D) -> Proved {
    let agent = "planner-codex";
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    open_agent(journey, agent)?;
    plan_mode(journey)?;
    send(journey, PLAN_PROMPT)?;
    // The plan is in the chat while the turn still runs, with no decision;
    // opened again, it is read with the keyboard down.
    let streaming =
        |drawn: &Drawn| drawn.says("Delete the old journal.") && composes(drawn) && at_work(drawn);
    journey.wait(streaming, "the plan streaming")?;
    reopen(journey, agent, streaming)?;
    photograph_running(journey, "plan-streaming")?;
    journey.request(open_gate("plan-streamed"), None)?;
    journey.wait(
        |drawn| plan_card(drawn) && drawn.says("Delete the old journal."),
        "the plan's decision",
    )?;
    journey.wait_chat(
        "desk",
        agent,
        |chat| phase(chat) == "NEEDS_YOU",
        "plan-needs-you",
    )?;
    journey.screen("plan-ready")?;
    journey.tap("Approve")?;
    journey.wait(
        |drawn| composes(drawn) && drawn.says(PLAN_DONE) && ended(drawn),
        "the implemented plan's work",
    )?;
    // A second plan, sent back with a note: Codex plans again on it.
    plan_mode(journey)?;
    send(journey, ROTATE_PROMPT)?;
    journey.wait(
        |drawn| plan_card(drawn) && drawn.says("Delete logs older than a week."),
        "the second plan",
    )?;
    send_back(journey, ROTATE_NOTE)?;
    journey.wait(
        |drawn| plan_card(drawn) && drawn.says("Delete logs older than a month."),
        "the revised plan",
    )?;
    journey.wait_chat(
        "desk",
        agent,
        |chat| phase(chat) == "NEEDS_YOU" && prompts(chat, ROTATE_NOTE).len() == 1,
        "revised",
    )?;
    // Opened again, so it is read at rest: the decision stands where the
    // composer was.
    reopen(journey, agent, |drawn| {
        plan_card(drawn) && drawn.says("Delete logs older than a month.")
    })?;
    journey.screen("sent-back")?;
    let expected = [
        ("plan", PLAN_PROMPT),
        ("default", IMPLEMENT),
        ("plan", ROTATE_PROMPT),
        ("plan", ROTATE_NOTE),
    ];
    let turns = codex_turns(&journey.provider_input(agent, "plan-turns")?)?;
    codex_plan_turns(&turns, &expected)?;
    let wrong = [
        expected[0],
        expected[1],
        expected[2],
        ("default", ROTATE_NOTE),
    ];
    let control = negative_control(codex_plan_turns(&turns, &wrong))?;
    Ok(vec![
        "plan picked on the settings card, the plan showed in the chat while Codex's turn still ran".to_owned(),
        "when the turn ended the plan's decision stood where the composer was and the desk said the agent needs you".to_owned(),
        format!(
            "Approve started a turn out of plan mode with {}, and its work ran",
            quoted(IMPLEMENT)
        ),
        "a second plan, sent back with a note, came back revised; the note went as the next prompt, still in plan mode".to_owned(),
        "Codex was started on the prompt and the note in plan mode and on the implement turn in default mode".to_owned(),
        control,
    ])
}

fn answer_questions<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    open_agent(journey, "asker")?;
    send(journey, "Add a settings screen.")?;
    let first = |drawn: &Drawn| drawn.has("How should the settings screen be laid out?");
    journey.wait(first, "the first question")?;
    reopen(journey, "asker", first)?;
    journey.screen("first-question")?;
    // Picked, an option shows its preview above the options.
    journey.tap("Stacked")?;
    journey.wait(
        |drawn| drawn.selected("Stacked") && drawn.says("Palette  terminal"),
        "Stacked's preview",
    )?;
    journey.screen("stacked-preview")?;
    journey.tap("Next")?;
    // The second is answered in the person's own words.
    journey.wait(
        |drawn| drawn.has("Where should the screen open from?"),
        "the second question",
    )?;
    journey.tap("Something else…")?;
    journey.type_text("Something else", OTHER)?;
    journey.tap("Next")?;
    // The third is skipped.
    journey.wait(
        |drawn| drawn.has(SKIPPED) && drawn.has("Skip"),
        "the third question",
    )?;
    journey.tap("Skip")?;
    journey.wait(
        |drawn| {
            drawn.has("Send Answers")
                && drawn.says("Stacked")
                && drawn.says(&format!("“{OTHER}”"))
                && drawn.says("Skipped")
        },
        "the answers for review",
    )?;
    reopen(journey, "asker", |drawn| drawn.has("Send Answers"))?;
    journey.screen("review")?;
    journey.tap("Send Answers")?;
    let done = "Thanks, I'll build it that way.";
    journey.wait(|drawn| composes(drawn) && drawn.says(done), "the reply")?;
    journey.wait_chat("desk", "asker", |chat| phase(chat) == "IDLE", "answered")?;
    reopen(journey, "asker", |drawn| drawn.says(done) && ended(drawn))?;
    journey.screen("answered")?;

    // A second ask, replied to instead in the person's own words.
    send(journey, PALETTE)?;
    journey.wait(
        |drawn| drawn.has("Which palette should it open in?") && drawn.has("Reply Instead"),
        "the second ask",
    )?;
    journey.tap("Reply Instead")?;
    journey.type_text("Reply in your own words", QUESTION_REPLY)?;
    let written = |drawn: &Drawn| drawn.enabled("Send Reply");
    journey.wait(written, "a reply written")?;
    reopen(journey, "asker", written)?;
    journey.screen("reply-instead")?;
    journey.tap("Send Reply")?;
    let later = "I'll leave the palette for later.";
    journey.wait(
        |drawn| composes(drawn) && drawn.says(later),
        "the reply to the reply",
    )?;
    journey.wait_chat(
        "desk",
        "asker",
        |chat| phase(chat) == "IDLE" && prompts(chat, PALETTE).len() == 1,
        "replied",
    )?;
    // The reply is the turn's work, folded under its line: opened, the turn
    // shows it between the line and the answer.
    reopen(journey, "asker", |drawn| {
        drawn.says(later) && turn_lines(drawn).count() > 1
    })?;
    turn_over(journey, None)?;
    journey.wait(
        |drawn| drawn.says(QUESTION_REPLY),
        "the replied turn opened",
    )?;
    journey.screen("replied")?;
    let decisions = control_responses(&journey.provider_input("asker", "answers")?)?;
    answered(&decisions, &answers())?;
    replied(&decisions, QUESTION_REPLY)?;
    let mut wrong = answers();
    wrong[SKIPPED] = json!("Relay");
    Ok(vec![
        "a picked option showed its preview above the options".to_owned(),
        "a picked option, a typed answer under Something else and a skipped question showed together for review".to_owned(),
        "Claude received one answer naming Stacked and the typed text, with the skipped question left out".to_owned(),
        "a second ask, replied to instead, reached Claude as the question refused with the person's words".to_owned(),
        negative_control(answered(&decisions, &wrong))?,
        negative_control(replied(&decisions, "Pick Terminal."))?,
    ])
}

/// The form's team, which says what is picked: "Team *: FOX".
fn team(drawn: &Drawn) -> Option<&Value> {
    drawn.iter().find(|element| {
        let name = element["name"].as_str().unwrap_or_default();
        name.starts_with("Team") && name.contains(": ")
    })
}

fn in_team(drawn: &Drawn, picked: &str) -> bool {
    let name = team(drawn).and_then(|team| team["name"].as_str());
    name.is_some_and(|name| name.ends_with(&format!(": {picked}")))
}

fn tool_server_asks<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    // A tool server's form, its fields in the order the server wrote.
    open_agent(journey, "filer")?;
    send(journey, "File the reconnect flake.")?;
    journey.wait(
        |drawn| drawn.has("Title") && team(drawn).is_some() && drawn.has("Estimate"),
        "the form",
    )?;
    reopen(journey, "filer", |drawn| drawn.has("Title"))?;
    journey.screen("form")?;
    journey.type_text("Title", FORM_TITLE)?;
    // A choice with no default starts unchosen: the person opens it and picks.
    journey.act("the team", json!({"kind": "tap"}), team)?;
    journey.choose("FOX")?;
    journey.wait(|drawn| in_team(drawn, "FOX"), "the team picked")?;
    journey.type_text("Estimate", "3")?;
    let filled = |drawn: &Drawn| {
        drawn.enabled("Submit")
            && drawn.value("Title") == FORM_TITLE
            && in_team(drawn, "FOX")
            && drawn.value("Estimate") == "3"
    };
    journey.wait(filled, "the form filled and ready to submit")?;
    // Leaving the chat mid-form and coming back finds what was typed.
    reopen(journey, "filer", filled)?;
    journey.screen("form-kept")?;
    // What goes is what the form shows.
    journey.tap("Submit")?;
    let filed = "Filed it in Linear.";
    journey.wait(
        |drawn| composes(drawn) && drawn.says(filed),
        "the filed reply",
    )?;
    journey.wait_chat("desk", "filer", |chat| phase(chat) == "IDLE", "filed")?;
    reopen(journey, "filer", |drawn| drawn.says(filed) && ended(drawn))?;
    journey.screen("form-sent")?;
    let decisions = control_responses(&journey.provider_input("filer", "form-answer")?)?;
    form_sent(&decisions, &form())?;
    let mut wrong = form();
    wrong["team"] = json!("CORE");
    let control = negative_control(form_sent(&decisions, &wrong))?;

    // A link: Codex asks to let the server's tool run, then the server
    // sends a link, worded from its own message.
    leave_chat(journey)?;
    open_agent(journey, "linker")?;
    send(journey, "Check the relay's error rate.")?;
    journey.wait(
        |drawn| drawn.says("grafana") && drawn.has("Allow"),
        "the tool's ask",
    )?;
    journey.tap("Allow")?;
    journey.wait(
        |drawn| drawn.has("Open Link") && drawn.says("https://grafana.example.com/login"),
        "the link",
    )?;
    reopen(journey, "linker", |drawn| drawn.has("Open Link"))?;
    journey.screen("link")?;
    journey.tap("I’m done")?;
    let reply = "I'll read the dashboards another way.";
    journey.wait(|drawn| composes(drawn) && drawn.says(reply), "the reply")?;
    journey.wait_chat("desk", "linker", |chat| phase(chat) == "IDLE", "linked")?;
    let results = codex_results(&journey.provider_input("linker", "link-answers")?)?;
    link_done(&results)?;
    reopen(journey, "linker", |drawn| drawn.says(reply) && ended(drawn))?;
    journey.screen("link-done")?;
    Ok(vec![
        "the form asked for title, team and estimate in the server's order and showed the answers before they went".to_owned(),
        "leaving the chat mid-form and coming back found the values typed".to_owned(),
        format!(
            "Claude received the form accepted with {{'title': {}, 'team': 'FOX', 'estimate': 3}}",
            quoted(FORM_TITLE)
        ),
        control,
        "Codex's ask to run the server's tool was allowed, then the link showed its message and address".to_owned(),
        "I’m done answered the link: Codex received two accepts, the link's with no content".to_owned(),
        negative_control(link_done(&[results[0].clone(), json!({"action": "decline"})]))?,
    ])
}

/// The waiting prompt that is `at`th from the oldest, back in the composer.
pub(super) fn take_back<D: Driver>(journey: &mut D, at: usize) -> Result<(), String> {
    journey.act("Take Back", json!({"kind": "tap"}), |drawn| {
        drawn.all("Take Back").nth(at)
    })
}

fn queue_and_steer<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    open_agent(journey, "worker")?;
    send(journey, RUN)?;
    journey.wait(
        |drawn| drawn.says("scripts/soak --for 1h") && at_work(drawn),
        "the long run",
    )?;
    // While it works, prompts queue under the feed.
    send(journey, STEER)?;
    send(journey, WITHDRAWN)?;
    let both = |drawn: &Drawn| {
        queued(drawn)
            == [
                (STEER.to_owned(), "queued".to_owned()),
                (WITHDRAWN.to_owned(), "queued".to_owned()),
            ]
    };
    journey.wait(both, "two queued")?;
    reopen(journey, "worker", both)?;
    photograph_running(journey, "queued")?;
    // Withdrawn, the newest is a draft again, and cleared.
    take_back(journey, 1)?;
    journey.wait(
        |drawn| {
            draft(drawn) == WITHDRAWN && queued(drawn) == [(STEER.to_owned(), "queued".to_owned())]
        },
        "the withdrawn prompt back in the composer",
    )?;
    clear_draft(journey)?;
    // The other goes into the turn now.
    journey.tap("Send Now")?;
    let steered = |drawn: &Drawn| queued(drawn) == [(STEER.to_owned(), "steered".to_owned())];
    journey.wait(steered, "the prompt steered into the turn")?;
    reopen(journey, "worker", steered)?;
    photograph_running(journey, "steered")?;
    journey.request(open_gate("run-done"), None)?;
    journey.wait(
        |drawn| queued(drawn).is_empty() && drawn.says("The run finished.") && !at_work(drawn),
        "the turn's end",
    )?;
    let settled = journey.wait_chat("desk", "worker", |chat| phase(chat) == "IDLE", "settled")?;
    reflected_once(&settled, RUN)?;
    reflected_once(&settled, STEER)?;
    never_sent(&settled, WITHDRAWN)?;
    let control = negative_control(never_sent(&settled, STEER))?;
    reopen(journey, "worker", |drawn| {
        drawn.says("The run finished.") && ended(drawn)
    })?;
    journey.screen("finished")?;
    Ok(vec![
        "two prompts sent while the agent worked queued under the feed".to_owned(),
        "withdrawn, the newest came back to the composer as a draft and was cleared; the desk never received it".to_owned(),
        format!(
            "sent now, {} went into the running turn and the desk holds it once",
            quoted(STEER)
        ),
        control,
    ])
}

fn send_while_away<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "cabin")?;
    open_agent(journey, "backups")?;
    // The cabin goes out of reach: its daemon stops, its agent kept.
    journey.request(stop_daemon("cabin"), None)?;
    journey.wait(
        |drawn| out_of_reach(drawn, "cabin"),
        "the cabin out of reach",
    )?;
    // Send is off: the message stays in the composer, unsent, and is still
    // there after leaving the chat.
    write(journey, BACKUP)?;
    journey.wait(
        |drawn| kept_unsent(drawn, BACKUP),
        "the message kept unsent",
    )?;
    reopen(journey, "backups", |drawn| {
        kept_unsent(drawn, BACKUP) && out_of_reach(drawn, "cabin")
    })?;
    journey.screen("away")?;

    // The cabin back: the message is still in the composer, and Send sends
    // it.
    journey.request(restart_daemon("cabin"), None)?;
    journey.wait(
        |drawn| draft(drawn) == BACKUP && can_send(drawn),
        "Send on again with the message kept",
    )?;
    press_send(journey)?;
    journey.wait(|drawn| drawn.says(BACKUP_DONE) && ended(drawn), "the reply")?;
    let heard = journey.wait_chat(
        "cabin",
        "backups",
        |chat| phase(chat) == "IDLE" && prompts(chat, BACKUP).len() == 1,
        "sent",
    )?;
    reflected_once(&heard, BACKUP)?;
    let control = negative_control(never_sent(&heard, BACKUP))?;
    reopen(journey, "backups", |drawn| {
        drawn.says(BACKUP_DONE) && ended(drawn)
    })?;
    journey.screen("sent")?;
    Ok(vec![
        "with the cabin out of reach, Send was off and the message stayed in the composer, unsent, across leaving the chat".to_owned(),
        format!(
            "with the cabin back, Send sent {}, and the cabin holds it once",
            quoted(BACKUP)
        ),
        control,
    ])
}

const LIMIT: &str = "Usage limit reached · resets ";
const SIGNED_OUT: &str = "Claude needs you to sign in";
const SIGN_IN: &str = "Run claude and sign in with /login on desk.";
const RETRY: &str = "Signed in elsewhere? Send a message to try again.";

fn composer_limits<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    // Stopped at a usage limit, the composer says so and when it resets
    // where the next message is typed, and sending still works. A screen
    // does not record the composer's words, so they are checked here.
    let limit_named = |drawn: &Drawn| composer_says(drawn).starts_with(LIMIT);
    open_agent(journey, "limited")?;
    journey.wait(
        |drawn| limit_named(drawn) && composes(drawn),
        "the limit named over the composer",
    )?;
    reopen(journey, "limited", limit_named)?;
    journey.screen("limit")?;
    send(journey, "Try again.")?;
    journey.wait(
        |drawn| drawn.says("Done after the limit.") && ended(drawn),
        "the reply past the limit",
    )?;
    let past = journey.wait_chat(
        "desk",
        "limited",
        |chat| phase(chat) == "IDLE" && prompts(chat, "Try again.").len() == 1,
        "limited-sent",
    )?;
    reflected_once(&past, "Try again.")?;
    let control = negative_control(reflected_once(&past, "Try again. (a wrong prompt)"))?;

    // A refused credential puts a notice over the composer: Claude must be
    // signed in again on the host it runs on. The composer still sends, and
    // sending is the retry once Claude is signed in elsewhere.
    leave_chat(journey)?;
    open_agent(journey, "expired")?;
    send(journey, "Check the links.")?;
    let asked = |drawn: &Drawn| {
        drawn.says(SIGNED_OUT) && drawn.says(SIGN_IN) && drawn.says(RETRY) && composes(drawn)
    };
    journey.wait(asked, "the sign-in notice over the composer")?;
    let refused = journey.wait_chat("desk", "expired", |chat| phase(chat) == "IDLE", "refused")?;
    reflected_once(&refused, "Check the links.")?;
    reopen(journey, "expired", asked)?;
    journey.screen("sign-in")?;
    send(journey, "Try them again.")?;
    journey.wait(
        |drawn| drawn.says("Links checked.") && !drawn.says(SIGNED_OUT),
        "the answer that clears the notice",
    )?;
    let retried = journey.wait_chat(
        "desk",
        "expired",
        |chat| phase(chat) == "IDLE" && prompts(chat, "Try them again.").len() == 1,
        "retried",
    )?;
    reflected_once(&retried, "Try them again.")?;
    Ok(vec![
        "stopped at its usage limit the chat's composer said so and when it resets".to_owned(),
        "a prompt still went past the limit and was answered; the desk holds it once".to_owned(),
        control,
        "refused its credential, Claude's chat put a sign-in notice over a composer that still sends, naming desk to sign in on".to_owned(),
        "the desk holds the refused turn's prompt once".to_owned(),
        "signed in again, a message sent from that composer was answered, the answer took the notice away, and the desk holds it once".to_owned(),
    ])
}

/// New Agent, open, set to run `agent` on `host`, in the folder it offers.
/// It starts on the device and the kind most recently at work.
pub(super) fn new_agent<D: Driver>(journey: &mut D, host: &str, agent: &str) -> Result<(), String> {
    for (what, wanted) in [("Device", host), ("Agent", agent)] {
        let drawn = journey.wait(
            |drawn| drawn.on("new-agent") && drawn.enabled(what),
            &format!("New Agent offering its {what}"),
        )?;
        let picked = format!("{what}, {wanted}");
        if !drawn.has(&picked) {
            journey.tap(what)?;
            journey.choose(wanted)?;
        }
        journey.wait_for(&[&picked])?;
    }
    journey.wait(
        |drawn| drawn.enabled(&format!("Start on {host}")),
        "New Agent ready to start",
    )?;
    Ok(())
}

fn manage_agent<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    let before = ids(&journey.wait_inventory("desk", |_| true, "inventory-before")?);

    // Created from the fleet: Claude on the desk, whose chat opens.
    journey.tab(Tab::Agents)?;
    journey.tap("New Agent")?;
    new_agent(journey, "desk", "Claude")?;
    journey.tap("Start on desk")?;
    let created = journey.wait_inventory(
        "desk",
        |agents| ids(agents).difference(&before).count() == 1,
        "created",
    )?;
    let id = ids(&created)
        .difference(&before)
        .next()
        .cloned()
        .unwrap_or_default();
    // Unnamed, an agent is given a word-pair name by its host, so the story
    // reads the one it was given.
    let named = listed(&created, &id)
        .and_then(|agent| agent["name"].as_str())
        .unwrap_or_default()
        .to_owned();
    lifecycle(&created, &id, &named, LIVE)?;
    journey.wait(composes, "the chat")?;
    send(journey, HELLO)?;
    journey.wait(
        |drawn| replies(drawn, READY) == 1 && ended(drawn),
        "the first reply",
    )?;

    // Renamed from the chat's menu: the desk lists the same agent under it.
    journey.tap("More")?;
    journey.choose("Rename")?;
    journey.wait_for(&["Name", "Rename"])?;
    journey.clear("Name")?;
    journey.type_text("Name", "helper")?;
    journey.tap("Rename")?;
    let renamed = journey.wait_inventory(
        "desk",
        |agents| listed(agents, &id).is_some_and(|agent| agent["name"] == "helper"),
        "renamed",
    )?;
    lifecycle(&renamed, &id, "helper", LIVE)?;
    journey.wait(
        |drawn| composes(drawn) && drawn.has("helper"),
        "the new name on the phone",
    )?;
    reopen(journey, "helper", |drawn| replies(drawn, READY) == 1)?;
    journey.screen("renamed")?;

    // Settled: exited on the desk with its history kept, put away on the
    // phone's Settled page, and resumable.
    settle_from_menu(journey)?;
    let settled = journey.wait_inventory(
        "desk",
        |agents| {
            listed(agents, &id)
                .is_some_and(|agent| agent["lifecycle"] == EXITED && agent["filing"] == SETTLED)
        },
        "settled",
    )?;
    lifecycle(&settled, &id, "helper", EXITED)?;
    let control = negative_control(lifecycle(&settled, &id, "helper", LIVE))?;
    let kept = journey.chat("desk", &id, "history-kept")?;
    reflected_once(&kept, HELLO)?;
    if !super::holds(&kept, READY) {
        return Err(format!(
            "the settled agent's history lost its reply: {kept}"
        ));
    }
    open_settled(journey, "helper")?;
    journey.tap("helper")?;
    journey.wait(
        |drawn| composes(drawn) && replies(drawn, READY) == 1,
        "the settled chat",
    )?;
    journey.screen("exited-and-resumable")?;

    // Resumed by sending, as to any agent: the same identity, live again
    // and back among the fleet's agents.
    send(journey, BACK)?;
    let resumed = journey.wait_inventory(
        "desk",
        |agents| {
            listed(agents, &id)
                .is_some_and(|agent| agent["lifecycle"] == LIVE && agent["filing"] == ACTIVE)
        },
        "resumed",
    )?;
    lifecycle(&resumed, &id, "helper", LIVE)?;
    let chat = journey.wait_chat(
        "desk",
        &id,
        |chat| prompts(chat, BACK).len() == 1 && phase(chat) == "IDLE",
        "resumed-chat",
    )?;
    reflected_once(&chat, HELLO)?;
    reflected_once(&chat, BACK)?;
    journey.wait(|drawn| replies(drawn, READY) == 2, "the resumed reply")?;
    // Off the Settled page, which no longer lists it, to the fleet, which
    // does.
    journey.back()?;
    journey.wait(
        |drawn| drawn.on("settled") && drawn.has("Nothing settled"),
        "the Settled page with nothing on it",
    )?;
    journey.back()?;
    back_to_row(journey, "helper")?;
    journey.tap("helper")?;
    journey.wait(
        |drawn| replies(drawn, READY) == 2 && ended(drawn),
        "the chat again",
    )?;
    journey.screen("resumed")?;

    // Deleted, explicitly: only a settled agent offers it, so settled again
    // first, then gone from the Settled page and from the desk.
    settle_from_menu(journey)?;
    journey.wait_inventory(
        "desk",
        |agents| {
            listed(agents, &id)
                .is_some_and(|agent| agent["lifecycle"] == EXITED && agent["filing"] == SETTLED)
        },
        "settled-again",
    )?;
    open_settled(journey, "helper")?;
    journey.tap("helper")?;
    journey.wait(
        |drawn| composes(drawn) && !at_work(drawn),
        "the settled chat again",
    )?;
    journey.tap("More")?;
    journey.choose("Delete Agent")?;
    journey.tap("Delete")?;
    journey.wait(
        |drawn| drawn.on("settled") && drawn.has("Nothing settled"),
        "the Settled page with nothing on it",
    )?;
    journey.wait_inventory("desk", |agents| listed(agents, &id).is_none(), "deleted")?;
    journey.screen("deleted")?;
    Ok(vec![
        "New Agent on the desk created a Claude agent the desk lists under its directory's name, and its chat answered".to_owned(),
        "Rename from the chat's menu: the desk lists the same id as helper".to_owned(),
        "Settle: the chat closed, the desk lists it exited and settled, with its prompt and reply kept, and the phone lists it on the Settled page".to_owned(),
        control,
        "a message from the settled agent's exited composer resumed the same id, filed it back among the fleet's agents, and each prompt is in the desk's chat once".to_owned(),
        "settled again, Delete Agent from its chat on the Settled page: gone from the phone and from the desk".to_owned(),
    ])
}

/// Settles the open chat's agent from its menu. An idle agent is settled at
/// once, with nothing to confirm, and the chat closes.
fn settle_from_menu<D: Driver>(journey: &mut D) -> Result<(), String> {
    journey.tap("More")?;
    journey.choose("Settle")?;
    journey.wait(|drawn| !drawn.on("conversation"), "the chat closed")?;
    Ok(())
}

/// The Settled page from the foot of the fleet, once it lists `agent`.
pub(super) fn open_settled<D: Driver>(journey: &mut D, agent: &str) -> Result<(), String> {
    back_to_row(journey, "Settled")?;
    journey.tap("Settled")?;
    journey.wait(
        |drawn| drawn.on("settled") && drawn.has(agent),
        "the Settled page",
    )?;
    Ok(())
}

/// The port of the server the terminal's story starts on the desk.
const TERMINAL_PORT: u16 = 41876;

/// What the open terminal shows.
fn cells(drawn: &Drawn) -> Option<&Value> {
    let filled = |element: &&Value| element["value"].as_str().is_some_and(|it| !it.is_empty());
    drawn.all("Terminal").find(filled)
}

fn grid(drawn: &Drawn) -> &str {
    cells(drawn).map_or("", |cells| cells["value"].as_str().unwrap_or_default())
}

fn type_in_terminal<D: Driver>(journey: &mut D, text: &str) -> Result<(), String> {
    journey.act("the terminal", json!({"kind": "type", "text": text}), cells)
}

/// Does what a screen reader offers on the terminal under that name.
fn in_terminal<D: Driver>(journey: &mut D, action: &str) -> Result<(), String> {
    let ask = json!({"kind": "perform", "action": action});
    journey.act("the terminal", ask, |drawn| {
        cells(drawn).filter(|cells| {
            let offered = cells["actions"].as_array();
            offered.is_some_and(|offered| offered.iter().any(|one| one == action))
        })
    })
}

/// A terminal in the agent's workspace: what is typed reaches the shell as
/// it is typed, a failed command goes into the chat, the screen is the same
/// after the app was away, and a server's address opens the preview.
fn terminal<D: Driver>(journey: &mut D) -> Proved {
    let work = journey.ready().root.join("desk/work");
    review_repository(&work)?;
    std::fs::write(
        work.join("check.sh"),
        "printf 'case one \\033[32mok\\033[0m\\ncase two \\033[31mFAILED\\033[0m\\n'\nexit 3\n",
    )
    .map_err(|error| error.to_string())?;

    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    open_agent(journey, "builder")?;
    journey.tap("More")?;
    journey.choose("Terminal")?;
    let shows = |drawn: &Drawn, text: &str| grid(drawn).contains(text);
    journey.wait(
        |drawn| shows(drawn, "work $"),
        "a prompt in the agent's folder",
    )?;

    // The shell's own grey suggestion, taken with the row's arrow.
    type_in_terminal(journey, "git sta")?;
    journey.wait(
        |drawn| shows(drawn, "git status --short"),
        "the shell's suggestion",
    )?;
    journey.screen("terminal-suggestion")?;
    journey.tap("Right arrow")?;
    type_in_terminal(journey, "\n")?;
    journey.wait(|drawn| shows(drawn, " M deploy.sh"), "what git says")?;

    type_in_terminal(journey, "sh ./check.sh\n")?;
    journey.wait(|drawn| shows(drawn, "case two FAILED"), "the failed check")?;
    journey.screen("terminal-failed")?;

    // Behind another app for longer than iOS lets a link live.
    let before = grid(&journey.elements()?).to_owned();
    journey.away(Duration::from_secs(10))?;
    journey.wait(
        |drawn| !drawn.says("Reconnecting…") && grid(drawn) == before,
        "the same screen, connected again",
    )?;

    // The failed command, into the composer, and then to the agent.
    in_terminal(journey, "Send “sh ./check.sh” to Chat")?;
    journey.wait(
        |drawn| composes(drawn) && drawn.says("$ sh ./check.sh"),
        "the command in the composer",
    )?;
    journey.screen("terminal-in-composer")?;
    send(journey, "Why does this fail?")?;
    journey.wait(
        |drawn| drawn.says("The check fails on its second case"),
        "the agent's answer",
    )?;
    // The agent reads its folder's changes as the turn ends.
    journey.wait(|drawn| changes(drawn).is_some(), "the folder's changes")?;
    journey.screen("terminal-card")?;
    let received = journey.provider_input("builder", "what the agent read")?;
    if !received.iter().any(|line| line.contains("case two FAILED")) {
        return Err(format!("the agent was not sent the output: {received:?}"));
    }

    // Opened again, it is the same shell, and still takes what is typed.
    journey.tap("More")?;
    journey.choose("Terminal")?;
    journey.wait(|drawn| shows(drawn, "case two FAILED"), "the same terminal")?;

    // A server started in it prints its address, which opens the preview.
    std::fs::write(
        work.join("index.html"),
        "<!doctype html><title>Served from the terminal</title><h1>Hello</h1>\n",
    )
    .map_err(|error| error.to_string())?;
    type_in_terminal(
        journey,
        &format!("python3 -m http.server {TERMINAL_PORT} --bind 127.0.0.1\n"),
    )?;
    journey.wait(
        |drawn| shows(drawn, "Serving HTTP on"),
        "the server's address",
    )?;
    in_terminal(
        journey,
        &format!("Open “http://127.0.0.1:{TERMINAL_PORT}/”"),
    )?;
    journey.wait(browsing, "the preview")?;
    let page = page_reading(journey, PAGE_READING, |page| {
        page["title"] == "Served from the terminal"
    })?;
    journey.back()?;
    journey.wait(
        |drawn| shows(drawn, "GET / HTTP"),
        "the same terminal, with the request the page made",
    )?;
    // Over a running command the keyboard stays down until asked for, and
    // the simulator, which has one attached, leaves the key row down with it.
    type_in_terminal(journey, " ")?;
    journey.tap("Control C")?;
    type_in_terminal(journey, "echo still $((40+2))\n")?;
    journey.wait(|drawn| shows(drawn, "still 42"), "the shell's answer")?;

    // What a command printed, copied and pasted at the prompt.
    in_terminal(journey, "Copy the output of “echo still $((40+2))”")?;
    journey.tap("More")?;
    journey.choose("Paste")?;
    journey.wait(
        |drawn| shows(drawn, "work $ still 42"),
        "what was copied, at the prompt",
    )?;

    // The workspace's terminals, each with its folder, and a new one.
    journey.tap("Terminals")?;
    journey.wait(
        |drawn| drawn.selected("work") && drawn.has("New Terminal"),
        "the terminal in the list, as the one in front",
    )?;
    Ok(vec![
        "the shell drew its suggestion as the words were typed, and the row's arrow accepted it".to_owned(),
        "after ten seconds behind another app the terminal drew the same screen, connected".to_owned(),
        "the failed command went into the composer from the terminal, and the agent read its output".to_owned(),
        "opened again from the chat, the terminal was the same shell with the same screen".to_owned(),
        format!(
            "the address a server printed in the terminal opened the preview, titled {}, and back from it the terminal showed the request",
            page["title"]
        ),
        "a command's output was copied and pasted at the prompt from the terminal's menu".to_owned(),
        "the list of terminals showed the shell as the one in front, and offered a new one".to_owned(),
    ])
}

/// What the agent changed in its folder, which opens the review: "1 file
/// changed, 1 added, 1 removed".
fn changes(drawn: &Drawn) -> Option<&Value> {
    drawn.iter().find(|element| {
        let name = element["name"].as_str().unwrap_or_default();
        let files = name.split(", ").next().unwrap_or_default();
        files.ends_with("file changed") || files.ends_with("files changed")
    })
}

fn attachment_or_review<D: Driver>(journey: &mut D) -> Proved {
    let work = journey.ready().root.join("desk/work");
    review_repository(&work)?;
    // An agent reads its folder's git facts when it starts and when a turn
    // ends, and the reviewer started before its folder was a repository:
    // start it again so the phone has changes to offer for review.
    journey.request(
        Control::SettleAgent {
            agent: "reviewer".to_owned(),
        },
        None,
    )?;
    journey.request(
        Control::Resume {
            agent: "reviewer".to_owned(),
            text: None,
        },
        None,
    )?;

    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    open_agent(journey, "reviewer")?;

    // Text, a long paste that becomes one chip, more text.
    write(journey, "Please check")?;
    journey.act(
        "the composer",
        json!({"kind": "paste", "text": pasted()}),
        composer,
    )?;
    journey.wait(|drawn| drawn.says("Pasted text"), "the paste as one chip")?;
    // The field keeps the space it put between the words and the paste.
    write(journey, "against")?;

    // A review of the desk's working tree, with a comment on one line.
    journey.act("the folder's changes", json!({"kind": "tap"}), changes)?;
    let edit = "line 3, added: rsync --delete build/ prod:/srv";
    journey.wait(
        |drawn| drawn.on("review") && drawn.has(edit),
        "the review's changed line",
    )?;
    journey.perform(edit, "Select Line")?;
    journey.wait_for(&["Line 3", "Comment"])?;
    journey.screen("review-diff")?;
    journey.tap("Comment")?;
    journey.type_text("Comment on line 3", COMMENT)?;
    journey.tap("Comment")?;
    journey.wait(
        |drawn| drawn.says(COMMENT) && drawn.has("Write Message"),
        "the comment on the line",
    )?;
    journey.screen("review-comment")?;
    journey.tap("Write Message")?;
    journey.wait(
        |drawn| composes(drawn) && drawn.says("Review · 1 comment"),
        "the chat again, the review's chip in the composer",
    )?;

    // The message was written over the review, which going back returns to,
    // and the chat is under that. Read there with the keyboard down: the
    // draft keeps its text and both chips.
    journey.back()?;
    journey.wait(|drawn| drawn.has("Write Message"), "the review again")?;
    journey.back()?;
    journey.wait(
        |drawn| composes(drawn) && drawn.says("Pasted text"),
        "the chat again",
    )?;
    journey.screen("composer-tokens")?;
    press_send(journey)?;
    journey.wait(
        |drawn| drawn.says("I read the review."),
        "the reviewer's reply",
    )?;

    // The desk received the text, the paste's exact text, and the review as
    // text naming its snapshot and the comment on its code.
    let received = journey.wait_chat(
        "desk",
        "reviewer",
        |chat| {
            phase(chat) == "IDLE"
                && items(chat).iter().any(|item| {
                    item["attachments"]
                        .as_array()
                        .is_some_and(|attached| !attached.is_empty())
                })
        },
        "received",
    )?;
    let (item, snapshot) = reviewed(&received, COMMENT)?;
    let control =
        negative_control(reviewed(&received, &format!("{COMMENT} (a wrong comment)")).map(drop))?;
    snapshot_outside(&work, &text(&item["attachments"][1]["text"]), &snapshot)?;

    // The desk's review holds the comment, sent in round 1 on that
    // snapshot.
    let desk_review = Control::Review {
        host: "desk".to_owned(),
        agent: "reviewer".to_owned(),
    };
    wait_sent_on_desk(
        || journey.request(desk_review.clone(), None),
        COMMENT,
        &snapshot,
    )?;
    journey.request(desk_review, Some("desk-review"))?;

    // Opened again, the chat shows what was sent and the reply.
    reopen(journey, "reviewer", |drawn| {
        drawn.says("I read the review.") && ended(drawn)
    })?;
    journey.screen("reopened")?;

    // The overview names the branch the agent's folder is on and counts the
    // files changed there. The count can arrive after the branch, so the
    // screen waits for both.
    journey.tap("More")?;
    journey.choose("Overview")?;
    let drawn = journey.wait(
        |drawn| overview(drawn) && changes(drawn).is_some(),
        "the overview's branch and its changes",
    )?;
    on_branch(&drawn, "main")?;
    let branch_control = negative_control(on_branch(&drawn, "develop"))?;
    journey.screen("overview-branch")?;
    Ok(vec![
        "the prompt reached the desk as the text, then the paste, then the review, as the composer showed them".to_owned(),
        "the paste arrived as one attachment holding exactly the twelve lines pasted".to_owned(),
        format!(
            "the review reached the agent as text: deploy.sh line 3, the changed line as diff, then {}, and the snapshot its line numbers refer to",
            quoted(COMMENT)
        ),
        control,
        "the snapshot is a commit kept outside the repository; the command the review gives reads it and finds the tree unmoved, and it holds the edit".to_owned(),
        "the desk's review holds the comment, sent in round 1 on that snapshot".to_owned(),
        "the chat opened again shows what was sent and the reply".to_owned(),
        "the chat's overview names the branch its folder is on, main".to_owned(),
        branch_control,
    ])
}

const FIRST: &str = "The recovery state is safely stored.";
const SECOND: &str = "A second turn arrived while you were away.";
const THIRD: &str = "Back after the restart.";
const DRAFT: &str = "Pick up where we left off.";
/// How long a desk keeps its agents with its daemon stopped, in the
/// topologies whose stories stop it and wait for it to come back:
/// `agent_grace_secs` in phone-stories.json and phone-push.json. It is longer
/// than a phone's dial to a gone desk takes to fail and the acts a story
/// makes meanwhile, and the stories say so plainly when an outage outgrows it.
const DESK_GRACE: Duration = Duration::from_secs(120);

/// The open chat's header says the desk is away, its link not up: what a
/// chat whose composer an ask has taken shows of the desk being gone.
fn desk_away(drawn: &Drawn) -> bool {
    titled(drawn, "desk · away")
}

fn leave_and_recover<D: Driver>(journey: &mut D) -> Proved {
    // A real first run makes the phone's replica of the desk's agent.
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    open_agent(journey, "keeper")?;
    journey.wait(|drawn| drawn.says(FIRST) && ended(drawn), "the first turn")?;
    journey.quit()?;

    // The desk moves on while the phone is closed, then goes out of reach:
    // its daemon stops, and its agent keeps its journal.
    journey.request(
        Control::Send {
            agent: "keeper".to_owned(),
            text: "Carry on.".to_owned(),
        },
        None,
    )?;
    journey.wait_chat(
        "desk",
        "keeper",
        |chat| phase(chat) == "IDLE" && super::holds(chat, SECOND),
        "desk-moved-on",
    )?;
    journey.request(stop_daemon("desk"), None)?;
    let away = Instant::now();

    // Opened again, the app paints the chat from its own store: the cached
    // tail, the desk out of reach, and a composer that keeps a draft.
    journey.relaunch(Launch::plain())?;
    journey.tab(Tab::Agents)?;
    back_to_row(journey, "keeper")?;
    journey.tap("keeper")?;
    // The desk reads as connecting until the phone's dial to it fails, at
    // the daemon's ten-second limit: the chat is waited on until its own
    // field and header say it is out of reach.
    let drawn = journey.wait(
        |drawn| replies(drawn, FIRST) > 0 && out_of_reach(drawn, "desk"),
        "the cached chat, out of reach",
    )?;
    if drawn.says(SECOND) {
        return Err("the cached chat shows a turn the phone never received".to_owned());
    }
    write(journey, DRAFT)?;
    let drawn = journey.wait(|drawn| draft(drawn) == DRAFT, "the draft written")?;
    if current(&drawn) {
        return Err("the chat reads current with the desk out of reach".to_owned());
    }
    let detached = reopen(journey, "keeper", |drawn| {
        draft(drawn) == DRAFT && out_of_reach(drawn, "desk")
    })?;
    if replies(&detached, FIRST) == 0 || detached.says(SECOND) {
        return Err("the chat opened again is not the cached tail out of reach".to_owned());
    }
    journey.screen("cached-offline")?;
    journey.record().observations.insert(
        "seconds-out-of-reach".to_owned(),
        json!((away.elapsed().as_secs_f64() * 10.0).round() / 10.0),
    );

    // The desk comes back: the missed turn appends once, and the chat says
    // it is current only once it has. Its agents outlive its daemon by the
    // grace its topology gives them, which is longer than the phone's dial
    // timeout and the acts above take; an outage past it ends the agent,
    // and the chat would rightly never offer Send, so it is said plainly.
    let outage = away.elapsed();
    if outage >= DESK_GRACE {
        return Err(format!(
            "the desk was away {}s, past the {}s its agents outlive its daemon",
            outage.as_secs(),
            DESK_GRACE.as_secs()
        ));
    }
    journey.request(restart_daemon("desk"), None)?;
    let deadline = Instant::now() + Duration::from_secs(60);
    let drawn = loop {
        let drawn = journey.elements()?;
        if current(&drawn) && replies(&drawn, SECOND) == 0 {
            return Err("the chat read current before the missed turn arrived".to_owned());
        }
        if current(&drawn) {
            break drawn;
        }
        if Instant::now() > deadline {
            let desk = journey.request(
                Control::Inventory {
                    host: "desk".to_owned(),
                },
                Some("desk-after-return"),
            )?;
            return Err(format!(
                "the chat did not come back after the desk did; the desk lists {}",
                desk["agents"]
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    journey
        .record()
        .actions
        .push("reached the missed turn, then a current chat".to_owned());
    if replies(&drawn, SECOND) != 1 || draft(&drawn) != DRAFT {
        return Err(format!(
            "the missed turn did not append once with the draft kept: {} rows of it, the field holding {:?}",
            replies(&drawn, SECOND),
            draft(&drawn)
        ));
    }
    press_send(journey)?;
    journey.wait(
        |drawn| replies(drawn, THIRD) > 0,
        "the reply to the kept draft",
    )?;
    let after = journey.wait_chat(
        "desk",
        "keeper",
        |chat| phase(chat) == "IDLE" && super::holds(chat, THIRD),
        "sent-after-return",
    )?;
    reflected_once(&after, DRAFT)?;
    let control = negative_control(reflected_once(&after, &format!("{DRAFT} (a wrong draft)")))?;
    reopen(journey, "keeper", |drawn| replies(drawn, THIRD) > 0)?;
    journey.screen("reconciled")?;

    // The desk loses power back to a checkpoint: the phone's replica is
    // Reset, and its rows stay on screen until the rebuilt chat swaps in.
    journey.request(
        Control::Checkpoint {
            host: "desk".to_owned(),
        },
        None,
    )?;
    journey.request(
        Control::Rewind {
            host: "desk".to_owned(),
            cuts: Vec::new(),
        },
        None,
    )?;
    // A restored drive has no running processes: an idle agent stays live
    // (suspended) across the reboot while the rebuilt chat swaps in under
    // the rows on screen, which never leave in between.
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let drawn = journey.elements()?;
        if replies(&drawn, FIRST) == 0 || replies(&drawn, THIRD) == 0 {
            return Err("rows left the screen during the Reset".to_owned());
        }
        if current(&drawn) {
            break;
        }
        if Instant::now() > deadline {
            return Err("the rebuilt chat never swapped in under the open chat".to_owned());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    journey
        .record()
        .actions
        .push("the rows stayed on screen until the rebuilt chat swapped in".to_owned());
    reopen(journey, "keeper", |drawn| {
        replies(drawn, THIRD) > 0 && current(drawn)
    })?;
    journey.screen("after-reset")?;
    Ok(vec![
        "opened again with the desk out of reach, the app painted the cached chat from its own store, without the turn it never received, and did not read current".to_owned(),
        "the draft typed while out of reach was kept".to_owned(),
        "when the desk came back the missed turn appeared once, and only then did the chat read current".to_owned(),
        "the kept draft reached the desk once and was answered".to_owned(),
        control,
        "rows stayed on screen through the desk's rewind and Reset until the rebuilt chat swapped in, reading the agent stopped".to_owned(),
    ])
}

/// The account a person picks from the account disc's menu.
fn switch_to<D: Driver>(journey: &mut D, account: &str) -> Result<(), String> {
    journey.tab(Tab::Agents)?;
    journey.tap(ACCOUNTS)?;
    journey.choose(account)?;
    journey.wait(
        |drawn| drawn.on("agents") && drawn.value(ACCOUNTS).starts_with(account),
        &format!("{account} on screen"),
    )?;
    Ok(())
}

/// The link put to the machine again, until the relay link that has just
/// come up (or re-read the account) carries it.
fn pair_by_link<D: Driver>(journey: &mut D, link: &str) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match journey.pair(link) {
            Ok(_) => return Ok(()),
            Err(AppError::Refused(error)) => {
                if Instant::now() > deadline {
                    return Err(error);
                }
                std::thread::sleep(Duration::from_secs(2));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// Pairs by the link `host` printed. The phone's relay link comes up a
/// moment after signing in, and until it has, the link reaches nobody; the
/// person scans the same code again.
fn pair_through_the_relay<D: Driver>(journey: &mut D, host: &str) -> Result<(), String> {
    let (mut pairing, link) = journey.pairing_link(host)?;
    if let Err(error) = pair_by_link(journey, &link) {
        pairing.kill();
        return Err(error);
    }
    pairing.wait(Duration::from_secs(30))
}

/// Signed in to `account` on the served relay, through the door.
fn connect<D: Driver>(journey: &mut D, account: &str) -> Result<(), String> {
    let relay = journey.cloud_url();
    journey.app(json!({"kind": "connect", "relay": relay, "token": net_harness::Relay::login(account), "user": account}))?;
    Ok(())
}

fn keep_authority<D: Driver>(journey: &mut D) -> Proved {
    let asked = "Are you there?";
    let unsent = "Still there?";
    journey.launch(Launch::plain())?;

    // Signed in to the desk's account, the phone pairs with the desk by the
    // link it printed; there is no local network between them, only the
    // relay.
    connect(journey, "ada")?;
    pair_through_the_relay(journey, "desk")?;
    journey.tab(Tab::Agents)?;
    back_to_row(journey, "guarded")?;

    // A second account is a profile of its own, on its own empty fleet.
    journey.app(
        json!({"kind": "addAccount", "user": "bob", "token": net_harness::Relay::login("bob")}),
    )?;
    journey.wait(
        |drawn| drawn.on("agents") && !drawn.has("guarded"),
        "bob's empty fleet",
    )?;
    journey.tab(Tab::Devices)?;
    let drawn = journey.wait(|drawn| drawn.on("hosts"), "bob's devices")?;
    if drawn.has("desk") {
        return Err("bob's profile knows the desk".to_owned());
    }
    journey.screen("other-account")?;
    switch_to(journey, "ada")?;

    // Through the relay the desk's agent answers.
    open_agent(journey, "guarded")?;
    send(journey, asked)?;
    journey.wait(
        |drawn| drawn.says("Only this account reaches me."),
        "the first reply",
    )?;
    let reached = journey.wait_chat("desk", "guarded", |chat| phase(chat) == "IDLE", "reached")?;
    reflected_once(&reached, asked)?;
    leave_chat(journey)?;

    // Signed out, the phone has no way to the desk: the chat says so and a
    // message written now never reaches it.
    journey.settings()?;
    journey.tap("Sign Out")?;
    journey.wait(|drawn| drawn.has("ada, Signed out"), "signed out")?;
    journey.close_settings()?;
    journey.tab(Tab::Devices)?;
    journey.wait(
        |drawn| drawn.says("sign in to reach it"),
        "the hosts tab naming the sign-out",
    )?;
    journey.screen("blocked-hosts")?;
    journey.tab(Tab::Agents)?;
    back_to_row(journey, "guarded")?;
    journey.tap("guarded")?;
    journey.wait(
        |drawn| composes(drawn) && drawn.says("phone is signed out"),
        "the chat naming the sign-out",
    )?;
    // Send is off: the message stays in the composer, unsent.
    write(journey, unsent)?;
    journey.wait(
        |drawn| kept_unsent(drawn, unsent),
        "the message kept unsent",
    )?;
    std::thread::sleep(Duration::from_secs(2));
    // It stays across leaving the chat; read with the keyboard down.
    reopen(journey, "guarded", |drawn| kept_unsent(drawn, unsent))?;
    journey.screen("blocked")?;
    let blocked = journey.chat("desk", "guarded", "while-signed-out")?;
    never_received(&blocked, unsent)?;
    let control = negative_control(never_received(&blocked, asked))?;

    // Signed in again: the chat is current, the message still in the
    // composer, and Send sends it, once.
    connect(journey, "ada")?;
    journey.wait(
        |drawn| !drawn.says("phone is signed out") && draft(drawn) == unsent && can_send(drawn),
        "Send on again with the message kept",
    )?;
    press_send(journey)?;
    journey.wait(
        |drawn| drawn.says("The relay carries us again."),
        "the reply after signing in",
    )?;
    let after = journey.wait_chat(
        "desk",
        "guarded",
        |chat| phase(chat) == "IDLE" && prompts(chat, unsent).len() == 1,
        "sent-after-sign-in",
    )?;
    reflected_once(&after, asked)?;
    reflected_once(&after, unsent)?;
    reopen(journey, "guarded", |drawn| {
        drawn.says("The relay carries us again.") && ended(drawn)
    })?;
    journey.screen("recovered")?;
    Ok(vec![
        "a second account opened on its own profile, with an empty fleet that knows no desk".to_owned(),
        format!("through the relay the desk received {} once and answered", quoted(asked)),
        "signed out, the phone named its own sign-out in the hosts tab and the chat, and kept the message in the composer with Send off, across leaving the chat; the desk never received it".to_owned(),
        control,
        format!(
            "signed in again, {} was still in the composer; Send sent it, it reached the desk once and was answered",
            quoted(unsent)
        ),
    ])
}

// --- the phone's own stories ---------------------------------------------
//
// What only a phone does: signing in through the account service, buying
// and restoring at the App Store, reporting a problem, being read at an
// accessibility text size, the local-network permission and a pairing link
// the system hands over, and a push that wakes the app while it is put away.

const RELAYED: &str = "Are you there?";
const THROUGH_RELAY: &str = "Reached through the relay.";

/// What the scripted account service answers: this account, whose relay
/// credential is the served relay's own login for it, at the served relay.
/// `fields` add to or override the script.
fn relay_cloud<D: Driver>(journey: &mut D, fields: Value) -> Result<Value, String> {
    let cloud = journey.cloud_url();
    let authority = cloud
        .split_once("://")
        .map_or(cloud.as_str(), |(_, rest)| rest);
    let authority = authority.split('/').next().unwrap_or_default();
    let (host, port) = authority.rsplit_once(':').unwrap_or((authority, ""));
    let mut fields = fields;
    let account = fields
        .as_object_mut()
        .and_then(|fields| fields.remove("account"))
        .and_then(|account| account.as_str().map(str::to_owned))
        .unwrap_or_else(|| "ada".to_owned());
    let mut script = json!({
        "account": account,
        "email": format!("{account}@example.com"),
        "token": net_harness::Relay::login(&account),
        "relayHost": host,
        "relayPort": port.parse::<u16>().ok(),
    });
    if let (Some(script), Some(fields)) = (script.as_object_mut(), fields.as_object()) {
        script.extend(fields.clone());
    }
    journey.app(json!({"kind": "cloud", "cloud": script}))?;
    journey
        .record()
        .actions
        .push(format!("the account service answers {script}"));
    Ok(script)
}

/// The app started by a link, as a code scanned with the camera starts it.
/// (`simctl openurl` would put the system's own Open in "Amux"? sheet in
/// front, which is outside the app and no door can press.) A scripted
/// account service is said again, for the launch to begin from it.
fn open_link(journey: &mut PhoneJourney, link: &str, cloud: Option<&Value>) -> Result<(), String> {
    let mut extra = vec!["-amux-link".to_owned(), link.to_owned()];
    if let Some(cloud) = cloud {
        extra.extend(["-amux-cloud-script".to_owned(), cloud.to_string()]);
    }
    journey.relaunch(Launch {
        extra,
        ..Launch::plain()
    })?;
    journey
        .record()
        .actions
        .push("the app opened by the link".to_owned());
    Ok(())
}

fn calls<D: Driver>(journey: &mut D, label: &str) -> Result<Value, String> {
    let reply = journey.app(json!({"kind": "calls"}))?;
    journey.record().observations.insert(
        label.to_owned(),
        json!({"cloud": reply["cloud"], "store": reply["store"]}),
    );
    Ok(reply)
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Sign In in Settings, handed off to the account service's page and back,
/// and Settings put away.
/// Signs in from Settings the way a person does: Sign In opens the browser
/// straight away, and the account it comes back as is on the phone in the
/// sheet it was pressed in, with nothing left to press.
fn sign_in_with<D: Driver>(journey: &mut D, expect_pro: bool) -> Result<(), String> {
    journey.settings()?;
    journey.tap("Sign In")?;
    signed_in_as_ada(journey, expect_pro)?;
    journey.close_settings()
}

fn signed_in_as_ada<D: Driver>(journey: &mut D, expect_pro: bool) -> Result<Drawn, String> {
    journey.wait(
        |drawn| {
            drawn.on("settings")
                && drawn.selected("ada")
                && drawn.has("Sign Out")
                && (!expect_pro || drawn.says("Subscribed"))
        },
        "ada in Settings",
    )
}

/// Waits for the account service to have been asked `call` exactly once.
fn asked_once<D: Driver>(journey: &mut D, call: &str) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let reply = journey.app(json!({"kind": "calls"}))?;
        let asked = strings(&reply["cloud"]);
        match asked.iter().filter(|asked| *asked == call).count() {
            1 => return Ok(()),
            0 if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                return Err(format!(
                    "the account service was not asked {call:?} once: {asked:?}"
                ));
            }
        }
    }
}

/// Opens `agent`, sends `prompt` and waits for `reply` on the phone and
/// the host; the chat is opened again for its photograph.
fn round_trip<D: Driver>(
    journey: &mut D,
    agent: &str,
    prompt: &str,
    reply: &str,
) -> Result<(), String> {
    open_agent(journey, agent)?;
    send(journey, prompt)?;
    journey.wait(
        |drawn| drawn.says(reply) && ended(drawn),
        &format!("{reply:?} on the phone"),
    )?;
    let heard = journey.wait_chat(
        "desk",
        agent,
        |chat| phase(chat) == "IDLE" && prompts(chat, prompt).len() == 1,
        &format!("{agent}-heard"),
    )?;
    reflected_once(&heard, prompt)?;
    reopen(journey, agent, |drawn| drawn.says(reply) && ended(drawn))?;
    Ok(())
}

const REFUSED_SIGN_IN: &str = "amux.sh could not sign this account in";

fn account_sign_in<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    journey.settings()?;
    journey.wait_for(&["Sign In"])?;
    journey.screen("signed-out")?;

    // Closing the browser without finishing is somebody changing their
    // mind: the row is Sign In again and nothing asks about it.
    relay_cloud(journey, json!({"signIn": "cancelled"}))?;
    journey.tap("Sign In")?;
    journey.wait(
        |drawn| drawn.enabled("Sign In") && !drawn.says("Signing in…"),
        "Sign In offered again",
    )?;
    asked_once(journey, "signIn select")?;
    let drawn = journey.wait_for(&["Sign In"])?;
    if drawn.says("Sign-in did not finish") {
        return Err("closing the browser was answered with an alert".to_owned());
    }

    // Refused, it says so in the account service's own words, and Try Again
    // asks again.
    relay_cloud(
        journey,
        json!({"signIn": "refused", "reason": REFUSED_SIGN_IN}),
    )?;
    journey.tap("Sign In")?;
    journey.wait(
        |drawn| drawn.says("Sign-in did not finish") && drawn.says(REFUSED_SIGN_IN),
        "the refusal in the account service's words",
    )?;
    journey.screen("refused")?;

    // Slowed, so the press is seen answering while the browser is up.
    relay_cloud(journey, json!({"latencyMillis": 8000}))?;
    journey.tap("Try Again")?;
    journey.wait(
        |drawn| drawn.says("Signing in…") && !drawn.has("Sign In"),
        "Settings saying it is signing in",
    )?;
    journey.screen("signing-in")?;
    relay_cloud(journey, json!({}))?;
    signed_in_as_ada(journey, true)?;
    journey.screen("signed-in")?;
    journey.close_settings()?;
    let asked_for = strings(&calls(journey, "account-service-calls")?["cloud"]);
    let selects = asked_for
        .iter()
        .filter(|call| *call == "signIn select")
        .count();
    if selects != 3 || !asked_for.iter().any(|call| call == "handOver ada") {
        return Err(format!(
            "the account service was not asked to sign in three times and to hand over ada's session: {asked_for:?}"
        ));
    }

    // Signed in, the phone reaches the desk only through the relay the
    // account service named: the desk has no network in common with it.
    pair_through_the_relay(journey, "desk")?;
    journey.tab(Tab::Devices)?;
    journey.wait(|drawn| trusted_as(drawn, "desk").is_ok(), "the desk paired")?;
    journey.screen("hosts")?;
    round_trip(journey, "desk-work", RELAYED, THROUGH_RELAY)?;
    journey.screen("reached")?;
    leave_chat(journey)?;

    // Signed out and signing back in as ada, the browser comes back as
    // somebody else: the question names both, and Cancel keeps nobody and
    // lets that sign-in's session go.
    journey.settings()?;
    journey.tap("Sign Out")?;
    journey.wait(|drawn| drawn.has("ada, Signed out"), "ada signed out")?;
    relay_cloud(journey, json!({"account": "grace"}))?;
    journey.tap("ada")?;
    journey.wait(
        |drawn| {
            drawn.says("Signed in as another account")
                && drawn.says("You signed in as grace@example.com, not ada@example.com.")
        },
        "the question naming both accounts",
    )?;
    journey.screen("another-account")?;
    journey.tap("Cancel")?;
    journey.wait(
        |drawn| {
            !drawn.says("Signed in as another account")
                && drawn.has("ada, Signed out")
                && !drawn.has("grace")
        },
        "nobody kept",
    )?;
    // The cancelling action runs once the dialog has gone, so its letting
    // go is waited for rather than read at once.
    asked_once(journey, "forgetSession grace")?;
    let after = strings(&calls(journey, "account-service-calls-after-mismatch")?["cloud"]);
    for expected in ["signIn hint ada@example.com", "forgetSession grace"] {
        if !after.iter().any(|call| call == expected) {
            return Err(format!(
                "the account service was never asked {expected:?}: {after:?}"
            ));
        }
    }
    if after.iter().any(|call| call == "handOver grace") {
        return Err(format!(
            "grace's session was handed over though nobody kept it: {after:?}"
        ));
    }
    journey.close_settings()?;
    Ok(vec![
        "signed out, the You tab offered Sign In, which opened the account service at once; closed without finishing, nothing was shown and Sign In was offered again".to_owned(),
        format!("refused, an alert said so in the account service's words ({}), and Try Again asked again", quoted(REFUSED_SIGN_IN)),
        "while the browser was up the Sign In row said it was signing in, and it came back signed in as ada in Settings with nothing more to press".to_owned(),
        format!("the account service was asked to sign in and to hand over ada's session: {asked_for:?}"),
        "the relay the hand-over named carried the pairing to the desk, which the phone lists by its own name".to_owned(),
        format!("through that relay the desk received {} once and answered", quoted(RELAYED)),
        format!("signing back in as ada and coming back as grace asked which was meant; Cancel kept nobody and let grace's session go: {after:?}"),
    ])
}

/// A signed-out phone paired with a signed-in desk takes the desk's
/// account with one tap.
fn one_tap_sign_in<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    journey.screen("paired")?;

    // The desk offers the phone it just paired its account, as its own
    // client does when the person ticks "Also sign in" there.
    journey.request(
        Control::OfferSignIn {
            host: "desk".to_owned(),
            to: None,
        },
        Some("offer"),
    )?;
    let question = "Sign in as ada@example.com?";
    let drawn = journey.wait(
        |drawn| drawn.says(question),
        "the desk's offer on the phone",
    )?;
    if !drawn.says("desk offers its account") {
        return Err("the offer did not name the desk that made it".to_owned());
    }
    journey.screen("offered")?;

    journey.tap("Sign In")?;
    journey.wait(|drawn| !drawn.says(question), "the offer put away")?;
    journey.settings()?;
    signed_in_as_ada(journey, true)?;
    journey.screen("signed-in")?;
    journey.close_settings()?;

    journey.tab(Tab::Devices)?;
    journey.wait(|drawn| trusted_as(drawn, "desk").is_ok(), "the desk paired")?;
    Ok(vec![
        "signed out, the phone asked the desk to pair and both showed one number".to_owned(),
        format!("the desk offered the phone its account, and the phone asked {} in a sheet naming the desk", quoted(question)),
        "one tap on Sign In put the sheet away and Settings showed the phone signed in as ada, with nothing else pressed".to_owned(),
        "the phone still lists the desk under its own name".to_owned(),
    ])
}

/// The paywall's button for the plan chosen, once the store has priced it.
fn buys(drawn: &Drawn) -> Option<&Value> {
    drawn.iter().find(|element| {
        let name = element["name"].as_str().unwrap_or_default();
        name.starts_with("Subscribe · ") && element["enabled"] != false
    })
}

fn purchase_restore(journey: &mut PhoneJourney) -> Proved {
    journey.launch(Launch::plain())?;
    let unpaid = relay_cloud(journey, json!({"entitlement": "none"}))?;
    sign_in_with(journey, false)?;

    // Nothing bought: the relay carries nothing to the desk, so the link it
    // printed, scanned with the camera, is answered with the offer of a
    // subscription rather than called a bad invitation.
    let (pairing, link) = journey.pairing_link("desk")?;
    open_link(journey, &link, Some(&unpaid))?;
    journey.wait_for(&["Get Pro"])?;
    journey.screen("needs-subscription")?;

    // Bought at the App Store while amux.sh cannot be reached: the purchase
    // is kept and the paywall says it is not confirmed.
    journey.app(
        json!({"kind": "store", "store": {"purchase": "bought", "restore": "nothingToRestore"}}),
    )?;
    relay_cloud(
        journey,
        json!({"entitlement": "none", "recordPurchase": "network"}),
    )?;
    journey.tap("Get Pro")?;
    journey.wait(
        |drawn| drawn.has("Restore Purchases") && buys(drawn).is_some(),
        "the paywall with a plan to buy",
    )?;
    journey.screen("paywall")?;
    journey.act("the plan's button", json!({"kind": "tap"}), buys)?;
    journey.wait_for(&["Your purchase is not confirmed yet"])?;
    journey.screen("unconfirmed")?;

    // amux.sh answers again and takes it; Restore Purchases finds the
    // subscription the App Store holds for this Apple Account and records
    // it. The relay learns what the account bought from amux.sh.
    relay_cloud(journey, json!({"entitlement": "none"}))?;
    journey.request(
        Control::SetTier {
            account: "ada".to_owned(),
            tier: TierDecl::Pro,
        },
        None,
    )?;
    journey.app(json!({"kind": "store", "store": {"purchase": "bought", "restore": "bought"}}))?;
    journey.tap("Restore Purchases")?;
    journey.wait_for(&["Pro is on for this account"])?;
    journey.screen("restored")?;
    let record = calls(journey, "purchase-calls")?;
    let (cloud, store) = (strings(&record["cloud"]), strings(&record["store"]));
    let recorded = cloud
        .iter()
        .filter(|call| call.starts_with("recordPurchase"))
        .count();
    if recorded != 2 || !store.iter().any(|call| call == "restore") {
        return Err(format!(
            "the purchase was not offered to amux.sh again by a restore: {record}"
        ));
    }
    journey.back()?;
    journey.wait(|drawn| !drawn.on("paywall"), "the paywall closed")?;

    // The relay link reads what the account buys again, and the same
    // invitation, still offered by the desk, pairs it through the relay.
    pair_by_link(journey, &link)?;
    pairing.wait(Duration::from_secs(30))?;
    paired_with(journey, "desk")?;
    journey.screen("paired")?;
    journey.tab(Tab::Devices)?;
    journey.wait(|drawn| trusted_as(drawn, "desk").is_ok(), "the desk paired")?;
    round_trip(journey, "desk-work", RELAYED, THROUGH_RELAY)?;
    journey.screen("reached")?;
    leave_chat(journey)?;
    Ok(vec![
        "signed in with nothing bought, the link the desk printed was answered with the offer of a subscription".to_owned(),
        "bought while amux.sh could not be reached, the paywall kept the purchase and said it was not confirmed".to_owned(),
        format!(
            "Restore Purchases offered it to amux.sh again, which took it: store {store:?}, account service {cloud:?}"
        ),
        format!(
            "subscribed, the same link paired the desk through the relay and the desk received {} once and answered",
            quoted(RELAYED)
        ),
    ])
}

/// The field for what is wrong.
const NOTE: &str = "What went wrong?";
const REPORT_NOTE: &str = "The desk's agent is listed twice.";
const REFUSED_UPLOAD: &str = "amux.sh could not take this report";

/// The app's own data container, which a Mac reads directly.
fn app_data(journey: &PhoneJourney) -> Result<PathBuf, String> {
    Ok(PathBuf::from(
        simctl(
            &["get_app_container", &journey.udid, BUNDLE_ID, "data"],
            Duration::from_secs(120),
        )?
        .trim(),
    ))
}

const CRASHED: &str = "amux quit unexpectedly";

/// Opened after a crash, the app asks about it once: not sent on the first
/// answer, sent on the second crash's.
fn crash(journey: &mut PhoneJourney) -> Proved {
    journey.launch(Launch::plain())?;
    connect(journey, "ada")?;
    pair_through_the_relay(journey, "desk")?;

    let crashes = app_data(journey)?.join("Library/Application Support/amux/Crashes");
    // As MetricKit describes a crash, which a simulator is never told of.
    let diagnostic = json!({
        "callStackTree": {"callStacks": [{
            "threadAttributed": true,
            "callStackRootFrames": [{"binaryName": "Amux", "offsetIntoBinaryTextSegment": 6148}]
        }]},
        "diagnosticMetaData": {"appVersion": "1.0.0", "signal": 5}
    })
    .to_string();
    let stopped = |name: &str| {
        std::fs::create_dir_all(&crashes)
            .and_then(|()| std::fs::write(crashes.join(name), &diagnostic))
            .map_err(|error| error.to_string())
    };
    let asked = |journey: &mut PhoneJourney| {
        journey.wait(|drawn| drawn.says(CRASHED), "the question about the crash")
    };
    let received = journey.output().join("received");

    stopped("first.json")?;
    journey.relaunch(Launch::plain())?;
    asked(journey)?;
    journey.screen("asked")?;
    journey.tap("Don’t Send")?;
    journey.wait(|drawn| !drawn.says(CRASHED), "the question gone")?;

    stopped("second.json")?;
    journey.relaunch(Launch::plain())?;
    asked(journey)?;
    let before = journey.request(Control::Reports { dir: None }, Some("before-the-answer"))?;
    if before["reports"]
        .as_array()
        .is_none_or(|reports| !reports.is_empty())
    {
        return Err(format!("a crash left the phone unasked: {before}"));
    }
    journey.tap("Send")?;
    journey.wait(|drawn| !drawn.says(CRASHED), "the question gone")?;

    let deadline = Instant::now() + Duration::from_secs(60);
    let reports = loop {
        let listing = journey.request(
            Control::Reports {
                dir: Some(received.clone()),
            },
            Some("received-reports"),
        )?;
        let reports = listing["reports"].as_array().cloned().unwrap_or_default();
        if !reports.is_empty() {
            break reports;
        }
        if Instant::now() > deadline {
            return Err("no crash reached the account service".to_owned());
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let [report] = reports.as_slice() else {
        return Err(format!("{} crashes were sent, not one", reports.len()));
    };
    let mut files = strings(&report["files"]);
    files.sort();
    if report["report_json"]["kind"] != "crash" || files != ["crash.json", "report.json"] {
        return Err(format!("the crash arrived as {report}"));
    }
    let sent = std::fs::read_to_string(received.join("1/crash.json"))
        .map_err(|error| format!("the crash's file: {error}"))?;
    let sent: Value = serde_json::from_str(&sent).map_err(|error| error.to_string())?;
    if sent["program"] != "ios" || sent["frames"].as_array().is_none_or(Vec::is_empty) {
        return Err(format!("the crash reads {sent}"));
    }
    Ok(vec![
        "opened after a crash, the app asked whether to send it; Don’t Send sent nothing".to_owned(),
        "opened after another, Send handed the account service that one crash: report.json and crash.json, nothing else".to_owned(),
    ])
}

fn report<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    connect(journey, "ada")?;
    pair_through_the_relay(journey, "desk")?;
    let agent = journey.agent_id("desk-work");
    journey.tab(Tab::Agents)?;
    back_to_row(journey, "desk-work")?;
    journey.request(
        Control::RefuseReports {
            reason: Some(REFUSED_UPLOAD.to_owned()),
        },
        None,
    )?;

    // The system photographs the app, and the app offers to report what was
    // on screen, over the frame it froze.
    journey.system_screenshot()?;
    journey.wait_for(&["Report a Problem"])?;
    journey.screen("offer")?;
    journey.tap("Report a Problem")?;
    journey.type_text(NOTE, REPORT_NOTE)?;
    journey.wait(|drawn| drawn.value(NOTE) == REPORT_NOTE, "the note written")?;

    // amux.sh turns it down in its own words; nothing written is lost. Sent
    // once the keyboard has finished rising, so the page the refusal lands
    // on rests at one place.
    journey.app(json!({"kind": "settle"}))?;
    journey.tap("Send Report")?;
    let refused = journey.wait(
        |drawn| drawn.says("Not sent: ") && drawn.has("Retry"),
        "the refusal",
    )?;
    if !refused.says(REFUSED_UPLOAD) {
        return Err(format!("the refusal says:\n{}", refused.record()));
    }
    if refused.value(NOTE) != REPORT_NOTE {
        return Err("the refusal lost the note".to_owned());
    }
    journey.screen("refused")?;

    // Retry hands over the same report, and it is taken.
    journey.request(Control::RefuseReports { reason: None }, None)?;
    journey.tap("Retry")?;
    let sent = journey.wait_for(&["Report sent"])?;
    if !sent.says("report-1") {
        return Err(format!("the receipt reads:\n{}", sent.record()));
    }
    journey.screen("sent")?;

    // What left the phone, read where it crossed into the account service.
    let received = journey.output().join("received");
    let listing = journey.request(
        Control::Reports {
            dir: Some(received.clone()),
        },
        Some("received-reports"),
    )?;
    let reports = listing["reports"].as_array().cloned().unwrap_or_default();
    let [first, retry] = reports.as_slice() else {
        return Err(format!(
            "the account service was handed {} reports",
            reports.len()
        ));
    };
    if first["refused"] != REFUSED_UPLOAD || !retry["refused"].is_null() {
        return Err(format!(
            "the refusals read {} and {}",
            first["refused"], retry["refused"]
        ));
    }
    if first["report_json"] != retry["report_json"] || first["files"] != retry["files"] {
        return Err("the retry did not hand over the same report".to_owned());
    }
    let header = &retry["report_json"];
    if retry["account"] != "ada" || header["kind"] != "report" {
        return Err(format!("the report reads {retry}"));
    }
    if header["note"] != REPORT_NOTE {
        return Err(format!("the report does not carry the note: {header}"));
    }
    let files = strings(&retry["files"]);
    let screen = received.join("2/frame.png");
    if std::fs::metadata(&screen).map_or(true, |metadata| metadata.len() == 0) {
        return Err(format!(
            "the report carries no picture of the screen: {files:?}"
        ));
    }
    std::fs::copy(&screen, journey.output().join("uploaded-frame.png"))
        .map_err(|error| error.to_string())?;
    // The dump inside it carries this phone's records: its core's, which
    // holds the desk's agent as its structure, and its fleet's.
    let dumped = strings(&retry["dump_files"]);
    for part in [
        "core/checkpoint",
        "core/store.sqlite",
        "manifest.json",
        "daemon.log",
    ] {
        if !dumped.iter().any(|file| file == part) {
            return Err(format!("the report's dump holds no {part}: {dumped:?}"));
        }
    }
    journey.wait_inventory(
        "desk",
        |agents| agents.iter().any(|item| item["id"] == agent.as_str()),
        "desk-lists-the-reported-agent",
    )?;
    Ok(vec![
        "a screenshot offered Report over the frozen frame; the report opened on it and took a note".to_owned(),
        format!(
            "amux.sh refused the report in its own words ({}) and the note was kept",
            quoted(REFUSED_UPLOAD)
        ),
        format!(
            "Retry handed the account service the same report ({}) and came back with receipt report-1",
            files.join(", ")
        ),
        "the report that left the phone carries the note, the frozen screen and a dump of this phone's records".to_owned(),
    ])
}

fn accessibility<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    let size = journey.large_text()?;
    pair_by_asking(journey, "desk")?;
    open_agent(journey, "decision-claude")?;
    journey.screen("chat")?;
    send(journey, PROMPT)?;
    journey.wait(
        |drawn| drawn.says("deploy --check") && drawn.has("Allow"),
        "the permission card",
    )?;
    journey.screen("permission")?;
    journey.tap("Allow")?;
    journey.wait(
        |drawn| composes(drawn) && drawn.says(REPLY),
        "the settled turn",
    )?;
    let settled = journey.wait_chat(
        "desk",
        "decision-claude",
        |chat| phase(chat) == "IDLE" && super::holds(chat, REPLY),
        "turn-settled",
    )?;
    reflected_once(&settled, PROMPT)?;
    let lines = journey.provider_input("decision-claude", "provider-input")?;
    if lines
        .iter()
        .filter(|line| line.to_lowercase().contains("allow"))
        .count()
        != 1
    {
        return Err(format!("the provider did not receive one allow: {lines:?}"));
    }
    reopen(journey, "decision-claude", |drawn| {
        drawn.says(REPLY) && ended(drawn)
    })?;
    journey.screen("settled")?;

    // Hosts and Settings at the same size: every control whole across the
    // screen, and the Appearance control's choices clear of one another.
    leave_chat(journey)?;
    journey.tab(Tab::Devices)?;
    journey.wait(|drawn| trusted_as(drawn, "desk").is_ok(), "the desk")?;
    across_the_screen(&journey.query()?)?;
    journey.screen("hosts")?;
    journey.settings()?;
    let choices = ["Light", "Dark", "System"];
    let settings = journey.wait_for(&choices)?;
    across_the_screen(&journey.query()?)?;
    apart(&settings, &choices)?;
    let control = negative_control(apart(&settings, &[choices[0], choices[0]]))?;
    journey.screen("settings")?;
    Ok(vec![
        format!("the app says it draws at {size}"),
        "at that size the desk was paired by comparing the number and the agent's chat opened".to_owned(),
        format!(
            "the permission card offered Allow, which was tapped; the desk holds {} once and answered",
            quoted(PROMPT)
        ),
        "the provider received exactly one allow".to_owned(),
        "at that size every control on Hosts and Settings lies whole across the screen, and the Appearance choices are clear of one another".to_owned(),
        control,
    ])
}

/// An element's rectangle as its left, top, right and bottom edges, in
/// points; None when it reports no frame.
fn rectangle(drawn: &Drawn, name: &str) -> Option<[f64; 4]> {
    edges(&drawn.get(name)?["frame"])
}

fn edges(frame: &Value) -> Option<[f64; 4]> {
    let (x, y) = (frame["x"].as_f64()?, frame["y"].as_f64()?);
    Some([
        x,
        y,
        x + frame["width"].as_f64()?,
        y + frame["height"].as_f64()?,
    ])
}

/// Nothing on the screen reaches past either side of it, as a control pushed
/// off the edge by large text would.
fn across_the_screen(state: &Value) -> Result<(), String> {
    let width = state["width"].as_f64().ok_or("the app says no width")?;
    let drawn = Drawn::new(state);
    let cut: Vec<String> = drawn
        .iter()
        .filter_map(|element| {
            let [left, _, right, _] = edges(&element["frame"])?;
            let name = element["name"].as_str().unwrap_or_default();
            (left < -0.5 || right > width + 0.5).then(|| format!("{name} at {left}..{right}"))
        })
        .collect();
    if cut.is_empty() {
        Ok(())
    } else {
        Err(format!("past the {width} pt screen: {}", cut.join(", ")))
    }
}

/// None of the named elements is drawn over another, beyond the point
/// their shared edges round to.
fn apart(drawn: &Drawn, names: &[&str]) -> Result<(), String> {
    for (at, first) in names.iter().enumerate() {
        for second in &names[at + 1..] {
            let (Some(a), Some(b)) = (rectangle(drawn, first), rectangle(drawn, second)) else {
                return Err(format!("{first} or {second} reports no frame"));
            };
            let across = a[2].min(b[2]) - a[0].max(b[0]);
            let down = a[3].min(b[3]) - a[1].max(b[1]);
            if across > 1.0 && down > 1.0 {
                return Err(format!("{first} is drawn over {second}"));
            }
        }
    }
    Ok(())
}

const UNSEEN: &str = "amux can’t see this network";

fn local_network(journey: &mut PhoneJourney) -> Proved {
    // Refused, the system's browser finds nothing, which the launch stands
    // in for by letting it report no machine.
    journey.launch(Launch {
        found: Some(Vec::new()),
        ..Launch::plain()
    })?;

    // Refused: the Hosts tab says so and where it is undone.
    journey.app(json!({"kind": "localNetwork", "permission": "denied"}))?;
    journey
        .record()
        .actions
        .push("the system says the local network was refused".to_owned());
    journey.tab(Tab::Devices)?;
    let drawn = journey.wait_for(&[UNSEEN, "Open Settings"])?;
    if drawn.has("desk") {
        return Err("the phone offers the desk with the local network refused".to_owned());
    }
    journey.screen("refused")?;

    // Turned on in Settings, which ends the app, and opened again: the desk
    // is found and offered.
    journey.relaunch(Launch::plain())?;
    journey
        .record()
        .actions
        .push("the local network granted in Settings and the app opened again".to_owned());
    journey.tab(Tab::Devices)?;
    journey.wait(
        |drawn| drawn.has("desk, Nearby") && !drawn.has(UNSEEN),
        "the desk found",
    )?;
    journey.screen("granted")?;

    // The link the desk printed, scanned with the camera, starts the app on
    // the desk's name, asking before anything is trusted.
    let (pairing, link) = journey.pairing_link("desk")?;
    open_link(journey, &link, None)?;
    let asked = journey.wait_for(&["Pair with desk?", "Pair"])?;
    if asked.has("Number") {
        return Err("the link, which proved the desk, still asked for a number".to_owned());
    }
    journey.screen("link-confirm")?;
    journey.tap("Pair")?;
    paired_with(journey, "desk")?;
    pairing.wait(Duration::from_secs(30))?;
    journey.tab(Tab::Devices)?;
    journey.wait(|drawn| trusted_as(drawn, "desk").is_ok(), "the desk paired")?;
    round_trip(
        journey,
        "desk-work",
        "Hello from the phone.",
        "The desk is reachable.",
    )?;
    journey.screen("reached")?;
    leave_chat(journey)?;
    Ok(lines(&[
        "with the local network refused the Hosts tab said so, offered Settings and listed no machine",
        "granted, the phone's browser found the desk and offered it",
        "the desk's pairing link started the app on the desk's name, asked without a number to compare, and paired it",
        "the desk received 'Hello from the phone.' once and answered",
    ]))
}

/// A push brings its chat current within this long, or gives up.
const WARM_LIMIT: Duration = Duration::from_secs(25);

/// The committed needs-you payload, addressed to `agent` on the desk.
fn needs_you_push(journey: &PhoneJourney, agent: &str) -> Result<PathBuf, String> {
    let mut payload = read_json(&root().join("journeys/fixtures/needs-you.apns"))?;
    payload["amux"]["host"] = json!(journey.host_id("desk"));
    payload["amux"]["agent"] = json!(journey.agent_id(agent));
    let built = journey.output().join("needs-you.apns");
    std::fs::write(
        &built,
        serde_json::to_string_pretty(&payload).unwrap_or_default() + "\n",
    )
    .map_err(|error| error.to_string())?;
    Ok(built)
}

/// Deliver a push to the app put away, the notification and the payload.
///
/// `xcrun simctl push` shows the notification a person sees. It never
/// reaches the app's didReceiveRemoteNotification on the simulator (seen on
/// iOS 26.5): a backgrounded app only gets a payload-less background-fetch
/// launch. So the debug door hands the same file to that handler, with the
/// app in the background as iOS would call it, and answers when the handler
/// returns.
fn push_to_handler(journey: &mut PhoneJourney, payload: &Path) -> Result<(), String> {
    simctl(
        &[
            "push",
            &journey.udid,
            BUNDLE_ID,
            payload.to_string_lossy().as_ref(),
        ],
        Duration::from_secs(120),
    )?;
    journey
        .record()
        .actions
        .push("xcrun simctl push needs-you.apns: the notification shows".to_owned());
    journey.app_within(
        json!({"kind": "push", "path": payload}),
        WARM_LIMIT + Duration::from_secs(15),
    )?;
    journey.record().actions.push(
        "the debug door handed the same needs-you.apns payload to AppDelegate's didReceiveRemoteNotification with the app in the background".to_owned(),
    );
    Ok(())
}

fn signposts(journey: &PhoneJourney) -> Result<Vec<String>, String> {
    Ok(journey.app(json!({"kind": "signposts"}))?["marks"]
        .as_array()
        .map(|marks| {
            marks
                .iter()
                .filter_map(|mark| mark["signpost"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default())
}

fn push_wake(journey: &mut PhoneJourney) -> Proved {
    // iOS leaves the app in front until what covers it has drawn, and the
    // first launch of Settings on a new simulator takes seconds to. Launched
    // here, it is ready to cover the app when the story puts that away.
    simctl(
        &["launch", &journey.udid, "com.apple.Preferences"],
        Duration::from_secs(120),
    )?;
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    journey.tab(Tab::Agents)?;
    journey.wait_for(&["asker", "bystander"])?;
    // A push needs the app's notifications let through: from iOS 27 the
    // simulator refuses `simctl push` to an app without that, and the
    // system alert a person answers is out of the driver's reach.
    // Provisional authorization is the one iOS gives without asking.
    journey.app(json!({"kind": "quietNotifications"}))?;
    journey
        .record()
        .actions
        .push("the app's notifications let through quietly (provisional authorization)".to_owned());

    // Put away. Both agents move on at the desk: one comes to need the
    // person, the other answers. The app asks for background time first, as
    // an app finishing a piece of work does, so it is still there to hand
    // the push to: this simulator never passes a push's payload to an app
    // put away (see push_to_handler).
    journey.app(json!({"kind": "holdBackground"}))?;
    simctl(
        &["launch", &journey.udid, "com.apple.Preferences"],
        Duration::from_secs(120),
    )?;
    // Waited for with its links closed: until then the desk still streams
    // both chats to the phone, and the bystander's news would reach it on
    // the way out, with no push to thank.
    journey.app(json!({"kind": "awaitSuspended", "seconds": 10}))?;
    let away = Instant::now();
    journey
        .record()
        .actions
        .push("the app put away behind Settings, holding background time for the push".to_owned());
    // The bystander is asked first: its answer has to be at the desk when
    // the push goes, or the push not bringing it in proves nothing.
    journey.request(
        Control::Send {
            agent: "bystander".to_owned(),
            text: "Anything new?".to_owned(),
        },
        None,
    )?;
    journey.request(
        Control::Send {
            agent: "asker".to_owned(),
            text: "Deploy it.".to_owned(),
        },
        None,
    )?;
    journey.wait_chat(
        "desk",
        "asker",
        |chat| phase(chat) == "NEEDS_YOU",
        "asker-needs-you",
    )?;

    // The push names the asker. Handled in the background, it brings that
    // one chat current and nothing else. It is handed over as soon as the
    // asker needs the person: the background time the app holds is the
    // system's to end, about half a minute after the app went away, and an
    // app it ends cannot answer its door.
    let payload = needs_you_push(journey, "asker")?;
    // Whether the bystander's answer was already at the desk when the push
    // went: only then does its chat lacking that answer afterwards show the
    // push brought in the named chat alone. Read, not waited for, so the
    // push still goes while the app has time to take it.
    let bystander_answered = super::holds(
        &journey.chat("desk", "bystander", "bystander-at-push")?,
        "The logs are quiet.",
    );
    let handed = Instant::now();
    push_to_handler(journey, &payload)?;
    journey.record().observations.insert(
        "push-seconds".to_owned(),
        json!({
            "away-before-push": (handed.duration_since(away).as_secs_f64() * 10.0).round() / 10.0,
            "handling": (handed.elapsed().as_secs_f64() * 10.0).round() / 10.0,
        }),
    );
    journey.record().observations.insert(
        "bystander-answered-before-push".to_owned(),
        json!(bystander_answered),
    );
    // The bystander answers while the app is away all the same.
    journey.wait_chat(
        "desk",
        "bystander",
        |chat| phase(chat) == "IDLE" && super::holds(chat, "The logs are quiet."),
        "bystander-answered",
    )?;

    // With the desk gone, what the phone holds is what the push fetched.
    journey.request(stop_daemon("desk"), None)?;
    let gone = Instant::now();
    simctl(
        &["launch", &journey.udid, BUNDLE_ID],
        Duration::from_secs(120),
    )?;
    journey
        .record()
        .actions
        .push("the app brought back to the foreground".to_owned());
    let woke: Vec<String> = signposts(journey)?
        .into_iter()
        .filter(|mark| mark.starts_with("push"))
        .collect();
    journey
        .record()
        .observations
        .insert("push-signposts".to_owned(), json!(woke));
    if woke != ["pushWoke", "pushCurrent"] {
        return Err(format!(
            "the push did not bring its chat current: the app marked {woke:?}"
        ));
    }
    journey.wait(
        |drawn| drawn.on("agents") && drawn.has("asker, Offline"),
        "the desk offline on the phone",
    )?;
    journey.tap("asker")?;
    // The chat opens dialling the desk and reads it away once the dial
    // fails; it is photographed at rest, away.
    journey.wait(
        |drawn| drawn.says("deploy --prod") && desk_away(drawn),
        "the asker's ask, fetched by the push, with the desk away",
    )?;
    journey.screen("warmed")?;
    leave_chat(journey)?;
    journey.tap("bystander")?;
    journey.wait(
        |drawn| drawn.says("Watching the logs.") && out_of_reach(drawn, "desk"),
        "the bystander's chat, with the desk away",
    )?;
    // Read once the chat is at rest. While it slides in the list is still
    // there under it, and the bystander's row says its newest words: those
    // are on the agent's record, which any link to the desk brings.
    if journey.look("not-warmed")?.says("The logs are quiet.") {
        return Err(
            "the bystander's chat was brought current by a push that named the asker".to_owned(),
        );
    }
    if !bystander_answered {
        return Err(
            "the bystander had not answered at the desk when the push went, so its chat lacking the answer proves nothing".to_owned(),
        );
    }
    journey.screen("not-warmed")?;
    leave_chat(journey)?;

    // In the foreground every agent is listed again: the desk back, the
    // bystander's answer arrives, and the ask is answered from the phone.
    let outage = gone.elapsed();
    journey.record().observations.insert(
        "seconds-desk-stopped".to_owned(),
        json!((outage.as_secs_f64() * 10.0).round() / 10.0),
    );
    if outage >= DESK_GRACE {
        return Err(format!(
            "the desk was stopped {}s, past the {}s its agents outlive its daemon",
            outage.as_secs(),
            DESK_GRACE.as_secs()
        ));
    }
    journey.request(restart_daemon("desk"), None)?;
    journey.tap("bystander")?;
    journey.wait_within(
        |drawn| drawn.says("The logs are quiet."),
        "the bystander current in the foreground",
        Duration::from_secs(90),
    )?;
    leave_chat(journey)?;
    journey.tap("asker")?;
    journey.wait(|drawn| drawn.has("Allow"), "the ask again")?;
    journey.tap("Allow")?;
    journey.wait(
        |drawn| drawn.says("Deployed to production."),
        "the deploy reply",
    )?;
    journey.wait_chat(
        "desk",
        "asker",
        |chat| phase(chat) == "IDLE" && super::holds(chat, "Deployed to production."),
        "asker-answered",
    )?;
    // Opened again, the chat dials the desk afresh and reads it away until
    // the link is up; it is photographed once the desk reads live.
    reopen(journey, "asker", |drawn| {
        drawn.says("Deployed to production.") && ended(drawn) && current(drawn)
    })?;
    // The command row's duration is how long the ask waited on the phone.
    journey.screen("answered")?;
    journey.back()?;
    Ok(lines(&[
        "put away, the desk's asker came to need the person and the bystander answered",
        "a push built from journeys/fixtures/needs-you.apns showed its notification, and its payload, handed to the app's remote-notification handler through the debug door with the app in the background, brought the asker's chat current: with the desk stopped it held the ask",
        "the bystander's chat did not hold the answer it gave while the app was away: only the named chat was brought current",
        "back in the foreground with the desk running again, the bystander caught up without being named",
        "Allow from the phone reached the desk, which finished the deploy",
    ]))
}

// The resume story: three launches of one installation, each read back
// from the link log the phone's runtime writes.

const RESUME_HOSTS: [&str; 2] = ["desk", "laptop"];
/// Where each launch's link log is kept, named by the launch.
const LINK_LOGS: &str = "target/ios/journey/resume";
const LINK_LINE: &str = "amux::link: link ";

/// The log the phone's runtime writes, in the installation's directory.
fn runtime_log(journey: &PhoneJourney) -> Result<PathBuf, String> {
    Ok(app_data(journey)?.join("Library/Application Support/amux/installation/runtime.log"))
}

/// The link log's lines written since `offset`, the log's length before the
/// launch. A log cut to its newest part since then is read whole.
fn logged_since(journey: &PhoneJourney, offset: u64) -> Result<Vec<String>, String> {
    let Ok(data) = std::fs::read(runtime_log(journey)?) else {
        return Ok(Vec::new());
    };
    let offset = usize::try_from(offset).unwrap_or(usize::MAX);
    let offset = if data.len() < offset { 0 } else { offset };
    Ok(String::from_utf8_lossy(&data[offset..])
        .lines()
        .filter(|line| line.contains(LINK_LINE))
        .map(str::to_owned)
        .collect())
}

/// A link line's `key=value` fields.
fn link_fields(line: &str) -> BTreeMap<String, String> {
    let said = line.split_once(LINK_LINE).map_or("", |(_, said)| said);
    said.split_whitespace()
        .filter_map(|field| field.split_once('='))
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
}

/// The lines for links to the machines that say `event`, by machine name in
/// the order written: the relay's own link is not a machine's.
fn machine_lines(
    journey: &PhoneJourney,
    lines: &[String],
    event: &str,
) -> Vec<(String, BTreeMap<String, String>)> {
    let names: BTreeMap<String, &str> = RESUME_HOSTS
        .iter()
        .map(|host| (journey.host_id(host), *host))
        .collect();
    lines
        .iter()
        .map(|line| link_fields(line))
        .filter_map(|fields| {
            let name = names.get(fields.get("peer")?)?;
            (fields.get("event").map(String::as_str) == Some(event))
                .then(|| ((*name).to_owned(), fields))
        })
        .collect()
}

type Ups = BTreeMap<String, BTreeMap<String, String>>;

/// Which of a launch's links to each machine a check judges.
#[derive(Clone, Copy)]
enum Judged {
    /// The first to come up, whoever dialled: on the first launch ever no
    /// end has a session ticket.
    FirstUp,
    /// The first the phone dialled itself. Only the dialling end logs its
    /// early data as `accepted` or `rejected`; a machine dialling in to the
    /// phone is logged `none` here, and can come up before the phone's own
    /// dial does.
    PhonesOwnDial,
}

/// The link `judged` picks to each machine, by machine name, with the
/// milliseconds its catch-up took from the first packet where it carried
/// one.
fn first_ups(journey: &PhoneJourney, lines: &[String], judged: Judged) -> Ups {
    let mut ups = Ups::new();
    for (name, fields) in machine_lines(journey, lines, "up") {
        if matches!(judged, Judged::PhonesOwnDial) && field(&fields, "early_data") == "none" {
            continue;
        }
        ups.entry(name).or_insert(fields);
    }
    for (name, fields) in machine_lines(journey, lines, "caught_up") {
        if let Some(up) = ups.get_mut(&name) {
            up.insert(
                "first_packet_to_catch_up_ms".to_owned(),
                fields
                    .get("first_packet_to_catch_up_ms")
                    .cloned()
                    .unwrap_or_default(),
            );
        }
    }
    ups
}

fn log_length(journey: &PhoneJourney) -> Result<u64, String> {
    Ok(std::fs::metadata(runtime_log(journey)?).map_or(0, |metadata| metadata.len()))
}

/// Waits for the launch to reconcile with every machine and for its link
/// log to name the link `judged` picks to each, then keeps that log as
/// `<launch>.log`.
fn reconciled_launch(
    journey: &mut PhoneJourney,
    launch: &str,
    offset: u64,
    judged: Judged,
) -> Result<Ups, String> {
    journey.app_within(
        json!({"kind": "awaitReconciled", "seconds": 60}),
        Duration::from_secs(70),
    )?;
    let deadline = Instant::now() + Duration::from_secs(60);
    while !signposts(journey)?.iter().any(|mark| mark == "reconciled") {
        if Instant::now() > deadline {
            return Err(format!(
                "the {launch} launch never read every machine current"
            ));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    journey
        .record()
        .actions
        .push(format!("the {launch} launch read every machine current"));
    let deadline = Instant::now() + Duration::from_secs(30);
    let (lines, ups) = loop {
        let lines = logged_since(journey, offset)?;
        let ups = first_ups(journey, &lines, judged);
        if ups.len() == RESUME_HOSTS.len() {
            break (lines, ups);
        }
        if Instant::now() > deadline {
            let named: Vec<&String> = ups.keys().collect();
            return Err(format!(
                "the {launch} launch logged links to {named:?} only: {lines:?}"
            ));
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    std::fs::write(
        root().join(LINK_LOGS).join(format!("{launch}.log")),
        lines.join("\n") + "\n",
    )
    .map_err(|error| error.to_string())?;
    journey
        .record()
        .observations
        .insert(format!("{launch}-links"), json!(ups));
    Ok(ups)
}

/// The machine restarted, as a person restarts amux on it: its daemon
/// killed and started again on the same disk.
fn restart(journey: &mut PhoneJourney, host: &str) -> Result<(), String> {
    journey.request(restart_daemon(host), None)?;
    journey.wait_inventory(host, |agents| !agents.is_empty(), &format!("{host}-back"))?;
    Ok(())
}

fn field<'a>(fields: &'a BTreeMap<String, String>, key: &str) -> &'a str {
    fields.get(key).map_or("", String::as_str)
}

/// The launch's links in words: each machine, its path and how it resumed.
fn spelled(launch: &Ups) -> String {
    launch
        .iter()
        .map(|(host, fields)| {
            let caught_up = match field(fields, "first_packet_to_catch_up_ms") {
                "none" => String::new(),
                ms => format!(", caught up {ms} ms after its first packet"),
            };
            format!(
                "{host} over {} (resumed={}, early data {}{caught_up})",
                field(fields, "path"),
                field(fields, "resumed"),
                field(fields, "early_data")
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn resume(journey: &mut PhoneJourney) -> Proved {
    let logs = root().join(LINK_LOGS);
    let _ = std::fs::remove_dir_all(&logs);
    std::fs::create_dir_all(&logs).map_err(|error| error.to_string())?;

    // The first launch ever: nothing kept, so every link is a full
    // handshake.
    journey.launch(Launch::plain())?;
    connect(journey, "ada")?;
    journey.record().actions.push("signed in as ada".to_owned());
    for host in RESUME_HOSTS {
        pair_by_asking(journey, host)?;
    }
    let first = reconciled_launch(journey, "first", 0, Judged::FirstUp)?;
    for (host, fields) in machine_lines(journey, &logged_since(journey, 0)?, "up") {
        if field(&fields, "resumed") != "false" || field(&fields, "early_data") != "none" {
            return Err(format!(
                "the first launch ever reached {host} on a resumed session: {fields:?}"
            ));
        }
    }

    // Closed and opened again: the phone's dial to every machine resumed,
    // its early data taken.
    journey.quit()?;
    let offset = log_length(journey)?;
    journey.relaunch(Launch::plain())?;
    let relaunch = reconciled_launch(journey, "relaunch", offset, Judged::PhonesOwnDial)?;
    for (host, fields) in &relaunch {
        if field(fields, "resumed") != "true" || field(fields, "early_data") != "accepted" {
            return Err(format!(
                "the relaunch did not resume {host} with its early data accepted: {fields:?}"
            ));
        }
    }

    // One machine restarted while the phone is closed: its session tickets
    // are kept on its disk, so the next launch still resumes it.
    journey.quit()?;
    restart(journey, "desk")?;
    let offset = log_length(journey)?;
    journey.relaunch(Launch::plain())?;
    let after = reconciled_launch(journey, "after-host-restart", offset, Judged::PhonesOwnDial)?;
    for (host, fields) in &after {
        if field(fields, "resumed") != "true" {
            return Err(format!(
                "after the desk restarted the launch did not resume {host}: {fields:?}"
            ));
        }
    }
    Ok(vec![
        format!(
            "the first launch ever reached both machines by full handshakes on every link: {}",
            spelled(&first)
        ),
        format!(
            "the relaunch resumed both with their early data accepted: {}",
            spelled(&relaunch)
        ),
        format!(
            "with the desk restarted while the phone was closed, the next launch still resumed both: {}",
            spelled(&after)
        ),
        format!("each launch's link log is kept in {LINK_LOGS}"),
    ])
}

fn stop_daemon(host: &str) -> Control {
    Control::StopDaemon {
        host: host.to_owned(),
    }
}

fn restart_daemon(host: &str) -> Control {
    Control::RestartDaemon {
        host: host.to_owned(),
    }
}

// --- fold-turns -------------------------------------------------------------

const SURVEY: &str = "Read every crate's README and check their links.";
const SURVEY_FIRST: &str = "Starting with the journal and the store.";
const SURVEY_NEWEST: &str = "Every README is read; checking their links now.";
const SURVEYED: &str =
    "Thirty READMEs, every link sound; three say too little about what their crate is for.";
/// The running turn's row for the work its opening left out.
const EARLIER: &str = "Earlier work";
const TOUR_READ: &str = "How does the journal rotate its files?";
const RUN_OF_READS: &str = "Read 1 file, searched once";
const TOUR_READ_DONE: &str = "Readers follow the sequence";
const TOUR_CHECK: &str = "Run the store's checks.";
const TOUR_LINT: &str = "Lint the store crate";
const TOUR_CHECK_DONE: &str = "the lint is clean";
const TOUR_NOTES: &str = "Draft the release notes for 0.11.";
const TOUR_STEER: &str = "Mention the store reset too.";
const TOUR_NOTES_DONE: &str = "Drafted the notes";
const TOUR_SOAK: &str = "Soak the relay for an hour.";
const TOUR_RETRY: &str = "Publish the notes.";
const TOUR_NIGHTLY: &str = "Start the nightly build in the background.";
const TOUR_NIGHTLY_STARTED: &str = "running in the background";
const TOUR_NIGHTLY_DONE: &str = "The nightly build finished";
const TOUR_FIXTURES: &str = "Tidy the stale fixtures.";

/// The agent's row in the fleet says `words`.
fn row_says(drawn: &Drawn, agent: &str, words: &str) -> bool {
    let row = drawn.get(agent).and_then(|row| row["name"].as_str());
    drawn.on("agents") && row.is_some_and(|row| row.contains(words))
}

/// A turn's line on screen saying how it ended, its words starting so.
fn line_says(drawn: &Drawn, words: &str) -> bool {
    turn_lines(drawn).any(|line| {
        let name = line["name"].as_str().unwrap_or_default();
        name.starts_with(words)
    })
}

/// The screen as it stands, held still where something on it moves.
fn shoot<D: Driver>(journey: &mut D, label: &str) -> Result<(), String> {
    photograph_running(journey, label)
}

/// Every way a turn ends, folded as Codex folds it, played by a
/// Claude agent: the phone's half of the `fold-turns` story.
fn fold_turns<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;

    // A second agent nobody prompted opens on an empty chat.
    open_agent(journey, "quiet")?;
    journey.wait(
        |drawn| drawn.has("Nothing here yet. Write to the agent below to start."),
        "an empty chat",
    )?;
    shoot(journey, "empty")?;
    leave_chat(journey)?;

    // A long turn, read from a chat opened while it runs: its prompt, one
    // row for the work the opening left out, and its newest work. Opened,
    // that work is read in under the row, which stays put. The fleet
    // streams every live agent while the app is open, so the prompt is sent
    // on the desk with the app closed: opened again, it reads the turn
    // mid-way rather than having watched it.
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
    journey.relaunch(Launch::plain())?;
    journey.tab(Tab::Agents)?;
    // The agent is still at work, its row in the fleet's at-work section.
    back_to_row(journey, "quiet")?;
    journey.tap("quiet")?;
    journey.wait(
        |drawn| {
            drawn.open(EARLIER) == Some(false)
                && drawn.says(SURVEY)
                && drawn.says(SURVEY_NEWEST)
                && !drawn.says(SURVEY_FIRST)
        },
        "the long turn opened mid-way, its earlier work as one row",
    )?;
    shoot(journey, "live-mid-way")?;
    journey.tap(EARLIER)?;
    journey.wait(
        |drawn| drawn.open(EARLIER) == Some(true) && drawn.says(SURVEY_FIRST),
        "the earlier work read in under its row",
    )?;
    shoot(journey, "earlier-opened")?;
    journey.request(open_gate("survey-done"), None)?;
    journey.wait_chat(
        "desk",
        "quiet",
        |chat| phase(chat) == "IDLE" && super::holds(chat, SURVEYED),
        "the long turn's answer",
    )?;
    journey.wait(|drawn| !at_work(drawn), "the long turn ended")?;
    leave_chat(journey)?;

    open_agent(journey, "tour")?;
    // A turn reading files between its messages folds to the prompt, its
    // line and its answer.
    send(journey, TOUR_READ)?;
    journey.wait(
        |drawn| drawn.says(TOUR_READ_DONE) && line_says(drawn, "Worked for"),
        "the first turn folded",
    )?;
    if journey.elements()?.says("Rotation lives in the writer") {
        return Err("a folded turn showed its intermediate message".to_owned());
    }

    // While the commands run, the run shows its newest step by its
    // description, and the fleet row names it so.
    send(journey, TOUR_CHECK)?;
    let running = |drawn: &Drawn| drawn.says(TOUR_LINT) && at_work(drawn);
    journey.wait(running, "the lint running")?;
    reopen(journey, "tour", running)?;
    shoot(journey, "live-run")?;
    journey.back()?;
    back_to_row(journey, "tour")?;
    journey.wait(
        |drawn| row_says(drawn, "tour", TOUR_LINT),
        "the fleet row naming the command by its description",
    )?;
    shoot(journey, "fleet-row-command")?;
    journey.tap("tour")?;
    journey.wait(composes, "the chat")?;
    journey.request(open_gate("lint-done"), None)?;
    journey.wait(
        |drawn| drawn.says(TOUR_CHECK_DONE) && !at_work(drawn),
        "the checks' turn ended",
    )?;

    // A steer sent into the running turn draws as a plain bubble once the
    // turn folds.
    send(journey, TOUR_NOTES)?;
    journey.wait(
        |drawn| drawn.says("List the changes since 0.10.2") && at_work(drawn),
        "the notes' log running",
    )?;
    send(journey, TOUR_STEER)?;
    journey.wait(
        |drawn| queued(drawn) == [(TOUR_STEER.to_owned(), "queued".to_owned())],
        "the steer queued",
    )?;
    journey.tap("Send Now")?;
    journey.wait(
        |drawn| queued(drawn) == [(TOUR_STEER.to_owned(), "steered".to_owned())],
        "the prompt steered into the turn",
    )?;
    journey.request(open_gate("notes-steer"), None)?;
    let steered =
        |drawn: &Drawn| drawn.says(TOUR_NOTES_DONE) && drawn.says(TOUR_STEER) && !at_work(drawn);
    journey.wait(steered, "the steered turn folded")?;
    reopen(journey, "tour", steered)?;
    shoot(journey, "steer")?;

    // Stopped by the person.
    send(journey, TOUR_SOAK)?;
    journey.wait(
        |drawn| drawn.says("Soak the relay") && drawn.has("Interrupt"),
        "the soak under way",
    )?;
    journey.tap("Interrupt")?;
    let stopped = |drawn: &Drawn| line_says(drawn, "Stopped after") && !at_work(drawn);
    journey.wait(stopped, "the stopped turn's line")?;
    reopen(journey, "tour", stopped)?;
    shoot(journey, "stopped")?;

    // Failed, with the failure's words.
    send(journey, TOUR_RETRY)?;
    let failed = |drawn: &Drawn| line_says(drawn, "Failed after") && drawn.says("Invalid API key");
    journey.wait(failed, "the failed turn's line and words")?;
    reopen(journey, "tour", failed)?;
    shoot(journey, "failed")?;

    // A background shell outlives its turn. The agent is at rest, so no
    // line says it works; the overview's tab says so in words, then keeps
    // only its handle, and the overview lists the job. Its notification
    // opens the next turn, and the tab goes with it.
    send(journey, TOUR_NIGHTLY)?;
    let running = |drawn: &Drawn| {
        drawn.says(TOUR_NIGHTLY_STARTED) && !at_work(drawn) && drawn.has("Overview")
    };
    journey.wait(running, "the shell running past its turn")?;
    reopen(journey, "tour", running)?;
    shoot(journey, "background-running")?;
    journey.tap("Overview")?;
    journey.wait(
        |drawn| overview(drawn) && drawn.has("Background, 1"),
        "the job on the overview",
    )?;
    shoot(journey, "background-job")?;
    journey.back()?;
    journey.wait(|drawn| !overview(drawn), "the overview closed")?;
    journey.request(open_gate("nightly-done"), None)?;
    let notified =
        |drawn: &Drawn| drawn.says(TOUR_NIGHTLY_DONE) && !at_work(drawn) && !drawn.has("Overview");
    journey.wait(notified, "the notification's turn folded")?;
    reopen(journey, "tour", notified)?;
    shoot(journey, "background-turn")?;

    // Claude exits under the last turn.
    send(journey, TOUR_FIXTURES)?;
    let exited = |drawn: &Drawn| line_says(drawn, "Ended after") && drawn.says("Claude exited");
    journey.wait(exited, "the exited turn's line")?;
    reopen(journey, "tour", exited)?;
    shoot(journey, "folded")?;

    // Opened, the first turn shows its messages between its line and its
    // answer, its reads folded to a run's line; the run opens to its steps.
    journey.app(json!({"kind": "scroll", "direction": "top"}))?;
    journey.wait(|drawn| drawn.says(TOUR_READ), "the first turn at the top")?;
    turn_over(journey, Some(0))?;
    journey.wait(
        |drawn| drawn.says("Rotation lives in the writer") && drawn.has(RUN_OF_READS),
        "the first turn opened",
    )?;
    shoot(journey, "turn-opened")?;
    journey.tap(RUN_OF_READS)?;
    journey.wait(
        |drawn| drawn.says("crates/journal/src/lib.rs") && drawn.says("ROTATE_AT"),
        "the run opened to its steps",
    )?;
    shoot(journey, "run-opened")?;

    let settled = journey.wait_chat("desk", "tour", |chat| phase(chat) != "WORKING", "settled")?;
    for prompt in [
        TOUR_READ,
        TOUR_CHECK,
        TOUR_NOTES,
        TOUR_STEER,
        TOUR_SOAK,
        TOUR_NIGHTLY,
    ] {
        reflected_once(&settled, prompt)?;
    }
    Ok(vec![
        "the unprompted agent opened on an empty chat".to_owned(),
        "opened half way through a long turn, the chat folded its earlier work to one row, which opened under itself"
            .to_owned(),
        "while the commands ran the chat showed the newest step by its description, and the fleet row named it so".to_owned(),
        "each finished turn folded to its prompt, its line and its answer: Worked for, Stopped after, Failed after with the failure's words, Ended after with Claude exited".to_owned(),
        format!("the steer {} drew as a plain bubble in its folded turn", quoted(TOUR_STEER)),
        "the background job was counted at the agent while it ran, and its notification opened the next turn".to_owned(),
        "opened, the first turn showed its message between the line and the answer, and its run opened to its steps".to_owned(),
        "the desk holds each prompt once".to_owned(),
    ])
}

// --- preview-localhost --------------------------------------------------------

/// The address the builder's reply names, as the chat draws it.
const SITE_LINK: &str = "http://localhost:41873/";
/// The site's title once its fetch of hello.txt landed with its stylesheet
/// applied: the page writes what its subresources did into its title.
const SITE_TITLE: &str = "Preview journey · fetched through the tunnel · styled";
/// The report's title once its image loaded.
const REPORT_TITLE: &str = "Report from the desk · logo";
/// The stylesheet's heading colour, as the page computes it.
const SITE_GREEN: &str = "rgb(20, 120, 60)";
/// What the page reads, evaluated in the preview's web view.
const PAGE_READING: &str = "({title: document.title, \
    from: (document.getElementById('from') || {}).textContent || '', \
    heading: (h => h ? getComputedStyle(h).color : '')(document.querySelector('h1')), \
    logo: (document.getElementById('logo') || {}).naturalWidth || 0, \
    ready: document.readyState})";

/// The builder starts a web server on the desk's loopback and names it.
/// Tapped on the phone, the link opens the workspace's preview, which loads
/// the page through the tunnel; the reply's report.html opens as a page read
/// from the desk's files.
fn preview_localhost<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    open_agent(journey, "builder")?;
    journey.wait(
        |drawn| drawn.says("The site is running at"),
        "the builder's reply",
    )?;
    // The desk runs in this process's net, so its loopback is this Mac's:
    // the server the builder started answers here before the phone asks.
    super::poll(
        Duration::from_secs(30),
        Duration::from_millis(250),
        || {
            std::net::TcpStream::connect_timeout(
                &([127, 0, 0, 1], 41873).into(),
                Duration::from_secs(1),
            )
            .map_err(|error| error.to_string())
        },
        |_| true,
    )
    .map_err(|(_, error)| format!("the builder's server never listened on the desk: {error}"))?;

    tap_link(journey, SITE_LINK)?;
    journey.wait(browsing, "the preview")?;
    let page = page_reading(journey, PAGE_READING, |page| {
        page["title"] == SITE_TITLE && page["from"] == "fetched through the tunnel"
    })?;
    if page["heading"] != SITE_GREEN {
        return Err(format!("the stylesheet did not reach the page: {page}"));
    }
    let drawn = journey.elements()?;
    let address = drawn.value("Address");
    if !address.contains("localhost:41873") {
        return Err(format!("the address bar shows {address:?}"));
    }
    let wrong = (page["title"] == "Served on the phone")
        .then_some(())
        .ok_or_else(|| format!("the title reads {}", page["title"]));
    let control = negative_control(wrong)?;
    journey.screen("site")?;

    journey.back()?;
    journey.wait(
        |drawn| composes(drawn) && !drawn.on("browser"),
        "back in the chat",
    )?;
    tap_link(journey, "report.html")?;
    journey.wait(browsing, "the report in the preview")?;
    let report = page_reading(journey, PAGE_READING, |page| {
        page["title"] == REPORT_TITLE && page["logo"].as_f64().unwrap_or_default() > 0.0
    })?;
    if report["heading"] != SITE_GREEN {
        return Err(format!("the report's stylesheet did not load: {report}"));
    }

    Ok(vec![
        format!("tapping {SITE_LINK} opened the preview, titled '{SITE_TITLE}'"),
        "the page's fetch read 'fetched through the tunnel' and its stylesheet coloured the heading"
            .to_owned(),
        format!("the address bar shows {address:?}"),
        control,
        format!(
            "report.html opened as '{REPORT_TITLE}', its image {} px wide and its stylesheet applied",
            report["logo"]
        ),
    ])
}

/// The address the Vite builder's reply names.
const VITE_LINK: &str = "http://localhost:41874/";
/// What the Vite app's page reads: its words, who is signed in, the form's
/// note, and when this page load began, which a hot update keeps and a
/// reload does not.
const NOTES_READING: &str = "({title: document.title, \
    message: (document.getElementById('message') || {}).textContent || '', \
    me: (document.getElementById('me') || {}).textContent || '', \
    note: (document.getElementById('note') || {}).value || '', \
    loadedAt: window.loadedAt || 0, \
    secure: window.secureCookie === true, \
    worker: window.swText || '', \
    iphone: /iPhone|iPad/.test(navigator.userAgent), \
    ready: document.readyState})";

/// The builder runs a Vite app on the desk with an API it proxies. On the
/// phone the preview signs in through the proxied API and stays signed in
/// across a reload; an edit on the desk arrives as a hot update; a note
/// half typed survives five seconds in another app; past the grace the
/// links are held for, the page loads again and says so; and a page that
/// calls its API by a literal `localhost` address gets the notice.
fn preview_vite<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    open_agent(journey, "builder")?;
    journey.wait(
        |drawn| drawn.says("The app is running at"),
        "the builder's reply",
    )?;
    // npm installs Vite first, so the servers can take a while.
    for port in [41875, 41874] {
        super::poll(
            Duration::from_secs(180),
            Duration::from_millis(500),
            || {
                std::net::TcpStream::connect_timeout(
                    &([127, 0, 0, 1], port).into(),
                    Duration::from_secs(1),
                )
                .map_err(|error| error.to_string())
            },
            |_| true,
        )
        .map_err(|(_, error)| format!("nothing listened on the desk's port {port}: {error}"))?;
    }

    tap_link(journey, VITE_LINK)?;
    journey.wait(browsing, "the preview")?;
    let first = page_reading(journey, NOTES_READING, |page| {
        page["message"] == "Hello from the desk" && page["me"] == "Signed out"
    })?;

    // Signing in sets a cookie through the dev server's proxy, on the
    // preview's own name; a reload keeps it.
    page_script(journey, "(document.getElementById('login').click(), true)")?;
    page_reading(journey, NOTES_READING, |page| {
        page["me"] == "Signed in as ada"
    })?;
    journey.tap("Reload")?;
    let loaded = page_reading(journey, NOTES_READING, |page| {
        page["me"] == "Signed in as ada" && page["loadedAt"] != first["loadedAt"]
    })?;
    journey.screen("signed-in")?;
    // The sign-in's Secure cookie came back over plain HTTP, the name under
    // .localhost being a secure context. A service worker controls the page
    // and answers for it, as Mock Service Worker does, except on an iPhone:
    // WebKit offers service workers there only to App-Bound Domains, a list
    // fixed in the app that would stop scripts on every other page,
    // including the agent's own files, so the page finds none.
    let page = page_reading(journey, NOTES_READING, |page| {
        let expected = if page["iphone"] == true {
            "no service worker"
        } else {
            "from the service worker"
        };
        page["secure"] == true && page["worker"] == expected
    })?;
    let worker = if page["iphone"] == true {
        "the iPhone's web view offered no service worker, as WebKit keeps them to App-Bound Domains"
    } else {
        "a service worker answered for the page"
    };

    // An edit on the desk is a hot update: the words change in the page
    // that is loaded.
    edited(
        journey.scratch(),
        "src/message.js",
        "Hello from the desk",
        "Edited on the desk",
    )?;
    page_reading(journey, NOTES_READING, |page| {
        page["message"] == "Edited on the desk" && page["loadedAt"] == loaded["loadedAt"]
    })?;

    // Five seconds in another app is inside the grace the links are held
    // for: the note half typed is still there, in the same page load.
    page_script(
        journey,
        "(document.getElementById('note').value = 'half-typed', true)",
    )?;
    journey.away(Duration::from_secs(5))?;
    page_reading(journey, NOTES_READING, |page| {
        page["note"] == "half-typed" && page["loadedAt"] == loaded["loadedAt"]
    })?;

    // Past the grace, the open connections were cut: the page loads again
    // and says why, still signed in.
    journey.away(Duration::from_secs(40))?;
    let reloaded = "so the page loaded again";
    journey.wait(|drawn| drawn.says(reloaded), "why the page loaded again")?;
    page_reading(journey, NOTES_READING, |page| {
        page["me"] == "Signed in as ada" && page["loadedAt"] != loaded["loadedAt"]
    })?;
    journey.screen("reloaded")?;

    // A page calling its API by a literal address reaches the phone itself,
    // and the notice names the address.
    page_script(journey, "(location.href = '/direct.html', true)")?;
    let notice = "This page is calling localhost:41875 directly";
    journey.wait(
        |drawn| drawn.says(notice),
        "the notice for the literal address",
    )?;
    journey.screen("notice")?;

    Ok(vec![
        format!("tapping {VITE_LINK} opened the Vite app through the tunnel"),
        "signing in through the dev server's proxied API set a cookie that a reload kept"
            .to_owned(),
        "a Secure cookie set over plain HTTP came back".to_owned(),
        worker.to_owned(),
        "an edit on the desk arrived as a hot update, without reloading the page".to_owned(),
        "a note half typed survived five seconds in another app".to_owned(),
        format!("after 40 s away the page loaded again, still signed in, saying {reloaded:?}"),
        format!("a call to http://localhost:41875 drew the notice {notice:?}"),
    ])
}

/// Evaluates `script` in the preview's page.
fn page_script<D: Driver>(journey: &mut D, script: &str) -> Result<(), String> {
    journey
        .app(json!({"kind": "web", "script": script}))
        .map_err(String::from)?;
    journey
        .record()
        .actions
        .push(format!("in the page: {script}"));
    Ok(())
}

/// Replaces `from` with `to` in every copy of the desk's file ending in
/// `path` under the run's scratch directory: the repository and the
/// workspace the agent works in, wherever amux put it.
fn edited(scratch: &std::path::Path, path: &str, from: &str, to: &str) -> Result<(), String> {
    fn walk(dir: &std::path::Path, path: &str, found: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let at = entry.path();
            if at
                .file_name()
                .is_some_and(|name| name == "node_modules" || name == ".git")
            {
                continue;
            }
            if at.is_dir() {
                walk(&at, path, found);
            } else if at.to_string_lossy().ends_with(path) {
                found.push(at);
            }
        }
    }
    let mut found = Vec::new();
    walk(scratch, path, &mut found);
    let mut changed = 0;
    for file in found {
        let text = std::fs::read_to_string(&file).map_err(|error| error.to_string())?;
        if text.contains(from) {
            std::fs::write(&file, text.replace(from, to)).map_err(|error| error.to_string())?;
            changed += 1;
        }
    }
    if changed == 0 {
        return Err(format!("no copy of {path} on the desk reads {from:?}"));
    }
    Ok(())
}

/// Taps the link reading `text` in the open chat.
fn tap_link<D: Driver>(journey: &mut D, text: &str) -> Result<(), String> {
    journey.wait(|drawn| drawn.says(text), &format!("{text} drawn"))?;
    journey.tap(text)
}

/// A page is open beside the chat, saying where it is.
fn browsing(drawn: &Drawn) -> bool {
    drawn.on("browser") && drawn.has("Address")
}

/// What the preview's page reads once `ready` accepts it, within 60 s.
fn page_reading<D: Driver>(
    journey: &mut D,
    script: &str,
    ready: impl Fn(&Value) -> bool,
) -> Result<Value, String> {
    let read = super::poll(
        Duration::from_secs(60),
        Duration::from_millis(500),
        || {
            let reply = journey
                .app(json!({"kind": "web", "script": script}))
                .map_err(String::from)?;
            let value = reply["value"].as_str().unwrap_or("null");
            let mut page =
                serde_json::from_str::<Value>(value).map_err(|error| error.to_string())?;
            page["url"] = reply["url"].clone();
            Ok(page)
        },
        |page| page["ready"] == "complete" && ready(page),
    );
    match read {
        Ok(page) => {
            journey
                .record()
                .observations
                .insert(format!("page {}", page["title"]), page.clone());
            Ok(page)
        }
        Err((last, error)) => Err(format!(
            "the page never read as expected ({error}); it last read {}",
            last.map_or_else(|| "nothing".to_owned(), |page| page.to_string())
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NATIVE: [&str; 16] = [
        "terminal",
        "account-sign-in",
        "one-tap-sign-in",
        "purchase-restore",
        "report",
        "crash",
        "accessibility",
        "local-network",
        "push-wake",
        "resume",
        "acp-conversation",
        "acp-interrupt-and-queue",
        "acp-unresumable",
        "acp-signed-out",
        "preview-localhost",
        "preview-vite",
    ];

    #[test]
    fn a_paired_device_is_told_from_one_nearby() {
        let devices = |rows: &[&str]| {
            let rows = rows
                .iter()
                .map(|name| json!({"name": name, "role": "button"}));
            Drawn::new(&json!({"screen": "hosts", "elements": rows.collect::<Vec<_>>()}))
        };
        let drawn = devices(&["desk, Connected · Direct", "laptop, Nearby"]);
        assert!(trusted_as(&drawn, "desk").is_ok());
        assert!(trusted_as(&drawn, "laptop").is_err());
        assert!(trusted_as(&drawn, "cabin").is_err());
    }

    /// What the desk receives for a review with one comment on deploy.sh
    /// line 3, as the agent reads it.
    fn review_text(comment: &str, snapshot: &str) -> String {
        format!(
            "I read your changes and wrote this comment myself. Act on it, also where I have changed my mind since I asked, or answer it if it asks something.\n\n## deploy.sh, line 3\n\n```diff\n \
             #!/bin/sh\n echo deploying\n-rsync build/ prod:/srv\n+rsync --delete build/ \
             prod:/srv\n```\n\n{comment}\n\n---\nLine numbers are those of snapshot \
             {snapshot}, a commit of the working tree taken for this review and kept outside \
             the repository.\n"
        )
    }

    #[test]
    fn a_review_is_read_as_text_then_paste_then_review_with_its_one_comment() {
        let snapshot = "4ad3b6b635913baff8282cc5a4d4db2c2811ddbe";
        let review = |text: String| {
            json!({
                "kind": "text",
                "name": "review",
                "text": text,
                "review": {"id": "ab", "round": 1, "comments": ["cd"]},
            })
        };
        let sent = json!({
            "text": "Please check \u{fffc} against",
            "attachments": [
                {"kind": "text", "name": "pasted-1", "text": pasted()},
                review(review_text(COMMENT, snapshot)),
            ],
        });
        let chat = json!({"items": [{"text": "earlier", "attachments": []}, sent]});
        assert_eq!(
            reviewed(&chat, COMMENT),
            Ok((sent.clone(), snapshot.to_owned()))
        );
        assert!(reviewed(&chat, "another comment").is_err());
        // The review's text without its entry is pasted text, not a review.
        let mut plain = sent.clone();
        plain["attachments"][1]
            .as_object_mut()
            .expect("an attachment")
            .remove("review");
        assert!(reviewed(&json!({"items": [plain]}), COMMENT).is_err());
        let mut swapped = sent.clone();
        swapped["attachments"]
            .as_array_mut()
            .expect("attachments")
            .reverse();
        assert!(reviewed(&json!({"items": [swapped]}), COMMENT).is_err());
        assert!(reviewed(&json!({"items": [sent, sent]}), COMMENT).is_err());
    }

    #[test]
    fn queued_prompts_read_oldest_first() {
        let said = |name: &str| json!({"name": name, "role": "text"});
        let drawn = Drawn::new(&json!({"screen": "conversation", "elements": [
            said("steered"),
            said("Waiting messages"),
            said("a"),
            said("steered"),
            said("b"),
            said("queued"),
            json!({"name": "Take Back", "role": "button"}),
        ]}));
        assert_eq!(
            queued(&drawn),
            [
                ("a".to_owned(), "steered".to_owned()),
                ("b".to_owned(), "queued".to_owned())
            ]
        );
    }

    #[test]
    fn a_link_line_names_its_fields() {
        let fields = link_fields(
            "2026 INFO amux::link: link peer=abc event=up resumed=true early_data=accepted",
        );
        assert_eq!(field(&fields, "peer"), "abc");
        assert_eq!(field(&fields, "early_data"), "accepted");
    }

    #[test]
    fn every_phone_story_written_is_declared_for_the_phone() {
        for (name, _) in stories() {
            let declared = super::super::story(name, "phone").expect("declared for the phone");
            let topology = declared
                .phone_topology
                .or(declared.topology)
                .expect("a topology");
            assert!(root().join(&topology).exists(), "{topology}");
        }
    }

    #[test]
    fn native_runs_exactly_the_stories_declared_for_the_phone_alone() {
        assert_eq!(
            selected(true, false, Vec::new()),
            Ok(NATIVE.map(str::to_owned).to_vec())
        );
    }

    #[test]
    fn smoke_runs_the_curated_native_smoke_subset() {
        assert_eq!(
            selected(false, true, Vec::new()),
            Ok(SMOKE.map(str::to_owned).to_vec())
        );
    }

    #[test]
    fn names_run_those_and_nothing_runs_every_story() {
        assert_eq!(
            selected(false, false, vec!["reach-host".to_owned()]),
            Ok(vec!["reach-host".to_owned()])
        );
        assert_eq!(
            selected(false, false, Vec::new()),
            Ok(stories().iter().map(|(id, _)| (*id).to_owned()).collect())
        );
        assert!(selected(false, false, vec!["no-such-story".to_owned()]).is_err());
    }

    #[test]
    fn the_desk_outlives_its_daemon_by_the_grace_its_topology_gives() {
        for topology in ["phone-stories.json", "phone-push.json"] {
            let topology = read_json(&root().join("journeys/topologies").join(topology))
                .expect("the topology");
            let desk = topology["hosts"]
                .as_array()
                .and_then(|hosts| hosts.iter().find(|host| host["name"] == "desk"))
                .expect("a desk");
            assert_eq!(desk["agent_grace_secs"], DESK_GRACE.as_secs());
        }
    }

    #[test]
    fn the_needs_you_push_carries_what_the_app_reads() {
        let payload =
            read_json(&root().join("journeys/fixtures/needs-you.apns")).expect("the payload");
        assert_eq!(payload["aps"]["content-available"], 1);
        let keys: Vec<&String> = payload["amux"].as_object().expect("amux").keys().collect();
        assert_eq!(keys, ["agent", "host"]);
    }
}
