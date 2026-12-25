//! Each provider child as the agent hosts it, against the fake providers:
//! launch, handshake, a turn, and a later incarnation continuing the
//! provider's own session.

use agent::ExitCause;
use provider_fakes::Step;
use support::*;
use wire::Kind;

use crate::support;

#[tokio::test(flavor = "multi_thread")]
async fn a_codex_agent_handshakes_runs_a_turn_and_resumes_its_thread() {
    let agent = Agent::start(Setup {
        kind: Kind::Codex,
        steps: vec![
            Step::Text {
                chunks: vec!["hello".into()],
            },
            Step::TurnEnd,
        ],
        ..Setup::claude()
    })
    .await;
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p1", "hi").await, Verdict::Accepted);
    agent
        .wait("the turn ends", |log| log.turn_ends() == 1)
        .await;
    assert!(agent.log().has_text("hello"));
    let thread = agent.provider_session();
    assert!(!thread.is_empty(), "the thread the server made is kept");

    daemon.stop().await;
    assert_eq!(agent.exit().await, ExitCause::Stopped);

    agent.resume();
    agent
        .wait("the resumed boundary", |log| {
            log.boundaries()
                .iter()
                .any(|boundary| boundary == "RESUMED")
        })
        .await;
    assert_eq!(agent.provider_session(), thread, "the same thread resumed");
    // A long thread's whole history can exceed what one message carries,
    // so the resume leaves the turns out, as Codex's own app does, and no
    // thread is ever read back in full, which Codex warns is deprecated.
    let input = agent.provider_input();
    // What amux never draws, Codex is asked not to send.
    let initialize = input
        .iter()
        .find(|line| line["method"] == "initialize")
        .expect("an initialize");
    let opted_out = &initialize["params"]["capabilities"]["optOutNotificationMethods"];
    assert!(
        opted_out
            .as_array()
            .is_some_and(|methods| methods.contains(&serde_json::json!("hook/started"))),
        "{initialize}"
    );
    let resume = input
        .iter()
        .find(|line| line["method"] == "thread/resume")
        .expect("a resume");
    assert_eq!(resume["params"]["excludeTurns"], true, "{resume}");
    let full = input
        .iter()
        .find(|line| line["method"] == "thread/read" && line["params"]["includeTurns"] == true);
    assert_eq!(full, None, "a thread was read back in full");
    let mut daemon = agent.dial().await;
    daemon.stop().await;
    assert_eq!(agent.exit().await, ExitCause::Stopped);
}

/// The thread id Codex answers with is what the next incarnation resumes;
/// an incarnation that cannot keep it ends rather than run a thread nobody
/// can find again. A read-only session file stands in for the full disk; a
/// resume keeps the thread it was given, so the new thread is a `/clear`'s.
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_thread_that_cannot_be_kept_ends_the_incarnation() {
    if let Some(why) = provider_fakes::faults::unenforced() {
        eprintln!("skipped: {why}");
        return;
    }
    let agent = Agent::start(Setup {
        kind: Kind::Codex,
        steps: vec![
            Step::Text {
                chunks: vec!["hello".into()],
            },
            Step::TurnEnd,
        ],
        ..Setup::claude()
    })
    .await;
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p1", "hi").await, Verdict::Accepted);
    agent
        .wait("the turn ends", |log| log.turn_ends() == 1)
        .await;
    daemon.stop().await;
    assert_eq!(agent.exit().await, ExitCause::Stopped);

    let session = agent.dir.join(agent::PRIVATE).join("provider-session");
    let read_only = provider_fakes::faults::read_only(&session).unwrap();
    agent.resume();
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p2", "/clear").await, Verdict::Accepted);
    let cause = agent.exit().await;
    drop(read_only);
    match cause {
        ExitCause::WriteFailed(why) => assert!(
            why.contains("provider-session"),
            "the cause names the file that could not be written: {why}"
        ),
        other => panic!("the resumed incarnation ends on the failed write: {other:?}"),
    }
    agent.assert_released();
}

/// A killed agent writes nothing more, so whatever was open stays open in
/// its state. The next incarnation rebuilds that state from the facts ring
/// (here small enough to have rotated, so from a checkpoint in the middle)
/// and starts by re-emitting every open item in full on its own key; the
/// keys it mints afterwards carry on from the last incarnation's.
/// What an agent offers is written into its directory as a blob, so the
/// catalogue a journaled snapshot names is there to be served.
#[tokio::test(flavor = "multi_thread")]
async fn the_catalogue_a_snapshot_names_is_in_the_agent_directory() {
    use prost::Message as _;
    use sha2::Digest as _;

    for kind in [Kind::Claude, Kind::Codex] {
        let agent = Agent::start(Setup {
            kind,
            ..Setup::claude()
        })
        .await;
        let _daemon = agent.dial().await;
        let named = |log: &support::Log| {
            log.steps
                .iter()
                .rev()
                .filter_map(|step| step.snapshot.as_ref())
                .find_map(|snapshot| snapshot.catalogue.clone())
        };
        agent
            .wait("a snapshot names a catalogue", |log| named(log).is_some())
            .await;
        let hash = named(&agent.log()).unwrap();
        let path = agent.dir.join(agent::BLOBS).join(interpret::to_hex(&hash));
        let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{kind:?}: {error}"));
        assert_eq!(sha2::Sha256::digest(&bytes).to_vec(), hash, "{kind:?}");
        let catalogue = wire::Catalogue::decode(bytes.as_slice()).unwrap();
        assert!(!catalogue.models.is_empty(), "{kind:?}: the fake's models");
        assert!(
            !agent.dir.join("catalogues").exists(),
            "{kind:?}: no directory of its own"
        );
    }
}

/// A person's image reaches Claude as a native image block with
/// the blob's bytes, right after the attachment's element in the text.
/// A generated image may be the last thing its turn does, and a finished
/// turn's items never change.
#[tokio::test(flavor = "multi_thread")]
async fn a_picture_generated_as_the_turns_last_act_is_on_its_step_before_the_turn_ends() {
    let agent = Agent::start(Setup {
        kind: Kind::Codex,
        steps: vec![
            Step::Tool(provider_fakes::Tool {
                name: Some("image_gen".into()),
                class: provider_fakes::ToolClass::Exploration,
                input: Some(serde_json::json!({ "path": "made.png" })),
                outcome: Default::default(),
                wait_for: None,
            }),
            Step::TurnEnd,
        ],
        ..Setup::claude()
    })
    .await;
    std::fs::write(agent.work().join("made.png"), b"\x89PNG\r\n\x1a\nrest").unwrap();
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p1", "draw it").await, Verdict::Accepted);
    agent
        .wait("the turn ends", |log| log.turn_ends() == 1)
        .await;

    let log = agent.log();
    let ended = log.steps.iter().position(|step| step.report.is_some());
    let pictured = log
        .items()
        .into_iter()
        .find(|(_, item)| !item.attachments.is_empty() && item.input_id.is_empty());
    let (at, _) = pictured.expect("the step holds the picture");
    assert!(Some(at) < ended, "it came after the turn's end");
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_gets_a_persons_image_as_an_image_block() {
    use sha2::Digest as _;

    let agent = Agent::start(Setup {
        steps: vec![
            Step::Text {
                chunks: vec!["a red square".into()],
            },
            Step::TurnEnd,
        ],
        ..Setup::claude()
    })
    .await;
    let bytes = b"\x89PNG\r\n\x1a\n a tiny square".to_vec();
    let hash = sha2::Sha256::digest(&bytes).to_vec();
    // The daemon stores a person's blobs in the agent's directory by hash.
    let blob = agent.dir.join(agent::BLOBS).join(interpret::to_hex(&hash));
    std::fs::create_dir_all(blob.parent().unwrap()).unwrap();
    std::fs::write(&blob, &bytes).unwrap();
    let image = wire::Attachment {
        of: Some(wire::attachment::Of::Image(wire::BlobRef {
            hash: hash.clone(),
            name: "square.png".into(),
            mime: "image/png".into(),
            size: bytes.len() as u64,
            ..Default::default()
        })),
        ..Default::default()
    };
    let input = wire::Input::new(
        b"p1".to_vec(),
        wire::ClaudeInput {
            of: Some(wire::claude_input::Of::Prompt(wire::PromptInput {
                text: format!("What colour is {} here?", attachments::PLACEHOLDER),
                attachments: vec![image.clone()],
                experimental: Default::default(),
            })),
        },
    );
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.input(input).await, Verdict::Accepted);
    agent
        .wait("the turn ends", |log| log.turn_ends() == 1)
        .await;
    let sent = agent
        .provider_input()
        .into_iter()
        .find(|line| line["type"] == "user")
        .expect("the prompt reached Claude");
    let element = attachments::element(&image, Some(&blob));
    assert_eq!(
        sent["message"]["content"],
        serde_json::json!([
            { "type": "text", "text": format!("What colour is {element}") },
            { "type": "image", "source": {
                "type": "base64",
                "media_type": "image/png",
                "data": "iVBORw0KGgogYSB0aW55IHNxdWFyZQ==",
            } },
            { "type": "text", "text": " here?" },
        ])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_from_the_checkpoint_re_emits_open_items_and_carries_keys_on() {
    let agent = Agent::start(Setup {
        steps: vec![
            Step::Text {
                chunks: vec!["one ".repeat(200)],
            },
            Step::Ask(provider_fakes::Ask::Permission(provider_fakes::Tool {
                name: None,
                class: provider_fakes::ToolClass::Consequential,
                input: None,
                outcome: provider_fakes::Outcome::default(),
                wait_for: None,
            })),
            Step::TurnEnd,
        ],
        ring_bytes: 4096,
        ..Setup::claude()
    })
    .await;
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p1", "go").await, Verdict::Accepted);
    agent
        .wait("the ask opens", |log| {
            log.phase() == Some(wire::Phase::NeedsYou)
        })
        .await;
    let facts = agent.dir.join(agent::PRIVATE).join("facts");
    let segments = journal::segments(&facts).unwrap();
    assert_eq!(segments.len(), 2, "the ring rotated and kept two segments");
    for start in &segments {
        assert!(
            facts
                .join(format!("{}.checkpoint", journal::segment_name(*start)))
                .exists(),
            "each segment starts from a checkpoint"
        );
    }

    let before = agent.log();
    let full = before.full_items();
    daemon.kill().await;
    assert_eq!(agent.exit().await, ExitCause::Killed);

    agent.resume();
    agent
        .wait("the killed incarnation's final boundary", |log| {
            log.boundaries()
                .iter()
                .any(|boundary| boundary == "EXITED ENDED_UNEXPECTEDLY")
        })
        .await;
    let mut daemon = agent.dial().await;
    agent.ready().await;
    let after = agent.log();
    // The recovered final boundary, then the resume step.
    let resumed = &after.steps[before.steps.len() + 1];
    assert!(
        resumed.snapshot.is_some(),
        "the resume step carries the snapshot"
    );
    for item in &resumed.items {
        let known = full
            .get(&item.key)
            .unwrap_or_else(|| panic!("{} was emitted before the kill", item.key));
        assert_eq!(item, known, "{} is re-emitted in full", item.key);
    }
    assert_eq!(daemon.prompt(b"p2", "again").await, Verdict::Accepted);
    agent
        .wait("the resumed boundary", |log| {
            log.boundaries()
                .iter()
                .any(|boundary| boundary == "RESUMED")
        })
        .await;
    let after = agent.log();
    // A key names one boundary: a later emission of it only fills that
    // boundary in (Claude's first init), never another's.
    let mut kinds = std::collections::BTreeMap::<String, std::collections::BTreeSet<String>>::new();
    for (_, item) in after.items() {
        if let Some(kind) = boundary(&item) {
            kinds.entry(item.key).or_default().insert(kind);
        }
    }
    assert!(
        kinds.values().all(|kinds| kinds.len() == 1),
        "no boundary key is reused: {kinds:?}"
    );
    daemon.kill().await;
    assert_eq!(agent.exit().await, ExitCause::Killed);
}

/// Whether Codex has answered the agent's request of `method`: the answer
/// is among the facts the interpreter was fed.
fn codex_acknowledged(agent: &Agent, method: &str) -> bool {
    let Some(id) = agent
        .provider_input()
        .into_iter()
        .find(|line| line["method"] == method)
        .map(|line| line["id"].clone())
    else {
        return false;
    };
    agent.facts().iter().any(|entry| {
        let interpret::ring::Entry::Fact { payload, .. } = entry else {
            return false;
        };
        serde_json::from_slice::<serde_json::Value>(payload)
            .ok()
            .is_some_and(|fact| fact["id"] == id && fact.get("result").is_some())
    })
}

fn held_turn() -> Vec<Step> {
    vec![
        Step::Text {
            chunks: vec!["working".into()],
        },
        Step::WaitFor {
            path: agent_release(),
        },
        Step::TurnEnd,
    ]
}

/// A parent's message reaches a one-shot child through the provider's own
/// channel while its turn runs: Claude's stdin, Codex's injected
/// items. The child counts it accepted but unconsumed until the provider's
/// record shows it taken, so the turn's end does not let the child exit
/// under it; once consumed and answered, the child finishes.
async fn a_message_mid_turn_is_consumed_before_a_one_shot_child_exits(kind: Kind) {
    let agent = Agent::start(Setup {
        kind,
        steps: held_turn(),
        initial_prompt: Some("start"),
        parent: true,
        ..Setup::claude()
    })
    .await;
    let mut daemon = agent.dial().await;
    agent
        .wait("the first turn is running", |log| log.has_text("working"))
        .await;
    // Accepted, and queued behind the running turn where the provider
    // says so.
    let verdict = daemon.message(b"m1", "a note from the parent").await;
    assert!(
        matches!(verdict, Verdict::Accepted | Verdict::Queued),
        "{verdict:?}"
    );
    if kind == Kind::Codex {
        // The agent accepts the message when it writes the inject; the turn
        // drains it only if Codex takes it while the turn still runs.
        agent
            .until("Codex acknowledges the inject", || {
                codex_acknowledged(&agent, "thread/inject_items")
            })
            .await;
    }
    agent.release();
    assert_eq!(agent.exit().await, ExitCause::Finished);
    let log = agent.log();
    assert!(
        log.full_items()
            .contains_key(&interpret::agent_message_key(b"m1")),
        "the message has its item"
    );
    // The provider's own record of taking the message comes before the
    // agent's exit: Claude's reflection of it. Codex drains an item injected mid-turn into that
    // turn, so the message is consumed at the inject's acknowledgement and
    // no turn is started for it.
    let facts = agent.facts();
    let exiting = facts
        .iter()
        .position(|entry| matches!(entry, interpret::ring::Entry::Exiting { .. }))
        .expect("the exit is in the facts ring");
    let taken = |want: interpret::Channel, took: &dyn Fn(&serde_json::Value) -> bool| {
        facts[..exiting].iter().any(|entry| {
            let interpret::ring::Entry::Fact { channel, payload } = entry else {
                return false;
            };
            *channel == want
                && serde_json::from_slice::<serde_json::Value>(payload)
                    .ok()
                    .is_some_and(|fact| {
                        fact.to_string().contains("a note from the parent") && took(&fact)
                    })
        })
    };
    match kind {
        Kind::Claude => assert!(
            taken(interpret::Channel::Stream, &|line| line["type"] == "user"
                && line["isReplay"] == true),
            "Claude reflected the message before the exit"
        ),
        _ => assert_eq!(
            log.sequence(),
            ["boundary STARTED", "turn end", "boundary EXITED FINISHED"],
            "the message was drained into the running turn"
        ),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_takes_an_agent_message_on_stdin() {
    a_message_mid_turn_is_consumed_before_a_one_shot_child_exits(Kind::Claude).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn codex_takes_an_agent_message_as_injected_items() {
    a_message_mid_turn_is_consumed_before_a_one_shot_child_exits(Kind::Codex).await;
}

// Strict replay: each fake plays a real recording from the Claude or Codex
// corpus (tests/replay/, its host lines rewritten to what the
// agent writes) and checks every byte the agent writes against it. An
// unexpected write, a missing one, or a write after the recording's end is
// reported in the provider's log and fails the test; a stdio provider
// reaching its end waits for the agent to close its input, which is the
// acknowledged end of file. Each test also checks the agent read the whole
// recording: the last thing the provider said is in the journal.

/// Answers the ask the snapshot holds open with `answer`, in the kind's
/// fixture answer syntax.
async fn answer(agent: &Agent, daemon: &mut Daemon, id: &[u8], answer: serde_json::Value) {
    agent
        .wait("an ask opens", |log| {
            log.phase() == Some(wire::Phase::NeedsYou)
        })
        .await;
    let ask = agent.log().ask_keys().remove(0);
    let input = interpret::FixtureInput::Answer { ask, answer };
    let input = match agent.kind() {
        Kind::Codex => interpret::codex_input(id.to_vec(), &input),
        _ => interpret::claude_input(id.to_vec(), &input),
    }
    .expect("an answer input");
    assert_eq!(daemon.input(input).await, Verdict::Accepted);
}

fn assert_no_drift(agent: &Agent) {
    assert_eq!(
        agent.provider_log(),
        "",
        "the agent wrote what the recording has"
    );
}

const CLAUDE_SESSION: &str = "d34066a8-442f-45df-b6b9-8c7054bd21c6";
const CLAUDE_PROMPT: &str = "Use AskUserQuestion to ask exactly one single-select question with header Color, question 'Which color do you prefer?', and options Red and Blue. Then repeat my answer.";

/// Claude: the initialize exchange, a turn whose thinking, tool
/// call and permission request interleave, the answer as a control reply,
/// the turn's result, and the end of input when the agent stops.
#[tokio::test(flavor = "multi_thread")]
async fn claude_replays_initialization_a_control_reply_and_the_end_of_input() {
    let agent = Agent::start(Setup {
        replay: Some("claude_question"),
        session: Some(CLAUDE_SESSION),
        ..Setup::claude()
    })
    .await;
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p1", CLAUDE_PROMPT).await, Verdict::Accepted);
    answer(
        &agent,
        &mut daemon,
        b"a1",
        serde_json::json!({"selected": [1]}),
    )
    .await;
    agent
        .wait("the turn ends", |log| log.turn_ends() == 1)
        .await;
    assert!(
        agent
            .log()
            .has_text("You chose **Blue** as your preferred color.")
    );
    daemon.stop().await;
    assert_eq!(agent.exit().await, ExitCause::Stopped);
    assert_no_drift(&agent);
}

/// Claude dies while its question is open: the agent records the
/// exit, closes the ask and ends.
#[tokio::test(flavor = "multi_thread")]
async fn claude_replays_transport_loss_mid_turn() {
    let agent = Agent::start(Setup {
        replay: Some("claude_lost"),
        session: Some(CLAUDE_SESSION),
        ..Setup::claude()
    })
    .await;
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p1", CLAUDE_PROMPT).await, Verdict::Accepted);
    assert_eq!(
        agent.exit().await,
        ExitCause::ProviderExited {
            code: Some(1),
            signal: None
        }
    );
    let log = agent.log();
    assert_eq!(
        log.boundaries().last().map(String::as_str),
        Some("EXITED PROVIDER_EXITED: exit code 1")
    );
    assert!(log.ask_keys().is_empty(), "the open ask is closed");
    assert_no_drift(&agent);
}

const CODEX_PROMPT: &str =
    "Run this exact shell command and no substitute: /usr/bin/touch <MACHINE_PATH> Then say DONE.";

/// Codex: the handshake, a turn whose deltas and items interleave, the
/// approval as the answer to the server's request, the turn's completion,
/// and the end of input when the agent stops.
#[tokio::test(flavor = "multi_thread")]
async fn codex_replays_the_handshake_an_approval_and_the_end_of_input() {
    let agent = Agent::start(Setup {
        kind: Kind::Codex,
        replay: Some("codex_approval"),
        ..Setup::claude()
    })
    .await;
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p1", CODEX_PROMPT).await, Verdict::Accepted);
    answer(
        &agent,
        &mut daemon,
        b"a1",
        serde_json::json!({"decision": "approve"}),
    )
    .await;
    agent
        .wait("the turn ends", |log| log.turn_ends() == 1)
        .await;
    assert!(agent.log().has_text("DONE"));
    daemon.stop().await;
    assert_eq!(agent.exit().await, ExitCause::Stopped);
    assert_no_drift(&agent);
}

/// The Codex app server dies while its approval is open.
#[tokio::test(flavor = "multi_thread")]
async fn codex_replays_transport_loss_mid_turn() {
    let agent = Agent::start(Setup {
        kind: Kind::Codex,
        replay: Some("codex_lost"),
        ..Setup::claude()
    })
    .await;
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p1", CODEX_PROMPT).await, Verdict::Accepted);
    assert_eq!(
        agent.exit().await,
        ExitCause::ProviderExited {
            code: Some(1),
            signal: None
        }
    );
    let log = agent.log();
    assert_eq!(
        log.boundaries().last().map(String::as_str),
        Some("EXITED PROVIDER_EXITED: exit code 1")
    );
    assert!(log.ask_keys().is_empty(), "the open ask is closed");
    assert_no_drift(&agent);
}

/// Claude stopped before its first prompt never began its
/// session, so Claude has no transcript to resume: the next incarnation
/// starts the session under the same id instead, and takes a prompt.
#[tokio::test(flavor = "multi_thread")]
async fn a_claude_session_that_never_began_is_started_not_resumed() {
    let agent = Agent::start(Setup {
        steps: vec![
            Step::Text {
                chunks: vec!["hello after all".into()],
            },
            Step::TurnEnd,
        ],
        ..Setup::claude()
    })
    .await;
    let mut daemon = agent.dial().await;
    agent.ready().await;
    let session = agent.provider_session();
    daemon.kill().await;
    assert_eq!(agent.exit().await, ExitCause::Killed);

    agent.resume();
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p1", "say hello").await, Verdict::Accepted);
    agent
        .wait("the turn ends", |log| log.turn_ends() == 1)
        .await;
    assert!(agent.log().has_text("hello after all"));
    assert_eq!(agent.provider_session(), session, "the same session id");
    daemon.stop().await;
    assert_eq!(agent.exit().await, ExitCause::Stopped);
}

/// A `/clear` gives Claude a new session, which the next
/// incarnation resumes: the conversation after the clear, not before it.
#[tokio::test(flavor = "multi_thread")]
async fn a_claude_clear_is_the_session_the_next_incarnation_resumes() {
    let agent = Agent::start(Setup {
        steps: vec![
            Step::Text {
                chunks: vec!["after the clear".into()],
            },
            Step::TurnEnd,
        ],
        ..Setup::claude()
    })
    .await;
    let mut daemon = agent.dial().await;
    agent.ready().await;
    let before = agent.provider_session();
    assert_eq!(daemon.prompt(b"p1", "/clear").await, Verdict::Accepted);
    agent
        .wait("the clear ends", |log| log.turn_ends() == 1)
        .await;
    assert_eq!(daemon.prompt(b"p2", "one").await, Verdict::Accepted);
    agent
        .wait("the turn ends", |log| log.turn_ends() == 2)
        .await;
    let after = agent.provider_session();
    assert_ne!(after, before, "the cleared session is saved");
    let sent: Vec<String> = agent
        .provider_input()
        .iter()
        .filter(|line| line["type"] == "user")
        .map(|line| line["session_id"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(
        sent.last(),
        Some(&after),
        "a prompt names the session it goes to"
    );
    daemon.stop().await;
    assert_eq!(agent.exit().await, ExitCause::Stopped);

    agent.resume();
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p3", "two").await, Verdict::Accepted);
    agent
        .wait("the resumed turn ends", |log| log.turn_ends() == 3)
        .await;
    assert_eq!(
        agent.provider_session(),
        after,
        "the cleared session resumed"
    );
    assert!(
        agent.log().boundaries().iter().all(|kind| kind != "FORKED"),
        "{:?}",
        agent.log().boundaries()
    );
    daemon.stop().await;
    assert_eq!(agent.exit().await, ExitCause::Stopped);
}

/// A session file holding no conversation (a Claude stopped before it
/// saved its first prompt leaves only metadata) cannot be resumed, and
/// Claude refuses a new session under its id: the next incarnation starts
/// a new session, under a new id it saves.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_file_with_no_conversation_is_replaced_by_a_new_session() {
    let agent = Agent::start(Setup {
        steps: vec![
            Step::Text {
                chunks: vec!["a new session".into()],
            },
            Step::TurnEnd,
        ],
        ..Setup::claude()
    })
    .await;
    let mut daemon = agent.dial().await;
    agent.ready().await;
    let session = agent.provider_session();
    daemon.kill().await;
    assert_eq!(agent.exit().await, ExitCause::Killed);
    let file = provider_fakes::playback::transcript_path(
        &agent.claude_config(),
        &os::fs::canonical(&agent.work()).unwrap(),
        &session,
    );
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        format!("{{\"type\":\"last-prompt\",\"sessionId\":\"{session}\"}}\n"),
    )
    .unwrap();

    agent.resume();
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p1", "say hello").await, Verdict::Accepted);
    agent
        .wait("the turn ends", |log| log.turn_ends() == 1)
        .await;
    assert!(agent.log().has_text("a new session"));
    assert_ne!(agent.provider_session(), session, "a new session id, saved");
    daemon.stop().await;
    assert_eq!(agent.exit().await, ExitCause::Stopped);
}

/// Claude that ran a turn began its session: the next incarnation
/// resumes it (Claude refuses to start a session under an id it has).
#[tokio::test(flavor = "multi_thread")]
async fn a_claude_session_that_began_is_resumed() {
    let agent = Agent::start(Setup {
        steps: vec![
            Step::Text {
                chunks: vec!["first".into()],
            },
            Step::TurnEnd,
        ],
        ..Setup::claude()
    })
    .await;
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p1", "one").await, Verdict::Accepted);
    agent
        .wait("the first turn ends", |log| log.turn_ends() == 1)
        .await;
    let session = agent.provider_session();
    daemon.stop().await;
    assert_eq!(agent.exit().await, ExitCause::Stopped);

    agent.resume();
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p2", "two").await, Verdict::Accepted);
    agent
        .wait("the second turn ends", |log| log.turn_ends() == 2)
        .await;
    assert_eq!(agent.provider_session(), session, "the same session id");
    daemon.stop().await;
    assert_eq!(agent.exit().await, ExitCause::Stopped);
}

/// Claude spares its background subagents on an interrupt, as it
/// spares background shells, only when its host declares at initialize that
/// it can stop each background task on its own. amux's interrupt ends the
/// turn and leaves background work running on every kind, so the agent
/// declares it.
#[tokio::test(flavor = "multi_thread")]
async fn claude_is_told_at_initialize_that_amux_stops_each_task_on_its_own() {
    let agent = Agent::start(Setup::claude()).await;
    let _daemon = agent.dial().await;
    agent.ready().await;
    let initialize = agent
        .provider_input()
        .into_iter()
        .find(|line| line["request"]["subtype"] == "initialize")
        .expect("the agent initializes Claude");
    assert_eq!(
        initialize["request"]["perTaskStopAffordance"],
        serde_json::json!(true),
        "the initialize request declares no per-task stop: {initialize}"
    );
}

/// Claude streams its subagents' text, thinking and prompts, and
/// its subagents' own subagents, only for a host whose initialize asks for
/// them.
#[tokio::test(flavor = "multi_thread")]
async fn claude_is_asked_at_initialize_to_forward_its_subagents_conversations() {
    let agent = Agent::start(Setup::claude()).await;
    let _daemon = agent.dial().await;
    agent.ready().await;
    let initialize = agent
        .provider_input()
        .into_iter()
        .find(|line| line["request"]["subtype"] == "initialize")
        .expect("the agent initializes Claude");
    for option in ["forwardSubagentText", "forwardNestedSubagentToolCalls"] {
        assert_eq!(
            initialize["request"][option],
            serde_json::json!(true),
            "the initialize request does not ask for {option}: {initialize}"
        );
    }
}

/// A folder of managed settings holding an organization's MCP config, as
/// `CLAUDE_CODE_MANAGED_SETTINGS_PATH` names it; it lives as long as the
/// test binary.
fn managed_mcp_folder() -> &'static str {
    let folder = tempfile::tempdir().unwrap().keep();
    std::fs::write(folder.join("managed-mcp.json"), r#"{"mcpServers":{}}"#).unwrap();
    Box::leak(folder.display().to_string().into_boxed_str())
}

/// Under an organization's managed MCP config Claude refuses a server added
/// on its command line and will not start; an agent there launches without
/// amux's tool server, runs a turn, and says amux's tools are off.
#[tokio::test(flavor = "multi_thread")]
async fn a_claude_agent_under_a_managed_mcp_config_runs_and_says_its_tools_are_off() {
    let agent = Agent::start(Setup {
        env: vec![("CLAUDE_CODE_MANAGED_SETTINGS_PATH", managed_mcp_folder())],
        steps: vec![
            Step::Text {
                chunks: vec!["hello under policy".into()],
            },
            Step::TurnEnd,
        ],
        ..Setup::claude()
    })
    .await;
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p1", "say hello").await, Verdict::Accepted);
    agent
        .wait("the turn ends", |log| log.turn_ends() == 1)
        .await;
    assert!(agent.log().has_text("hello under policy"));
    let servers = agent.log().tool_servers();
    assert!(
        servers
            .iter()
            .any(|server| server.name == interpret::AMUX_TOOL_SERVER
                && server.status == wire::ToolServerStatus::Failed as i32
                && server.error.contains("organization")),
        "amux's tool server is not reported off by policy: {servers:?}"
    );
    daemon.stop().await;
    assert_eq!(agent.exit().await, ExitCause::Stopped);
}

/// Claude gets an image block only for bytes it reads natively,
/// typed by the bytes rather than the label; anything else goes as the
/// file its element names.
#[tokio::test(flavor = "multi_thread")]
async fn claude_gets_an_image_block_typed_by_its_bytes_and_anything_else_as_a_file() {
    use sha2::Digest as _;

    let agent = Agent::start(Setup {
        steps: vec![
            Step::Text {
                chunks: vec!["seen".into()],
            },
            Step::TurnEnd,
        ],
        ..Setup::claude()
    })
    .await;
    let store = |bytes: &[u8], name: &str, mime: &str| {
        let hash = sha2::Sha256::digest(bytes).to_vec();
        let blob = agent.dir.join(agent::BLOBS).join(interpret::to_hex(&hash));
        std::fs::create_dir_all(blob.parent().unwrap()).unwrap();
        std::fs::write(&blob, bytes).unwrap();
        wire::Attachment {
            of: Some(wire::attachment::Of::Image(wire::BlobRef {
                hash,
                name: name.into(),
                mime: mime.into(),
                size: bytes.len() as u64,
                ..Default::default()
            })),
            ..Default::default()
        }
    };
    // A PNG the phone labelled JPEG, and an SVG labelled an image.
    let png = store(b"\x89PNG\r\n\x1a\n a square", "photo.jpg", "image/jpeg");
    let svg = store(
        b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
        "logo.svg",
        "image/svg+xml",
    );
    let input = wire::Input::new(
        b"p1".to_vec(),
        wire::ClaudeInput {
            of: Some(wire::claude_input::Of::Prompt(wire::PromptInput {
                text: format!("{0} and {0}", attachments::PLACEHOLDER),
                attachments: vec![png, svg],
                experimental: Default::default(),
            })),
        },
    );
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.input(input).await, Verdict::Accepted);
    agent
        .wait("the turn ends", |log| log.turn_ends() == 1)
        .await;
    let sent = agent
        .provider_input()
        .into_iter()
        .find(|line| line["type"] == "user")
        .expect("the prompt reached Claude");
    let images: Vec<&serde_json::Value> = sent["message"]["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|block| block["type"] == "image")
        .collect();
    assert_eq!(images.len(), 1, "{sent}");
    assert_eq!(images[0]["source"]["media_type"], "image/png");
}

/// A person stops one background command: the agent sends the provider's
/// own stop for that job, the job reads stopping, and it leaves the list
/// when the provider says it ended. The agent keeps running.
async fn one_job_stops(kind: Kind) {
    let never = tempfile::tempdir().unwrap().keep().join("never");
    let agent = Agent::start(Setup {
        kind,
        steps: vec![
            Step::Tool(provider_fakes::Tool {
                name: Some("Bash".into()),
                class: provider_fakes::ToolClass::Consequential,
                input: Some(serde_json::json!({
                    "command": "cargo watch", "description": "cargo watch",
                    "run_in_background": true,
                })),
                outcome: Default::default(),
                wait_for: Some(never),
            }),
            Step::TurnEnd,
        ],
        ..Setup::claude()
    })
    .await;
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p1", "watch it").await, Verdict::Accepted);
    agent
        .wait("the job is listed with its key", |log| {
            log.background_jobs().iter().any(|job| !job.key.is_empty())
        })
        .await;
    let key = agent.log().background_jobs()[0].key.clone();
    let stop = wire::StopJob { key: key.clone() };
    let input = match kind {
        Kind::Codex => wire::Input::new(
            b"s1".to_vec(),
            wire::CodexInput {
                of: Some(wire::codex_input::Of::StopJob(stop)),
            },
        ),
        _ => wire::Input::new(
            b"s1".to_vec(),
            wire::ClaudeInput {
                of: Some(wire::claude_input::Of::StopJob(stop)),
            },
        ),
    };
    assert_eq!(daemon.input(input).await, Verdict::Accepted);
    agent
        .wait("the job leaves the list", |log| {
            log.background_jobs().is_empty()
        })
        .await;
    let sent = agent.provider_input();
    let stopped = sent.iter().any(|line| match kind {
        Kind::Codex => {
            line["method"] == "thread/backgroundTerminals/terminate"
                && line["params"]["processId"] == key.as_str()
        }
        _ => {
            line["request"]["subtype"] == "stop_task" && line["request"]["task_id"] == key.as_str()
        }
    });
    assert!(stopped, "no stop for {key} reached the provider");
    assert!(!agent.finished(), "the agent keeps running");
    daemon.stop().await;
    assert_eq!(agent.exit().await, ExitCause::Stopped);
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_stops_one_background_job() {
    one_job_stops(Kind::Claude).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn codex_stops_one_background_job() {
    one_job_stops(Kind::Codex).await;
}

/// A person stops a Codex subagent from its chat, end to end through the
/// fake: the agent interrupts the child's turn, ends the command that turn
/// left running on the child's thread, and steers the parent's turn so its
/// `wait` ends; the subagent ends stopped and the parent finishes its turn.
#[tokio::test(flavor = "multi_thread")]
async fn codex_stops_a_subagent_in_three_steps() {
    let sleep = provider_fakes::Tool {
        name: None,
        class: provider_fakes::ToolClass::Consequential,
        input: Some(serde_json::json!({"command": "sleep 97", "run_in_background": true})),
        outcome: Default::default(),
        wait_for: None,
    };
    let agent = Agent::start(Setup {
        kind: Kind::Codex,
        steps: vec![
            Step::Subagents {
                agents: vec![provider_fakes::script::Subagent {
                    task: "sleep".into(),
                    nickname: Some("Lovelace".into()),
                    await_read: false,
                    background: false,
                    steps: vec![Step::Tool(sleep), Step::Pause { ms: 60_000 }],
                }],
            },
            Step::Text {
                chunks: vec!["STOPPED".into()],
            },
            Step::TurnEnd,
        ],
        ..Setup::claude()
    })
    .await;
    let mut daemon = agent.dial().await;
    agent.ready().await;
    assert_eq!(daemon.prompt(b"p1", "delegate").await, Verdict::Accepted);
    agent
        .wait("the subagent runs its command", |log| {
            log.subagent_parts().iter().any(|part| {
                part.items.iter().any(|item| {
                    matches!(
                        <wire::CodexItem as prost::Message>::decode(item.body.as_slice())
                            .ok()
                            .and_then(|item| item.kind),
                        Some(wire::codex_item::Kind::Work(wire::Work {
                            of: Some(wire::work::Of::Command(_)),
                            ..
                        }))
                    )
                })
            })
        })
        .await;
    let start = agent
        .log()
        .subagent_parts()
        .into_iter()
        .find(|part| part.start.is_some())
        .expect("the subagent started");
    let child = start.start.unwrap().provider_child_id;
    let stop = wire::Input::new(
        b"s1".to_vec(),
        wire::CodexInput {
            of: Some(wire::codex_input::Of::StopJob(wire::StopJob {
                key: child.clone(),
            })),
        },
    );
    assert_eq!(
        daemon.child_input(start.agent_id.clone(), stop).await,
        Verdict::Accepted
    );
    agent
        .wait("the subagent ends", |log| {
            log.subagent_parts().iter().any(|part| part.end.is_some())
        })
        .await;
    let end = agent
        .log()
        .subagent_parts()
        .into_iter()
        .find_map(|part| part.end)
        .unwrap();
    assert_eq!(end.cause, wire::ExitCause::Stopped as i32);
    agent
        .wait("the parent stops waiting and finishes", |log| {
            log.turn_ends() == 1
        })
        .await;
    let sent = agent.provider_input();
    let on = |method: &str, thread: &str| {
        sent.iter()
            .any(|line| line["method"] == method && line["params"]["threadId"] == thread)
    };
    assert!(
        on("turn/interrupt", &child),
        "the child's turn was not interrupted"
    );
    assert!(
        on("thread/backgroundTerminals/terminate", &child),
        "the child's command was not ended"
    );
    let steered = sent
        .iter()
        .any(|line| line["method"] == "turn/steer" && line["params"]["threadId"] != child.as_str());
    assert!(steered, "the parent was not told");
    assert!(agent.log().has_text("STOPPED"));
    daemon.stop().await;
    assert_eq!(agent.exit().await, ExitCause::Stopped);
}
