//! The phone stories. The shared ones run on either phone through the
//! [`Driver`] it is driven by: the iPhone app on its simulator and the
//! Android app on its emulator read the same identifiers, words and values,
//! so each story is told once. The iPhone's own (buying, the local-network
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
    AppError, BUNDLE_ID, Drawn, Launch, PhoneJourney, Target, at_work, golden_udid, labelled,
    simctl,
};
use super::{
    Proved, items, negative_control, never_sent, phase, prompts, quoted, reflected_once, root,
};

pub(crate) type Tell<D> = fn(&mut D) -> Proved;

/// The stories either phone tells, in the order a whole run tells them.
///
/// Every shared story runs on Android too. The iPhone's own stay off it:
/// buying and restoring (`purchase-restore`) needs Google Play Billing,
/// which the Android app does not have yet; the local-network permission
/// (`local-network`) is iOS's own, as Android browses with `NsdManager`
/// behind no permission; a push that wakes the app (`push-wake`) needs a
/// push delivered to it, which the Android app does not take yet; the
/// link log `resume` reads is the simulator's, read from its app container;
/// a crash (`crash`) is the one MetricKit describes, which Android has not;
/// and the ACP agents' stories (`acp-*`) are written against the iPhone's
/// driver, as the Android app does not offer ACP agents yet.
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
        ("acp-conversation", super::phone_acp::conversation),
        (
            "acp-interrupt-and-queue",
            super::phone_acp::interrupt_and_queue,
        ),
        ("acp-unresumable", super::phone_acp::unresumable),
        ("acp-signed-out", super::phone_acp::signed_out),
        ("fold-turns", fold_turns),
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

/// The ask choice a person reads as `label`.
pub(super) fn choice(drawn: &Drawn, label: &str) -> Result<String, String> {
    let choices = || {
        drawn
            .iter()
            .filter(|(name, _)| name.starts_with("ask.choice."))
    };
    choices()
        .find(|(_, element)| element["label"] == label)
        .map(|(name, _)| name.to_owned())
        .ok_or_else(|| {
            let offered: Vec<&Value> = choices().map(|(_, element)| &element["label"]).collect();
            format!("no choice reads {label:?}; the card offers {offered:?}")
        })
}

/// The phone lists the machine it paired with by its own id and name.
fn trusted_as(drawn: &Drawn, host_id: &str, name: &str) -> Result<(), String> {
    let row = format!("hosts.row.{host_id}");
    if drawn.has(&row) && drawn.label(&row).starts_with(&format!("{name}, ")) {
        Ok(())
    } else {
        Err(format!(
            "the phone does not list {name} ({host_id}) as a host: {:?}",
            drawn.get(&row)
        ))
    }
}

/// `text` waits in the composer, unsent, with Send off: what a chat that is
/// not current does with a message, which nothing sends until the person
/// does once it is current.
fn kept_unsent(drawn: &Drawn, text: &str) -> bool {
    drawn.value("chat.field") == text && !drawn.enabled("chat.send")
}

/// The open chat says `host` is out of reach: its own field and header.
/// Any label saying so is not enough: the fleet under the chat offers to
/// sign in to a machine out of reach while the chat still reads as
/// connecting, and the header says "<host> · out of reach" while the chat
/// is detached from a machine still listed as reachable.
fn out_of_reach(drawn: &Drawn, host: &str) -> bool {
    drawn.label("chat.field") == format!("{host} is out of reach · your draft is kept")
        && drawn.label("chat.header") == format!("{host} · away")
}

/// The chat is current: its header says its machine is linked and the
/// composer sends. A chat still dialling its machine reads "Reply" too, but
/// its header says it is detached.
fn current(drawn: &Drawn) -> bool {
    drawn.value("chat.header") == "live"
        && matches!(drawn.label("chat.field"), "Reply" | "Queue a message")
}

/// The prompts waiting under the feed, oldest first: each one's words and
/// how it waits.
pub(super) fn queued(drawn: &Drawn) -> Vec<(String, String)> {
    let mut rows: Vec<(u32, &Value)> = drawn
        .iter()
        .filter_map(|(name, element)| {
            let index = name.strip_prefix("chat.queued.")?;
            index
                .bytes()
                .all(|byte| byte.is_ascii_digit())
                .then(|| index.parse().ok())
                .flatten()
                .map(|index| (index, element))
        })
        .collect();
    rows.sort_by_key(|(index, _)| *index);
    rows.into_iter()
        .map(|(_, element)| {
            (
                element["label"].as_str().unwrap_or_default().to_owned(),
                element["value"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

pub(super) fn asking(drawn: &Drawn, question: &str) -> bool {
    drawn.label("ask.question") == question
}

/// How many of the chat's rows hold `text`. Android draws a row's prose in
/// a `markdown.root` of its own inside the row, so the row's own label is
/// empty there and the prose is counted where it is drawn.
pub(super) fn replies(drawn: &Drawn, text: &str) -> usize {
    drawn
        .iter()
        .filter(|(name, element)| {
            (name.starts_with("chat.row") || name.starts_with("markdown.root"))
                && element["label"]
                    .as_str()
                    .is_some_and(|label| label.contains(text))
        })
        .count()
}

fn plan_card(drawn: &Drawn) -> bool {
    drawn.has("ask") && drawn.has("ask.approve")
}

/// No row on the phone is a step writing the plan file.
fn no_plan_file(drawn: Drawn) -> Result<Drawn, String> {
    let shown: Vec<String> = drawn
        .iter()
        .filter(|(_, element)| {
            let label = element["label"].as_str().unwrap_or_default();
            ["/.claude/plans/", "move-the-journal.md"]
                .iter()
                .any(|part| label.contains(part))
        })
        .map(|(name, element)| format!("{name}: {}", element["label"]))
        .collect();
    if shown.is_empty() {
        Ok(drawn)
    } else {
        Err(format!("the plan file shows as a step: {shown:?}"))
    }
}

/// The chat's overview names the branch the agent's folder is on.
fn on_branch(drawn: &Drawn, branch: &str) -> Result<(), String> {
    match drawn.field("chat.overview.branch", "value") {
        said if *said == branch => Ok(()),
        said => Err(format!(
            "the overview does not say it is on {branch:?}: {said}"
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

/// The phone's browser finds `host` and lists it as ready to pair; its Pair
/// asks `host`, and the phone shows the number to compare.
pub(super) fn compare_with<D: Driver>(journey: &mut D, host: &str) -> Result<(), String> {
    journey.tab(Tab::Devices)?;
    journey.found(host)?;
    let pair = format!("hosts.pair.{}", journey.host_id(host));
    journey.wait_for(&[&pair])?;
    journey.tap(&pair)?;
    let name = host.to_owned();
    journey.wait(
        |drawn| drawn.has("pair.match") && drawn.value("pair.name") == name,
        &format!("the number to compare with {host}"),
    )?;
    Ok(())
}

/// The person at the phone says the numbers match, and so does the one at
/// `host`, whose own number is the phone's; the two are then paired.
pub(super) fn agree_with<D: Driver>(journey: &mut D, host: &str) -> Result<(), String> {
    let shown = journey
        .wait_for(&["pair.number"])?
        .value("pair.number")
        .to_owned();
    journey.tap("pair.match")?;
    let asked = journey.request(
        Control::AnswerAsk {
            host: host.to_owned(),
            pair: true,
        },
        None,
    )?;
    if asked["number"] != json!(shown) {
        return Err(format!(
            "{host} showed another number than {shown}: {asked}"
        ));
    }
    journey.wait_for(&["pair.done"])?;
    journey.tap("pair.done")?;
    journey.tab(Tab::Devices)?;
    let row = format!("hosts.row.{}", journey.host_id(host));
    journey.wait(
        |drawn| drawn.has(&row) && !drawn.has("pair"),
        &format!("{host} paired"),
    )?;
    Ok(())
}

/// Pairs with `host` by asking it.
pub(super) fn pair_by_asking<D: Driver>(journey: &mut D, host: &str) -> Result<(), String> {
    compare_with(journey, host)?;
    agree_with(journey, host)
}

pub(super) fn open_agent<D: Driver>(journey: &mut D, name: &str) -> Result<String, String> {
    let agent = journey.agent_id(name);
    journey.tab(Tab::Agents)?;
    journey.wait_for(&[&format!("home.row.{agent}")])?;
    journey.tap(&format!("home.row.{agent}"))?;
    journey.wait_for(&["chat.field"])?;
    Ok(agent)
}

pub(super) fn send<D: Driver>(journey: &mut D, text: &str) -> Result<(), String> {
    journey.type_text("chat.field", text)?;
    journey.wait(
        |drawn| drawn.enabled("chat.send"),
        "a message ready to send",
    )?;
    journey.tap("chat.send")
}

/// Waits for the fleet with the agent's row on it. An agent at work stands at
/// the list's end, which can be past the screen's.
pub(super) fn back_to_row<D: Driver>(
    journey: &mut D,
    agent: &str,
    left: impl Fn(&Drawn) -> bool,
) -> Result<(), String> {
    let row = format!("home.row.{agent}");
    let drawn = journey.wait(
        |drawn| left(drawn) && drawn.iter().any(|(name, _)| name.starts_with("home.row.")),
        "the fleet",
    )?;
    if !drawn.has(&row) {
        journey.app(json!({"kind": "scroll", "direction": "bottom"}))?;
        journey.wait_for(&[&row])?;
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
    back_to_row(journey, agent, |drawn| !drawn.has("chat.field"))?;
    journey.tap(&format!("home.row.{agent}"))?;
    journey.wait(
        |drawn| drawn.has("chat.field") && ready(drawn),
        "the chat again",
    )
}

/// Leaves the chat for the fleet and opens it again with an ask standing
/// where the composer was, so it is read with the keyboard down.
fn reopen_card<D: Driver>(
    journey: &mut D,
    agent: &str,
    ready: impl Fn(&Drawn) -> bool,
) -> Result<Drawn, String> {
    journey.back()?;
    back_to_row(journey, agent, |drawn| !drawn.has("chat"))?;
    journey.tap(&format!("home.row.{agent}"))?;
    journey.wait(|drawn| drawn.has("ask") && ready(drawn), "the chat again")
}

/// Back from a chat to the fleet, once the page has finished leaving.
fn back_to_fleet<D: Driver>(journey: &mut D) -> Result<(), String> {
    journey.back()?;
    journey.wait(|drawn| !drawn.has("chat.field"), "the fleet")?;
    journey.app(json!({"kind": "settle"}))?;
    Ok(())
}

/// Back from a chat to the fleet.
fn leave_chat<D: Driver>(journey: &mut D) -> Result<(), String> {
    journey.back()?;
    journey.wait(|drawn| !drawn.has("chat.field"), "the fleet")?;
    Ok(())
}

/// Send back… opens the note the plan goes back with; the send-back under
/// it is offered only once something is written.
fn send_back<D: Driver>(journey: &mut D, card: &Drawn, note: &str) -> Result<(), String> {
    journey.tap(&choice(card, "Send back…")?)?;
    journey.wait_for(&["ask.note"])?;
    journey.type_text("ask.note", note)?;
    let drawn = journey.wait(
        |drawn| {
            drawn.iter().any(|(name, element)| {
                name.starts_with("ask.choice.")
                    && element["label"] == "Send back"
                    && enabled_or_unsaid(element)
            })
        },
        "a note ready to send back",
    )?;
    journey.tap(&choice(&drawn, "Send back")?)
}

/// An element that does not say it is disabled.
fn enabled_or_unsaid(element: &Value) -> bool {
    element
        .get("enabled")
        .is_none_or(|enabled| *enabled != false && !enabled.is_null())
}

/// Plan picked as Codex's mode on the settings card the model chip opens;
/// the card closed once the agent reports it.
fn plan_mode<D: Driver>(journey: &mut D) -> Result<(), String> {
    journey.tap("chat.model")?;
    journey.wait_for(&["chat.settings.workmode.plan"])?;
    // Codex's card holds more than fits above the chat, and the mode is the
    // last thing on it; it is swiped once the card has finished rising.
    journey.app(json!({"kind": "settle"}))?;
    journey.app(json!({"kind": "scroll", "direction": "bottom", "identifier": "chat.settings.workmode.plan"}))?;
    journey.app(json!({"kind": "settle"}))?;
    journey.tap("chat.settings.workmode.plan")?;
    // A list of settings that closes once one is picked needs no closing.
    let drawn = journey.wait(
        |drawn| {
            drawn.value("chat.settings.workmode.plan") == "current"
                || !drawn.has("chat.settings") && drawn.label("chat.model").contains("Plan")
        },
        "plan mode current",
    )?;
    // A card that closes once a setting is picked can go between reading
    // the screen and the tap; only a card still open needs closing.
    if drawn.has("chat.settings")
        && let Err(error) = journey.tap("chat.settings.close")
        && journey.elements()?.has("chat.settings")
    {
        return Err(error);
    }
    journey.wait(
        |drawn| !drawn.has("chat.settings") && drawn.label("chat.model").contains("Plan"),
        "the settings card closed and the model chip naming the mode",
    )?;
    Ok(())
}

/// The activity bar slides while the turn runs; under reduced motion it
/// stands still, so the screen can be photographed. Its elapsed time is
/// masked.
pub(super) fn photograph_running<D: Driver>(journey: &mut D, label: &str) -> Result<(), String> {
    journey.reduce_motion(true)?;
    journey.screen(label, &["chat.activity", "chat.live"])?;
    journey.reduce_motion(false)?;
    Ok(())
}

// --- the shared stories --------------------------------------------------

fn reach_host<D: Driver>(journey: &mut D) -> Proved {
    let desk = journey.host_id("desk");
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
        journey.wait_for(&["home.localNetwork.look"])?;
        journey.screen("first-run", &[])?;
        journey.tap("home.localNetwork.look")?;
        proved.push("a first run explained the local network before browsing".to_owned());
    }
    proved.extend(journey.self_checks()?);

    // Unpaired: the phone's own browser finds the desk, and a phone paired
    // with nothing lists it on home, ready to pair.
    journey.found("desk")?;
    journey.wait_for(&[&format!("home.pair.{desk}")])?;
    journey.screen("found-not-paired", &[])?;

    // Pair asks the desk, and the phone shows the number to compare. Saying
    // yes here waits for the person at the desk, whose own yes pairs them.
    compare_with(journey, "desk")?;
    journey.screen("pair-compare", &[])?;
    agree_with(journey, "desk")?;
    let row = format!("hosts.row.{desk}");
    let drawn = journey.wait_for(&[&row])?;
    trusted_as(&drawn, &desk, "desk")?;
    let control = negative_control(trusted_as(&drawn, &desk, "laptop"))?;
    journey.screen("paired", &[])?;

    // The desk's agent is in the fleet; the phone opens it, writes, and the
    // desk holds the prompt once and answers.
    journey.tab(Tab::Agents)?;
    let agent = journey.agent_id("desk-work");
    let agent_row = format!("home.row.{agent}");
    journey.wait_for(&[&agent_row])?;
    journey.tap(&agent_row)?;
    journey.wait_for(&["chat.field"])?;
    send(journey, prompt)?;
    let heard = journey.wait_chat(
        "desk",
        "desk-work",
        |chat| phase(chat) == "IDLE" && prompts(chat, prompt).len() == 1,
        "desk-heard",
    )?;
    reflected_once(&heard, prompt)?;
    journey.wait(
        |drawn| labelled(drawn, reply),
        "the desk's reply on the phone",
    )?;

    // Leaving the chat comes back to the fleet; opened again, the chat holds
    // the prompt and the reply.
    journey.back()?;
    journey.wait(
        |drawn| drawn.has(&agent_row) && !drawn.has("chat.field"),
        "the fleet",
    )?;
    journey.tap(&agent_row)?;
    journey.wait(
        |drawn| drawn.has("chat.row.turn-line") && labelled(drawn, reply),
        "the chat opened again",
    )?;
    journey.screen("usable-chat", &["chat.row.turn-line"])?;
    journey.bars("idle-bars")?;
    journey.back()?;
    journey.wait(
        |drawn| drawn.has(&agent_row) && !drawn.has("chat.field"),
        "the fleet",
    )?;
    proved.extend([
        "the phone's own browser found the desk in the net's scope and listed it as ready to pair".to_owned(),
        "the phone and the desk showed one number, and both people said yes before either trusted the other".to_owned(),
        control,
        format!("the phone lists desk {desk} as its host after Pair"),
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
    let agent_id = open_agent(journey, agent)?;
    send(journey, PROMPT)?;
    let card = journey.wait(
        |drawn| drawn.has("ask") && labelled(drawn, "deploy --check") && labelled(drawn, "Allow"),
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
    journey.screen("permission", &[])?;
    journey.tap(&choice(&card, "Allow")?)?;
    journey.wait(
        |drawn| !drawn.has("ask") && labelled(drawn, REPLY),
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
    leave_chat(journey)?;
    journey.tap(&format!("home.row.{agent_id}"))?;
    journey.wait(
        |drawn| drawn.has("chat.row.turn-line") && labelled(drawn, REPLY),
        "the chat opened again",
    )?;
    journey.screen("settled", &["chat.row.turn-line"])?;
    Ok(proved)
}

fn decide_plan<D: Driver>(journey: &mut D) -> Proved {
    let agent = "planner";
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    let agent_id = open_agent(journey, agent)?;
    send(journey, PLAN_PROMPT)?;
    let card = no_plan_file(journey.wait(
        |drawn| plan_card(drawn) && labelled(drawn, "Delete the old journal."),
        "the plan and its decision",
    )?)?;
    journey.screen("plan", &[])?;
    send_back(journey, &card, PLAN_NOTE)?;
    no_plan_file(journey.wait(
        |drawn| {
            plan_card(drawn)
                && labelled(drawn, "Plan sent back")
                && labelled(drawn, PLAN_NOTE)
                && labelled(drawn, "Keep the old journal for a week.")
        },
        "the revised plan",
    )?)?;
    journey.screen("revised", &[])?;
    journey.tap("ask.approve")?;
    journey.wait(
        |drawn| !drawn.has("ask") && labelled(drawn, PLAN_DONE),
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
    no_plan_file(reopen(journey, &agent_id, |drawn| {
        labelled(drawn, PLAN_DONE) && drawn.has("chat.row.turn-line")
    })?)?;
    journey.screen("approved", &["chat.row.turn-line"])?;
    Ok(proved)
}

fn decide_plan_codex<D: Driver>(journey: &mut D) -> Proved {
    let agent = "planner-codex";
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    let agent_id = open_agent(journey, agent)?;
    plan_mode(journey)?;
    send(journey, PLAN_PROMPT)?;
    // The plan is in the chat while the turn still runs, with no decision;
    // opened again, it is read with the keyboard down.
    let streaming = |drawn: &Drawn| {
        labelled(drawn, "Delete the old journal.") && !drawn.has("ask") && at_work(drawn)
    };
    journey.wait(streaming, "the plan streaming")?;
    reopen(journey, &agent_id, streaming)?;
    photograph_running(journey, "plan-streaming")?;
    journey.request(open_gate("plan-streamed"), None)?;
    journey.wait(
        |drawn| plan_card(drawn) && labelled(drawn, "Delete the old journal."),
        "the plan's decision",
    )?;
    journey.wait_chat(
        "desk",
        agent,
        |chat| phase(chat) == "NEEDS_YOU",
        "plan-needs-you",
    )?;
    journey.screen("plan-ready", &[])?;
    journey.tap("ask.approve")?;
    journey.wait(
        |drawn| !drawn.has("ask") && labelled(drawn, PLAN_DONE) && drawn.has("chat.row.turn-line"),
        "the implemented plan's work",
    )?;
    // A second plan, sent back with a note: Codex plans again on it.
    plan_mode(journey)?;
    send(journey, ROTATE_PROMPT)?;
    let card = journey.wait(
        |drawn| plan_card(drawn) && labelled(drawn, "Delete logs older than a week."),
        "the second plan",
    )?;
    send_back(journey, &card, ROTATE_NOTE)?;
    journey.wait(
        |drawn| plan_card(drawn) && labelled(drawn, "Delete logs older than a month."),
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
    journey.back()?;
    back_to_row(journey, &agent_id, |drawn| !drawn.has("chat"))?;
    let row = format!("home.row.{agent_id}");
    journey.tap(&row)?;
    journey.wait(
        |drawn| plan_card(drawn) && labelled(drawn, "Delete logs older than a month."),
        "the chat again",
    )?;
    journey.screen("sent-back", &[])?;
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
    let asker = open_agent(journey, "asker")?;
    send(journey, "Add a settings screen.")?;
    let first = |drawn: &Drawn| asking(drawn, "How should the settings screen be laid out?");
    journey.wait(first, "the first question")?;
    reopen_card(journey, &asker, first)?;
    journey.screen("first-question", &[])?;
    // Picked, an option shows its preview above the options.
    journey.tap("ask.option.1")?;
    journey.wait(
        |drawn| drawn.value("ask.option.1") == "selected" && labelled(drawn, "Palette  terminal"),
        "Stacked's preview",
    )?;
    journey.screen("stacked-preview", &[])?;
    journey.tap("ask.next")?;
    // The second is answered in the person's own words.
    journey.wait(
        |drawn| asking(drawn, "Where should the screen open from?"),
        "the second question",
    )?;
    journey.tap("ask.option.other")?;
    journey.wait_for(&["ask.other"])?;
    journey.type_text("ask.other", OTHER)?;
    journey.wait(|drawn| drawn.enabled("ask.next"), "an answer typed")?;
    journey.tap("ask.next")?;
    // The third is skipped.
    journey.wait(
        |drawn| asking(drawn, SKIPPED) && drawn.has("ask.skip"),
        "the third question",
    )?;
    journey.tap("ask.skip")?;
    let review = journey.wait(
        |drawn| {
            drawn.has("ask.send")
                && labelled(drawn, "Stacked")
                && labelled(drawn, &format!("“{OTHER}”"))
                && labelled(drawn, "Skipped")
        },
        "the answers for review",
    )?;
    if review.value("ask.review.2") != "skipped" {
        return Err(format!(
            "the review does not hold the third question skipped: {:?}",
            review.get("ask.review.2")
        ));
    }
    reopen_card(journey, &asker, |drawn| drawn.has("ask.send"))?;
    journey.screen("review", &[])?;
    journey.tap("ask.send")?;
    let done = "Thanks, I'll build it that way.";
    journey.wait(
        |drawn| !drawn.has("ask") && labelled(drawn, done),
        "the reply",
    )?;
    journey.wait_chat("desk", "asker", |chat| phase(chat) == "IDLE", "answered")?;
    reopen(journey, &asker, |drawn| {
        labelled(drawn, done) && drawn.has("chat.row.turn-line")
    })?;
    journey.screen("answered", &["chat.row.turn-line"])?;

    // A second ask, replied to instead in the person's own words.
    send(journey, PALETTE)?;
    journey.wait(
        |drawn| asking(drawn, "Which palette should it open in?") && drawn.has("ask.reply"),
        "the second ask",
    )?;
    journey.tap("ask.reply")?;
    journey.wait_for(&["ask.reply.text"])?;
    journey.type_text("ask.reply.text", QUESTION_REPLY)?;
    let written = |drawn: &Drawn| drawn.enabled("ask.reply.send");
    journey.wait(written, "a reply written")?;
    reopen_card(journey, &asker, written)?;
    journey.screen("reply-instead", &[])?;
    journey.tap("ask.reply.send")?;
    let later = "I'll leave the palette for later.";
    journey.wait(
        |drawn| !drawn.has("ask") && labelled(drawn, later),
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
    reopen(journey, &asker, |drawn| {
        labelled(drawn, later) && drawn.has("chat.row.turn-line:2")
    })?;
    journey.tap("chat.row.turn-line:2")?;
    journey.wait(
        |drawn| labelled(drawn, QUESTION_REPLY),
        "the replied turn opened",
    )?;
    journey.screen("replied", &["chat.row.turn-line"])?;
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

fn tool_server_asks<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    // A tool server's form, its fields in the order the server wrote.
    let filer = open_agent(journey, "filer")?;
    send(journey, "File the reconnect flake.")?;
    journey.wait_for(&["ask.field.title", "ask.field.team", "ask.field.estimate"])?;
    reopen_card(journey, &filer, |drawn| drawn.has("ask.field.title"))?;
    journey.screen("form", &[])?;
    journey.type_text("ask.field.title", FORM_TITLE)?;
    // A choice with no default starts unchosen: the person opens it and picks.
    journey.tap("ask.field.team")?;
    journey.choose("FOX")?;
    journey.wait(
        |drawn| drawn.value("ask.field.team") == "FOX",
        "the team picked",
    )?;
    journey.type_text("ask.field.estimate", "3")?;
    let filled = |drawn: &Drawn| {
        drawn.enabled("ask.submit")
            && [("title", FORM_TITLE), ("team", "FOX"), ("estimate", "3")]
                .iter()
                .all(|(name, value)| drawn.value(&format!("ask.field.{name}")) == *value)
    };
    journey.wait(filled, "the form filled and ready to submit")?;
    // Leaving the chat mid-form and coming back finds what was typed.
    reopen_card(journey, &filer, filled)?;
    journey.screen("form-kept", &[])?;
    // What goes is what the form shows.
    journey.tap("ask.submit")?;
    let filed = "Filed it in Linear.";
    journey.wait(
        |drawn| !drawn.has("ask") && labelled(drawn, filed),
        "the filed reply",
    )?;
    journey.wait_chat("desk", "filer", |chat| phase(chat) == "IDLE", "filed")?;
    reopen(journey, &filer, |drawn| {
        labelled(drawn, filed) && drawn.has("chat.row.turn-line")
    })?;
    journey.screen("form-sent", &["chat.row.turn-line"])?;
    let decisions = control_responses(&journey.provider_input("filer", "form-answer")?)?;
    form_sent(&decisions, &form())?;
    let mut wrong = form();
    wrong["team"] = json!("CORE");
    let control = negative_control(form_sent(&decisions, &wrong))?;

    // A link: Codex asks to let the server's tool run, then the server
    // sends a link, worded from its own message.
    leave_chat(journey)?;
    let linker = open_agent(journey, "linker")?;
    send(journey, "Check the relay's error rate.")?;
    let card = journey.wait(
        |drawn| drawn.has("ask") && labelled(drawn, "grafana"),
        "the tool's ask",
    )?;
    journey.tap(&choice(&card, "Allow")?)?;
    journey.wait(
        |drawn| drawn.has("ask.open") && labelled(drawn, "https://grafana.example.com/login"),
        "the link",
    )?;
    reopen_card(journey, &linker, |drawn| drawn.has("ask.open"))?;
    journey.screen("link", &[])?;
    let drawn = journey.elements()?;
    journey.tap(&choice(&drawn, "I’m done")?)?;
    let reply = "I'll read the dashboards another way.";
    journey.wait(
        |drawn| !drawn.has("ask") && labelled(drawn, reply),
        "the reply",
    )?;
    journey.wait_chat("desk", "linker", |chat| phase(chat) == "IDLE", "linked")?;
    let results = codex_results(&journey.provider_input("linker", "link-answers")?)?;
    link_done(&results)?;
    reopen(journey, &linker, |drawn| {
        labelled(drawn, reply) && drawn.has("chat.row.turn-line")
    })?;
    journey.screen("link-done", &["chat.row.turn-line"])?;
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

fn queue_and_steer<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    let worker = open_agent(journey, "worker")?;
    send(journey, RUN)?;
    journey.wait(
        |drawn| labelled(drawn, "scripts/soak --for 1h") && at_work(drawn),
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
    reopen(journey, &worker, both)?;
    photograph_running(journey, "queued")?;
    journey.bars("working-bars")?;
    // Withdrawn, the newest is a draft again, and cleared.
    journey.tap("chat.queued.1.withdraw")?;
    journey.wait(
        |drawn| {
            drawn.value("chat.field") == WITHDRAWN
                && queued(drawn) == [(STEER.to_owned(), "queued".to_owned())]
        },
        "the withdrawn prompt back in the composer",
    )?;
    journey.clear("chat.field")?;
    journey.wait(
        |drawn| drawn.value("chat.field").is_empty(),
        "the draft cleared",
    )?;
    // The other goes into the turn now.
    journey.tap("chat.queued.0.sendNow")?;
    let steered = |drawn: &Drawn| queued(drawn) == [(STEER.to_owned(), "steered".to_owned())];
    journey.wait(steered, "the prompt steered into the turn")?;
    reopen(journey, &worker, steered)?;
    photograph_running(journey, "steered")?;
    journey.request(open_gate("run-done"), None)?;
    journey.wait(
        |drawn| queued(drawn).is_empty() && labelled(drawn, "The run finished.") && !at_work(drawn),
        "the turn's end",
    )?;
    let settled = journey.wait_chat("desk", "worker", |chat| phase(chat) == "IDLE", "settled")?;
    reflected_once(&settled, RUN)?;
    reflected_once(&settled, STEER)?;
    never_sent(&settled, WITHDRAWN)?;
    let control = negative_control(never_sent(&settled, STEER))?;
    reopen(journey, &worker, |drawn| {
        labelled(drawn, "The run finished.") && drawn.has("chat.row.turn-line")
    })?;
    journey.screen("finished", &["chat.row.turn-line"])?;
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
    let backups = open_agent(journey, "backups")?;
    // The cabin goes out of reach: its daemon stops, its agent kept.
    journey.request(stop_daemon("cabin"), None)?;
    journey.wait(
        |drawn| out_of_reach(drawn, "cabin"),
        "the cabin out of reach",
    )?;
    // Send is off: the message stays in the composer, unsent, and is still
    // there after leaving the chat.
    journey.type_text("chat.field", BACKUP)?;
    journey.wait(
        |drawn| kept_unsent(drawn, BACKUP),
        "the message kept unsent",
    )?;
    reopen(journey, &backups, |drawn| {
        kept_unsent(drawn, BACKUP) && out_of_reach(drawn, "cabin")
    })?;
    journey.screen("away", &[])?;
    journey.bars("away-bars")?;

    // The cabin back: the message is still in the composer, and Send sends
    // it.
    journey.request(restart_daemon("cabin"), None)?;
    journey.wait(
        |drawn| drawn.value("chat.field") == BACKUP && drawn.enabled("chat.send"),
        "Send on again with the message kept",
    )?;
    journey.tap("chat.send")?;
    journey.wait(
        |drawn| labelled(drawn, BACKUP_DONE) && drawn.has("chat.row.turn-line"),
        "the reply",
    )?;
    let heard = journey.wait_chat(
        "cabin",
        "backups",
        |chat| phase(chat) == "IDLE" && prompts(chat, BACKUP).len() == 1,
        "sent",
    )?;
    reflected_once(&heard, BACKUP)?;
    let control = negative_control(never_sent(&heard, BACKUP))?;
    reopen(journey, &backups, |drawn| {
        labelled(drawn, BACKUP_DONE) && drawn.has("chat.row.turn-line")
    })?;
    journey.screen("sent", &["chat.row.turn-line"])?;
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
const SIGN_IN: &str = "Run claude and sign in with /login on desk.";
const RETRY: &str = "Signed in elsewhere? Send a message to try again.";

fn composer_limits<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    // Stopped at a usage limit, the composer says so and when it resets
    // where the next message is typed, and sending still works. A screen
    // does not record the composer's words, so they are checked here.
    let limit_named = |drawn: &Drawn| drawn.label("chat.field").starts_with(LIMIT);
    let limited = open_agent(journey, "limited")?;
    journey.wait(
        |drawn| limit_named(drawn) && drawn.has("chat.field"),
        "the limit named over the composer",
    )?;
    reopen(journey, &limited, limit_named)?;
    journey.screen("limit", &[])?;
    send(journey, "Try again.")?;
    journey.wait(
        |drawn| labelled(drawn, "Done after the limit.") && drawn.has("chat.row.turn-line"),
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
    let expired = open_agent(journey, "expired")?;
    send(journey, "Check the links.")?;
    let asked = |drawn: &Drawn| {
        drawn.label("chat.foot.sign-in") == "Claude needs you to sign in"
            && drawn.value("chat.foot.sign-in").contains(SIGN_IN)
            && drawn.value("chat.foot.sign-in").contains(RETRY)
            && drawn.has("chat.field")
    };
    journey.wait(asked, "the sign-in notice over the composer")?;
    let refused = journey.wait_chat("desk", "expired", |chat| phase(chat) == "IDLE", "refused")?;
    reflected_once(&refused, "Check the links.")?;
    journey.back()?;
    back_to_row(journey, &expired, |drawn| !drawn.has("chat"))?;
    let row = format!("home.row.{expired}");
    journey.tap(&row)?;
    journey.wait(asked, "the chat again")?;
    journey.screen("sign-in", &["chat.row.turn-line"])?;
    send(journey, "Try them again.")?;
    journey.wait(
        |drawn| labelled(drawn, "Links checked.") && !drawn.has("chat.foot.sign-in"),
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

fn manage_agent<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    let before = ids(&journey.wait_inventory("desk", |_| true, "inventory-before")?);

    // Created from the fleet: Claude on the desk, whose chat opens.
    journey.tab(Tab::Agents)?;
    journey.tap("home.newAgent")?;
    let drawn = journey.wait_for(&["new-agent"])?;
    if drawn.value("new-agent.host") != "desk" {
        journey.tap("new-agent.host")?;
        journey.choose("desk")?;
    }
    // New Agent starts on the kind most recently at work, which on this
    // desk may be Codex.
    if drawn.value("new-agent.provider") != "claude" {
        journey.tap("new-agent.provider")?;
        journey.choose("Claude")?;
    }
    journey.wait(
        |drawn| !drawn.value("new-agent.directory").is_empty(),
        "a directory chosen",
    )?;
    journey.tap("new-agent.start")?;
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
    journey.wait_for(&["chat.field"])?;
    send(journey, HELLO)?;
    journey.wait(
        |drawn| replies(drawn, READY) == 1 && drawn.has("chat.row.turn-line"),
        "the first reply",
    )?;
    reopen(journey, &id, |drawn| replies(drawn, READY) == 1)?;
    journey.screen("created", &["chat.row.turn-line"])?;

    // Renamed from the chat's menu: the desk lists the same agent under it.
    journey.tap("chat.more")?;
    journey.choose("Rename")?;
    journey.wait_for(&["chat.rename.field"])?;
    journey.clear("chat.rename.field")?;
    journey.type_text("chat.rename.field", "helper")?;
    journey.tap("chat.rename.confirm")?;
    let renamed = journey.wait_inventory(
        "desk",
        |agents| listed(agents, &id).is_some_and(|agent| agent["name"] == "helper"),
        "renamed",
    )?;
    lifecycle(&renamed, &id, "helper", LIVE)?;
    journey.wait(
        |drawn| drawn.value("chat.title") == "helper",
        "the new name on the phone",
    )?;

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
    let row = format!("home.row.{id}");
    open_settled(journey, &id)?;
    journey.tap(&row)?;
    journey.wait(
        |drawn| drawn.has("chat.field") && replies(drawn, READY) == 1,
        "the settled chat",
    )?;
    journey.screen("exited-and-resumable", &[])?;

    // Resumed by sending, as to any agent: the same identity, live again
    // and back among the fleet's agents.
    journey.type_text("chat.field", BACK)?;
    journey.wait(
        |drawn| drawn.enabled("chat.send"),
        "a message ready to resume with",
    )?;
    journey.tap("chat.send")?;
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
    // The fleet under the page lists it again, so the page is read by
    // its own words.
    journey.wait(
        |drawn| drawn.has("settled.empty") && !drawn.has("chat"),
        "the Settled page with nothing on it",
    )?;
    journey.back()?;
    journey.wait(|drawn| drawn.has(&row), "the fleet with it")?;
    journey.tap(&row)?;
    journey.wait(
        |drawn| replies(drawn, READY) == 2 && drawn.has("chat.row.turn-line"),
        "the chat again",
    )?;
    journey.screen("resumed", &["chat.row.turn-line"])?;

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
    open_settled(journey, &id)?;
    journey.tap(&row)?;
    journey.wait(
        |drawn| drawn.has("chat.more") && drawn.has("chat.field") && !at_work(drawn),
        "the settled chat again",
    )?;
    journey.tap("chat.more")?;
    journey.choose("Delete Agent")?;
    journey.wait_for(&["chat.delete.confirm"])?;
    journey.tap("chat.delete.confirm")?;
    journey.wait(
        // The chat's bar button outlives the chat while the bar fades it out.
        |drawn| {
            !drawn.has("chat")
                && !drawn.has("chat.more")
                && drawn.has("settled.empty")
                && !drawn.has(&row)
        },
        "the Settled page with nothing on it",
    )?;
    journey.wait_inventory("desk", |agents| listed(agents, &id).is_none(), "deleted")?;
    journey.screen("deleted", &[])?;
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
    journey.tap("chat.more")?;
    journey.choose("Settle")?;
    journey.wait(|drawn| !drawn.has("chat"), "the chat closed")?;
    Ok(())
}

/// The Settled page from the foot of the fleet, once it lists `agent`.
pub(super) fn open_settled<D: Driver>(journey: &mut D, agent: &str) -> Result<(), String> {
    journey.wait_for(&["home.settled"])?;
    journey.tap("home.settled")?;
    let row = format!("home.row.{agent}");
    journey.wait(
        |drawn| drawn.has("settled") && drawn.has(&row),
        "the Settled page",
    )?;
    Ok(())
}

/// The port of the server the terminal's story starts on the desk.
const TERMINAL_PORT: u16 = 41876;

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
    journey.tap("chat.more")?;
    journey.choose("Terminal")?;
    let shows = |drawn: &Drawn, text: &str| drawn.value("terminal.grid").contains(text);
    journey.wait(
        |drawn| shows(drawn, "work $"),
        "a prompt in the agent's folder",
    )?;

    // The shell's own grey suggestion, taken with the row's arrow.
    journey.type_text("terminal.grid", "git sta")?;
    journey.wait(
        |drawn| shows(drawn, "git status --short"),
        "the shell's suggestion",
    )?;
    journey.screen("terminal-suggestion", &[])?;
    journey.tap("terminal.key.right")?;
    journey.type_text("terminal.grid", "\n")?;
    journey.wait(|drawn| shows(drawn, " M deploy.sh"), "what git says")?;

    journey.type_text("terminal.grid", "sh ./check.sh\n")?;
    journey.wait(|drawn| shows(drawn, "case two FAILED"), "the failed check")?;
    journey.screen("terminal-failed", &[])?;

    // Behind another app for longer than iOS lets a link live.
    let before = journey.elements()?.value("terminal.grid").to_owned();
    journey.leave_and_return(Duration::from_secs(10))?;
    journey.wait(
        |drawn| !labelled(drawn, "Reconnecting…") && drawn.value("terminal.grid") == before,
        "the same screen, connected again",
    )?;

    // The failed command, into the composer, and then to the agent.
    journey.perform("terminal.grid", "Send “sh ./check.sh” to Chat")?;
    journey.wait(
        |drawn| drawn.has("chat.field") && labelled(drawn, "$ sh ./check.sh"),
        "the command in the composer",
    )?;
    journey.screen("terminal-in-composer", &[])?;
    journey.type_text("chat.field", "Why does this fail?")?;
    journey.wait(|drawn| drawn.enabled("chat.send"), "the message ready")?;
    journey.tap("chat.send")?;
    journey.wait(
        |drawn| labelled(drawn, "The check fails on its second case"),
        "the agent's answer",
    )?;
    // The agent reads its folder's changes as the turn ends.
    journey.wait_for(&["chat.changes"])?;
    journey.screen("terminal-card", &[])?;
    let received = journey.provider_input("builder", "what the agent read")?;
    if !received.iter().any(|line| line.contains("case two FAILED")) {
        return Err(format!("the agent was not sent the output: {received:?}"));
    }

    // Opened again, it is the same shell, and still takes what is typed.
    journey.tap("chat.more")?;
    journey.choose("Terminal")?;
    journey.wait(|drawn| shows(drawn, "case two FAILED"), "the same terminal")?;

    // A server started in it prints its address, which opens the preview.
    std::fs::write(
        work.join("index.html"),
        "<!doctype html><title>Served from the terminal</title><h1>Hello</h1>\n",
    )
    .map_err(|error| error.to_string())?;
    journey.type_text(
        "terminal.grid",
        &format!("python3 -m http.server {TERMINAL_PORT} --bind 127.0.0.1\n"),
    )?;
    journey.wait(
        |drawn| shows(drawn, "Serving HTTP on"),
        "the server's address",
    )?;
    journey.perform(
        "terminal.grid",
        &format!("Open “http://127.0.0.1:{TERMINAL_PORT}/”"),
    )?;
    journey.wait_for(&["browser", "browser.address"])?;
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
    journey.type_text("terminal.grid", " ")?;
    journey.wait_for(&["terminal.key.controlC"])?;
    journey.tap("terminal.key.controlC")?;
    journey.type_text("terminal.grid", "echo still $((40+2))\n")?;
    journey.wait(|drawn| shows(drawn, "still 42"), "the shell's answer")?;

    // The workspace's terminals, each with what it said last.
    journey.tap("terminal.switcher")?;
    journey.wait(
        |drawn| {
            drawn.iter().any(|(name, element)| {
                name != "terminal.grid"
                    && element["label"]
                        .as_str()
                        .is_some_and(|label| label.contains("still 42"))
            })
        },
        "the terminal in the list, with its last line",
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
        "the list of terminals showed the last line the shell's command printed".to_owned(),
    ])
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
    let reviewer = open_agent(journey, "reviewer")?;

    // Text, a long paste that becomes one chip, more text.
    journey.type_text("chat.field", "Please check")?;
    journey.paste("chat.field", &pasted())?;
    journey.wait(
        |drawn| labelled(drawn, "Pasted text"),
        "the paste as one chip",
    )?;
    // The field keeps the space it put between the words and the paste.
    journey.type_text("chat.field", "against")?;

    // A review of the desk's working tree, with a comment on one line.
    journey.wait_for(&["chat.changes"])?;
    journey.tap("chat.changes")?;
    let edit = |name: &str, element: &Value| {
        name.starts_with("review.line")
            && element["label"]
                .as_str()
                .is_some_and(|label| label.contains("rsync --delete"))
    };
    let drawn = journey.wait(
        |drawn| drawn.iter().any(|(name, element)| edit(name, element)),
        "the review's changed line",
    )?;
    let line = drawn
        .iter()
        .find(|(name, element)| edit(name, element))
        .map(|(name, _)| name.to_owned())
        .ok_or("no review line holds the edit")?;
    journey.perform(&line, "Select line")?;
    journey.wait(
        |drawn| drawn.enabled("review.commentOn"),
        "the line selected to comment on",
    )?;
    journey.screen("review-diff", &[])?;
    journey.tap("review.commentOn")?;
    journey.wait_for(&["review.note"])?;
    journey.type_text("review.note", COMMENT)?;
    journey.wait(
        |drawn| drawn.enabled("review.add"),
        "a comment ready to add",
    )?;
    journey.tap("review.add")?;
    journey.wait(
        |drawn| labelled(drawn, COMMENT) && drawn.has("review.done"),
        "the comment on the line",
    )?;
    journey.screen("review-comment", &[])?;
    journey.tap("review.done")?;
    journey.wait(
        |drawn| drawn.has("chat.field") && drawn.has("chat.review.chip"),
        "the chat again, the review's chip in the composer",
    )?;

    // The message was written over the review, which going back returns to,
    // and the chat is under that. Read there with the keyboard down: the
    // draft keeps its text and both chips.
    journey.back()?;
    journey.wait(|drawn| drawn.has("review.done"), "the review again")?;
    journey.back()?;
    journey.wait(
        |drawn| drawn.has("chat.field") && labelled(drawn, "Pasted text"),
        "the chat again",
    )?;
    journey.screen("composer-tokens", &[])?;
    journey.wait(
        |drawn| drawn.enabled("chat.send"),
        "the draft ready to send",
    )?;
    journey.tap("chat.send")?;
    journey.wait(
        |drawn| labelled(drawn, "I read the review."),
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
    reopen(journey, &reviewer, |drawn| {
        labelled(drawn, "I read the review.") && drawn.has("chat.row.turn-line")
    })?;
    journey.screen("reopened", &["chat.row.turn-line"])?;

    // The overview names the branch the agent's folder is on and counts the
    // files changed there. The count can arrive after the branch, so the
    // screen waits for both.
    journey.tap("chat.more")?;
    journey.choose("Overview")?;
    let drawn = journey.wait(
        |drawn| drawn.has("chat.overview.branch") && drawn.has("chat.overview.changes"),
        "the overview's branch and its changes",
    )?;
    on_branch(&drawn, "main")?;
    let branch_control = negative_control(on_branch(&drawn, "develop"))?;
    journey.screen("overview-branch", &[])?;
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
    drawn.label("chat.header") == "desk · away" && drawn.value("chat.header") == "detached"
}

/// The story reads the chat's own rows (`replies`) and head, never any
/// label on screen: the fleet under the chat still reports its elements,
/// and its row for the agent shows the agent's last words.
fn leave_and_recover<D: Driver>(journey: &mut D) -> Proved {
    // A real first run makes the phone's replica of the desk's agent.
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    let keeper = open_agent(journey, "keeper")?;
    journey.wait(
        |drawn| labelled(drawn, FIRST) && drawn.has("chat.row.turn-line"),
        "the first turn",
    )?;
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
    let row = format!("home.row.{keeper}");
    journey.wait_for(&[&row])?;
    journey.tap(&row)?;
    // The desk reads as connecting until the phone's dial to it fails, at
    // the daemon's ten-second limit: the chat is waited on until its own
    // field and header say it is out of reach.
    let drawn = journey.wait(
        |drawn| replies(drawn, FIRST) > 0 && out_of_reach(drawn, "desk"),
        "the cached chat, out of reach",
    )?;
    if labelled(&drawn, SECOND) {
        return Err("the cached chat shows a turn the phone never received".to_owned());
    }
    journey.type_text("chat.field", DRAFT)?;
    let drawn = journey.wait(
        |drawn| drawn.value("chat.field") == DRAFT,
        "the draft written",
    )?;
    if current(&drawn) {
        return Err("the chat reads current with the desk out of reach".to_owned());
    }
    let detached = reopen(journey, &keeper, |drawn| {
        drawn.value("chat.field") == DRAFT && out_of_reach(drawn, "desk")
    })?;
    if replies(&detached, FIRST) == 0 || labelled(&detached, SECOND) {
        return Err("the chat opened again is not the cached tail out of reach".to_owned());
    }
    journey.screen("cached-offline", &["chat.row.turn-line"])?;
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
    if replies(&drawn, SECOND) != 1 || drawn.value("chat.field") != DRAFT {
        return Err(format!(
            "the missed turn did not append once with the draft kept: {} rows of it, the field holding {:?}",
            replies(&drawn, SECOND),
            drawn.value("chat.field")
        ));
    }
    journey.tap("chat.send")?;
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
    reopen(journey, &keeper, |drawn| replies(drawn, THIRD) > 0)?;
    journey.screen("reconciled", &["chat.row.turn-line"])?;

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
        if current(&drawn) && drawn.enabled("chat.field") {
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
    reopen(journey, &keeper, |drawn| {
        replies(drawn, THIRD) > 0 && current(drawn)
    })?;
    journey.screen("after-reset", &["chat.row.turn-line"])?;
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
    journey.tap("home.accounts")?;
    journey.choose(account)?;
    journey.wait(
        |drawn| drawn.value("home.accounts") == account,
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
    let desk = journey.host_id("desk");
    let guarded = journey.agent_id("guarded");
    let row = format!("home.row.{guarded}");
    journey.launch(Launch::plain())?;

    // Signed in to the desk's account, the phone pairs with the desk by the
    // link it printed; there is no local network between them, only the
    // relay.
    connect(journey, "ada")?;
    pair_through_the_relay(journey, "desk")?;
    journey.tab(Tab::Agents)?;
    journey.wait_for(&[&row])?;

    // A second account is a profile of its own, on its own empty fleet.
    journey.app(
        json!({"kind": "addAccount", "user": "bob", "token": net_harness::Relay::login("bob")}),
    )?;
    journey.wait(
        |drawn| !drawn.has(&row) && drawn.has("home"),
        "bob's empty fleet",
    )?;
    journey.tab(Tab::Devices)?;
    let drawn = journey.wait(|drawn| drawn.has("hosts"), "bob's hosts")?;
    if drawn.has(&format!("hosts.row.{desk}")) {
        return Err("bob's profile knows the desk".to_owned());
    }
    journey.screen("other-account", &[])?;
    switch_to(journey, "ada")?;
    journey.wait_for(&[&row])?;

    // Through the relay the desk's agent answers.
    journey.tap(&row)?;
    journey.wait_for(&["chat.field"])?;
    send(journey, asked)?;
    journey.wait(
        |drawn| labelled(drawn, "Only this account reaches me."),
        "the first reply",
    )?;
    let reached = journey.wait_chat("desk", "guarded", |chat| phase(chat) == "IDLE", "reached")?;
    reflected_once(&reached, asked)?;
    leave_chat(journey)?;

    // Signed out, the phone has no way to the desk: the chat says so and a
    // message written now never reaches it.
    journey.settings()?;
    journey.wait_for(&["you.signOut"])?;
    journey.tap("you.signOut")?;
    journey.wait(
        |drawn| {
            drawn
                .label("account.ada@example.com")
                .contains("Signed out")
        },
        "signed out",
    )?;
    journey.close_settings()?;
    journey.tab(Tab::Devices)?;
    journey.wait(
        |drawn| labelled(drawn, "sign in to reach it"),
        "the hosts tab naming the sign-out",
    )?;
    journey.screen("blocked-hosts", &[])?;
    journey.tab(Tab::Agents)?;
    journey.tap(&row)?;
    journey.wait(
        |drawn| drawn.has("chat.field") && labelled(drawn, "phone is signed out"),
        "the chat naming the sign-out",
    )?;
    // Send is off: the message stays in the composer, unsent.
    journey.type_text("chat.field", unsent)?;
    journey.wait(
        |drawn| kept_unsent(drawn, unsent),
        "the message kept unsent",
    )?;
    std::thread::sleep(Duration::from_secs(2));
    // It stays across leaving the chat; read with the keyboard down.
    leave_chat(journey)?;
    journey.tap(&row)?;
    journey.wait(|drawn| kept_unsent(drawn, unsent), "the message still kept")?;
    journey.screen("blocked", &[])?;
    let blocked = journey.chat("desk", "guarded", "while-signed-out")?;
    never_received(&blocked, unsent)?;
    let control = negative_control(never_received(&blocked, asked))?;

    // Signed in again: the chat is current, the message still in the
    // composer, and Send sends it, once.
    connect(journey, "ada")?;
    journey.wait(
        |drawn| {
            !labelled(drawn, "phone is signed out")
                && drawn.value("chat.field") == unsent
                && drawn.enabled("chat.send")
        },
        "Send on again with the message kept",
    )?;
    journey.tap("chat.send")?;
    journey.wait(
        |drawn| labelled(drawn, "The relay carries us again."),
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
    leave_chat(journey)?;
    journey.tap(&row)?;
    journey.wait(
        |drawn| labelled(drawn, "The relay carries us again.") && drawn.has("chat.row.turn-line"),
        "the chat again",
    )?;
    journey.screen("recovered", &["chat.row.turn-line"])?;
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
    journey.wait_for(&["you.signIn"])?;
    journey.tap("you.signIn")?;
    signed_in_as_ada(journey, expect_pro)?;
    journey.close_settings()
}

fn signed_in_as_ada<D: Driver>(journey: &mut D, expect_pro: bool) -> Result<Drawn, String> {
    journey.wait(
        |drawn| {
            drawn.value("you") == "ada@example.com"
                && drawn.has("account.ada@example.com")
                && (!expect_pro
                    || ((!drawn.has("settings.account.subscription")
                        || drawn
                            .label("settings.account.subscription")
                            .contains("Subscribed"))
                        && (!drawn.has("you.subscription")
                            || drawn.value("you.subscription").contains("Subscribed"))))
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
) -> Result<String, String> {
    let agent_id = open_agent(journey, agent)?;
    send(journey, prompt)?;
    journey.wait(
        |drawn| labelled(drawn, reply) && drawn.has("chat.row.turn-line"),
        &format!("{reply:?} on the phone"),
    )?;
    let heard = journey.wait_chat(
        "desk",
        agent,
        |chat| phase(chat) == "IDLE" && prompts(chat, prompt).len() == 1,
        &format!("{agent}-heard"),
    )?;
    reflected_once(&heard, prompt)?;
    reopen(journey, &agent_id, |drawn| {
        labelled(drawn, reply) && drawn.has("chat.row.turn-line")
    })?;
    Ok(agent_id)
}

const REFUSED_SIGN_IN: &str = "amux.sh could not sign this account in";

fn account_sign_in<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    journey.settings()?;
    journey.wait_for(&["you.signIn"])?;
    journey.screen("signed-out", &[])?;

    // Closing the browser without finishing is somebody changing their
    // mind: the row is Sign In again and nothing asks about it.
    relay_cloud(journey, json!({"signIn": "cancelled"}))?;
    journey.tap("you.signIn")?;
    journey.wait(
        |drawn| drawn.enabled("you.signIn") && drawn.value("you.signIn").is_empty(),
        "Sign In offered again",
    )?;
    asked_once(journey, "signIn select")?;
    let drawn = journey.wait_for(&["you.signIn"])?;
    if labelled(&drawn, "Sign-in did not finish") {
        return Err("closing the browser was answered with an alert".to_owned());
    }

    // Refused, it says so in the account service's own words, and Try Again
    // asks again.
    relay_cloud(
        journey,
        json!({"signIn": "refused", "reason": REFUSED_SIGN_IN}),
    )?;
    journey.tap("you.signIn")?;
    journey.wait(
        |drawn| labelled(drawn, "Sign-in did not finish") && labelled(drawn, REFUSED_SIGN_IN),
        "the refusal in the account service's words",
    )?;
    journey.screen("refused", &[])?;

    // Slowed, so the press is seen answering while the browser is up.
    relay_cloud(journey, json!({"latencyMillis": 8000}))?;
    journey.choose("Try Again")?;
    journey.wait(
        |drawn| drawn.value("you.signIn") == "signing in" && !drawn.enabled("you.signIn"),
        "Sign In saying it is signing in",
    )?;
    journey.screen("signing-in", &[])?;
    relay_cloud(journey, json!({}))?;
    signed_in_as_ada(journey, true)?;
    journey.screen("signed-in", &[])?;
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
    let desk = journey.host_id("desk");
    let drawn = journey.wait_for(&[&format!("hosts.row.{desk}")])?;
    trusted_as(&drawn, &desk, "desk")?;
    journey.screen("hosts", &[])?;
    round_trip(journey, "desk-work", RELAYED, THROUGH_RELAY)?;
    journey.screen("reached", &["chat.row.turn-line"])?;
    leave_chat(journey)?;

    // Signed out and signing back in as ada, the browser comes back as
    // somebody else: the question names both, and Cancel keeps nobody and
    // lets that sign-in's session go.
    journey.settings()?;
    journey.wait_for(&["you.signOut"])?;
    journey.tap("you.signOut")?;
    journey.wait(
        |drawn| {
            drawn
                .label("account.ada@example.com")
                .contains("Signed out")
        },
        "ada signed out",
    )?;
    relay_cloud(journey, json!({"account": "grace"}))?;
    journey.tap("account.ada@example.com")?;
    journey.wait(
        |drawn| {
            labelled(drawn, "Signed in as another account")
                && labelled(
                    drawn,
                    "You signed in as grace@example.com, not ada@example.com.",
                )
        },
        "the question naming both accounts",
    )?;
    journey.screen("another-account", &[])?;
    // The dialog draws no Cancel: it is put away by a tap outside it, which
    // runs its cancelling action. That action is what is pressed here.
    journey.app(json!({"kind": "choose", "label": "Cancel"}))?;
    journey
        .record()
        .actions
        .push("put the dialog away with its cancelling action".to_owned());
    journey.wait(
        |drawn| {
            !labelled(drawn, "Signed in as another account")
                && drawn
                    .label("account.ada@example.com")
                    .contains("Signed out")
                && !drawn.has("account.grace@example.com")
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
    journey.screen("paired", &[])?;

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
        |drawn| drawn.value("sign-in-offer") == "offered" && labelled(drawn, question),
        "the desk's offer on the phone",
    )?;
    if !labelled(&drawn, "desk offers its account") {
        return Err("the offer did not name the desk that made it".to_owned());
    }
    journey.screen("offered", &[])?;

    journey.tap("sign-in-offer.accept")?;
    journey.wait(|drawn| !drawn.has("sign-in-offer"), "the offer put away")?;
    journey.settings()?;
    signed_in_as_ada(journey, true)?;
    journey.screen("signed-in", &[])?;
    journey.close_settings()?;

    journey.tab(Tab::Devices)?;
    let desk = journey.host_id("desk");
    let drawn = journey.wait_for(&[&format!("hosts.row.{desk}")])?;
    trusted_as(&drawn, &desk, "desk")?;
    Ok(vec![
        "signed out, the phone asked the desk to pair and both showed one number".to_owned(),
        format!("the desk offered the phone its account, and the phone asked {} in a sheet naming the desk", quoted(question)),
        "one tap on Sign In put the sheet away and Settings showed the phone signed in as ada, with nothing else pressed".to_owned(),
        "the phone still lists the desk under its own name".to_owned(),
    ])
}

fn purchase_restore(journey: &mut PhoneJourney) -> Proved {
    let desk = journey.host_id("desk");
    journey.launch(Launch::plain())?;
    let unpaid = relay_cloud(journey, json!({"entitlement": "none"}))?;
    sign_in_with(journey, false)?;

    // Nothing bought: the relay carries nothing to the desk, so the link it
    // printed, scanned with the camera, is answered with the offer of a
    // subscription rather than called a bad invitation.
    let (pairing, link) = journey.pairing_link("desk")?;
    open_link(journey, &link, Some(&unpaid))?;
    journey.wait_for(&["pair.subscribe"])?;
    journey.screen("needs-subscription", &[])?;

    // Bought at the App Store while amux.sh cannot be reached: the purchase
    // is kept and the paywall says it is not confirmed.
    journey.app(
        json!({"kind": "store", "store": {"purchase": "bought", "restore": "nothingToRestore"}}),
    )?;
    relay_cloud(
        journey,
        json!({"entitlement": "none", "recordPurchase": "network"}),
    )?;
    journey.tap("pair.subscribe")?;
    journey.wait(
        |drawn| drawn.has("paywall.restore") && drawn.enabled("paywall.buy"),
        "the paywall with a plan to buy",
    )?;
    journey.screen("paywall", &[])?;
    journey.tap("paywall.buy")?;
    journey.wait_for(&["paywall.unconfirmed"])?;
    journey.screen("unconfirmed", &[])?;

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
    journey.tap("paywall.restore")?;
    journey.wait_for(&["paywall.subscribed"])?;
    journey.screen("restored", &[])?;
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
    journey.wait(|drawn| !drawn.has("paywall"), "the paywall closed")?;

    // The relay link reads what the account buys again, and the same
    // invitation, still offered by the desk, pairs it through the relay.
    pair_by_link(journey, &link)?;
    pairing.wait(Duration::from_secs(30))?;
    journey.wait_for(&["pair.done"])?;
    journey.tap("pair.done")?;
    journey.wait(|drawn| !drawn.has("pair"), "the pairing sheet closed")?;
    journey.screen("paired", &[])?;
    journey.tab(Tab::Devices)?;
    let drawn = journey.wait_for(&[&format!("hosts.row.{desk}")])?;
    trusted_as(&drawn, &desk, "desk")?;
    round_trip(journey, "desk-work", RELAYED, THROUGH_RELAY)?;
    journey.screen("reached", &["chat.row.turn-line"])?;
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
        journey.wait(
            |drawn| labelled(drawn, CRASHED),
            "the question about the crash",
        )
    };
    let received = journey.output().join("received");

    stopped("first.json")?;
    journey.relaunch(Launch::plain())?;
    asked(journey)?;
    journey.screen("asked", &[])?;
    journey.choose("Don’t Send")?;
    journey.wait(|drawn| !labelled(drawn, CRASHED), "the question gone")?;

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
    journey.choose("Send")?;
    journey.wait(|drawn| !labelled(drawn, CRASHED), "the question gone")?;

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
    journey.wait_for(&[&format!("home.row.{agent}")])?;
    journey.request(
        Control::RefuseReports {
            reason: Some(REFUSED_UPLOAD.to_owned()),
        },
        None,
    )?;

    // The system photographs the app, and the app offers to report what was
    // on screen, over the frame it froze.
    journey.system_screenshot()?;
    journey.wait_for(&["report.prompt"])?;
    journey.screen("offer", &[])?;
    journey.tap("report.prompt")?;
    journey.wait_for(&["report.screen", "report.note"])?;
    journey.type_text("report.note", REPORT_NOTE)?;
    journey.wait(
        |drawn| drawn.value("report.note") == REPORT_NOTE,
        "the note written",
    )?;

    // amux.sh turns it down in its own words; nothing written is lost. Sent
    // once the keyboard has finished rising, so the page the refusal lands
    // on rests at one place.
    journey.app(json!({"kind": "settle"}))?;
    journey.tap("report.send")?;
    let refused = journey.wait_for(&["report.refusal"])?;
    if !refused.value("report.refusal").contains(REFUSED_UPLOAD) {
        return Err(format!(
            "the refusal says {:?}",
            refused.get("report.refusal")
        ));
    }
    if journey.elements()?.value("report.note") != REPORT_NOTE {
        return Err("the refusal lost the note".to_owned());
    }
    journey.screen("refused", &[])?;

    // Retry hands over the same report, and it is taken.
    journey.request(Control::RefuseReports { reason: None }, None)?;
    journey.tap("report.send")?;
    let sent = journey.wait_for(&["report.sent"])?;
    if sent.value("report.sent") != "report-1" {
        return Err(format!("the receipt reads {:?}", sent.get("report.sent")));
    }
    journey.screen("sent", &[])?;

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
    if journey.elements()?.has("report.cancel") {
        journey.tap("report.cancel")?;
    }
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
    let agent = open_agent(journey, "decision-claude")?;
    journey.screen("chat", &[])?;
    journey.bars("chat-bars")?;
    send(journey, PROMPT)?;
    let card = journey.wait(
        |drawn| drawn.has("ask") && labelled(drawn, "deploy --check") && labelled(drawn, "Allow"),
        "the permission card",
    )?;
    journey.screen("permission", &[])?;
    journey.tap(&choice(&card, "Allow")?)?;
    journey.wait(
        |drawn| !drawn.has("ask") && labelled(drawn, REPLY),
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
    reopen(journey, &agent, |drawn| {
        labelled(drawn, REPLY) && drawn.has("chat.row.turn-line")
    })?;
    // The command's row says how long it ran, which at this size is wide
    // enough to move more than the comparison allows; the desk's record of
    // the call is checked above.
    journey.screen("settled", &["chat.row.turn-line", "chat.row.command"])?;

    // Hosts and Settings at the same size: every control whole across the
    // screen, and the Appearance control's choices clear of one another.
    leave_chat(journey)?;
    journey.tab(Tab::Devices)?;
    let row = format!("hosts.row.{}", journey.host_id("desk"));
    let hosts = journey.wait_for(&[&row])?;
    across_the_screen(&hosts, "hosts.")?;
    journey.screen("hosts", &[])?;
    journey.settings()?;
    let choices = [
        "you.appearance.light",
        "you.appearance.dark",
        "you.appearance.system",
    ];
    let settings = journey.wait_for(&choices)?;
    across_the_screen(&settings, "you.")?;
    apart(&settings, &choices)?;
    let control = negative_control(apart(&settings, &["you.appearance", choices[0]]))?;
    journey.screen("you", &[])?;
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
    let frame = drawn.field(name, "frame");
    let (x, y) = (frame["x"].as_f64()?, frame["y"].as_f64()?);
    Some([
        x,
        y,
        x + frame["width"].as_f64()?,
        y + frame["height"].as_f64()?,
    ])
}

/// No element named under `prefix` reaches past either side of the screen,
/// as a control pushed off the edge by large text would. The screen is the
/// shell's width.
fn across_the_screen(drawn: &Drawn, prefix: &str) -> Result<(), String> {
    let width = rectangle(drawn, "shell").ok_or("the shell reports no frame")?[2];
    let cut: Vec<String> = drawn
        .names()
        .filter(|name| name.starts_with(prefix))
        .filter_map(|name| {
            let [left, _, right, _] = rectangle(drawn, name)?;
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

fn local_network(journey: &mut PhoneJourney) -> Proved {
    let desk = journey.host_id("desk");
    let offer = format!("hosts.pair.{desk}");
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
    let drawn = journey.wait_for(&["hosts.localNetwork.refused", "hosts.localNetwork.settings"])?;
    if drawn.has(&offer) {
        return Err("the phone offers the desk with the local network refused".to_owned());
    }
    journey.screen("refused", &[])?;

    // Turned on in Settings, which ends the app, and opened again: the desk
    // is found and offered.
    journey.relaunch(Launch::plain())?;
    journey
        .record()
        .actions
        .push("the local network granted in Settings and the app opened again".to_owned());
    journey.tab(Tab::Devices)?;
    journey.wait(
        |drawn| drawn.has(&offer) && !drawn.has("hosts.localNetwork.refused"),
        "the desk found",
    )?;
    journey.screen("granted", &[])?;

    // The link the desk printed, scanned with the camera, starts the app on
    // the desk's name, asking before anything is trusted.
    let (pairing, link) = journey.pairing_link("desk")?;
    open_link(journey, &link, None)?;
    // The relaunch the link starts the app with finds the desk again behind
    // the sheet; the screen is read once it has.
    let asked = journey.wait(
        |drawn| drawn.has("pair.match") && drawn.has(&format!("home.pair.{desk}")),
        "the link's question over the desk found",
    )?;
    if asked.value("pair.name") != "desk" {
        return Err(format!(
            "the link reached {:?}, not the desk",
            asked.get("pair.name")
        ));
    }
    if asked.has("pair.number") {
        return Err("the link, which proved the desk, still asked for a number".to_owned());
    }
    journey.screen("link-confirm", &[])?;
    journey.tap("pair.match")?;
    journey.wait_for(&["pair.done"])?;
    journey.tap("pair.done")?;
    journey.wait(|drawn| !drawn.has("pair"), "the pairing sheet closed")?;
    pairing.wait(Duration::from_secs(30))?;
    journey.tab(Tab::Devices)?;
    let drawn = journey.wait_for(&[&format!("hosts.row.{desk}")])?;
    trusted_as(&drawn, &desk, "desk")?;
    round_trip(
        journey,
        "desk-work",
        "Hello from the phone.",
        "The desk is reachable.",
    )?;
    journey.screen("reached", &["chat.row.turn-line"])?;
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
    let asker = journey.agent_id("asker");
    let bystander = journey.agent_id("bystander");
    let (asker_row, bystander_row) = (format!("home.row.{asker}"), format!("home.row.{bystander}"));
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    journey.tab(Tab::Agents)?;
    journey.wait_for(&[&asker_row, &bystander_row])?;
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
        |drawn| labelled(drawn, "desk is offline"),
        "the desk offline on the phone",
    )?;
    journey.tap(&asker_row)?;
    // The chat opens dialling the desk and reads it away once the dial
    // fails; it is photographed at rest, away.
    journey.wait(
        |drawn| drawn.has("ask") && labelled(drawn, "deploy --prod") && desk_away(drawn),
        "the asker's ask, fetched by the push, with the desk away",
    )?;
    journey.screen("warmed", &["chat.row.turn-line"])?;
    back_to_fleet(journey)?;
    journey.tap(&bystander_row)?;
    let drawn = journey.wait(
        |drawn| labelled(drawn, "Watching the logs.") && out_of_reach(drawn, "desk"),
        "the bystander's chat, with the desk away",
    )?;
    if labelled(&drawn, "The logs are quiet.") {
        return Err(
            "the bystander's chat was brought current by a push that named the asker".to_owned(),
        );
    }
    if !bystander_answered {
        return Err(
            "the bystander had not answered at the desk when the push went, so its chat lacking the answer proves nothing".to_owned(),
        );
    }
    journey.screen("not-warmed", &["chat.row.turn-line"])?;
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
    journey.tap(&bystander_row)?;
    journey.wait_within(
        |drawn| labelled(drawn, "The logs are quiet."),
        "the bystander current in the foreground",
        Duration::from_secs(90),
    )?;
    back_to_fleet(journey)?;
    journey.tap(&asker_row)?;
    let card = journey.wait(
        |drawn| drawn.has("ask") && labelled(drawn, "Allow"),
        "the ask again",
    )?;
    journey.tap(&choice(&card, "Allow")?)?;
    journey.wait(
        |drawn| labelled(drawn, "Deployed to production."),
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
    reopen(journey, &asker, |drawn| {
        labelled(drawn, "Deployed to production.")
            && drawn.has("chat.row.turn-line")
            && drawn.value("chat.header") == "live"
    })?;
    // The command row's duration is how long the ask waited on the phone.
    journey.screen("answered", &["chat.row.turn-line", "chat.row.command"])?;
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
/// The running turn's earlier-work row, by its own tag.
const EARLIER: &str = "chat.row.earlier-work";
const TOUR_READ: &str = "How does the journal rotate its files?";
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

/// A turn's line on screen saying how it ended, its words starting so.
fn line_says(drawn: &Drawn, words: &str) -> bool {
    drawn.iter().any(|(name, element)| {
        name.starts_with("chat.row.turn-line")
            && element["label"]
                .as_str()
                .is_some_and(|label| label.starts_with(words))
    })
}

/// The screen as it stands, light and then dark, each under its own label;
/// the app goes back to light after. Durations and the activity's clock are
/// masked, as every chat capture masks them.
fn shoot<D: Driver>(journey: &mut D, label: &str) -> Result<(), String> {
    let volatile = [
        "chat.row.turn-line",
        "chat.activity",
        "chat.live",
        "chat.row.command",
        // How long the job has run.
        "chat.overview.job.0.age.volatile",
    ];
    journey.reduce_motion(true)?;
    journey.screen(label, &volatile)?;
    journey.app(json!({"kind": "appearance", "appearance": "dark"}))?;
    journey.screen(&format!("{label}-dark"), &volatile)?;
    journey.app(json!({"kind": "appearance", "appearance": "light"}))?;
    journey.reduce_motion(false)
}

/// Every way a turn ends, folded as Codex folds it, played by a
/// Claude agent: the phone's half of the `fold-turns` story.
fn fold_turns<D: Driver>(journey: &mut D) -> Proved {
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;

    // A second agent nobody prompted opens on an empty chat.
    open_agent(journey, "quiet")?;
    journey.wait(
        |drawn| !drawn.names().any(|name| name.starts_with("chat.row.")),
        "an empty chat",
    )?;
    shoot(journey, "empty")?;
    back_to_fleet(journey)?;

    // A long turn, read from a chat opened while it runs: its prompt, one
    // row for the work the opening left out, and its newest work. Opened,
    // that work is read in under the row, which stays put. The fleet
    // streams every live agent while the app is open, so the prompt is sent
    // on the desk with the app closed: opened again, it reads the turn
    // mid-way rather than having watched it.
    let quiet = journey.agent_id("quiet");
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
    back_to_row(journey, &quiet, |_| true)?;
    let row = format!("home.row.{quiet}");
    journey.tap(&row)?;
    journey.wait(
        |drawn| {
            drawn.value(EARLIER) == "folded"
                && labelled(drawn, SURVEY)
                && labelled(drawn, SURVEY_NEWEST)
                && !labelled(drawn, SURVEY_FIRST)
        },
        "the long turn opened mid-way, its earlier work as one row",
    )?;
    shoot(journey, "live-mid-way")?;
    journey.tap(EARLIER)?;
    journey.wait(
        |drawn| drawn.value(EARLIER) == "open" && labelled(drawn, SURVEY_FIRST),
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
    back_to_fleet(journey)?;

    let tour = open_agent(journey, "tour")?;
    // A turn reading files between its messages folds to the prompt, its
    // line and its answer.
    send(journey, TOUR_READ)?;
    journey.wait(
        |drawn| labelled(drawn, TOUR_READ_DONE) && line_says(drawn, "Worked for"),
        "the first turn folded",
    )?;
    if labelled(
        &journey.wait(|_| true, "the chat")?,
        "Rotation lives in the writer",
    ) {
        return Err("a folded turn showed its intermediate message".to_owned());
    }

    // While the commands run, the run shows its newest step by its
    // description, and the fleet row names it so.
    send(journey, TOUR_CHECK)?;
    let running = |drawn: &Drawn| labelled(drawn, TOUR_LINT) && at_work(drawn);
    journey.wait(running, "the lint running")?;
    reopen(journey, &tour, running)?;
    shoot(journey, "live-run")?;
    journey.back()?;
    back_to_row(journey, &tour, |drawn| !drawn.has("chat.field"))?;
    let row = format!("home.row.{tour}");
    journey.wait(
        |drawn| drawn.label(&row).contains(TOUR_LINT),
        "the fleet row naming the command by its description",
    )?;
    shoot(journey, "fleet-row-command")?;
    journey.tap(&row)?;
    journey.wait_for(&["chat.field"])?;
    journey.request(open_gate("lint-done"), None)?;
    journey.wait(
        |drawn| labelled(drawn, TOUR_CHECK_DONE) && !at_work(drawn),
        "the checks' turn ended",
    )?;

    // A steer sent into the running turn draws as a plain bubble once the
    // turn folds.
    send(journey, TOUR_NOTES)?;
    journey.wait(
        |drawn| labelled(drawn, "List the changes since 0.10.2") && at_work(drawn),
        "the notes' log running",
    )?;
    send(journey, TOUR_STEER)?;
    journey.wait(
        |drawn| queued(drawn) == [(TOUR_STEER.to_owned(), "queued".to_owned())],
        "the steer queued",
    )?;
    journey.tap("chat.queued.0.sendNow")?;
    journey.wait(
        |drawn| queued(drawn) == [(TOUR_STEER.to_owned(), "steered".to_owned())],
        "the prompt steered into the turn",
    )?;
    journey.request(open_gate("notes-steer"), None)?;
    let steered = |drawn: &Drawn| {
        labelled(drawn, TOUR_NOTES_DONE) && labelled(drawn, TOUR_STEER) && !at_work(drawn)
    };
    journey.wait(steered, "the steered turn folded")?;
    reopen(journey, &tour, steered)?;
    shoot(journey, "steer")?;

    // Stopped by the person.
    send(journey, TOUR_SOAK)?;
    journey.wait(
        |drawn| labelled(drawn, "Soak the relay") && drawn.has("chat.stop"),
        "the soak under way",
    )?;
    journey.tap("chat.stop")?;
    let stopped = |drawn: &Drawn| line_says(drawn, "Stopped after") && !at_work(drawn);
    journey.wait(stopped, "the stopped turn's line")?;
    reopen(journey, &tour, stopped)?;
    shoot(journey, "stopped")?;

    // Failed, with the failure's words.
    send(journey, TOUR_RETRY)?;
    let failed =
        |drawn: &Drawn| line_says(drawn, "Failed after") && labelled(drawn, "Invalid API key");
    journey.wait(failed, "the failed turn's line and words")?;
    reopen(journey, &tour, failed)?;
    shoot(journey, "failed")?;

    // A background shell outlives its turn. The agent is at rest, so no
    // line says it works; the overview's tab says so in words, then keeps
    // only its handle, and the overview lists the job. Its notification
    // opens the next turn, and the tab goes with it.
    send(journey, TOUR_NIGHTLY)?;
    let running = |drawn: &Drawn| {
        labelled(drawn, TOUR_NIGHTLY_STARTED)
            && !at_work(drawn)
            && drawn.has("chat.tab")
            && !drawn.has("chat.tab.words")
    };
    journey.wait(running, "the shell running past its turn")?;
    reopen(journey, &tour, running)?;
    shoot(journey, "background-running")?;
    journey.tap("chat.tab")?;
    journey.wait_for(&["chat.overview.job.0"])?;
    shoot(journey, "background-job")?;
    journey.tap("chat.title")?;
    journey.wait(|drawn| !drawn.has("chat.overview"), "the overview closed")?;
    journey.request(open_gate("nightly-done"), None)?;
    let notified = |drawn: &Drawn| {
        labelled(drawn, TOUR_NIGHTLY_DONE) && !at_work(drawn) && !drawn.has("chat.tab")
    };
    journey.wait(notified, "the notification's turn folded")?;
    reopen(journey, &tour, notified)?;
    shoot(journey, "background-turn")?;

    // Claude exits under the last turn.
    send(journey, TOUR_FIXTURES)?;
    let exited =
        |drawn: &Drawn| line_says(drawn, "Ended after") && labelled(drawn, "Claude exited");
    journey.wait(exited, "the exited turn's line")?;
    reopen(journey, &tour, exited)?;
    shoot(journey, "folded")?;

    // Opened, the first turn shows its messages between its line and its
    // answer, its reads folded to a run's line; the run opens to its steps.
    journey.app(json!({"kind": "scroll", "direction": "top"}))?;
    journey.wait(
        |drawn| labelled(drawn, TOUR_READ),
        "the first turn at the top",
    )?;
    journey.tap("chat.row.turn-line:1")?;
    journey.wait(
        |drawn| labelled(drawn, "Rotation lives in the writer") && drawn.has("chat.row.run"),
        "the first turn opened",
    )?;
    shoot(journey, "turn-opened")?;
    journey.tap("chat.row.run")?;
    journey.wait(
        |drawn| labelled(drawn, "crates/journal/src/lib.rs") && labelled(drawn, "ROTATE_AT"),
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
        |drawn| labelled(drawn, "The site is running at"),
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
    journey.wait_for(&["browser", "browser.address"])?;
    let page = page_reading(journey, PAGE_READING, |page| {
        page["title"] == SITE_TITLE && page["from"] == "fetched through the tunnel"
    })?;
    if page["heading"] != SITE_GREEN {
        return Err(format!("the stylesheet did not reach the page: {page}"));
    }
    let drawn = journey.elements()?;
    let address = drawn.value("browser.address");
    if !address.contains("localhost:41873") {
        return Err(format!("the address bar shows {address:?}"));
    }
    let wrong = (page["title"] == "Served on the phone")
        .then_some(())
        .ok_or_else(|| format!("the title reads {}", page["title"]));
    let control = negative_control(wrong)?;
    journey.screen("site", &[])?;

    journey.back()?;
    journey.wait(
        |drawn| drawn.has("chat.field") && !drawn.has("browser"),
        "back in the chat",
    )?;
    tap_link(journey, "report.html")?;
    journey.wait_for(&["browser"])?;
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
        |drawn| labelled(drawn, "The app is running at"),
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
    journey.wait_for(&["browser", "browser.address"])?;
    let first = page_reading(journey, NOTES_READING, |page| {
        page["message"] == "Hello from the desk" && page["me"] == "Signed out"
    })?;

    // Signing in sets a cookie through the dev server's proxy, on the
    // preview's own name; a reload keeps it.
    page_script(journey, "(document.getElementById('login').click(), true)")?;
    page_reading(journey, NOTES_READING, |page| {
        page["me"] == "Signed in as ada"
    })?;
    journey.tap("browser.reload")?;
    let loaded = page_reading(journey, NOTES_READING, |page| {
        page["me"] == "Signed in as ada" && page["loadedAt"] != first["loadedAt"]
    })?;
    journey.screen("signed-in", &[])?;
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
    let said = journey.wait_for(&["browser.reloaded"])?;
    let reloaded = said.value("browser.reloaded");
    page_reading(journey, NOTES_READING, |page| {
        page["me"] == "Signed in as ada" && page["loadedAt"] != loaded["loadedAt"]
    })?;
    journey.screen("reloaded", &[])?;

    // A page calling its API by a literal address reaches the phone itself,
    // and the notice names the address.
    page_script(journey, "(location.href = '/direct.html', true)")?;
    let drawn = journey.wait(
        |drawn| drawn.has("browser.notice") && drawn.value("browser.notice").contains("41875"),
        "the notice for the literal address",
    )?;
    let notice = drawn.value("browser.notice");
    journey.screen("notice", &[])?;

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
    journey.wait(|drawn| labelled(drawn, text), &format!("{text} drawn"))?;
    journey.app(json!({"kind": "tapLink", "text": text}))?;
    journey
        .record()
        .actions
        .push(format!("tap the link {text}"));
    Ok(())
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
    use super::super::phone::tests::{DESK, element};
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
    fn a_paired_host_is_recognised_by_id_and_name_and_a_wrong_name_fails() {
        let drawn = Drawn::of(&[element(
            &format!("hosts.row.{DESK}"),
            [0.0; 4],
            Some("desk, connected, direct"),
        )]);
        assert!(trusted_as(&drawn, DESK, "desk").is_ok());
        assert!(trusted_as(&drawn, DESK, "laptop").is_err());
        assert!(trusted_as(&Drawn::default(), DESK, "desk").is_err());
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
        let drawn = Drawn::of(&[
            json!({"identifier": "chat.queued.1", "label": "b", "value": "queued"}),
            json!({"identifier": "chat.queued.0", "label": "a", "value": "steered"}),
            json!({"identifier": "chat.queued.0.withdraw", "label": "Withdraw"}),
        ]);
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
