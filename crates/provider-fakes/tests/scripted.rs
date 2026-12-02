//! Scripted mode held to the corpus. Each fake's script engine plays the
//! scenario of a recording: the host's recorded input, sent at the point
//! the recording sent it, and a script standing in for the model. What the
//! fake reports must be the ordered sequence of frame kinds the provider
//! recorded (message type, subtype, method, lifecycle state, result subtype
//! and terminal reason). Ids, timestamps and model text are not compared,
//! nor are frames the fakes do not model at all: rate limits, hook
//! progress, background task tracking and streaming deltas. Recordings run
//! until the host closes the provider's input, so the whole sequence is
//! compared.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use provider_fakes::playback::{self, Channel, Process};
use provider_fakes::{Kind, SCRIPT_ENV};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// How long the fake may take to catch up with the recording before the
/// host's next input; past it the comparison shows where they parted.
const SYNC: Duration = Duration::from_secs(10);
/// How long a finished session may take to end.
const END: Duration = Duration::from_secs(20);
/// Stands for a file the driver creates when the recording's gated frame is
/// due, releasing a held call.
const GATE: &str = "$GATE";

struct Scenario {
    kind: Kind,
    recording: &'static str,
    /// The model's side of the recorded session.
    script: Value,
    /// The first recorded frame of this kind is where the held call returns:
    /// the driver creates the gate once the fake has caught up to it.
    gate_before: Option<&'static str>,
}

fn root(kind: Kind) -> PathBuf {
    let corpus = match kind {
        Kind::ClaudeSdk => "interpret/fixtures/claude_sdk/live",
        Kind::Codex => "interpret/fixtures/codex/live",
        Kind::Acp => "interpret/fixtures/acp/live",
    };
    source_tree::crate_dir!().join("..").join(corpus)
}

fn binary(kind: Kind) -> &'static str {
    match kind {
        Kind::ClaudeSdk => source_tree::bin!("fake-claude-sdk"),
        Kind::Codex => source_tree::bin!("fake-codex"),
        Kind::Acp => source_tree::bin!("fake-acp"),
    }
}

/// The kind of a frame a stdio provider wrote, or `None` for frames no
/// fake models.
fn frame_kind(kind: Kind, frame: &Value) -> Option<String> {
    match kind {
        Kind::ClaudeSdk => sdk_kind(frame),
        Kind::Codex => codex_kind(frame),
        Kind::Acp => unreachable!("the ACP fake's scenarios are its own suite's"),
    }
}

fn blocks(content: &Value) -> String {
    content
        .as_array()
        .into_iter()
        .flatten()
        .map(|block| match block["type"].as_str().unwrap_or_default() {
            // Claude's interruption markers are protocol, not model text.
            "text"
                if block["text"]
                    .as_str()
                    .is_some_and(|t| t.starts_with("[Request")) =>
            {
                format!("text {}", block["text"].as_str().unwrap_or_default())
            }
            other => other.to_owned(),
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn sdk_kind(frame: &Value) -> Option<String> {
    let kind = frame["type"].as_str()?;
    let subtype = frame["subtype"].as_str().unwrap_or_default();
    Some(match kind {
        "stream_event" | "rate_limit_event" => return None,
        "system"
            if matches!(
                subtype,
                "hook_started"
                    | "hook_response"
                    | "thinking_tokens"
                    | "task_started"
                    | "task_progress"
                    | "task_notification"
                    | "status"
            ) =>
        {
            return None;
        }
        "command_lifecycle" => format!("command_lifecycle {}", frame["state"].as_str()?),
        "result" => format!(
            "result {subtype} {}",
            frame["terminal_reason"].as_str().unwrap_or_default()
        ),
        "control_request" => format!(
            "control_request {}",
            frame["request"]["subtype"].as_str().unwrap_or_default()
        ),
        "control_response" => format!(
            "control_response {}",
            frame["response"]["subtype"].as_str().unwrap_or_default()
        ),
        "user" if frame["isReplay"] == true => "user replay".into(),
        "user" | "assistant" => format!("{kind} {}", blocks(&frame["message"]["content"])),
        _ if subtype.is_empty() => kind.to_owned(),
        _ => format!("{kind} {subtype}"),
    })
}

fn codex_kind(frame: &Value) -> Option<String> {
    let Some(method) = frame["method"].as_str() else {
        return Some(
            if frame.get("error").is_some() {
                "error"
            } else {
                "response"
            }
            .into(),
        );
    };
    if frame.get("id").is_some() {
        return Some(format!("request {method}"));
    }
    Some(match method {
        "item/agentMessage/delta"
        | "item/reasoning/summaryPartAdded"
        | "item/reasoning/summaryTextDelta"
        | "item/reasoning/textDelta"
        | "item/commandExecution/outputDelta"
        | "item/plan/delta"
        | "thread/tokenUsage/updated"
        | "account/rateLimits/updated"
        | "account/updated"
        | "mcpServer/startupStatus/updated"
        | "remoteControl/status/changed"
        | "warning" => return None,
        "thread/status/changed" => {
            let status = &frame["params"]["status"];
            let flags: Vec<&str> = status["activeFlags"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            format!(
                "{method} {} {}",
                status["type"].as_str().unwrap_or_default(),
                flags.join(",")
            )
        }
        "item/started" | "item/completed" => format!(
            "{method} {}",
            frame["params"]["item"]["type"].as_str().unwrap_or_default()
        ),
        _ => method.to_owned(),
    })
}

/// A script with its placeholders pointing at real files.
fn script(scenario: &Scenario, dir: &Path) -> (PathBuf, PathBuf) {
    let gate = dir.join("gate");
    fn place(value: &mut Value, gate: &Path) {
        match value {
            Value::String(text) if text == GATE => *text = gate.display().to_string(),
            Value::Array(items) => items.iter_mut().for_each(|item| place(item, gate)),
            Value::Object(fields) => fields.values_mut().for_each(|v| place(v, gate)),
            _ => {}
        }
    }
    let mut script = scenario.script.clone();
    place(&mut script, &gate);
    // The script must load as the fakes load it.
    let script: provider_fakes::Script = serde_json::from_value(script).unwrap();
    let path = dir.join("script.json");
    std::fs::write(&path, serde_json::to_vec(&script).unwrap()).unwrap();
    (path, gate)
}

fn first_process(scenario: &Scenario) -> Process {
    playback::load(&root(scenario.kind).join(scenario.recording))
        .unwrap()
        .into_iter()
        .next()
        .expect("a recorded provider process")
}

fn mismatch(what: &str, fake: &[String], recorded: &[String]) -> String {
    let at = fake
        .iter()
        .zip(recorded)
        .position(|(a, b)| a != b)
        .unwrap_or(fake.len().min(recorded.len()));
    let show = |items: &[String]| {
        items
            .iter()
            .enumerate()
            .map(|(index, item)| format!("{}{index:3} {item}", if index == at { ">" } else { " " }))
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        "{what} part at {at}\nfake\n{}\nrecording\n{}",
        show(fake),
        show(recorded)
    )
}

async fn stdio(scenario: &Scenario) -> Result<(), String> {
    crate::support::ready();
    let process = first_process(scenario);
    let dir = tempfile::tempdir().unwrap();
    let (path, gate) = script(scenario, dir.path());
    // A Codex recording taken on a Unix socket names it; the run speaks to
    // the fake over stdio, as hosts do.
    let mut argv = process.argv.clone();
    if let Some(at) = argv.iter().position(|arg| arg == "--listen") {
        argv[at + 1] = "stdio://".into();
    }
    let mut child = tokio::process::Command::new(binary(scenario.kind))
        .args(&argv)
        .env(SCRIPT_ENV, &path)
        // Keeps a fake Claude's transcript out of the person's own
        // `~/.claude`, where it would otherwise write it as Claude does.
        .env("CLAUDE_CONFIG_DIR", dir.path().join("claude"))
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut fake: Vec<(String, Value)> = Vec::new();
    let mut recorded: Vec<(String, Value)> = Vec::new();
    // Read the fake's frames until it has written `count` compared ones.
    async fn catch_up(
        kind: Kind,
        lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
        fake: &mut Vec<(String, Value)>,
        count: usize,
        within: Duration,
    ) {
        let until = Instant::now() + within;
        while fake.len() < count {
            let left = until.saturating_duration_since(Instant::now());
            let line = match tokio::time::timeout(left, lines.next_line()).await {
                Ok(Ok(Some(line))) => line,
                Ok(Ok(None)) => panic!(
                    "the fake's stdout ended at {} of {count} compared frames",
                    fake.len()
                ),
                Ok(Err(error)) => panic!("reading the fake's stdout failed: {error}"),
                Err(_) => panic!(
                    "the fake wrote {} of {count} compared frames within {within:?}",
                    fake.len()
                ),
            };
            let frame: Value = serde_json::from_str(&line).unwrap();
            if let Some(kind) = frame_kind(kind, &frame) {
                fake.push((kind, frame));
            }
        }
    }
    // Reads the fake's frames to its end, once its stdin is closed.
    async fn drain(
        kind: Kind,
        lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
        fake: &mut Vec<(String, Value)>,
        within: Duration,
    ) {
        let read = tokio::time::timeout(within, async {
            while let Some(line) = lines.next_line().await.unwrap() {
                let frame: Value = serde_json::from_str(&line).unwrap();
                if let Some(kind) = frame_kind(kind, &frame) {
                    fake.push((kind, frame));
                }
            }
        })
        .await;
        assert!(
            read.is_ok(),
            "the fake did not end within {within:?} of its stdin closing"
        );
    }
    for event in &process.events {
        match event.channel {
            Channel::Input => {
                catch_up(scenario.kind, &mut lines, &mut fake, recorded.len(), SYNC).await;
                let mut frame: Value = serde_json::from_slice(&event.bytes).unwrap();
                answer_the_fake(scenario.kind, &mut frame, &fake, &recorded);
                name_the_fakes_thread(scenario.kind, &mut frame, &fake, &recorded);
                let mut line = serde_json::to_vec(&frame).unwrap();
                line.push(b'\n');
                let _ = stdin.as_mut().unwrap().write_all(&line).await;
            }
            Channel::Output => {
                let frame: Value = serde_json::from_slice(&event.bytes).unwrap();
                let Some(kind) = frame_kind(scenario.kind, &frame) else {
                    continue;
                };
                if scenario.gate_before == Some(kind.as_str()) && !gate.exists() {
                    catch_up(scenario.kind, &mut lines, &mut fake, recorded.len(), SYNC).await;
                    std::fs::write(&gate, "").unwrap();
                }
                recorded.push((kind, frame));
            }
            other => panic!("a stdio recording has no {other:?}"),
        }
    }
    drop(stdin.take());
    drain(scenario.kind, &mut lines, &mut fake, END).await;
    let _ = tokio::time::timeout(END, child.wait()).await;
    let fake = from_the_first_turn(scenario.kind, fake);
    let recorded = from_the_first_turn(scenario.kind, recorded);
    if fake != recorded {
        return Err(mismatch("frames", &fake, &recorded));
    }
    Ok(())
}

/// The kinds of the frames compared. Codex answers the agent's handshake
/// requests as each finishes, not in the order they were asked, so a Codex
/// session is compared from its first turn.
fn from_the_first_turn(kind: Kind, frames: Vec<(String, Value)>) -> Vec<String> {
    let kinds = frames.into_iter().map(|(kind, _)| kind);
    match kind {
        Kind::Codex => kinds.skip_while(|kind| kind != "turn/started").collect(),
        _ => kinds.collect(),
    }
}

/// Point a recorded answer at the fake's request: the provider's request
/// ids differ between the recording and the fake, so each recorded request
/// is matched to the fake's frame at the same place in the sequence.
fn answer_the_fake(
    kind: Kind,
    input: &mut Value,
    fake: &[(String, Value)],
    recorded: &[(String, Value)],
) {
    let (slot, id_of): (&mut Value, fn(&Value) -> &Value) = match kind {
        Kind::ClaudeSdk if input["type"] == "control_response" => (
            &mut input["response"]["request_id"],
            |frame| &frame["request_id"],
        ),
        Kind::Codex if input.get("method").is_none() && input.get("id").is_some() => {
            (&mut input["id"], |frame| &frame["id"])
        }
        _ => return,
    };
    let request = |kind: &str| kind.starts_with("control_request") || kind.starts_with("request ");
    for ((recorded_kind, recorded_frame), (fake_kind, fake_frame)) in recorded.iter().zip(fake) {
        if request(recorded_kind) && request(fake_kind) && id_of(recorded_frame) == slot {
            *slot = id_of(fake_frame).clone();
            return;
        }
    }
}

/// Point a recorded request at the fake's thread: the fake starts a thread
/// of its own id where the recording's host started the recorded one, and
/// a child thread of its own id for each child the recording's spawned, in
/// the same order.
fn name_the_fakes_thread(
    kind: Kind,
    input: &mut Value,
    fake: &[(String, Value)],
    recorded: &[(String, Value)],
) {
    let threads = |frames: &[(String, Value)]| {
        let own = frames
            .iter()
            .find_map(|(_, frame)| frame["result"]["thread"]["id"].as_str().map(str::to_owned));
        let children = frames.iter().filter_map(|(_, frame)| {
            let item = &frame["params"]["item"];
            (frame["method"] == "item/started"
                && item["type"] == "subAgentActivity"
                && item["kind"] == "started")
                .then(|| item["agentThreadId"].as_str().map(str::to_owned))
                .flatten()
        });
        own.into_iter().chain(children).collect::<Vec<_>>()
    };
    if kind != Kind::Codex {
        return;
    }
    let named = input["params"]["threadId"].clone();
    if let Some(at) = threads(recorded)
        .iter()
        .position(|thread| named == thread.as_str())
        && let Some(fake) = threads(fake).get(at)
    {
        input["params"]["threadId"] = json!(fake);
    }
}

async fn conforms(scenario: Scenario) {
    if let Err(drift) = stdio(&scenario).await {
        panic!(
            "{} {}: {drift}",
            scenario.kind.binary_name(),
            scenario.recording
        );
    }
}

fn text() -> Value {
    json!({"text": {"chunks": ["Done"]}})
}

fn bash(wait_for: Option<&str>) -> Value {
    let mut tool = json!({"name": "Bash", "class": "consequential", "input": {"command": "true"},
                          "outcome": {"output": "S1"}});
    if let Some(path) = wait_for {
        tool["wait_for"] = json!(path);
    }
    json!({ "tool": tool })
}

fn permission() -> Value {
    json!({"ask": {"permission": {"name": "Bash", "class": "consequential",
                                  "input": {"command": "touch x"}, "outcome": {"output": "ok"}}}})
}

fn question() -> Value {
    json!({"ask": {"question": {"questions": [
        {"question": "Which?", "header": "Pick", "options": ["A", "B"]},
    ]}}})
}

mod claude_sdk {
    use super::*;

    fn scenario(recording: &'static str, steps: Value, gate: Option<&'static str>) -> Scenario {
        Scenario {
            kind: Kind::ClaudeSdk,
            recording,
            script: json!({ "steps": steps }),
            gate_before: gate,
        }
    }

    #[tokio::test]
    async fn steer_folded() {
        conforms(scenario(
            "steer_folded",
            // The message reached Claude before its first call.
            json!([
                {"wait_for": {"path": GATE}},
                bash(None),
                bash(None),
                text(),
                "turn_end",
                text(),
                "turn_end"
            ]),
            Some("assistant tool_use"),
        ))
        .await;
    }

    #[tokio::test]
    async fn question_asked() {
        conforms(scenario(
            "question_asked",
            json!([question(), text(), "turn_end"]),
            None,
        ))
        .await;
    }

    #[tokio::test]
    async fn permission_callback() {
        conforms(scenario(
            "permission_callback",
            json!([permission(), text(), "turn_end"]),
            None,
        ))
        .await;
    }
}

mod codex {
    use super::*;

    fn scenario(recording: &'static str, steps: Value) -> Scenario {
        Scenario {
            kind: Kind::Codex,
            recording,
            script: json!({ "steps": steps }),
            gate_before: None,
        }
    }

    #[tokio::test]
    async fn approval_allow() {
        conforms(scenario(
            "approval_allow",
            json!([permission(), text(), "turn_end"]),
        ))
        .await;
    }

    #[tokio::test]
    async fn access_grant() {
        conforms(scenario(
            "access_grant",
            json!([text(),
                   {"ask": {"grant": {"reason": "Write outside", "paths": ["/tmp/x"]}}},
                   bash(None), text(), "turn_end"]),
        ))
        .await;
    }

    #[tokio::test]
    async fn tool_server_form() {
        conforms(scenario(
            "tool_server_form",
            json!([text(),
                   {"ask": {"form": {"server": "spec", "message": "Confirm the word BLUE.",
                                     "schema": {"type": "object", "properties": {}}}}},
                   {"ask": {"link": {"server": "spec", "message": "Open the page to confirm.",
                                     "url": "https://example.com/confirm"}}},
                   text(), "turn_end"]),
        ))
        .await;
    }

    #[tokio::test]
    async fn plan() {
        let read = json!({"tool": {"name": "Read", "class": "exploration",
                                   "input": {"command": "cat README.md"},
                                   "outcome": {"output": "CURRENT"}}});
        conforms(scenario(
            "plan",
            json!([text(), read, {"ask": {"plan": {"markdown": "## Change the line"}}},
                   "turn_end",
                   text(), permission(), bash(None), bash(None), text(), "turn_end"]),
        ))
        .await;
    }

    /// A subagent runs a command in a child thread while its parent waits.
    #[tokio::test]
    async fn child_command() {
        conforms(scenario(
            "child_command",
            json!([text(),
                   {"subagents": {"agents": [
                       {"task": "run echo", "await_read": true, "steps": [bash(None), text()]},
                   ]}},
                   text(), "turn_end"]),
        ))
        .await;
    }

    /// A subagent's command asks, named by its thread, and is allowed.
    #[tokio::test]
    async fn child_approval() {
        conforms(scenario(
            "child_approval",
            json!([{"subagents": {"agents": [
                       {"task": "touch a file", "steps": [permission(), text()]},
                   ]}},
                   text(), "turn_end"]),
        ))
        .await;
    }
}
