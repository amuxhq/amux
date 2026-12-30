//! The terminal client's stories: each drives the client as a person
//! would, captures the frames its goldens review and proves what the hosts
//! recorded, one claim per line.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use net_harness::door::Control;
use serde_json::{Value, json};

use super::common::*;
use super::terminal::{
    TerminalJourney, agent_row, at_home, at_rest, chat_of, offered, timed, working,
};
use super::{
    Proved, holds, items, negative_control, never_sent, phase, poll, prompts, quoted,
    reflected_once, root,
};
use crate::ctl::phone::copy_dir;

type Tell = fn(&mut TerminalJourney) -> Proved;

const STORIES: &[(&str, Tell)] = &[
    ("conversation-decision-claude", |j| {
        conversation_decision(j, "decision-claude")
    }),
    ("conversation-decision-codex", |j| {
        conversation_decision(j, "decision-codex")
    }),
    ("leave-and-recover", leave_and_recover),
    ("manage-agent", manage_agent),
    ("reach-host", reach_host),
    ("attachment-or-review", attachment_or_review),
    ("keep-authority", keep_authority),
    ("decide-plan-claude", decide_plan),
    ("decide-plan-codex", decide_plan_codex),
    ("answer-questions", answer_questions),
    ("tool-server-asks", tool_server_asks),
    ("queue-and-steer", queue_and_steer),
    ("send-while-away", send_while_away),
    ("send-may-not-have-arrived", send_may_not_have_arrived),
    ("composer-limits", composer_limits),
    ("new-agent-worktree", new_agent_worktree),
    ("report-a-problem", report_a_problem),
    ("first-run", first_run),
    ("provider-subagents", provider_subagents),
    ("fold-turns", super::terminal_turns::fold_turns),
    (
        "acp-create-from-config",
        super::terminal_acp::create_from_config,
    ),
    ("acp-permission", super::terminal_acp::permission),
    ("acp-interrupt", super::terminal_acp::interrupt),
    (
        "acp-queue-and-withdraw",
        super::terminal_acp::queue_and_withdraw,
    ),
    ("acp-ends-for-good", super::terminal_acp::ends_for_good),
    ("acp-sign-in", super::terminal_acp::sign_in),
];

/// The bound one story runs under.
const STORY: Duration = Duration::from_secs(600);

/// Runs one story; its result lands in `target/journeys/<story>`.
pub(crate) fn run(name: &str) -> ExitCode {
    let Some((_, tell)) = STORIES.iter().find(|(id, _)| *id == name) else {
        let names: Vec<&str> = STORIES.iter().map(|(id, _)| *id).collect();
        eprintln!(
            "usage: testnet journey terminal {{all,{}}}",
            names.join(",")
        );
        return ExitCode::from(2);
    };
    let mut journey =
        match super::story(name, "terminal").and_then(|story| TerminalJourney::start(&story)) {
            Ok(journey) => journey,
            Err(error) => {
                eprintln!("FAIL {name}: {error}");
                return ExitCode::FAILURE;
            }
        };
    let told = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| tell(&mut journey)))
        .unwrap_or_else(|panic| Err(format!("panicked: {}", panic_message(&panic))));
    match &told {
        Ok(proved) => journey.finish(proved),
        Err(error) => journey.fail(error),
    }
    let closed = journey.close();
    match (told, closed) {
        (Ok(proved), Ok(())) => {
            println!("PASS {name}");
            for line in proved {
                println!("- {line}");
            }
            ExitCode::SUCCESS
        }
        (Err(error), _) | (Ok(_), Err(error)) => {
            eprintln!("FAIL {name}: {error}");
            ExitCode::FAILURE
        }
    }
}

fn panic_message(panic: &Box<dyn std::any::Any + Send>) -> String {
    panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|said| (*said).to_owned()))
        .unwrap_or_default()
}

fn parse_shard(spec: &str) -> Result<(usize, usize), String> {
    let (left, right) = spec
        .split_once('/')
        .ok_or_else(|| format!("invalid --shard {spec:?}; expected INDEX/TOTAL (e.g. 0/4)"))?;
    let index: usize = left
        .parse()
        .map_err(|_| format!("invalid --shard {spec:?}; expected INDEX/TOTAL"))?;
    let total: usize = right
        .parse()
        .map_err(|_| format!("invalid --shard {spec:?}; expected INDEX/TOTAL"))?;
    if total == 0 || index >= total {
        return Err(format!(
            "invalid --shard {spec:?}; expected 0 <= INDEX < TOTAL"
        ));
    }
    Ok((index, total))
}

/// Every terminal story in the manifest (or one deterministic shard when
/// `--shard INDEX/TOTAL` is given), each in a process of its own under its own
/// bound, a failure not stopping the rest. One line per story goes to the
/// screen as it ends and to `target/journeys/summary.txt` (or
/// `summary-<index>.txt` for a shard) in the manifest's order, each story's
/// whole output to `target/journeys/<story>.log`.
///
/// Half as many stories run at once as the machine has cores (capped at 2 per
/// shard so four concurrent shards saturate the 8 fixed scratch slots without
/// oversubscribing a worker): a story is a net of daemons, agents and a
/// terminal, and mostly waits on them.
pub(crate) fn run_all(shard: Option<&str>) -> ExitCode {
    let parsed_shard = match shard.map(parse_shard).transpose() {
        Ok(value) => value,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let include_quarantined = super::run_quarantined();
    let all_names: Vec<String> = match super::manifest() {
        Ok(stories) => stories
            .into_iter()
            .filter(|story| story.clients.iter().any(|client| client == "terminal"))
            .filter(|story| {
                if story.quarantine.is_some() && !include_quarantined {
                    println!("SKIP {} (quarantined)", story.id);
                    return false;
                }
                true
            })
            .map(|story| story.id)
            .collect(),
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let names: Vec<String> = match parsed_shard {
        Some((index, total)) => all_names
            .into_iter()
            .enumerate()
            .filter_map(|(i, name)| (i % total == index).then_some(name))
            .collect(),
        None => all_names,
    };
    let output = root().join("target/journeys");
    if let Err(error) = std::fs::create_dir_all(&output) {
        eprintln!("{}: {error}", output.display());
        return ExitCode::FAILURE;
    }
    let summary = match parsed_shard {
        Some((index, _)) => output.join(format!("summary-{index}.txt")),
        None => output.join("summary.txt"),
    };
    let max_slots = if parsed_shard.is_some() {
        2
    } else {
        super::terminal::SLOTS
    };
    let at_once = std::thread::available_parallelism()
        .map_or(1, |cores| cores.get() / 2)
        .clamp(1, max_slots);
    let next = AtomicUsize::new(0);
    let ended: Mutex<Vec<Option<(bool, String)>>> = Mutex::new(vec![None; names.len()]);
    let written = |ended: &[Option<(bool, String)>]| {
        let lines: Vec<&str> = ended
            .iter()
            .flatten()
            .map(|(_, line)| line.as_str())
            .collect();
        lines.join("\n") + "\n"
    };
    std::thread::scope(|scope| {
        for _ in 0..at_once {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(name) = names.get(at) else {
                        break;
                    };
                    let result = run_bounded(name, &output);
                    println!("{}", result.1);
                    let mut ended = ended.lock().unwrap();
                    ended[at] = Some(result);
                    let _ = std::fs::write(&summary, written(&ended));
                }
            });
        }
    });
    let ended = ended.into_inner().unwrap();
    let failed = ended.iter().flatten().filter(|(passed, _)| !passed).count();
    let total = format!(
        "{} of {} terminal stories passed",
        names.len() - failed,
        names.len()
    );
    println!("{total}");
    let _ = std::fs::write(&summary, written(&ended) + &total + "\n");
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// One story in a child process, its output kept; how it went in one line.
fn run_bounded(name: &str, output: &Path) -> (bool, String) {
    let log = output.join(format!("{name}.log"));
    let started = Instant::now();
    let spawned = File::create(&log).and_then(|file| {
        let errors = file.try_clone()?;
        Command::new(std::env::current_exe()?)
            .args(["journey", "terminal", name])
            .current_dir(root())
            .stdin(Stdio::null())
            .stdout(file)
            .stderr(errors)
            .spawn()
    });
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => return (false, format!("FAIL {name} (0s): {error}")),
    };
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() >= STORY => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(_) => break None,
        }
    };
    let seconds = started.elapsed().as_secs();
    if status.is_some_and(|status| status.success()) {
        return (true, format!("PASS {name} ({seconds}s)"));
    }
    let said = std::fs::read_to_string(&log).unwrap_or_default();
    // The story's last word on why, with every line under it: a golden
    // that differs says so on one line and gives the diff on the next.
    let prefix = format!("FAIL {name}: ");
    let lines: Vec<&str> = said.lines().collect();
    let reason = lines
        .iter()
        .rposition(|line| line.starts_with(&prefix))
        .map(|at| lines[at..].join("\n")[prefix.len()..].to_owned())
        .unwrap_or_else(|| match status.and_then(|status| status.code()) {
            None => format!("timed out after {}s", STORY.as_secs()),
            Some(code) => format!("exited {code}"),
        });
    (false, format!("FAIL {name} ({seconds}s): {reason}"))
}

// --- reading frames ------------------------------------------------------

/// `first`, then at least one space, then `then`, somewhere in `text`.
pub(crate) fn spaced(text: &str, first: &str, then: &str) -> bool {
    text.match_indices(first).any(|(at, _)| {
        let rest = &text[at + first.len()..];
        let after = rest.trim_start();
        after.len() < rest.len() && after.starts_with(then)
    })
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// A count of edits drawn as a step: `3 edits`, `1 edit`.
fn counts_edits(frame: &str) -> bool {
    frame.match_indices(" edit").any(|(at, _)| {
        let before = &frame[..at];
        let digits = before.len() - before.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let bounded_before = before[..before.len() - digits]
            .chars()
            .next_back()
            .is_none_or(|c| !word_char(c));
        let after = &frame[at + " edit".len()..];
        let after = after.strip_prefix('s').unwrap_or(after);
        digits > 0 && bounded_before && after.chars().next().is_none_or(|c| !word_char(c))
    })
}

fn answered_with(chat: &Value, words: &str) -> bool {
    phase(chat) == "IDLE" && holds(chat, words)
}

// --- the stories ---------------------------------------------------------

const DRAFT: &str = "Keep this draft through the outage.";

fn conversation_decision(journey: &mut TerminalJourney, agent: &str) -> Proved {
    let pane = journey.launch("terminal", "desk", &[])?;
    journey.open_chat(&pane, agent)?;
    journey.type_text(&pane, PROMPT)?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait_terms(&pane, &[PROMPT])?;
    journey.read_ask(&pane, &["Wants to run", "deploy --check", "1. Yes"])?;
    let sent = journey.wait_chat(
        "desk",
        agent,
        |chat| !prompts(chat, PROMPT).is_empty(),
        "prompt-reflected",
    )?;
    reflected_once(&sent, PROMPT)?;
    let control = negative_control(reflected_once(&sent, &format!("{PROMPT} (a wrong prompt)")))?;
    journey.frame(&pane, "permission")?;
    // The first choice is Yes, this once.
    journey.keys(&pane, &["1"])?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &[REPLY]) && !frame.contains("Wants to run"),
        "the settled turn",
    )?;
    let settled = journey.wait_chat(
        "desk",
        agent,
        |chat| answered_with(chat, REPLY),
        "turn-settled",
    )?;
    reflected_once(&settled, PROMPT)?;
    let mut proved = vec![
        format!("{} reflected once in the desk's chat", quoted(PROMPT)),
        control,
        "the permission ask offered its choices in the composer's box and Yes was taken".to_owned(),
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
    journey.frame(&pane, "settled")?;
    journey.quit_client(&pane)?;
    proved.push("the client exited 0".to_owned());
    Ok(proved)
}

fn leave_and_recover(journey: &mut TerminalJourney) -> Proved {
    let first = "The recovery state is safely stored.";
    let second = "A second turn arrived while you were away.";
    let third = "Back after the restart.";
    // A real first run on the laptop makes its replica of the desk's agent.
    let pane = journey.launch("first-run", "laptop", &[])?;
    journey.open_chat(&pane, "keeper")?;
    journey.wait_terms(&pane, &[first])?;
    journey.wait_chat(
        "laptop",
        "keeper",
        |chat| holds(chat, first),
        "replica-made",
    )?;
    journey.quit_client(&pane)?;

    // The desk goes out of reach; a fresh client opens from the laptop's
    // store, with the composer waiting and the draft kept.
    journey.request(sever("desk", "laptop"), None)?;
    let pane = journey.launch("terminal", "laptop", &[])?;
    journey.open_chat(&pane, "keeper")?;
    journey.wait_terms(&pane, &[first, "desk is offline"])?;
    journey.type_text(&pane, DRAFT)?;
    journey.wait_terms(&pane, &[DRAFT, "can’t send until its device is back"])?;
    journey.frame(&pane, "cached-offline")?;

    // Work goes on at the desk while the laptop is cut off; when the link
    // returns the delta appends once and the composer is live again.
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
        |chat| holds(chat, second),
        "desk-moved-on",
    )?;
    journey.request(restore("desk", "laptop"), None)?;
    journey.wait(
        &pane,
        |frame| frame.contains(second) && !frame.contains("is offline") && frame.contains(DRAFT),
        "the reconciled chat with the draft kept",
    )?;
    let desk = journey.chat("desk", "keeper", Some("desk-after-restore"))?;
    let laptop = journey.wait_chat(
        "laptop",
        "keeper",
        |chat| keys_of(chat) == keys_of(&desk),
        "laptop-matches-desk",
    )?;
    let arrived = items(&laptop)
        .iter()
        .filter(|item| {
            item["text"]
                .as_str()
                .is_some_and(|said| said.contains(second))
        })
        .count();
    if arrived != 1 {
        return Err(format!("the delta arrived other than once: {laptop}"));
    }
    journey.frame(&pane, "reconciled")?;

    // The laptop's own daemon restarts under the open chat: the client
    // reconnects by itself, keeps the chat and the draft, and sends. The
    // daemon stays down until the client says so, because the live screen
    // reads the same before the outage as after it and a send pressed while
    // the client is reconnecting is not taken.
    journey.request(
        Control::KillDaemon {
            host: "laptop".to_owned(),
        },
        None,
    )?;
    journey.wait_terms(
        &pane,
        &["reconnecting", DRAFT, "can’t send until amux is back"],
    )?;
    journey.request(
        Control::RestartDaemon {
            host: "laptop".to_owned(),
        },
        None,
    )?;
    journey.wait(
        &pane,
        |frame| {
            frame.contains(DRAFT) && !frame.contains("can’t send until") && frame.contains(second)
        },
        "the chat live again after the restart",
    )?;
    journey.keys(&pane, &["Enter"])?;
    // The turn ends a moment after its reply shows: the frame waits for
    // both, or it can catch the turn still working.
    journey.wait(
        &pane,
        |frame| at_rest(frame, &[third]),
        "the turn after the restart",
    )?;
    let after = journey.wait_chat(
        "desk",
        "keeper",
        |chat| holds(chat, third),
        "sent-after-restart",
    )?;
    reflected_once(&after, DRAFT)?;
    journey.frame(&pane, "after-restart")?;
    // The desk rewinds: the laptop's replica is Reset, and the rows stay on
    // screen until the rebuilt transcript swaps in.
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
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        let screen = journey.capture(&pane)?;
        if !screen.contains(first) || !screen.contains(third) {
            return Err(format!("rows left the screen during the Reset:\n{screen}"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let desk = journey.chat("desk", "keeper", Some("desk-after-rewind"))?;
    journey.wait_chat(
        "laptop",
        "keeper",
        |chat| keys_of(chat) == keys_of(&desk),
        "laptop-after-reset",
    )?;
    // A restored drive has no running processes: an idle agent stays live
    // (suspended) across the reboot, ready to resume on the next message.
    journey.wait(
        &pane,
        |frame| {
            !frame.contains("is offline")
                && frame.contains(third)
                && frame.contains("Message keeper")
        },
        "the chat after the Reset",
    )?;
    journey.frame(&pane, "after-reset")?;

    journey.quit_client(&pane)?;
    Ok(lines(&[
        "a fresh client painted the cached chat from the laptop's store with the desk away and the composer waiting",
        "the draft typed while detached was kept through the outage and the daemon restart",
        "the desk's second turn appended once when the link returned; the laptop holds exactly the desk's items",
        "after the laptop's daemon restarted the client reconnected on its own and the draft was sent and answered",
        "rows stayed on screen through the desk's rewind and Reset until the rebuilt transcript swapped in",
        "the client exited 0",
    ]))
}

fn manage_agent(journey: &mut TerminalJourney) -> Proved {
    let before = ids(&journey.inventory("desk", Some("inventory-before"))?);
    let pane = journey.launch("terminal", "desk", &[])?;
    journey.wait_terms(&pane, &["keeper", "n new"])?;
    // Started from home with its first prompt: a Claude agent, whose chat
    // opens on the first reply.
    journey.keys(&pane, &["n"])?;
    journey.wait_terms(&pane, &["What should the new agent work on?", "Claude"])?;
    journey.type_text(&pane, HELLO)?;
    journey.keys(&pane, &["Enter"])?;
    // The chat opens on the reply, and offers the agent's permissions once
    // it has fetched them.
    journey.wait(
        &pane,
        |frame| chat_of(frame).is_some() && at_rest(frame, &[HELLO, READY]) && offered(frame),
        "the first reply, with the agent's permissions",
    )?;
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
    let made = listed(&created, &id).cloned().unwrap_or_default();
    if made["lifecycle"] != LIVE {
        return Err(format!("the desk lists the new agent as {made}"));
    }
    // Created without a name, it has the word pair its host gave it.
    let name = text(&made["name"]);
    if name.is_empty() {
        return Err(format!("the desk gave the new agent no name: {made}"));
    }
    journey.assigned.push(name.clone());
    journey.frame(&pane, "created")?;

    // Renamed in place on home, where a nameless agent goes by its provider's
    // title: the host lists the same agent under the name.
    journey.home(&pane)?;
    journey.select_agent(&pane, "Fake session title")?;
    journey.keys(&pane, &["r", "C-u"])?;
    journey.type_text(&pane, "helper")?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| agent_row(frame, "helper").is_some(),
        "helper on home",
    )?;
    let renamed = journey.wait_inventory(
        "desk",
        |agents| listed(agents, &id).is_some_and(|agent| agent["name"] == "helper"),
        "renamed",
    )?;
    lifecycle(&renamed, &id, "helper", LIVE)?;

    // Settled: idle, so x settles it at once with nothing to confirm; exited
    // on the host with its history kept, folded away, and resumable.
    journey.select_agent(&pane, "helper")?;
    journey.keys(&pane, &["x"])?;
    journey.wait(
        &pane,
        |frame| frame.contains("▸ Settled 1 ") && agent_row(frame, "helper").is_none(),
        "helper settled",
    )?;
    journey.frame(&pane, "settled")?;
    let stopped = journey.wait_inventory(
        "desk",
        |agents| {
            listed(agents, &id)
                .is_some_and(|agent| agent["lifecycle"] == EXITED && agent["filing"] == SETTLED)
        },
        "settled",
    )?;
    lifecycle(&stopped, &id, "helper", EXITED)?;
    let control = negative_control(lifecycle(&stopped, &id, "helper", LIVE))?;
    let kept = journey.chat("desk", &id, Some("history-kept"))?;
    reflected_once(&kept, HELLO)?;
    if !holds(&kept, READY) {
        return Err(format!(
            "the settled agent's history lost its reply: {kept}"
        ));
    }
    journey.open_settled(&pane)?;
    journey.open_chat(&pane, "helper")?;
    journey.wait_terms(&pane, &[HELLO, READY, "enter resume"])?;
    journey.frame(&pane, "exited-and-resumable")?;

    // Resumed from the exited composer: the same identity, live again and
    // filed back among the fleet's agents.
    journey.type_text(&pane, BACK)?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| frame.matches(READY).count() == 2 && !working(frame),
        "the resumed reply",
    )?;
    let resumed = journey.wait_inventory(
        "desk",
        |agents| {
            listed(agents, &id)
                .is_some_and(|agent| agent["lifecycle"] == LIVE && agent["filing"] == ACTIVE)
        },
        "resumed",
    )?;
    lifecycle(&resumed, &id, "helper", LIVE)?;
    let resumed = journey.wait_chat(
        "desk",
        &id,
        |chat| prompts(chat, BACK).len() == 1,
        "resumed-chat",
    )?;
    reflected_once(&resumed, HELLO)?;
    reflected_once(&resumed, BACK)?;
    journey.frame(&pane, "resumed")?;

    // Deleted, explicitly: only a settled agent offers it, so settled
    // again first, then gone from home and from the host.
    journey.home(&pane)?;
    journey.select_agent(&pane, "helper")?;
    journey.keys(&pane, &["x"])?;
    journey.wait_inventory(
        "desk",
        |agents| {
            listed(agents, &id)
                .is_some_and(|agent| agent["lifecycle"] == EXITED && agent["filing"] == SETTLED)
        },
        "settled-again",
    )?;
    if journey
        .wait_terms(&pane, &["Settled "])?
        .contains("▸ Settled ")
    {
        journey.open_settled(&pane)?;
    }
    journey.select_agent(&pane, "helper")?;
    journey.keys(&pane, &["x"])?;
    journey.wait_terms(&pane, &["Delete helper and its history?"])?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| agent_row(frame, "helper").is_none(),
        "home without helper",
    )?;
    journey.wait_inventory("desk", |agents| listed(agents, &id).is_none(), "deleted")?;
    journey.frame(&pane, "deleted")?;
    journey.quit_client(&pane)?;
    let mut proved = lines(&[
        "n, a first prompt and enter started a Claude the desk lists, and its chat opened on the reply",
        "r renamed it in place; the desk lists the same id as helper",
        "x settled it at once, as it was idle: the desk lists it exited and settled, with its prompt and reply kept, and home folds it under Settled",
    ]);
    proved.push(control);
    proved.extend(lines(&[
        "a message from the settled agent's exited composer resumed the same id and filed it back among the fleet's agents, and each prompt is in the desk's chat once",
        "settled again, x on its settled row deleted it: gone from home and from the desk",
        "the client exited 0",
    ]));
    Ok(proved)
}

/// The laptop lists the desk, under the desk's own host id, as paired.
fn identified(frame: &str, host_id: &str) -> Result<(), String> {
    if frame.lines().any(|line| {
        let mut words = line.split_whitespace();
        words.next() == Some("desk") && words.last() == Some(host_id) && !line.contains("no:")
    }) {
        Ok(())
    } else {
        Err(format!("no paired desk {host_id} is listed:\n{frame}"))
    }
}

fn reach_host(journey: &mut TerminalJourney) -> Proved {
    let desk_id = journey.host_id("desk");
    let prompt = "Hello from the laptop.";
    // Unpaired: the laptop finds the desk and says how to pair with it.
    let pane = journey.launch("terminal", "laptop", &[])?;
    journey.wait(&pane, at_home, "home")?;
    journey.keys(&pane, &["h"])?;
    journey.wait_terms(&pane, &["Ready to pair", "desk", "nearby"])?;
    journey.frame(&pane, "found-not-paired")?;
    let hosts = journey.launch("devices", "laptop", &["devices"])?;
    let listing = journey.wait_terms(&hosts, &["AMUX_EXIT_0"])?;
    let found = ["desk", "nearby", "no:", "amux", "pair", "desk", &desk_id];
    if !listing
        .lines()
        .any(|line| line.split_whitespace().eq(found.iter().copied()))
    {
        return Err(format!(
            "devices does not list the desk by its id as found:\n{listing}"
        ));
    }

    // The laptop asks, both show one number, and each person says yes.
    let asking = journey.launch("pair", "laptop", &["pair", "desk"])?;
    let compare = journey.wait_terms(&asking, &["Does desk show"])?;
    let number = between(&compare, "Does desk show ", "?")
        .map(str::to_owned)
        .ok_or_else(|| format!("no number on the laptop:\n{compare}"))?;
    let asked = journey.launch("asked", "desk", &["pair"])?;
    let question = format!("laptop wants to pair. Does it show {number}? [y/N]");
    journey.wait_terms(&asked, &[&question])?;
    journey.type_text(&asking, "y")?;
    journey.keys(&asking, &["Enter"])?;
    journey.wait_terms(&asking, &["Waiting for desk."])?;
    journey.type_text(&asked, "y")?;
    journey.keys(&asked, &["Enter"])?;
    journey.wait_terms(&asking, &["✓ Paired with desk", "AMUX_EXIT_0"])?;
    journey.wait_terms(&asked, &["✓ Paired with laptop", "AMUX_EXIT_0"])?;
    let hosts = journey.launch("paired-devices", "laptop", &["devices"])?;
    let paired = journey.wait_terms(&hosts, &["AMUX_EXIT_0"])?;
    identified(&paired, &desk_id)?;
    let control = negative_control(identified(&paired, "00000000-0000-0000-0000-000000000000"))?;
    let desk_hosts = journey.launch("desk-devices", "desk", &["devices"])?;
    let trusted = journey.wait_terms(&desk_hosts, &["AMUX_EXIT_0"])?;
    let laptop_id = journey.host_id("laptop");
    let lists_laptop = trusted.lines().any(|line| {
        let words: Vec<&str> = line.split_whitespace().collect();
        words.first() == Some(&"laptop") && words.ends_with(&["today", &laptop_id])
    });
    if !lists_laptop {
        return Err(format!(
            "the desk does not list the laptop as paired:\n{trusted}"
        ));
    }

    // The running client's overlay says so, and the desk's work is there.
    // The net's machines share one network, so the desk reads local; it is
    // marked new until the list has been looked at.
    journey.wait(
        &pane,
        |frame| !frame.contains("Ready to pair") && spaced(frame, "desk •", "local"),
        "the desk paired in the overlay",
    )?;
    journey.frame(&pane, "paired")?;
    journey.keys(&pane, &["Escape"])?;
    journey.open_chat(&pane, "desk-work")?;
    journey.type_text(&pane, prompt)?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["The desk is reachable."]),
        "the desk's reply",
    )?;
    let heard = journey.wait_chat(
        "desk",
        "desk-work",
        |chat| phase(chat) == "IDLE" && prompts(chat, prompt).len() == 1,
        "desk-heard",
    )?;
    reflected_once(&heard, prompt)?;
    journey.frame(&pane, "usable-chat")?;
    journey.quit_client(&pane)?;
    Ok(vec![
        "the unpaired laptop listed the desk as ready to pair, and `amux devices` named it by its id"
            .to_owned(),
        format!(
            "the laptop asked the desk, both showed {number}, and two yeses paired the laptop with desk {desk_id}"
        ),
        control,
        "the desk lists the laptop as paired".to_owned(),
        "the running client's overlay showed the desk online and local without a restart".to_owned(),
        format!(
            "the desk's agent opened from the laptop; the desk holds {} once and its reply",
            quoted(prompt)
        ),
        "the client left the chat and exited 0".to_owned(),
    ])
}

/// The one prompt carrying the paste and the review, as the desk holds it:
/// text, the paste, text and the review, in that order. Answers it, and the
/// snapshot the review names.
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
    // The paste stands in the words; the review, sent from the chip beside
    // the composer, follows them.
    if item["text"] != "Please check \u{fffc} against\u{fffc}"
        || kinds != [&json!("text"), &json!("text")]
        || !attachments[1]["review"].is_object()
    {
        return Err(format!(
            "the prompt's order is not text, paste, text, review: {item}"
        ));
    }
    if attachments[0]["text"] != pasted() || attachments[0]["review"].is_object() {
        return Err("the pasted text arrived changed".to_owned());
    }
    let snapshot = sent_review(&attachments[1], comment)?;
    Ok(((*item).clone(), snapshot))
}

fn attachment_or_review(journey: &mut TerminalJourney) -> Proved {
    // The reviewer's working tree on the desk: one commit and an edit.
    let work = journey.ready.root.join("desk/work");
    review_repository(&work)?;

    // On the laptop: text, a long paste as one token, text, and a review of
    // the desk's working tree with one comment on the changed line.
    let pane = journey.launch("terminal", "laptop", &[])?;
    journey.open_chat(&pane, "reviewer")?;
    journey.type_text(&pane, "Please check ")?;
    journey.paste(&pane, &pasted())?;
    journey.wait_terms(&pane, &["Please check [pasted-1 · 12 lines]"])?;
    // A chip takes no space after it by itself; the person types one.
    journey.type_text(&pane, " against ")?;
    journey.keys(&pane, &["C-a", "r"])?;
    journey.wait_terms(&pane, &["Since main", "0 of 1 read", "+2 −1"])?;
    let mut on_line = false;
    for _ in 0..12 {
        if spaced(&journey.capture(&pane)?, "▌", "3 + rsync --delete") {
            on_line = true;
            break;
        }
        journey.keys(&pane, &["j"])?;
    }
    if !on_line {
        return Err(format!(
            "no line to comment on:\n{}",
            journey.capture(&pane)?
        ));
    }
    journey.frame(&pane, "review-diff")?;
    journey.keys(&pane, &["c"])?;
    journey.type_text(&pane, COMMENT)?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait_terms(&pane, &["▎ Draft", &format!("▎ {COMMENT}")])?;
    journey.frame(&pane, "review-comment")?;
    journey.keys(&pane, &["w"])?;
    journey.wait_terms(
        &pane,
        &[
            "Please check [pasted-1 · 12 lines] against",
            "[review · 1 comment ✕]",
        ],
    )?;
    journey.frame(&pane, "composer-tokens")?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["I read the review."]),
        "the reviewer's reply",
    )?;

    // The desk received the tokens in order, the paste's exact text, and
    // the review as text naming its snapshot and the comment on its code.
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

    // Revisited: the chat opened again shows the paste's opening lines in
    // place and the review as its token.
    journey.home(&pane)?;
    journey.open_chat(&pane, "reviewer")?;
    journey.wait_terms(
        &pane,
        &[
            "Please check",
            "deploy log 0:",
            "against [review · 1 comment]",
            "I read the review.",
        ],
    )?;
    journey.frame(&pane, "reopened")?;
    journey.quit_client(&pane)?;
    Ok(vec![
        "the prompt reached the desk as text, the paste, text and the review, in that order".to_owned(),
        "the paste arrived as one token holding exactly the twelve lines pasted".to_owned(),
        format!(
            "the review reached the agent as text: deploy.sh line 3, the changed line as diff, then {}, and the snapshot its line numbers refer to",
            quoted(COMMENT)
        ),
        control,
        "the snapshot is a commit kept outside the repository; the command the review gives reads it and finds the tree unmoved, and it holds the edit"
            .to_owned(),
        "the desk's review holds the comment, sent in round 1 on that snapshot".to_owned(),
        "the chat opened again shows the paste in place, the review token and the reply".to_owned(),
        "the client exited 0".to_owned(),
    ])
}

fn keep_authority(journey: &mut TerminalJourney) -> Proved {
    let asked = "Are you there?";
    let unsent = "Still there?";
    // The two machines are one account's, reached only through the relay.
    journey.request(trust("desk", "laptop"), None)?;
    journey.request(trust("laptop", "desk"), None)?;

    // A second profile on the laptop is a fleet of its own.
    let created = journey.launch("profile", "laptop", &["profile", "new", "work"])?;
    journey.wait_terms(&created, &["Created profile work", "AMUX_EXIT_0"])?;
    journey.request(
        Control::SetUp {
            host: "laptop".to_owned(),
            profile: Some("work".to_owned()),
        },
        None,
    )?;
    let other = journey.launch("other", "laptop", &["--profile", "work"])?;
    journey.wait_terms(&other, &["No agents yet"])?;
    journey.keys(&other, &["h"])?;
    journey.wait(
        &other,
        |frame| spaced(frame, "laptop", "this device") && !frame.contains("desk"),
        "hosts without the desk",
    )?;
    journey.frame(&other, "other-profile")?;
    journey.keys(&other, &["Escape"])?;
    journey.quit_client(&other)?;

    // The default profile reaches the desk's agent through the relay.
    let pane = journey.launch("terminal", "laptop", &[])?;
    journey.open_chat(&pane, "guarded")?;
    journey.type_text(&pane, asked)?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["Only this account reaches me."]),
        "the first reply",
    )?;
    let reached = journey.wait_chat("desk", "guarded", |chat| phase(chat) == "IDLE", "reached")?;
    reflected_once(&reached, asked)?;

    // Signed out, the laptop has no way to the desk: the chat says so and
    // a message written now stays in the composer, never sent.
    let signed_out = journey.launch("logout", "laptop", &["logout"])?;
    journey.wait_terms(&signed_out, &["Signed default out", "AMUX_EXIT_0"])?;
    // The reason named is this machine's sign-out, never a claim about the
    // desk, and the hosts overlay says the same.
    journey.wait_terms(
        &pane,
        &[
            "desk is out of reach · this device is signed out",
            "can’t send until this device signs in",
        ],
    )?;
    journey.home(&pane)?;
    journey.keys(&pane, &["h"])?;
    journey.wait_terms(&pane, &["offline · this device is signed out"])?;
    journey.frame(&pane, "blocked-hosts")?;
    journey.keys(&pane, &["Escape"])?;
    journey.open_chat(&pane, "guarded")?;
    journey.wait_terms(&pane, &["desk is out of reach · this device is signed out"])?;
    journey.type_text(&pane, unsent)?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait_terms(&pane, &[unsent, "can’t send until this device signs in"])?;
    journey.frame(&pane, "blocked")?;
    std::thread::sleep(Duration::from_secs(2));
    let blocked = journey.chat("desk", "guarded", Some("while-signed-out"))?;
    never_received(&blocked, unsent)?;
    let control = negative_control(never_received(&blocked, asked))?;

    // Signed in again: the chat is current, the message still in the
    // composer, and Enter sends it, once.
    journey.request(
        Control::SignIn {
            host: "laptop".to_owned(),
            account: "ada".to_owned(),
        },
        None,
    )?;
    journey.wait(
        &pane,
        |frame| {
            !frame.contains("is offline")
                && frame.contains(unsent)
                && !frame.contains("can’t send until")
        },
        "the chat current again with the message in the composer",
    )?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &[unsent, "The relay carries us again."]),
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
    journey.frame(&pane, "recovered")?;
    journey.quit_client(&pane)?;
    Ok(vec![
        "a second profile on the laptop opened on its own empty fleet, knowing no desk".to_owned(),
        format!("through the relay the desk received {} once and answered", quoted(asked)),
        "signed out, the laptop named its own sign-out as the reason the desk was away, in the chat and the hosts overlay, and Enter left the message in the composer; the desk never received it".to_owned(),
        control,
        format!(
            "signed in again, the chat was current with {} still in the composer; Enter sent it, it reached the desk once and was answered",
            quoted(unsent)
        ),
        "the clients exited 0".to_owned(),
    ])
}

const PLAN_FILE: &str = ".claude/plans/";

/// The screen shows no step writing the plan file, open or folded into
/// the steps before the plan.
fn no_plan_file(frame: &str) -> Result<(), String> {
    if frame.contains(PLAN_FILE) || frame.contains("move-the-journal.md") || counts_edits(frame) {
        Err(format!("the plan file shows as a step:\n{frame}"))
    } else {
        Ok(())
    }
}

fn decide_plan(journey: &mut TerminalJourney) -> Proved {
    let agent = "planner";
    let pane = journey.launch("terminal", "laptop", &[])?;
    journey.open_chat(&pane, agent)?;
    journey.type_text(&pane, PLAN_PROMPT)?;
    journey.keys(&pane, &["Enter"])?;
    no_plan_file(&journey.read_ask(
        &pane,
        &[
            "Plan ready",
            "3. Delete the old journal.",
            "No, keep planning",
        ],
    )?)?;
    journey.frame(&pane, "plan")?;
    // Esc answers nothing. No asks for the note it carries.
    journey.keys(&pane, &["Escape", "3"])?;
    journey.wait_terms(&pane, &["Why (needed):", "No, keep planning"])?;
    journey.type_text(&pane, PLAN_NOTE)?;
    journey.wait_terms(&pane, &[PLAN_NOTE])?;
    journey.keys(&pane, &["Enter"])?;
    no_plan_file(&journey.read_ask(
        &pane,
        &[
            "sent back",
            PLAN_NOTE,
            "4. Keep the old journal for a week.",
            "Plan ready",
        ],
    )?)?;
    journey.frame(&pane, "revised")?;
    journey.keys(&pane, &["1"])?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["Worked for", PLAN_DONE]),
        "the approved plan's work, its turn folded",
    )?;
    let settled = journey.wait_chat(
        "desk",
        agent,
        |chat| answered_with(chat, PLAN_DONE),
        "plan-settled",
    )?;
    reflected_once(&settled, PLAN_PROMPT)?;
    plans_only(&settled)?;
    let mut extra = items(&settled).to_vec();
    extra.push(json!({"key": "toolu_write", "text": ""}));
    let mut proved = vec![
        format!("{} reflected once in the desk's chat", quoted(PLAN_PROMPT)),
        "the plan showed in the feed with its decision in the composer's box".to_owned(),
        "sent back with a note, the revised plan arrived; approved, the work ran".to_owned(),
        "the plan file Claude wrote before each plan showed as no step, on screen or on the desk"
            .to_owned(),
        negative_control(plans_only(&json!({ "items": extra })))?,
    ];
    let decisions = control_responses(&journey.provider_input(agent, "plan-decisions")?)?;
    sent_back_then_approved(&decisions, PLAN_NOTE)?;
    proved.push("Claude received the plan sent back with the note, then one approval".to_owned());
    proved.push(negative_control(sent_back_then_approved(
        &decisions,
        "a note never written",
    ))?);
    journey.frame(&pane, "approved")?;
    journey.quit_client(&pane)?;
    proved.push("the client exited 0".to_owned());
    Ok(proved)
}

fn decide_plan_codex(journey: &mut TerminalJourney) -> Proved {
    let agent = "planner-codex";
    let pane = journey.launch("terminal", "laptop", &[])?;
    journey.open_chat(&pane, agent)?;
    // Shift+Tab puts Codex in plan mode before the prompt.
    journey.keys(&pane, &["BTab"])?;
    journey.wait_terms(&pane, &["· plan ─╯"])?;
    journey.type_text(&pane, PLAN_PROMPT)?;
    journey.keys(&pane, &["Enter"])?;
    // The plan is in the feed while the turn still runs. Wait for the elapsed
    // clock to tick once so the frame does not depend on load.
    journey.wait(
        &pane,
        |frame| {
            frame.contains("3. Delete the old journal.")
                && working(frame)
                && timed(frame)
                && !frame.contains("Plan ready")
        },
        "the plan streaming",
    )?;
    journey.frame(&pane, "plan-streaming")?;
    journey.request(open_gate("plan-streamed"), None)?;
    journey.read_ask(
        &pane,
        &[
            "Plan ready",
            "1. Yes, implement this plan",
            "No, keep planning",
        ],
    )?;
    journey.wait_chat(
        "desk",
        agent,
        |chat| phase(chat) == "NEEDS_YOU",
        "plan-needs-you",
    )?;
    journey.frame(&pane, "plan-ready")?;
    journey.keys(&pane, &["1"])?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["approved", PLAN_DONE]),
        "the implemented plan's work",
    )?;
    // A second plan, sent back with a note: Codex plans again on it.
    journey.keys(&pane, &["BTab"])?;
    journey.wait_terms(&pane, &["· plan ─╯"])?;
    journey.type_text(&pane, ROTATE_PROMPT)?;
    journey.keys(&pane, &["Enter"])?;
    journey.read_ask(&pane, &["Plan ready", "2. Delete logs older than a week."])?;
    journey.keys(&pane, &["2"])?;
    journey.wait_terms(&pane, &["Why (needed):", "No, keep planning"])?;
    journey.type_text(&pane, ROTATE_NOTE)?;
    journey.wait_terms(&pane, &[ROTATE_NOTE])?;
    journey.keys(&pane, &["Enter"])?;
    journey.read_ask(
        &pane,
        &[
            "sent back",
            ROTATE_NOTE,
            "3. Delete logs older than a month.",
            "Plan ready",
        ],
    )?;
    journey.wait_chat(
        "desk",
        agent,
        |chat| phase(chat) == "NEEDS_YOU" && prompts(chat, ROTATE_NOTE).len() == 1,
        "revised",
    )?;
    journey.frame(&pane, "sent-back")?;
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
    journey.quit_client(&pane)?;
    Ok(vec![
        "the plan showed in the feed while Codex's turn still ran".to_owned(),
        "when the turn ended the plan's decision took the composer's box and the desk said the agent needs you"
            .to_owned(),
        format!(
            "implement started a turn out of plan mode with {}, and its work ran",
            quoted(IMPLEMENT)
        ),
        "a second plan, sent back with a note, came back revised; the note went as the next prompt, still in plan mode".to_owned(),
        "Codex was started on the prompt and the note in plan mode and on the implement turn in default mode"
            .to_owned(),
        control,
        "the client exited 0".to_owned(),
    ])
}

fn answer_questions(journey: &mut TerminalJourney) -> Proved {
    let pane = journey.launch("terminal", "laptop", &[])?;
    journey.open_chat(&pane, "asker")?;
    journey.type_text(&pane, "Add a settings screen.")?;
    journey.keys(&pane, &["Enter"])?;
    // The first option's preview beside the options.
    journey.read_ask(
        &pane,
        &[
            "How should the settings screen be laid out?",
            "1. Sidebar",
            "│ Address  relay.amux.dev",
        ],
    )?;
    journey.frame(&pane, "first-question")?;
    journey.keys(&pane, &["Down"])?;
    journey.wait_terms(&pane, &["Relay ──────────", "Palette  terminal"])?;
    journey.frame(&pane, "other-preview")?;
    // An option with a preview is picked where it is; next goes on.
    journey.keys(&pane, &["2", "n"])?;
    journey.wait_terms(
        &pane,
        &["Where should the screen open from?", "3. Something else"],
    )?;
    // Something else is written where the option stood.
    journey.keys(&pane, &["3"])?;
    journey.type_text(&pane, OTHER)?;
    journey.wait_terms(&pane, &[&format!("3. ▎ {OTHER}")])?;
    journey.keys(&pane, &["Enter"])?;
    // The third is skipped by the key the card names.
    journey.wait_terms(&pane, &[SKIPPED, "s skip", "w reply instead"])?;
    journey.keys(&pane, &["s"])?;
    journey.wait_terms(
        &pane,
        &[
            "s send answers",
            "→ Stacked",
            &format!("→ {OTHER}"),
            "→ skipped",
        ],
    )?;
    journey.frame(&pane, "review")?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["Worked for", "Thanks, I'll build it that way."]),
        "the reply, its turn folded",
    )?;
    // Opened, the turn shows the answers among its work.
    journey.click(&pane, "Worked for")?;
    journey.wait_terms(&pane, &["Answered 2 of 3 questions"])?;
    journey.frame(&pane, "answered")?;
    // A second ask, replied to instead: Esc points at Reply instead.
    journey.type_text(&pane, PALETTE)?;
    journey.keys(&pane, &["Enter"])?;
    journey.read_ask(
        &pane,
        &["Which palette should it open in?", "w reply instead"],
    )?;
    // Replied to by the key the card names.
    journey.keys(&pane, &["w"])?;
    journey.type_text(&pane, QUESTION_REPLY)?;
    journey.wait_terms(&pane, &[&format!("▎ {QUESTION_REPLY}")])?;
    journey.frame(&pane, "reply-instead")?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| {
            at_rest(
                frame,
                &[PALETTE, "Worked for", "I'll leave the palette for later."],
            )
        },
        "the reply to the reply, its turn folded",
    )?;
    // Opened, its line holds its place and its work runs below the
    // screen, where the reader goes to read it.
    journey.click(&pane, "Worked for")?;
    journey.wait_terms(&pane, &["Replied instead of a question"])?;
    journey.keys(&pane, &["C-End"])?;
    journey.wait_terms(&pane, &[QUESTION_REPLY])?;
    journey.frame(&pane, "replied")?;
    let decisions = control_responses(&journey.provider_input("asker", "answers")?)?;
    answered(&decisions, &answers())?;
    replied(&decisions, QUESTION_REPLY)?;
    let mut wrong = answers();
    wrong[SKIPPED] = json!("Relay");
    let controls = [
        negative_control(answered(&decisions, &wrong))?,
        negative_control(replied(&decisions, "Pick Terminal."))?,
    ];
    journey.quit_client(&pane)?;
    let mut proved = lines(&[
        "each option's preview showed beside the options as the selection moved",
        "a picked option, a typed answer under Something else and a skipped question showed together for review",
        "Claude received one answer naming Stacked and the typed text, with the skipped question left out",
        "a second ask, replied to instead, reached Claude as the question refused with the person's words",
    ]);
    proved.extend(controls);
    proved.push("the client exited 0".to_owned());
    Ok(proved)
}

fn tool_server_asks(journey: &mut TerminalJourney) -> Proved {
    let pane = journey.launch("terminal", "laptop", &[])?;
    // A tool server's form, its fields on one page in the order the server
    // wrote, walked with Tab.
    journey.open_chat(&pane, "filer")?;
    journey.type_text(&pane, "File the reconnect flake.")?;
    journey.keys(&pane, &["Enter"])?;
    journey.read_ask(
        &pane,
        &[
            "linear needs details",
            "Title · required",
            "Team · required",
            "Estimate",
        ],
    )?;
    journey.frame(&pane, "form")?;
    journey.type_text(&pane, FORM_TITLE)?;
    journey.keys(&pane, &["Tab", "Enter"])?;
    journey.wait_terms(&pane, &["(•) FOX", "( ) CORE"])?;
    journey.keys(&pane, &["Tab", "Tab"])?;
    journey.type_text(&pane, "3")?;
    journey.wait_terms(
        &pane,
        &[&format!("▎ {FORM_TITLE}"), "(•) FOX", "▎ 3", "1. Submit"],
    )?;
    journey.frame(&pane, "form-review")?;
    // Enter in a field submits the form.
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["Worked for", "Filed it in Linear."]),
        "the filed reply, its turn folded",
    )?;
    let decisions = control_responses(&journey.provider_input("filer", "form-answer")?)?;
    form_sent(&decisions, &form())?;
    let mut wrong = form();
    wrong["team"] = json!("CORE");
    let control = negative_control(form_sent(&decisions, &wrong))?;

    // A link: Codex asks to let the server's tool run, then the server
    // sends a link, worded from its own message.
    journey.home(&pane)?;
    journey.open_chat(&pane, "linker")?;
    journey.type_text(&pane, "Check the relay's error rate.")?;
    journey.keys(&pane, &["Enter"])?;
    journey.read_ask(&pane, &["Wants to use", "grafana ask"])?;
    journey.keys(&pane, &["1"])?;
    journey.read_ask(
        &pane,
        &[
            "grafana sent a link",
            "https://grafana.example.com/login",
            "Done",
        ],
    )?;
    journey.frame(&pane, "link")?;
    journey.keys(&pane, &["2"])?;
    journey.wait(
        &pane,
        |frame| {
            at_rest(
                frame,
                &["Worked for", "I'll read the dashboards another way."],
            )
        },
        "the reply, its turn folded",
    )?;
    let results = codex_results(&journey.provider_input("linker", "link-answers")?)?;
    let actions: Vec<&Value> = results.iter().map(|result| &result["action"]).collect();
    if actions != [&json!("accept"), &json!("accept")] || !results[1]["content"].is_null() {
        return Err(format!("Codex was answered {results:?}"));
    }
    journey.frame(&pane, "link-opened")?;
    journey.quit_client(&pane)?;
    Ok(vec![
        "the form asked for title, team and estimate on one page in the server's order, and showed them filled in before it was sent".to_owned(),
        format!(
            "Claude received the form accepted with {{'title': {}, 'team': 'FOX', 'estimate': 3}}",
            quoted(FORM_TITLE)
        ),
        control,
        "Codex's ask to run the server's tool was allowed, then the link showed its message and address".to_owned(),
        "'Done' answered the link: Codex received two accepts, the link's with no content".to_owned(),
        "the client exited 0".to_owned(),
    ])
}

fn queue_and_steer(journey: &mut TerminalJourney) -> Proved {
    let pane = journey.launch("terminal", "laptop", &[])?;
    journey.open_chat(&pane, "worker")?;
    journey.type_text(&pane, RUN)?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait_terms(
        &pane,
        &["Soak", "$ scripts/soak --for 1h", "ctrl+x interrupt"],
    )?;
    // While it works, prompts queue under the feed.
    journey.type_text(&pane, STEER)?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| spaced(frame, STEER, "queued"),
        "first prompt queued",
    )?;
    journey.type_text(&pane, WITHDRAWN)?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        // The running step counts its time from its first second: waited
        // for, the frame is the same however long the queueing took.
        |frame| {
            spaced(frame, STEER, "queued")
                && spaced(frame, WITHDRAWN, "queued")
                && frame.contains("● Soak · ")
        },
        "two queued",
    )?;
    journey.frame(&pane, "queued")?;
    // ↑ reaches the newest; withdrawn, it is a draft again, and cleared.
    journey.keys(&pane, &["Up"])?;
    journey.wait_terms(&pane, &["[Send Now] [Withdraw]", "backspace withdraw"])?;
    journey.keys(&pane, &["BSpace"])?;
    journey.wait_terms(&pane, &[&format!("› {WITHDRAWN}")])?;
    journey.keys(&pane, &["C-c"])?;
    journey.wait(
        &pane,
        |frame| !frame.contains(WITHDRAWN),
        "the withdrawn prompt cleared",
    )?;
    // The other goes into the turn now.
    journey.keys(&pane, &["Up"])?;
    journey.wait_terms(&pane, &["[Send Now] [Withdraw]"])?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait_terms(&pane, &["sending into this turn"])?;
    journey.request(open_gate("run-done"), None)?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &[STEER, "Worked for", "The run finished."]),
        "the turn's end, folded with the steer in it",
    )?;
    let settled = journey.wait_chat("desk", "worker", |chat| phase(chat) == "IDLE", "settled")?;
    reflected_once(&settled, RUN)?;
    reflected_once(&settled, STEER)?;
    never_sent(&settled, WITHDRAWN)?;
    let control = negative_control(never_sent(&settled, STEER))?;
    journey.frame(&pane, "steered")?;
    journey.quit_client(&pane)?;
    Ok(vec![
        "two prompts sent while the agent worked queued under the feed".to_owned(),
        "withdrawn, the newest came back to the composer as a draft and was cleared; the desk never received it"
            .to_owned(),
        format!(
            "sent now, {} went into the running turn and the desk holds it once",
            quoted(STEER)
        ),
        control,
        "the client exited 0".to_owned(),
    ])
}

const MAYBE: &str = "Prune the old snapshots.";
fn send_while_away(journey: &mut TerminalJourney) -> Proved {
    let pane = journey.launch("terminal", "laptop", &[])?;
    journey.open_chat(&pane, "backups")?;
    journey.request(sever("cabin", "laptop"), None)?;
    journey.wait_terms(&pane, &["cabin is offline"])?;
    // Enter with the cabin away sends nothing: the words stay in the
    // composer, whose top edge says why.
    journey.type_text(&pane, BACKUP)?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait_terms(
        &pane,
        &[
            BACKUP,
            "cabin is offline",
            "can’t send until its device is back",
        ],
    )?;
    journey.frame(&pane, "away")?;
    std::thread::sleep(Duration::from_secs(2));
    let away = journey.chat("cabin", "backups", Some("while-away"))?;
    never_sent(&away, BACKUP)?;
    // The cabin back, the draft is still there and nothing sent it.
    journey.request(restore("cabin", "laptop"), None)?;
    journey.wait(
        &pane,
        |frame| {
            frame.contains(BACKUP)
                && !frame.contains("cabin is offline")
                && !frame.contains("can’t send until")
        },
        "the composer live again with the draft",
    )?;
    journey.frame(&pane, "back")?;
    let back = journey.chat("cabin", "backups", Some("back"))?;
    never_sent(&back, BACKUP)?;
    // Enter now sends it.
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &[BACKUP, BACKUP_DONE]),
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
    journey.frame(&pane, "sent")?;
    journey.quit_client(&pane)?;
    Ok(vec![
        "with the cabin away, Enter sent nothing: the prompt stayed in the composer, whose top edge said the cabin is offline, and the cabin never received it"
            .to_owned(),
        "with the cabin back, the prompt was still in the composer and nothing had sent it".to_owned(),
        format!(
            "Enter then sent it, and the cabin holds {} once and answered",
            quoted(BACKUP)
        ),
        control,
        "the client exited 0".to_owned(),
    ])
}

fn send_may_not_have_arrived(journey: &mut TerminalJourney) -> Proved {
    let pane = journey.launch("terminal", "laptop", &[])?;
    journey.open_chat(&pane, "backups")?;
    // The cabin's agent takes the prompt in and answers nothing while
    // frozen, so the send waits on the cabin when the link is cut.
    journey.request(
        Control::Freeze {
            agent: "backups".to_owned(),
        },
        None,
    )?;
    journey.type_text(&pane, MAYBE)?;
    journey.wait_terms(&pane, &[MAYBE])?;
    journey.keys(&pane, &["Enter"])?;
    // Sent: the composer is empty again. The carried call reaches the
    // cabin at once and waits there for an answer that does not come.
    journey.wait_for(
        &pane,
        |frame| frame.contains("› Message backups"),
        "the prompt on its way",
        Duration::from_secs(5),
    )?;
    std::thread::sleep(Duration::from_secs(2));
    journey.request(sever("cabin", "laptop"), None)?;
    journey.wait_terms_for(&pane, &["cabin is offline"], Duration::from_secs(5))?;
    std::thread::sleep(Duration::from_secs(1));
    // The link returns with the agent still frozen. The laptop sends the
    // prompt once more, and gives up on an answer after 30 seconds. It is
    // neither queued nor in the chat, so it may not have arrived.
    journey.request(restore("cabin", "laptop"), None)?;
    journey.wait_for(
        &pane,
        |frame| spaced(frame, MAYBE, "may not have arrived") && !frame.contains("cabin is offline"),
        "may not have arrived",
        Duration::from_secs(45),
    )?;
    journey.frame(&pane, "may-not-have-arrived")?;
    // The agent goes on with what it took in, and the prompt settles with
    // no resend: the cabin had it, once.
    journey.request(
        Control::Thaw {
            agent: "backups".to_owned(),
        },
        None,
    )?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &[MAYBE, BACKUP_DONE]) && !frame.contains("may not have arrived"),
        "the prompt settled and answered",
    )?;
    let heard = journey.wait_chat(
        "cabin",
        "backups",
        |chat| phase(chat) == "IDLE" && prompts(chat, MAYBE).len() == 1,
        "settled",
    )?;
    reflected_once(&heard, MAYBE)?;
    let control = negative_control(never_sent(&heard, MAYBE))?;
    journey.frame(&pane, "settled")?;
    journey.quit_client(&pane)?;
    Ok(vec![
        "with the link cut while the cabin held the prompt unanswered, it was sent once more over the next"
            .to_owned(),
        "with the link back and the cabin's agent still frozen, the prompt read may not have arrived".to_owned(),
        format!(
            "once the agent went on it settled without a resend, and the cabin holds {} once",
            quoted(MAYBE)
        ),
        control,
        "the client exited 0".to_owned(),
    ])
}

/// What a chat says on another computer than its Claude, once that is refused.
const SIGNED_OUT: &str = "Claude isn’t signed in on desk.";

fn composer_limits(journey: &mut TerminalJourney) -> Proved {
    // The page of a sign-in opens in the person's browser: here, in none.
    let pane = journey.launch_with("terminal", "laptop", &[], &[("BROWSER", "true")])?;
    // At a usage limit the composer says so, and sending still works.
    journey.open_chat(&pane, "limited")?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["Usage limit reached · resets"]) && offered(frame),
        "the limit over the composer, with what the agent offers",
    )?;
    journey.frame(&pane, "limit")?;
    journey.type_text(&pane, "Try again.")?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["Done after the limit."]),
        "the reply past the limit",
    )?;
    let limited = journey.wait_chat(
        "desk",
        "limited",
        |chat| phase(chat) == "IDLE" && prompts(chat, "Try again.").len() == 1,
        "limited-sent",
    )?;
    reflected_once(&limited, "Try again.")?;

    // A refused credential puts a card over the composer: Claude must be
    // signed in again where it runs, which its button does from here.
    journey.home(&pane)?;
    journey.open_chat(&pane, "expired")?;
    journey.type_text(&pane, "Check the links.")?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| {
            at_rest(
                frame,
                &["Failed after", SIGNED_OUT, "[Sign In]", "Message expired"],
            )
        },
        "the sign-in notice after the failed turn settles",
    )?;
    let refused = journey.wait_chat("desk", "expired", |chat| phase(chat) == "IDLE", "refused")?;
    journey.frame(&pane, "sign-in")?;
    reflected_once(&refused, "Check the links.")?;
    journey.keys(&pane, &["Tab", "Enter"])?;
    journey.wait(
        &pane,
        |frame| {
            at_rest(
                frame,
                &["Sign In to Claude on desk", "If it shows you a code"],
            )
        },
        "the sheet that takes the page's code",
    )?;
    journey.frame(&pane, "code")?;
    // The code and Enter in one go, as somebody types who doesn't wait for
    // the screen: Sign In can be pressed only once the code is there.
    let code = provider_fakes::sign_in::PASTED_CODE;
    journey.type_text(&pane, &format!("{code}\r"))?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["Message expired"]) && !frame.contains("Sign In"),
        "the chat with neither the sheet nor the card",
    )?;
    journey.type_text(&pane, "Try them again.")?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["Links checked."]) && !frame.contains(SIGNED_OUT),
        "the answer",
    )?;
    let retried = journey.wait_chat(
        "desk",
        "expired",
        |chat| phase(chat) == "IDLE" && prompts(chat, "Try them again.").len() == 1,
        "retried",
    )?;
    reflected_once(&retried, "Try them again.")?;
    journey.frame(&pane, "signed-in-again")?;
    journey.quit_client(&pane)?;
    Ok(lines(&[
        "stopped at its usage limit the chat's composer said so and when it resets, and a prompt still went and was answered",
        "refused its credential, Claude's chat said over a composer that still sends that it isn't signed in on the desk",
        "its Sign In ran Claude's own sign-in on the desk, which took the code typed on the laptop, and the card went",
        "a message sent then was answered",
        "the desk holds each prompt once",
        "the client exited 0",
    ]))
}

/// `git worktree list --porcelain` of `repository`, one map per tree.
fn worktrees(repository: &Path) -> Result<Vec<serde_json::Map<String, Value>>, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repository)
        .args(["worktree", "list", "--porcelain"])
        .output()
        .map_err(|error| format!("git worktree list: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git worktree list: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim()
        .split("\n\n")
        .map(|block| {
            block
                .lines()
                .filter_map(|line| line.split_once(' '))
                .map(|(key, value)| (key.to_owned(), Value::String(value.to_owned())))
                .collect()
        })
        .collect())
}

/// Picks `label` in an open flyover by the number it is listed under.
fn pick(journey: &mut TerminalJourney, pane: &str, label: &str) -> Result<(), String> {
    let frame = journey.capture(pane)?;
    let number = frame
        .match_indices(&format!(". {label}"))
        .find_map(|(at, found)| {
            let digit = frame[..at]
                .chars()
                .next_back()
                .filter(char::is_ascii_digit)?;
            let bounded = frame[at + found.len()..]
                .chars()
                .next()
                .is_none_or(|c| !word_char(c));
            bounded.then_some(digit)
        });
    let number = number.ok_or_else(|| format!("no flyover lists {}", quoted(label)))?;
    journey.type_text(pane, &number.to_string())
}

fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

/// The one tree of `trees` at `folder`, on `branch`.
fn on_branch(trees: &[serde_json::Map<String, Value>], folder: &Path, branch: &str) -> bool {
    let at: Vec<_> = trees
        .iter()
        .filter(|tree| {
            tree.get("worktree")
                .and_then(Value::as_str)
                .is_some_and(|path| real(Path::new(path)) == folder)
        })
        .collect();
    at.len() == 1
        && at[0].get("branch").and_then(Value::as_str) == Some(&format!("refs/heads/{branch}"))
}

fn new_agent_worktree(journey: &mut TerminalJourney) -> Proved {
    let name = "site-redesign";
    let pane = journey.launch("terminal", "laptop", &[])?;
    journey.wait(&pane, at_home, "home")?;
    journey.keys(&pane, &["n"])?;
    journey.wait_terms(&pane, &["What should the new agent work on?"])?;
    // On the desk, which offers a model the laptop does not.
    journey.keys(&pane, &["C-s", "h"])?;
    journey.wait_terms(&pane, &["╭─ Device", ". desk"])?;
    pick(journey, &pane, "desk")?;
    journey.wait(
        &pane,
        |frame| frame.contains("│ desk ─╯") && !frame.contains("╭─ Device"),
        "the desk chosen",
    )?;
    journey.keys(&pane, &["C-s", "m"])?;
    journey.wait_terms(&pane, &["╭─ Model", ". Fable 5"])?;
    journey.frame(&pane, "desk-models")?;
    pick(journey, &pane, "Fable 5")?;
    // Another model keeps the effort the host would start it on, when it
    // takes that effort.
    journey.wait(
        &pane,
        |frame| frame.contains("Claude · Fable 5 (High) · ") && !frame.contains("╭─ Model"),
        "Fable 5 chosen",
    )?;
    // In the desk's repository, which its agent already works in.
    journey.keys(&pane, &["C-s", "d"])?;
    journey.wait_terms(&pane, &["╭─ Folder"])?;
    journey.type_text(&pane, "repositories/site")?;
    journey.wait_terms(&pane, &["desk/repositories/site"])?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| !frame.contains("╭─ Folder") && frame.contains("repositories/site"),
        "the repository chosen",
    )?;
    journey.keys(&pane, &["C-s", "n"])?;
    journey.wait_terms(&pane, &["╭─ Name"])?;
    journey.type_text(&pane, name)?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| frame.contains(&format!("─ {name} │")),
        "the name given",
    )?;
    journey.keys(&pane, &["C-s", "w"])?;
    journey.wait_terms(&pane, &["╭─ Runs in"])?;
    pick(journey, &pane, "New Worktree")?;
    journey.wait_terms(&pane, &["· new worktree │"])?;
    journey.type_text(&pane, "Redesign the landing page.")?;
    journey.wait_terms(&pane, &["› Redesign the landing page."])?;
    journey.frame(&pane, "worktree-set")?;
    journey.keys(&pane, &["Enter"])?;
    // The branch reaches the header with the turn's end, which can land just
    // after the reply does.
    journey.wait(
        &pane,
        |frame| {
            chat_of(frame).as_deref() == Some(name)
                && at_rest(frame, &["Working in the new worktree."])
                && frame.contains(&format!("{name} │ desk · {name} "))
                && offered(frame)
        },
        "the new agent's reply, on its branch",
    )?;
    journey.frame(&pane, "worktree-chat")?;

    // The desk made it there, on the chosen model, in a worktree of its
    // repository on a branch named after the agent.
    let made = journey.wait_inventory(
        "desk",
        |agents| {
            agents
                .iter()
                .any(|agent| agent["name"] == name && agent["branch"] == name)
        },
        "created-in-worktree",
    )?;
    let agent = named(&made, name)?.clone();
    if agent["host_id"] != journey.host_id("desk") {
        return Err(format!("{name} runs on {}, not the desk", agent["host_id"]));
    }
    let chat = journey.wait_chat(
        "desk",
        &text(&agent["id"]),
        |chat| phase(chat) == "IDLE",
        "answered",
    )?;
    reflected_once(&chat, "Redesign the landing page.")?;
    if chat["model"] != "claude-fable-5" {
        return Err(format!(
            "{name} runs {}, not the desk's Fable 5",
            chat["model"]
        ));
    }
    let repository = journey.ready.root.join("desk/repositories/site");
    let trees = worktrees(&repository)?;
    journey.record.observations.insert(
        "desk-worktrees".to_owned(),
        Value::Array(trees.iter().cloned().map(Value::Object).collect()),
    );
    let folder = real(Path::new(&text(&agent["folder"])));
    if !on_branch(&trees, &folder, name) {
        return Err(format!(
            "the desk's repository lists {trees:?}, not {} on {name}",
            folder.display()
        ));
    }
    if folder == real(&repository) || folder.file_name().is_none_or(|file| file != name) {
        return Err(format!(
            "{name} works in {}, not a worktree of its own",
            folder.display()
        ));
    }

    // The same name again: names are unique on a host, so the second agent
    // gets the next free one and a worktree and branch of its own.
    journey.home(&pane)?;
    journey.keys(&pane, &["n"])?;
    journey.wait_terms(
        &pane,
        &["What should the new agent work on?", "· new worktree │"],
    )?;
    journey.keys(&pane, &["C-s", "n"])?;
    journey.wait_terms(&pane, &["╭─ Name"])?;
    journey.type_text(&pane, name)?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| frame.contains(&format!("─ {name} │")),
        "the name given again",
    )?;
    journey.type_text(&pane, "Redesign it again.")?;
    journey.wait_terms(&pane, &["› Redesign it again."])?;
    journey.keys(&pane, &["Enter"])?;
    let second = format!("{name}-2");
    journey.wait(
        &pane,
        |frame| {
            chat_of(frame).as_deref() == Some(second.as_str())
                && at_rest(
                    frame,
                    &["Redesign it again.", "Working in the new worktree."],
                )
                && frame.contains(&format!("{second} │ desk · {second} "))
                && offered(frame)
        },
        "the second agent's reply, on its branch",
    )?;
    journey.frame(&pane, "name-taken")?;
    let again = journey.wait_inventory(
        "desk",
        |agents| agents.iter().any(|agent| agent["name"] == second.as_str()),
        "after-second",
    )?;
    if again.iter().filter(|agent| agent["name"] == name).count() != 1 {
        return Err(format!("the desk lists {again:?}"));
    }
    let other = named(&again, &second)?;
    let other_folder = real(Path::new(&text(&other["folder"])));
    let trees = worktrees(&repository)?;
    if !on_branch(&trees, &other_folder, &second) || other_folder == folder {
        return Err(format!(
            "the desk's repository lists {trees:?}, not {} on {second}",
            other_folder.display()
        ));
    }
    journey.home(&pane)?;
    journey.quit_client(&pane)?;
    Ok(vec![
        "the new agent was set to run on the desk, on Fable 5 from the desk's own catalogue, in the desk's repository, in a new worktree".to_owned(),
        "it started on the desk on claude-fable-5 and answered; its prompt reached the desk once".to_owned(),
        format!("the desk's repository lists the agent's folder as a worktree on branch {name}, named after the agent"),
        format!(
            "started again as {name}, the desk named the second agent {name}-2, in a worktree of its own on branch {name}-2"
        ),
        "the client exited 0".to_owned(),
    ])
}

fn private(path: &Path) -> bool {
    os::testing::is_private(path).unwrap_or(false)
}

fn report_a_problem(journey: &mut TerminalJourney) -> Proved {
    let pane = journey.launch("terminal", "laptop", &[])?;
    journey.open_chat(&pane, "limited")?;
    journey.wait_terms(&pane, &["The FAQ is rewritten."])?;
    let before = journey.capture(&pane)?;
    journey.keys(&pane, &["C-a", "b"])?;
    journey.wait_terms(
        &pane,
        &["Report a problem", "What went wrong?", "enter send"],
    )?;
    // A drag over the reply, as the terminal reports a mouse: press, move,
    // let go, in cells counted from one.
    let screen: Vec<&str> = before.lines().collect();
    let row = screen
        .iter()
        .position(|line| line.contains("The FAQ is rewritten."))
        .ok_or("the reply left the screen")?;
    let col = screen[row]
        .find("The FAQ")
        .map(|at| screen[row][..at].chars().count())
        .unwrap_or_default();
    let press = format!("\x1b[<0;{};{}M", col + 1, row + 1);
    let drag = format!("\x1b[<32;{};{}M", col + 21, row + 1);
    let release = format!("\x1b[<0;{};{}m", col + 21, row + 1);
    for sequence in [press, drag, release] {
        journey.type_text(&pane, &sequence)?;
        std::thread::sleep(Duration::from_millis(150));
    }
    journey.wait_terms(&pane, &["Mark 1: what is wrong here?", "1 mark"])?;
    journey.type_text(&pane, "This says rewritten but nothing changed.")?;
    journey.keys(&pane, &["Enter"])?;
    journey.type_text(&pane, "The reply claims work it did not do.")?;
    journey.wait_terms(&pane, &["▎ The reply claims work it did not do."])?;
    journey.frame(&pane, "report")?;
    journey.keys(&pane, &["Enter"])?;
    // The laptop is signed in to no account, so the report is kept and the
    // client says why it did not go.
    journey.wait_terms(&pane, &["Not sent:", "A copy is on"])?;
    // Kept, the report stays open to be sent again; closed, the chat is back.
    // What was written is asked about before it goes, though a copy is kept.
    journey.click(&pane, "esc close")?;
    journey.wait_terms(&pane, &["Throw away what you wrote?"])?;
    journey.keys(&pane, &["y"])?;
    journey.wait(
        &pane,
        |frame| !frame.contains("Report a problem"),
        "the report closed",
    )?;
    let reports = journey.ready.root.join("laptop/data/reports");
    let bundles: Vec<PathBuf> = std::fs::read_dir(&reports)
        .map_err(|error| format!("{}: {error}", reports.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("report-"))
        })
        .collect();
    let [bundle] = bundles.as_slice() else {
        return Err(format!("the laptop holds {} reports", bundles.len()));
    };
    // Kept with the run's evidence, to read.
    copy_dir(bundle, &journey.output.join("bundle"))?;
    let header = read_json(&bundle.join("report.json"))?;
    let expected_mark = json!({
        "x": col, "y": row, "width": 21, "height": 1,
        "note": "This says rewritten but nothing changed.",
        "redact": false,
    });
    if header["marks"] != json!([expected_mark])
        || header["note"] != "The reply claims work it did not do."
    {
        return Err(format!("report.json holds {header}"));
    }
    if header["viewport"] != json!([110, 34])
        || header["parts"]["frame"] != "present"
        || header["parts"]["dump"] != "present"
    {
        return Err(format!("report.json declares {header}"));
    }
    if header["schema_version"] != node::REPORT_SCHEMA || header["kind"] != "report" {
        return Err(format!("report.json is not this build's report: {header}"));
    }
    let reason = &header["parts"]["trace"]["absent"]["reason"];
    if reason.is_null() || *reason == "" {
        return Err(format!(
            "the trace is not declared absent with a reason: {}",
            header["parts"]
        ));
    }
    let frame =
        std::fs::read_to_string(bundle.join("frame.txt")).map_err(|error| error.to_string())?;
    if !frame.contains("The FAQ is rewritten.")
        || !frame.contains("limited │")
        || frame.contains("Report a problem")
    {
        return Err(format!("frame.txt is not the frozen chat:\n{frame}"));
    }
    let cells = read_json(&bundle.join("frame.json"))?;
    let rows = cells["rows"].as_array().map_or(&[][..], Vec::as_slice);
    let runs: Vec<&Value> = rows
        .iter()
        .flat_map(|row| row.as_array().map_or(&[][..], Vec::as_slice))
        .collect();
    if cells["width"] != 110 || cells["height"] != 34 || rows.len() != 34 {
        return Err(format!(
            "frame.json is not the 110x34 screen: {}x{}",
            cells["width"], cells["height"]
        ));
    }
    if !runs.iter().any(|run| {
        run["text"]
            .as_str()
            .is_some_and(|said| said.contains("The FAQ is rewritten."))
    }) {
        return Err("frame.json does not hold the reply".to_owned());
    }
    let coloured = runs.iter().any(|run| run["fg"] != "default");
    let bold = runs.iter().any(|run| {
        run["styles"]
            .as_array()
            .is_some_and(|styles| styles.iter().any(|style| style == "bold"))
    });
    if !coloured || !bold {
        return Err(format!(
            "frame.json carries no colours or styles: {:?}",
            &runs[..runs.len().min(5)]
        ));
    }
    let dump = bundle.join("dump");
    let parts = walk(&dump);
    let named_parts = || -> Vec<String> {
        parts
            .iter()
            .filter_map(|path| path.strip_prefix(&dump).ok())
            .map(|path| path.display().to_string())
            .collect()
    };
    if !dump.join("manifest.json").is_file() || !dump.join("core/checkpoint").is_file() {
        return Err(format!("the dump is not whole: {:?}", named_parts()));
    }
    if !named_parts().iter().any(|part| part.contains("client")) {
        return Err(format!("the dump has no client parts: {:?}", named_parts()));
    }
    if !private(bundle) || !private(&bundle.join("report.json")) {
        return Err("the report is readable by others".to_owned());
    }
    journey.quit_client(&pane)?;
    Ok(vec![
        "leader b froze the chat under the report's panel".to_owned(),
        "a mouse drag marked the reply, and its note and the overall note were written".to_owned(),
        format!("the bundle holds report.json with the mark in cells ({col},{row} 21×1) and both notes"),
        "frame.txt is the chat as it was at the key, without the report's panel".to_owned(),
        "frame.json holds the same 110x34 cells with their colours and styles".to_owned(),
        "the dump is whole: its manifest, the core's record and this client's parts".to_owned(),
        "the parts not captured are declared absent with their reasons, and only this user can read the report"
            .to_owned(),
        "signed in to no account, the client said the report was kept and not sent".to_owned(),
        "the client exited 0".to_owned(),
    ])
}

// --- door requests -------------------------------------------------------

/// How many rows of a QR code a frame shows.
fn code_rows(frame: &str) -> usize {
    frame
        .lines()
        .filter(|line| line.chars().filter(|c| "█▀▄".contains(*c)).count() > 10)
        .count()
}

/// What a frame says between `before` and the next `after`.
fn between<'a>(frame: &'a str, before: &str, after: &str) -> Option<&'a str> {
    let (_, rest) = frame.split_once(before)?;
    rest.split_once(after).map(|(said, _)| said)
}

/// A first `amux` on a new installation: setting up opens on Welcome before
/// home, pairs a second machine that asks, signs in through the
/// browser at the net's account service and offers the account to the
/// machine just paired, resumes past the steps done after the client quits
/// half way, keeps the repository chosen, and lands on the agent the other
/// machine starts.
fn first_run(journey: &mut TerminalJourney) -> Proved {
    let cloud = journey
        .ready
        .cloud_url
        .clone()
        .ok_or("the topology declares no relay")?;
    // A chat with Claude Code ran lately in a repository the desk has not
    // pinned: setting up offers both. (The desk's own repository is pinned already,
    // and a pinned folder is not asked about again.)
    let desk = journey.host_dir("desk");
    let repository = desk.join("home/code/app");
    std::fs::create_dir_all(repository.join(".git")).map_err(|error| error.to_string())?;
    let repository = repository
        .canonicalize()
        .map_err(|error| error.to_string())?;
    const SESSION: &str = "0f4b1c52-6d9e-4a37-9c1b-2f6f0a7d1e33";
    let log = provider_fakes::playback::transcript_path(&desk.join("claude"), &repository, SESSION);
    std::fs::create_dir_all(log.parent().expect("a project's folder"))
        .map_err(|error| error.to_string())?;
    let said = |of: &str, uuid: &str, content: Value| {
        json!({
            "type": of,
            "uuid": uuid,
            "cwd": repository,
            "entrypoint": "cli",
            "isSidechain": false,
            "sessionId": SESSION,
            "timestamp": "2026-12-01T10:00:00.000Z",
            "message": {"id": uuid, "role": of, "content": content},
        })
    };
    std::fs::write(
        &log,
        format!(
            "{}\n{}\n",
            said("user", "u1", json!("Name the harbor")),
            said(
                "assistant",
                "a1",
                json!([{"type": "text", "text": "Rosehaven"}])
            ),
        ),
    )
    .map_err(|error| error.to_string())?;
    // The browser a person would see: every link the client opens, kept.
    let opened = journey.output.join("opened.txt");
    let browser = journey.output.join("browser.sh");
    std::fs::write(
        &browser,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{}'\n",
            opened.display()
        ),
    )
    .map_err(|error| error.to_string())?;
    os::fs::make_executable(&browser).map_err(|error| error.to_string())?;
    let browser = browser.display().to_string();
    let args = ["--cloud-url", cloud.as_str()];
    let env = [("BROWSER", browser.as_str())];
    let opened_links = || std::fs::read_to_string(&opened).unwrap_or_default();

    // Setting up opens before home, on Welcome: this machine's name, what
    // can run here, and the reports choice, ticked here.
    let pane = journey.launch_with("terminal", "desk", &args, &env)?;
    // Welcome checks its agents as it opens, and asks nothing of the person
    // once both say they are signed in.
    let welcome = journey.wait_terms(
        &pane,
        &[
            "Welcome to amux",
            "▎ desk",
            "as your phone will see it",
            "[ ] Send a report automatically when something goes wrong",
            "2.1.283 (Claude Code) ✓ signed in",
            "codex-cli 0.157.0 ✓ signed in",
        ],
    )?;
    if welcome.contains("Install and sign in") {
        return Err(format!(
            "Welcome asked for an agent already signed in:\n{welcome}"
        ));
    }
    if at_home(&welcome) {
        return Err(format!("setting up did not open on Welcome:\n{welcome}"));
    }
    // Setting up names the kind of machine it is on, and its table is as
    // wide as the paths in it, so these frames are the goldens' on a Mac
    // alone.
    let on_a_mac = cfg!(target_os = "macos");
    if on_a_mac {
        journey.frame(&pane, "welcome")?;
    }
    // The arrows walk from the name to the reports box, Enter ticks it,
    // and Enter on continue goes on.
    journey.keys(&pane, &["Down", "Down", "Enter"])?;
    journey.wait_terms(&pane, &["[x] Send a report automatically"])?;
    journey.keys(&pane, &["Down", "Enter"])?;

    // Then pairing, once the daemon has made a code.
    let at_code = |frame: &str| {
        ["Connect your phone", "Waiting for your phone", "esc later"]
            .iter()
            .all(|term| frame.contains(term))
            && code_rows(frame) > 0
    };
    let pairing = journey.wait(&pane, at_code, "pairing, with its code")?;
    // The whole invitation's code (QR version 5, 19 rows of modules and a
    // margin row above and below) where there is room, else the page that
    // gets amux (13 rows and its margin).
    let code_rows = code_rows(&pairing);
    if !(13..=21).contains(&code_rows) {
        return Err(format!("a code of {code_rows} rows:\n{pairing}"));
    }

    // The laptop stands in for the phone and asks; its ask takes the code's
    // place, with the number the laptop shows, and both say yes.
    let asking = journey.launch("pair", "laptop", &["pair", "desk"])?;
    let compare = journey.wait_terms(&asking, &["Does desk show"])?;
    let number = between(&compare, "Does desk show ", "?")
        .map(str::to_owned)
        .ok_or_else(|| format!("no number on the laptop:\n{compare}"))?;
    journey.wait_terms(&pane, &["laptop wants to pair", &number])?;
    if on_a_mac {
        journey.frame(&pane, "asked")?;
    }
    journey.type_text(&asking, "y")?;
    journey.keys(&asking, &["Enter"])?;
    // The ask opens on its pair button.
    journey.keys(&pane, &["Enter"])?;
    journey.wait_terms(&asking, &["✓ Paired with desk", "AMUX_EXIT_0"])?;
    // The laptop is no phone, so the step stays for one, and is put off.
    // Keeping the desk reachable is asked only once a phone has paired.
    journey.wait_terms(&pane, &["laptop paired too."])?;
    journey.keys(&pane, &["Escape"])?;

    // Signing in.
    journey.wait_terms(&pane, &["Reach this computer from anywhere"])?;
    if on_a_mac {
        journey.frame(&pane, "sign-in")?;
    }
    journey.keys(&pane, &["Down", "Enter"])?;
    let waiting = journey.wait_terms(
        &pane,
        &["Sign in with any browser", "Waiting for you to sign in"],
    )?;
    let code = between(&waiting, "approve it there.", "█")
        .map(|code| code.trim().to_owned())
        .filter(|code| !code.is_empty())
        .ok_or_else(|| format!("no code to check:\n{waiting}"))?;
    // No frame of this screen is kept: its QR code holds the net's port,
    // which differs from run to run.
    let approval = format!("/device?userCode={code}");
    // The browser is spawned and not waited for, so the words can reach the
    // screen before it has written anything down.
    let opened_approval = poll(
        std::time::Duration::from_secs(10),
        std::time::Duration::from_millis(50),
        || Ok(opened_links()),
        |links: &String| links.lines().any(|link| link.ends_with(&approval)),
    );
    if opened_approval.is_err() {
        return Err(format!(
            "the browser was not opened at the approval page {approval}: {}",
            opened_links()
        ));
    }
    journey.request(
        Control::ApproveSignIn {
            code: code.clone(),
            account: "jordan".to_owned(),
        },
        Some("approved"),
    )?;
    // Only a phone is offered the account it signed in to; the laptop
    // is no phone.

    // Repositories next. Quit there; the next `amux` resumes at the first
    // step still to do. Connecting a phone was put off, and the steps done
    // and put off are not asked again.
    journey.wait_terms(&pane, &["Where should agents work?", "enter continue"])?;
    let midway = journey.request(
        Control::Onboarding {
            host: "desk".to_owned(),
        },
        Some("quit-midway"),
    )?;
    journey.interrupt_client(&pane)?;
    let again = journey.launch_with("again", "desk", &args, &env)?;

    // The chat and the repository it ran in, offered ticked once the desk
    // has listed the chats, and kept. Folders of the person's own are added
    // in Settings.
    journey.wait(
        &again,
        |frame| {
            [
                "Where should agents work?",
                "/code/app",
                "[x] Bring in 1 recent chat",
            ]
            .iter()
            .all(|term| frame.contains(term))
        },
        "the repository the chat ran in and the chat, both offered ticked",
    )?;
    if on_a_mac {
        journey.frame(&again, "repositories")?;
    }
    journey.keys(&again, &["Enter"])?;

    // Home, with nothing to wait on: the first agent is home's business.
    journey.wait(&again, at_home, "home once the repositories are kept")?;

    // An agent the laptop starts on the desk, as the phone would, opens,
    // and home says where it was started from.
    journey.request(
        Control::Create {
            from: "laptop".to_owned(),
            host: "desk".to_owned(),
            name: "first-agent".to_owned(),
        },
        Some("created-from-the-laptop"),
    )?;
    journey.wait_terms(&again, &["first-agent │", "Message first-agent"])?;
    journey.keys(&again, &["C-a", "s"])?;
    // Connecting a phone is still to do, so the offer to finish stays.
    let home = journey.wait(
        &again,
        |frame| {
            at_home(frame)
                && frame.contains("Your first agent was started from laptop")
                && frame.contains("first-agent")
                && frame.contains("Finish setting up (1)")
                // The chat brought in, asleep below what it last said.
                && frame.contains("Rosehaven")
                // An agent counts as working until it has started.
                && !frame.contains("1 working")
        },
        "home with the first agent, saying where it was started from",
    )?;
    journey.frame(&again, "started-from")?;
    if home.contains("Start one from") {
        return Err(format!("a laptop was taken for a phone:\n{home}"));
    }
    let done = journey.request(
        Control::Onboarding {
            host: "desk".to_owned(),
        },
        Some("set-up"),
    )?;
    let state = |of: &Value, step: &str| of["steps"][step].as_str().unwrap_or_default().to_owned();
    let expect = [
        ("ONBOARDING_STEP_ID_WELCOME", "STEP_STATE_DONE"),
        ("ONBOARDING_STEP_ID_SIGN_IN", "STEP_STATE_DONE"),
        ("ONBOARDING_STEP_ID_REPOSITORIES", "STEP_STATE_DONE"),
        ("ONBOARDING_STEP_ID_FIRST_AGENT", "STEP_STATE_DONE"),
        ("ONBOARDING_STEP_ID_PAIR_PHONE", "STEP_STATE_SKIPPED"),
    ];
    for (step, wanted) in expect {
        if state(&done, step) != wanted {
            return Err(format!("{step} is not {wanted}: {done}"));
        }
    }
    if state(&midway, "ONBOARDING_STEP_ID_REPOSITORIES") != "STEP_STATE_NEEDED"
        || state(&midway, "ONBOARDING_STEP_ID_SIGN_IN") != "STEP_STATE_DONE"
    {
        return Err(format!("quitting half way left the wrong steps: {midway}"));
    }
    let kept = repository.display().to_string();
    let repositories: Vec<&str> = done["repositories"]
        .as_array()
        .map(|paths| paths.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if repositories != [kept.as_str()] || done["auto_reports"] != true {
        return Err(format!(
            "the desk does not keep what setting up chose: {done}"
        ));
    }
    journey.quit_client(&again)?;
    Ok(vec![
        "a first `amux` opened setting up on Welcome, before home; reports were ticked there".to_owned(),
        format!("pairing showed a code of {code_rows} rows"),
        format!("the laptop's ask took the code's place, both showed {number}, and two yeses paired them; the laptop, no phone, left the step for one"),
        format!("signing in opened the browser at the approval page for {code}, and approved, went on"),
        "quit at repositories, the next `amux` resumed past the steps done".to_owned(),
        "the repository Claude Code ran in was offered ticked and kept".to_owned(),
        "an agent the other machine started on the desk opened, home said it was started from the laptop, and no card took the laptop for a phone".to_owned(),
        "the desk keeps welcome, sign-in, repositories and first agent done, pairing a phone skipped, reports on".to_owned(),
    ])
}

/// The subagents the lead starts, by the description its calls give them.
const SURVEY: &str = "Survey the redraw paths";
const RETENTION: &str = "Check the journal's retention";
const MIGRATIONS: &str = "Read the store's migrations";
const FIXTURES: &str = "Look for stale fixtures";

/// Back in the lead's chat with its turn's subagents listed, one line each.
fn lead_with_calls_listed(journey: &mut TerminalJourney, pane: &str) -> Result<String, String> {
    journey.home(pane)?;
    journey.open_chat(pane, "lead")?;
    // A group stays open while its turn runs, and folds with it.
    let frame = journey.wait_terms(pane, &[" 4 subagents"])?;
    if frame.contains("▸ 4 subagents") {
        journey.click(pane, "▸ 4 subagents")?;
    }
    journey.wait_terms(pane, &["▾ 4 subagents", MIGRATIONS])
}

/// The provider's own id for the subagent the lead's call `title` started,
/// from the desk's inventory.
fn task_of(agents: &[Value], title: &str) -> Option<String> {
    agents
        .iter()
        .find(|agent| agent["title"] == title)
        .and_then(|agent| agent["native_child"].as_str())
        .map(str::to_owned)
}

/// Claude was sent a stop of the task `task`, and of no other.
fn stopped_task(sent: &[Value], task: &str) -> Result<(), String> {
    let stops: Vec<&Value> = sent
        .iter()
        .filter(|line| {
            line["type"] == "control_request" && line["request"]["subtype"] == "stop_task"
        })
        .collect();
    match stops.as_slice() {
        [stop] if stop["request"]["task_id"] == task => Ok(()),
        _ => Err(format!(
            "Claude was sent the stops {stops:?}, not one of {task}"
        )),
    }
}

/// Claude was answered one permission, allowing the command `command`.
fn allowed_once(decisions: &[Value], command: &str) -> Result<(), String> {
    match decisions {
        [decision]
            if decision["behavior"] == "allow"
                && decision["updatedInput"]["command"] == command =>
        {
            Ok(())
        }
        _ => Err(format!("Claude was answered {decisions:?}")),
    }
}

fn provider_subagents(journey: &mut TerminalJourney) -> Proved {
    const MEASURE: &str = "du -sh ~/.local/share/amux/journal";
    let pane = journey.launch("terminal", "laptop", &[])?;
    journey.open_chat(&pane, "lead")?;
    // An earlier turn, which the subagents' work must not push out.
    journey.type_text(&pane, "Look over the journal module.")?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["rotates it at 64 MB"]),
        "the first turn's reply",
    )?;
    journey.type_text(&pane, "Survey the four areas in parallel.")?;
    journey.keys(&pane, &["Enter"])?;
    // Two finished, one waits on its ask, the last runs.
    let frame = journey.wait_terms(
        &pane,
        &[
            " 4 subagents · 1 running · 1 waiting on you · 2 done",
            "rotates it at 64 MB",
            // The line over the composer says how long from its first
            // second on.
            "  2 subagents · 1 running · 1 waiting on you · ",
        ],
    )?;
    // The group may be open while its turn runs; folded, it is one line.
    if frame.contains("▾ 4 subagents") {
        journey.click(&pane, "▾ 4 subagents")?;
    }
    journey.wait_terms(
        &pane,
        &["▸ 4 subagents · 1 running · 1 waiting on you · 2 done"],
    )?;
    journey.frame(&pane, "grouped")?;
    journey.click(&pane, "▸ 4 subagents")?;
    journey.wait_terms(
        &pane,
        &[
            "▾ 4 subagents",
            &format!("Ran subagent {SURVEY}"),
            &format!("Ran subagent {FIXTURES}"),
            &format!("Running subagent {RETENTION} · waiting on you"),
            &format!("Running subagent {MIGRATIONS}"),
        ],
    )?;
    journey.frame(&pane, "group-open")?;

    // The finished subagent's own chat: its prompt, steps and answer.
    journey.click(&pane, SURVEY)?;
    journey.wait_terms(
        &pane,
        &[
            "Find every path that redraws the terminal client's screen",
            "Two paths redraw the screen",
            "Claude runs this subagent · it takes no messages",
        ],
    )?;
    journey.frame(&pane, "subagent-chat")?;

    // Home lists the lead alone, needing the person for the subagent that
    // asks, whose question its line carries; the subagents are reached
    // from the lead's chat, never listed.
    journey.home(&pane)?;
    let fleet = journey.wait_terms(
        &pane,
        &["lead", "wants to run du -sh ~/.local/share/amux/journal"],
    )?;
    if [SURVEY, RETENTION, MIGRATIONS, FIXTURES]
        .iter()
        .any(|title| fleet.contains(title))
        || fleet.contains("background job")
    {
        return Err(format!("home lists the lead's subagents:\n{fleet}"));
    }
    journey.frame(&pane, "fleet")?;

    // The asking subagent, reached from its call, which reads waiting on
    // you; its permission is answered in its own chat.
    lead_with_calls_listed(journey, &pane)?;
    journey.frame(&pane, "parent-waiting")?;
    journey.click(&pane, RETENTION)?;
    journey.read_ask(&pane, &["Wants to run", MEASURE, "ctrl+x stop"])?;
    journey.frame(&pane, "subagent-ask")?;
    journey.keys(&pane, &["1"])?;
    journey.wait(
        &pane,
        |frame| !frame.contains("Wants to run") && frame.contains("Claude runs this subagent"),
        "the ask answered",
    )?;

    // Another subagent, stopped from its chat once it is at its command.
    lead_with_calls_listed(journey, &pane)?;
    journey.click(&pane, MIGRATIONS)?;
    journey.wait(
        &pane,
        |frame| {
            frame.contains("Read the store's migrations and list any")
                && frame.contains("Dump the store's schema")
                && frame.contains("ctrl+x stop")
                && timed(frame)
        },
        "stop offered",
    )?;
    journey.frame(&pane, "stop-offered")?;
    journey.keys(&pane, &["C-x"])?;
    journey.wait_terms(
        &pane,
        &[&format!(
            "Stop {MIGRATIONS}? The agent that started it continues without it."
        )],
    )?;
    journey.frame(&pane, "stop-confirm")?;
    journey.keys(&pane, &["Enter"])?;
    journey.wait(
        &pane,
        // The offer goes before the stop lands: until then the composer
        // says it is stopping and the command still runs. Wait until the
        // subagent's stopped state has also reached the header and rule.
        |frame| {
            frame.contains("Claude runs this subagent")
                && frame.contains("stopped │")
                && frame.contains("stopped ─")
                && !frame.contains("ctrl+x stop")
                && !frame.contains("Stopping…")
        },
        "the subagent stopped",
    )?;
    journey.frame(&pane, "stopped")?;

    // The lead's turn goes on to its reply, the group saying how it ended.
    journey.home(&pane)?;
    journey.open_chat(&pane, "lead")?;
    journey.wait(
        &pane,
        |frame| at_rest(frame, &["Worked for", "The migrations survey was stopped."]),
        "the lead's reply, its turn folded",
    )?;
    // Opened, the turn shows the group saying how its subagents ended.
    journey.click(&pane, "Worked for")?;
    // The group was opened above, and stays open.
    journey.wait_terms(&pane, &["▾ 4 subagents · 3 done · 1 stopped"])?;
    journey.frame(&pane, "lead-done")?;

    let agents = journey.inventory("desk", Some("subagents"))?;
    let task = task_of(&agents, MIGRATIONS)
        .ok_or_else(|| format!("the desk lists no {MIGRATIONS}: {agents:?}"))?;
    let other = task_of(&agents, FIXTURES).unwrap_or_default();
    let input = journey.provider_input("lead", "sent")?;
    let sent: Vec<Value> = input
        .iter()
        .map(|line| serde_json::from_str(line).map_err(|error| format!("{line}: {error}")))
        .collect::<Result<_, _>>()?;
    stopped_task(&sent, &task)?;
    let decisions = control_responses(&input)?;
    allowed_once(&decisions, MEASURE)?;
    let controls = [
        negative_control(stopped_task(&sent, &other))?,
        negative_control(allowed_once(&decisions, "rm -rf ~/.local/share/amux"))?,
    ];
    journey.quit_client(&pane)?;
    let mut proved = lines(&[
        "the lead's earlier turn stayed in view while four subagents worked",
        "the four calls folded into one row reading 1 running, 1 waiting on you and 2 done, and opened to each call's own state",
        "a click on a call opened its subagent's chat, with its own prompt, steps and answer and a composer taking no messages",
        "home listed the lead alone, its line carrying the asking subagent's command and naming no subagent",
        "the asking subagent's call read waiting on you, and its permission answered in its own chat reached Claude once, allowing its command",
        "Stop in another subagent's chat asked first, then reached Claude as a stop of that subagent's task alone, and its group row ended reading 1 stopped",
    ]);
    proved.extend(controls);
    proved.push("the client exited 0".to_owned());
    Ok(proved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_readers_match_what_the_stories_look_for() {
        assert!(spaced("And email me.   queued", WITHDRAWN, "queued"));
        assert!(!spaced("And email me.queued", WITHDRAWN, "queued"));
        assert!(counts_edits("  ▸ 3 edits\n"));
        assert!(counts_edits("1 edit"));
        assert!(!counts_edits("a3 edits"));
        assert!(!counts_edits("3 editor"));
        assert!(!counts_edits("no edits"));
    }
}
