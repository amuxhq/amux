//! `fake-codex`: `codex app-server --listen stdio://`, JSON-RPC over stdio,
//! one message per line.
//!
//! Modelled on codex-cli 0.157.0: the host initializes, starts or resumes a
//! thread and starts turns; a turn reports its items as started, streamed
//! and completed notifications and ends with `turn/completed`. Asks are
//! server requests (command, file-change and access approvals, questions,
//! tool-server forms and links) that block the turn until the host
//! answers. `thread/inject_items` is acknowledged at once and reports
//! nothing: written while a turn runs, the turn drains it and goes on;
//! written to an idle thread, it waits for the next `turn/start`.
//! `turn/steer` adds the host's input to the running turn as a user
//! message; `turn/interrupt` ends the turn as interrupted.
//!
//! The chats a script says Codex already has are listed (`thread/list`) and
//! copied (`thread/fork`), and the copy's turns and items are read back in
//! pages, as Codex 0.166.0 does.
//!
//! At the end of its input, or asked to finish (SIGTERM), it finishes the
//! running turn and exits; a script's `exit_ms` holds a server asked to
//! finish either way that much longer first.
//!
//! A server that starts or resumes a thread is that thread's writer for as
//! long as it runs, across processes, as Codex is: it holds a lock on the
//! thread under its Codex home (`CODEX_HOME`, or a folder in the system's
//! temporary directory, never the working directory, whose changes a chat's
//! review shows). Another server's resume of the thread while the writer lives
//! is refused with Codex's own error, `thread <id> already has an active
//! writer` (codex-cli 0.161.0, recorded in a QA run).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader, Stdout};
use tokio::sync::mpsc;

use crate::lines::Out;
use crate::script::{
    Ask, OfferedCommand, OfferedModel, PastChat, Question, Script, Step, Subagent, Tool,
};
use crate::{DRIFT_EXIT, Mode};

/// The asks Codex can raise.
pub const RAISES: &[&str] = &["permission", "question", "plan", "form", "link", "grant"];
/// The provider-specific steps Codex can play.
pub const PLAYS: &[&str] = &["usage", "auth_failed", "subagents"];

/// The Codex version the fake reports: the newest the corpus shows.
pub const VERSION: &str = "0.157.0";

pub fn main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--version") {
        println!("codex-cli {}", crate::scripted_version(VERSION));
        return 0;
    }
    let mode = match crate::mode_from_env() {
        Ok(mode) => mode,
        Err(error) => {
            eprintln!("fake-codex: {error}");
            return DRIFT_EXIT;
        }
    };
    if let Some(at) = args.iter().position(|arg| arg == "--listen")
        && args.get(at + 1).map(String::as_str) != Some("stdio://")
    {
        eprintln!("fake-codex: serves stdio only, not {:?}", args.get(at + 1));
        return DRIFT_EXIT;
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a tokio runtime");
    let code = runtime.block_on(async move {
        match mode {
            Mode::Playback(process) => {
                let input = BufReader::new(tokio::io::stdin());
                match crate::lines::play(&process, input, tokio::io::stdout()).await {
                    Ok(code) => code.unwrap_or(0),
                    Err(error) => {
                        eprintln!("fake-codex: {error}");
                        DRIFT_EXIT
                    }
                }
            }
            Mode::Script(script) => {
                if let Err(error) = script.check("Codex", RAISES, PLAYS) {
                    eprintln!("fake-codex: {error}");
                    return DRIFT_EXIT;
                }
                if reaches_a_limit(&script.steps) {
                    // No recording shows how Codex reports a reached limit.
                    eprintln!("fake-codex: Codex can be scripted near a usage limit, not past it");
                    return DRIFT_EXIT;
                }
                Engine::new(script, serve()).run().await
            }
        }
    });
    // The stdin reader blocks in a thread the runtime would wait for on
    // drop, so a script's exit would wait for the host to close stdin.
    runtime.shutdown_background();
    code
}

/// What the host's side of stdio tells the server.
enum Event {
    /// One line the host wrote, as written.
    Frame(String),
    /// The host closed its input.
    Closed,
    /// Asked to finish (SIGTERM, or another of the OS's stops).
    Terminated,
}

/// Start reading the host's input, and listening for a stop.
fn serve() -> mpsc::UnboundedReceiver<Event> {
    let (tx, events) = mpsc::unbounded_channel();
    let terminated = tx.clone();
    tokio::spawn(async move {
        if os::signal::terminated().await.is_ok() {
            let _ = terminated.send(Event::Terminated);
        }
    });
    tokio::spawn(async move {
        let mut lines = BufReader::new(tokio::io::stdin()).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if tx.send(Event::Frame(line)).is_err() {
                return;
            }
        }
        let _ = tx.send(Event::Closed);
    });
    events
}

/// Why a server could not become a thread's writer.
enum WriterError {
    /// Another live server is the thread's writer.
    Held,
    Io(std::io::Error),
}

struct Engine {
    /// The chats Codex already has, and the one the thread is a copy of.
    chats: Vec<PastChat>,
    copied: Option<PastChat>,
    events: mpsc::UnboundedReceiver<Event>,
    out: Out<Stdout>,
    eof: bool,
    steps: VecDeque<Step>,
    model: String,
    /// What `model/list` and `skills/list` answer.
    models: Vec<OfferedModel>,
    skills: Vec<OfferedCommand>,
    cwd: String,
    thread: Option<String>,
    name: Option<String>,
    /// The running turn's id.
    turn: Option<String>,
    /// `turn/start` requests waiting to run: the id and input.
    starts: VecDeque<(Value, Value)>,
    interrupted: bool,
    /// The ids of our server requests still waiting for an answer.
    pending: BTreeSet<String>,
    /// Responses to our server requests, by id.
    answers: BTreeMap<String, Value>,
    next_request: u64,
    next_item: u64,
    last_message: Option<Value>,
    /// The tool servers the launch configured.
    servers: crate::mcp::ToolServers,
    edit_files: bool,
    chunk_ms: u64,
    /// A form schema the next frame carries, as the script wrote it.
    schema: Option<crate::script::Schema>,
    /// `account/read` answers no account.
    signed_out: bool,
    account: crate::script::Account,
    redeemed: crate::Redeemed,
    /// Turns completed on each thread, which its total counts.
    spent: BTreeMap<String, i64>,
    /// How long a server asked to finish, by the end of its input or by
    /// SIGTERM, lingers before it exits.
    exit_ms: u64,
    /// The lock that makes this process its thread's writer, held until it
    /// exits.
    writer: Option<std::fs::File>,
    /// Commands run in the background that still run, as (thread, turn,
    /// item), each carrying its process id.
    terminals: Vec<(String, String, Value)>,
    /// The child thread whose step plays now, its items and asks naming
    /// it; None while the agent's own thread plays.
    speaking: Option<String>,
    /// The child threads the agent's subagents run in, by thread id.
    children: BTreeMap<String, ChildThread>,
    /// The child threads the host has read and been answered about.
    children_read: BTreeSet<String>,
    /// Child threads whose running turn the host interrupted.
    interrupted_children: BTreeSet<String>,
    /// The host steered or injected into the running turn since its
    /// subagents started: what tells a parent left waiting on a stopped
    /// subagent.
    told: bool,
}

/// A subagent's thread, as Codex reads it back.
struct ChildThread {
    nickname: String,
    /// The child's turn running now, if one is.
    turn: Option<String>,
}

/// The nicknames Codex gives subagents, in the order the fake hands them
/// out when a script names none.
const NICKNAMES: &[&str] = &[
    "Poincare", "Noether", "Turing", "Lovelace", "Euler", "Hopper",
];

/// Codex's refusal of a turn addressed to a subagent's thread, as 0.166.0
/// words it.
const CHILD_INPUT_REFUSED: &str =
    "direct app-server input is not allowed for multi-agent v2 sub-agents";

impl Engine {
    fn new(script: Script, events: mpsc::UnboundedReceiver<Event>) -> Self {
        Self {
            chats: script.chats,
            copied: None,
            events,
            out: Out::new(tokio::io::stdout()),
            eof: false,
            steps: script.steps.into(),
            models: OfferedModel::offered(
                &script.models,
                script.model.as_deref().unwrap_or("gpt-fake"),
            ),
            skills: script.commands,
            model: script.model.unwrap_or_else(|| "gpt-fake".into()),
            cwd: std::env::current_dir()
                .map(|dir| dir.display().to_string())
                .unwrap_or_default(),
            thread: None,
            name: None,
            turn: None,
            starts: VecDeque::new(),
            interrupted: false,
            pending: BTreeSet::new(),
            answers: BTreeMap::new(),
            next_request: 0,
            next_item: 0,
            last_message: None,
            servers: crate::mcp::ToolServers::from_codex(
                &std::env::args().skip(1).collect::<Vec<_>>(),
            ),
            edit_files: script.edit_files,
            chunk_ms: script.chunk_ms,
            schema: None,
            signed_out: script.signed_out,
            account: script.account,
            redeemed: crate::Redeemed::of_script(),
            spent: BTreeMap::new(),
            exit_ms: script.exit_ms,
            writer: None,
            terminals: Vec::new(),
            speaking: None,
            children: BTreeMap::new(),
            children_read: BTreeSet::new(),
            interrupted_children: BTreeSet::new(),
            told: false,
        }
    }

    async fn run(mut self) -> i32 {
        loop {
            if let Some((id, params)) = self.starts.pop_front() {
                if let Some(code) = self.run_turn(id, params).await {
                    return code;
                }
                continue;
            }
            if self.eof {
                if self.exit_ms > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(self.exit_ms)).await;
                }
                return 0;
            }
            let event = self.events.recv().await;
            self.receive(event).await;
        }
    }

    async fn receive(&mut self, event: Option<Event>) {
        match event {
            Some(Event::Frame(line)) => {
                crate::script::log_input(&line);
                match serde_json::from_str::<Value>(&line) {
                    Ok(frame) => self.handle(frame).await,
                    Err(error) => eprintln!("fake-codex: unreadable input {line}: {error}"),
                }
            }
            // A host that closes its input still reads the output: the
            // process goes on to the script's end, then exits, as one asked
            // to finish does.
            None | Some(Event::Closed | Event::Terminated) => self.eof = true,
        }
    }

    /// A frame's text. A form schema waits for the frame that carries it.
    fn compose(&mut self, frame: &Value) -> String {
        let carries = self
            .schema
            .as_ref()
            .is_some_and(|_| frame.to_string().contains(crate::script::SCHEMA_SLOT));
        match self.schema.take() {
            Some(schema) if carries => crate::lines::with_schema(frame, &schema),
            kept => {
                self.schema = kept;
                serde_json::to_string(frame).expect("JSON values serialise")
            }
        }
    }

    /// Sends a frame to the host.
    async fn send(&mut self, frame: Value) {
        let text = self.compose(&frame);
        if self.out.raw(text.as_bytes()).await.is_err() {
            // A host that stopped reading has gone for good.
            std::process::exit(0);
        }
    }

    async fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({ "method": method, "params": params, "emittedAtMs": now_ms() }))
            .await;
    }

    async fn respond(&mut self, id: &Value, result: Value) {
        self.send(json!({ "id": id, "result": result })).await;
    }

    async fn refuse(&mut self, id: &Value, code: i64, message: &str) {
        self.send(json!({ "id": id, "error": { "code": code, "message": message } }))
            .await;
    }

    async fn drain(&mut self) {
        loop {
            match self.events.try_recv() {
                Ok(event) => self.receive(Some(event)).await,
                Err(mpsc::error::TryRecvError::Empty) => return,
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    self.eof = true;
                    return;
                }
            }
        }
    }

    async fn pump(&mut self) {
        if self.eof {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            return;
        }
        tokio::select! {
            event = self.events.recv() => self.receive(event).await,
            () = tokio::time::sleep(std::time::Duration::from_millis(20)) => {}
        }
    }

    /// Becomes `thread`'s writer, unless another live server is.
    fn take_writer(&self, thread: &str) -> Result<std::fs::File, WriterError> {
        let home = std::env::var_os("CODEX_HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("amux-fake-codex"));
        let dir = home.join("writers");
        std::fs::create_dir_all(&dir).map_err(WriterError::Io)?;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(format!("{thread}.lock")))
            .map_err(WriterError::Io)?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(std::fs::TryLockError::WouldBlock) => Err(WriterError::Held),
            Err(std::fs::TryLockError::Error(error)) => Err(WriterError::Io(error)),
        }
    }

    fn thread_id(&self) -> String {
        self.thread.clone().unwrap_or_default()
    }

    /// The thread the step playing now reports on: a subagent's while its
    /// step plays, the agent's own otherwise.
    fn on_thread(&self) -> String {
        self.speaking.clone().unwrap_or_else(|| self.thread_id())
    }

    async fn handle(&mut self, frame: Value) {
        let Some(method) = frame["method"].as_str().map(str::to_owned) else {
            // A response to one of our requests: the first answer wins.
            if let Some(id) = frame.get("id").map(key)
                && self.pending.contains(&id)
            {
                self.answers.entry(id).or_insert(frame);
            }
            return;
        };
        let Some(id) = frame.get("id").cloned() else {
            // `initialized` and other notifications need nothing.
            return;
        };
        let params = &frame["params"];
        match method.as_str() {
            "initialize" => {
                let result = json!({
                    "codexHome": format!("{}/.codex", self.cwd),
                    "platformFamily": "unix",
                    "platformOs": std::env::consts::OS,
                    "userAgent": format!("fake-codex/{VERSION}"),
                });
                self.respond(&id, result).await;
            }
            "thread/start" | "thread/resume" => {
                if let Some(model) = params["model"].as_str() {
                    self.model = model.to_owned();
                }
                if let Some(cwd) = params["cwd"].as_str() {
                    self.cwd = cwd.to_owned();
                }
                let thread = params["threadId"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                match self.take_writer(&thread) {
                    Ok(writer) => self.writer = Some(writer),
                    Err(WriterError::Held) => {
                        let message = format!("thread {thread} already has an active writer");
                        self.refuse(&id, -32600, &message).await;
                        return;
                    }
                    Err(WriterError::Io(error)) => {
                        eprintln!("fake-codex: the thread's writer lock: {error}");
                    }
                }
                self.thread = Some(thread);
                let result = if method == "thread/start" {
                    self.thread_result(params)
                } else {
                    self.resume_result(params)
                };
                self.respond(&id, result).await;
                if method == "thread/start" {
                    let thread = self.thread_value();
                    self.notify("thread/started", json!({ "thread": thread }))
                        .await;
                }
            }
            "thread/list" => {
                let threads: Vec<Value> = self
                    .chats
                    .iter()
                    .map(|chat| self.past_thread(chat))
                    .collect();
                self.respond(&id, json!({"data": threads, "nextCursor": null}))
                    .await;
            }
            "thread/fork" => {
                let wanted = params["threadId"].as_str().unwrap_or_default();
                let Some(chat) = self.chats.iter().find(|chat| chat.session == wanted) else {
                    let message = format!("no rollout found for thread id {wanted}");
                    return self.refuse(&id, -32600, &message).await;
                };
                self.name = Some(chat.title.clone());
                self.copied = Some(chat.clone());
                if let Some(cwd) = params["cwd"].as_str() {
                    self.cwd = cwd.to_owned();
                }
                self.thread = Some(uuid::Uuid::new_v4().to_string());
                let mut result = self.thread_result(params);
                result["thread"]["forkedFromId"] = json!(wanted);
                self.respond(&id, result).await;
            }
            "thread/turns/list" | "thread/items/list" => {
                let Some(chat) = self.copied.clone() else {
                    return self.refuse(&id, -32600, "thread not loaded").await;
                };
                crate::script::released(&chat).await;
                let page = if method == "thread/turns/list" {
                    json!({"data": past_turns(&chat), "nextCursor": null})
                } else {
                    // A page a turn, so a host reads more than one.
                    let turn: usize = params["cursor"]
                        .as_str()
                        .and_then(|cursor| cursor.parse().ok())
                        .unwrap_or_default();
                    let next = (turn + 1 < chat.turns.len()).then(|| (turn + 1).to_string());
                    json!({"data": past_items(&chat, turn), "nextCursor": next})
                };
                self.respond(&id, page).await;
            }
            // A subagent takes input only from its parent's model.
            "turn/start"
                if params["threadId"]
                    .as_str()
                    .is_some_and(|thread| self.children.contains_key(thread)) =>
            {
                self.refuse(&id, -32600, CHILD_INPUT_REFUSED).await
            }
            "turn/start" => {
                if self.turn.is_some() {
                    self.refuse(&id, -32600, "a turn is already running").await;
                } else {
                    self.starts.push_back((id, params.clone()));
                }
            }
            "turn/steer" => {
                let expected = params["expectedTurnId"].as_str();
                match self.turn.clone() {
                    Some(turn) if expected.is_none_or(|expected| expected == turn) => {
                        self.told = true;
                        self.respond(&id, json!({ "turnId": turn })).await;
                        self.user_message(&turn, params).await;
                    }
                    _ => self.refuse(&id, -32600, "no active turn to steer").await,
                }
            }
            // A subagent's turn ends interrupted; what it was running runs
            // on, and its parent goes on waiting, as Codex 0.166.0 does.
            "turn/interrupt"
                if params["threadId"]
                    .as_str()
                    .is_some_and(|thread| self.children.contains_key(thread)) =>
            {
                let thread = params["threadId"].as_str().unwrap_or_default().to_owned();
                if self
                    .children
                    .get(&thread)
                    .is_some_and(|child| child.turn.is_some())
                {
                    self.interrupted_children.insert(thread);
                }
                self.respond(&id, json!({})).await;
            }
            "turn/interrupt" => {
                if self.turn.is_some() {
                    self.interrupted = true;
                }
                self.respond(&id, json!({})).await;
            }
            // Drained by a running turn, held for the next by an idle one;
            // either way nothing is reported.
            "thread/inject_items" => {
                self.told |= self.turn.is_some();
                self.respond(&id, json!({})).await
            }
            // Each thread lists its own: a subagent's commands under its
            // thread, not the agent's.
            "thread/backgroundTerminals/list" => {
                let asked = params["threadId"].as_str().map(str::to_owned);
                let data: Vec<Value> = self
                    .terminals
                    .iter()
                    .filter(|(thread, _, _)| asked.as_ref().is_none_or(|asked| asked == thread))
                    .map(|(_, _, item)| {
                        json!({
                            "itemId": item["id"], "processId": item["processId"],
                            "command": item["command"], "cwd": item["cwd"],
                            "cpuPercent": null, "osPid": null, "rssKb": null,
                        })
                    })
                    .collect();
                self.respond(&id, json!({ "data": data, "nextCursor": null }))
                    .await;
            }
            // Codex ends the command by its process id; the command's item
            // completes as one killed does.
            "thread/backgroundTerminals/terminate" => {
                let at = self
                    .terminals
                    .iter()
                    .position(|(_, _, item)| item["processId"] == params["processId"]);
                self.respond(&id, json!({ "terminated": at.is_some() }))
                    .await;
                if let Some(at) = at {
                    let (thread, turn, mut item) = self.terminals.remove(at);
                    item["status"] = json!("failed");
                    item["exitCode"] = json!(143);
                    item["durationMs"] = json!(0);
                    item["aggregatedOutput"] = json!("");
                    let speaking = self.speaking.replace(thread);
                    self.item(&turn, "item/completed", &item).await;
                    self.speaking = speaking;
                }
            }
            // A subagent's thread reads back as Codex's does: its nickname,
            // its parent, and that it takes no direct input.
            "thread/read"
                if params["threadId"]
                    .as_str()
                    .is_some_and(|thread| self.children.contains_key(thread)) =>
            {
                let thread = params["threadId"].as_str().unwrap_or_default().to_owned();
                let child = self.child_value(&thread);
                self.respond(&id, json!({ "readState": null, "thread": child }))
                    .await;
                self.children_read.insert(thread);
            }
            "thread/read" if self.thread.as_deref() == params["threadId"].as_str() => {
                let thread = self.thread_value();
                let read_state = json!({
                    "firstUnread": null,
                    "revision": format!("initial:{}", self.thread_id()),
                });
                self.respond(&id, json!({ "readState": read_state, "thread": thread }))
                    .await;
            }
            "thread/compact/start" => {
                self.respond(&id, json!({})).await;
                self.compact().await;
            }
            "thread/name/set" => {
                self.respond(&id, json!({})).await;
                self.name = params["name"].as_str().map(str::to_owned);
                let thread = self.thread_id();
                self.notify(
                    "thread/name/updated",
                    json!({ "threadId": thread, "threadName": params["name"] }),
                )
                .await;
            }
            // One page: the shapes codex-cli 0.157.0 answers with, the
            // fields no host reads left out.
            "model/list" => {
                let data = self
                    .models
                    .iter()
                    .map(|model| {
                        json!({
                            "id": model.value,
                            "model": model.value,
                            "displayName": model.display_name(),
                            "description": model.description,
                            "hidden": false,
                            "supportedReasoningEfforts": model
                                .efforts
                                .iter()
                                .map(|effort| json!({ "reasoningEffort": effort, "description": "" }))
                                .collect::<Vec<_>>(),
                            // Codex always names one.
                            "defaultReasoningEffort": model
                                .default_effort
                                .as_deref()
                                .or(model.efforts.first().map(String::as_str))
                                .unwrap_or("medium"),
                            "isDefault": model.value == self.model,
                        })
                    })
                    .collect::<Vec<_>>();
                self.respond(&id, json!({ "data": data, "nextCursor": null }))
                    .await
            }
            "skills/list" => {
                let skills = self
                    .skills
                    .iter()
                    .map(|skill| {
                        json!({
                            "name": skill.name,
                            "description": skill.description,
                            "path": format!("{}/.codex/skills/{}/SKILL.md", self.cwd, skill.name),
                            "scope": "user",
                            "enabled": true,
                            "pluginId": null,
                        })
                    })
                    .collect::<Vec<_>>();
                let folder = json!({ "cwd": self.cwd, "skills": skills, "errors": [] });
                self.respond(&id, json!({ "data": [folder] })).await
            }
            "account/read" => {
                let account = if self.signed_out {
                    Value::Null
                } else {
                    json!({
                        "type": "chatgpt",
                        "planType": "pro",
                        "email": self.account.email,
                    })
                };
                self.respond(
                    &id,
                    json!({ "account": account, "requiresOpenaiAuth": true }),
                )
                .await
            }
            "account/rateLimits/read" => {
                let limits = self.listed_limits();
                self.respond(&id, limits).await
            }
            "account/rateLimitResetCredit/consume" => {
                let key = params["idempotencyKey"].as_str().unwrap_or_default();
                let credit = params["creditId"].as_str().unwrap_or_default();
                let redeemed = self.redeemed.read();
                let outcome = if redeemed.iter().any(|(_, by)| by == key) {
                    "alreadyRedeemed"
                } else if redeemed.iter().any(|(gone, _)| gone == credit)
                    || !self.account.resets.iter().any(|held| held == credit)
                {
                    "noCredit"
                } else {
                    self.redeemed.add(credit, key);
                    "reset"
                };
                self.respond(&id, json!({ "outcome": outcome })).await
            }
            other => {
                self.refuse(&id, -32601, &format!("method not found: {other}"))
                    .await
            }
        }
    }

    fn thread_result(&self, params: &Value) -> Value {
        json!({
            "activePermissionProfile": null,
            "approvalPolicy": params["approvalPolicy"].as_str().unwrap_or("on-request"),
            "approvalsReviewer": params["approvalsReviewer"].as_str().unwrap_or("user"),
            "cwd": self.cwd,
            "disabledPluginIds": [],
            "instructionSources": [],
            "model": self.model,
            "modelProvider": "openai",
            "multiAgentMode": "explicitRequestOnly",
            "reasoningEffort": null,
            "runtimeWorkspaceRoots": [self.cwd],
            "sandbox": {
                "excludeSlashTmp": false,
                "excludeTmpdirEnvVar": false,
                "networkAccess": false,
                "type": "workspaceWrite",
                "writableRoots": [],
            },
            "serviceTier": null,
            "thread": self.thread_value(),
        })
    }

    /// Codex 0.166.0 answers a resume as it answers a start, with the
    /// cursors that page the thread's history back, its collaboration mode
    /// and its reasoning effort besides.
    fn resume_result(&self, params: &Value) -> Value {
        let mut result = self.thread_result(params);
        let thread = self.thread_id();
        let cursor = |scope: &str, ordinal: u64| {
            json!({
                "requestedThreadId": thread,
                "rolloutOrdinal": ordinal,
                "includeAnchor": true,
                "scope": {"kind": scope},
            })
            .to_string()
        };
        result["initialTurnsPage"] = Value::Null;
        result["itemsBackwardsCursor"] = json!(cursor("itemsByCreatedAtOrdinal", 1));
        result["turnsBackwardsCursor"] = json!(cursor("turns", 1));
        result["reasoningEffort"] = json!("medium");
        result["thread"]["reasoningEffort"] = json!("medium");
        result["collaborationMode"] = json!({
            "mode": "default",
            "settings": {
                "developer_instructions": null,
                "model": self.model,
                "reasoning_effort": "medium",
            },
        });
        result
    }

    fn thread_value(&self) -> Value {
        let now = now_ms() / 1000;
        let thread = self.thread_id();
        json!({
            "agentNickname": null,
            "agentRole": null,
            "canAcceptDirectInput": true,
            "cliVersion": VERSION,
            "createdAt": now,
            "cwd": self.cwd,
            "daybreakEnabled": null,
            "environments": [{
                "cwd": self.cwd,
                "environmentId": "local",
                "runtimeWorkspaceRoots": [self.cwd],
            }],
            "ephemeral": false,
            "extra": null,
            "forkedFromId": null,
            "gitInfo": null,
            "historyMode": "paginated",
            "id": thread,
            "model": self.model,
            "modelProvider": "openai",
            "name": self.name,
            "originator": "fake-codex",
            "parentThreadId": null,
            "path": format!("{}/.codex/sessions/{thread}.jsonl", self.cwd),
            "preview": "",
            "projectId": null,
            "reasoningEffort": null,
            "recencyAt": now,
            "section": null,
            "sectionEnteredAt": null,
            "sessionId": thread,
            "source": "vscode",
            "status": { "type": "idle" },
            "threadSource": null,
            "turns": [],
            "updatedAt": now,
        })
    }

    /// A chat Codex already has, as `thread/list` lists it.
    fn past_thread(&self, chat: &PastChat) -> Value {
        let mut value = self.thread_value();
        let originator = if chat.originator.is_empty() {
            "codex_cli_rs"
        } else {
            &chat.originator
        };
        for (key, field) in [
            ("id", json!(chat.session)),
            ("sessionId", json!(chat.session)),
            ("cwd", json!(chat.folder)),
            ("name", json!(chat.title)),
            ("originator", json!(originator)),
            ("source", json!("cli")),
            ("updatedAt", json!(chat.last_used_at_ms / 1000)),
            ("status", json!({ "type": "notLoaded" })),
        ] {
            value[key] = field;
        }
        value
    }

    /// A subagent's thread as `thread/read` answers it.
    fn child_value(&self, thread: &str) -> Value {
        let parent = self.thread_id();
        let nickname = self
            .children
            .get(thread)
            .map(|child| child.nickname.clone())
            .unwrap_or_default();
        let mut value = self.thread_value();
        let status = if self
            .children
            .get(thread)
            .is_some_and(|child| child.turn.is_some())
        {
            json!({ "type": "active", "activeFlags": [] })
        } else {
            json!({ "type": "idle" })
        };
        for (key, field) in [
            ("id", json!(thread)),
            ("agentNickname", json!(nickname)),
            ("canAcceptDirectInput", json!(false)),
            ("forkedFromId", json!(parent)),
            ("name", Value::Null),
            ("parentThreadId", json!(parent)),
            (
                "path",
                json!(format!("{}/.codex/sessions/{thread}.jsonl", self.cwd)),
            ),
            ("sessionId", json!(parent)),
            (
                "source",
                json!({ "subAgent": { "thread_spawn": {
                    "agent_nickname": nickname,
                    "agent_path": child_path(&nickname),
                    "agent_role": null,
                    "depth": 1,
                    "parent_thread_id": parent,
                }}}),
            ),
            ("status", status),
            ("threadSource", json!("subagent")),
        ] {
            value[key] = field;
        }
        value
    }

    fn turn_value(&self, turn: &str, status: &str, items: Vec<Value>) -> Value {
        let done = status != "inProgress";
        json!({
            "completedAt": if done { json!(now_ms() / 1000) } else { Value::Null },
            "durationMs": if done { json!(1) } else { Value::Null },
            "error": null,
            "id": turn,
            "items": items,
            "itemsView": if done && status == "completed" { "summary" } else { "notLoaded" },
            "rootTurnId": turn,
            "startedAt": now_ms() / 1000,
            "status": status,
        })
    }

    fn item_id(&mut self, prefix: &str) -> String {
        self.next_item += 1;
        crate::claude::support::numbered(prefix, self.next_item)
    }

    /// Reports an item started or completed, with the times Codex 0.166
    /// puts on the item itself.
    async fn item(&mut self, turn: &str, phase: &str, item: &Value) {
        let thread = self.on_thread();
        let mut item = item.clone();
        let started = item["startedAtMs"].as_i64().unwrap_or_else(now_ms);
        item["startedAtMs"] = json!(started);
        let mut params = json!({ "threadId": thread, "turnId": turn });
        if phase == "item/started" {
            item["completedAtMs"] = Value::Null;
            params["startedAtMs"] = json!(now_ms());
        } else {
            item["completedAtMs"] = json!(now_ms());
            params["completedAtMs"] = json!(now_ms());
        }
        params["item"] = item;
        self.notify(phase, params).await;
    }

    /// The user message a turn start or steer reports, echoing the client
    /// message id it was sent with, as Codex does.
    async fn user_message(&mut self, turn: &str, params: &Value) {
        let content: Vec<Value> = params["input"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|part| {
                let mut part = part.clone();
                if part.get("text_elements").is_none() && part["type"] == "text" {
                    part["text_elements"] = json!([]);
                }
                part
            })
            .collect();
        if content.is_empty() {
            return;
        }
        let item = json!({
            "clientId": params["clientUserMessageId"].as_str(),
            "content": content,
            "id": self.item_id("user_"),
            "type": "userMessage",
        });
        self.item(turn, "item/started", &item).await;
        self.item(turn, "item/completed", &item).await;
    }

    async fn status(&mut self, active: Option<&[&str]>) {
        let status = match active {
            Some(flags) => json!({ "type": "active", "activeFlags": flags }),
            None => json!({ "type": "idle" }),
        };
        let thread = self.on_thread();
        self.notify(
            "thread/status/changed",
            json!({ "status": status, "threadId": thread }),
        )
        .await;
    }

    async fn compact(&mut self) {
        let turn = uuid::Uuid::new_v4().to_string();
        let thread = self.thread_id();
        self.status(Some(&[])).await;
        let started = self.turn_value(&turn, "inProgress", vec![]);
        self.notify(
            "turn/started",
            json!({ "threadId": thread, "turn": started }),
        )
        .await;
        let item = json!({ "id": self.item_id("compact_"), "type": "contextCompaction" });
        self.item(&turn, "item/started", &item).await;
        self.item(&turn, "item/completed", &item).await;
        self.status(None).await;
        let mut done = self.turn_value(&turn, "completed", vec![]);
        done["itemsView"] = json!("notLoaded");
        self.notify(
            "turn/completed",
            json!({ "threadId": thread, "turn": done }),
        )
        .await;
    }

    /// Run a turn. `Some(code)` ends the process.
    async fn run_turn(&mut self, id: Value, params: Value) -> Option<i32> {
        let turn = uuid::Uuid::new_v4().to_string();
        let thread = self.thread_id();
        self.turn = Some(turn.clone());
        self.interrupted = false;
        self.last_message = None;
        if let Some(mode) = params
            .get("collaborationMode")
            .filter(|mode| !mode.is_null())
        {
            self.settings(mode).await;
        }
        let started = self.turn_value(&turn, "inProgress", vec![]);
        let mut response = started.clone();
        response["startedAt"] = Value::Null;
        self.respond(&id, json!({ "turn": response })).await;
        self.status(Some(&[])).await;
        self.notify(
            "turn/started",
            json!({ "threadId": thread, "turn": started }),
        )
        .await;
        self.user_message(&turn, &params).await;
        let exit = loop {
            self.drain().await;
            if self.interrupted {
                break None;
            }
            let Some(step) = crate::script::next_step(&mut self.steps) else {
                break None;
            };
            match step {
                Step::Text { chunks } => self.text(&turn, &chunks).await,
                Step::Thinking { text } => self.reasoning(&turn, &text).await,
                Step::Tool(tool) => self.tool(&turn, &tool, None).await,
                Step::Ask(ask) => self.ask(&turn, ask).await,
                Step::WaitFor { path } => {
                    while !path.exists() && !self.interrupted {
                        self.pump().await;
                    }
                }
                Step::Spawn { command } => crate::script::spawn_detached(&command),
                Step::Pause { ms } => {
                    let until = tokio::time::Instant::now() + std::time::Duration::from_millis(ms);
                    while tokio::time::Instant::now() < until && !self.interrupted {
                        self.pump().await;
                    }
                }
                Step::TurnEnd => break None,
                Step::Exit { code } => break Some(code),
                Step::Usage(usage) => self.rate_limits(&usage).await,
                Step::AuthFailed { message } => {
                    self.unauthorized(&turn, &message).await;
                    let mut failed = self.turn_value(&turn, "failed", vec![]);
                    failed["error"] = json!({
                        "additionalDetails": null,
                        "codexErrorInfo": "other",
                        "message": message,
                        "misalignment": null,
                    });
                    self.status(None).await;
                    self.notify(
                        "turn/completed",
                        json!({ "threadId": thread, "turn": failed }),
                    )
                    .await;
                    self.turn = None;
                    return None;
                }
                Step::Repeat { .. } => unreachable!("next_step unrolls repeats"),
                Step::Subagents { agents } => self.subagents(&turn, agents).await,
                Step::Call(_)
                | Step::ToolServer(_)
                | Step::Context { .. }
                | Step::Title { .. }
                | Step::Stop { .. } => unreachable!("refused when the script loaded"),
            }
        };
        if exit.is_some() {
            return exit;
        }
        let status = if self.interrupted {
            while let Some(step) = crate::script::next_step(&mut self.steps) {
                if step == Step::TurnEnd {
                    break;
                }
            }
            "interrupted"
        } else {
            let usage = self.token_usage(&thread);
            self.notify(
                "thread/tokenUsage/updated",
                json!({ "threadId": thread, "turnId": turn, "tokenUsage": usage }),
            )
            .await;
            "completed"
        };
        self.status(None).await;
        let items = if status == "completed" {
            self.last_message.clone().into_iter().collect()
        } else {
            vec![]
        };
        let done = self.turn_value(&turn, status, items);
        self.notify(
            "turn/completed",
            json!({ "threadId": thread, "turn": done }),
        )
        .await;
        self.turn = None;
        None
    }

    /// Subagents started together and waited for, as Codex runs them: each
    /// in a child thread its items and asks name, started on the parent by
    /// a `subAgentActivity` item, the parent holding a `wait` until the last
    /// has ended. Their steps take turns, one each, so their items
    /// interleave. A child the host interrupts ends its turn
    /// interrupted with nothing said on the parent, and what it left
    /// running runs on; the parent's wait then holds until the host steers
    /// or injects into its turn, as Codex 0.166.0's parent waits on.
    async fn subagents(&mut self, turn: &str, agents: Vec<Subagent>) {
        struct Running {
            thread: String,
            turn: String,
            steps: VecDeque<Step>,
            said: Option<Value>,
        }
        let parent = self.thread_id();
        self.told = false;
        let mut running = Vec::new();
        for agent in agents {
            let thread = uuid::Uuid::new_v4().to_string();
            let child_turn = uuid::Uuid::new_v4().to_string();
            let nickname = agent
                .nickname
                .clone()
                .unwrap_or_else(|| NICKNAMES[self.children.len() % NICKNAMES.len()].to_owned());
            let started = json!({
                "agentPath": child_path(&nickname),
                "agentThreadId": thread,
                "id": self.item_id("call_"),
                "kind": "started",
                "model": self.model,
                "reasoningEffort": "low",
                "type": "subAgentActivity",
            });
            self.children.insert(
                thread.clone(),
                ChildThread {
                    nickname,
                    turn: Some(child_turn.clone()),
                },
            );
            // Codex reports the child's thread idle as the spawn makes it,
            // then active as its turn starts.
            self.item(turn, "item/started", &started).await;
            self.speaking = Some(thread.clone());
            self.status(None).await;
            self.speaking = None;
            self.item(turn, "item/completed", &started).await;
            // Read as the spawn completes, the nickname's answer comes
            // before the child's turn starts.
            if agent.await_read {
                while !self.eof && !self.children_read.contains(&thread) {
                    let event = self.events.recv().await;
                    self.receive(event).await;
                }
            }
            self.speaking = Some(thread.clone());
            self.status(Some(&[])).await;
            let mut value = self.turn_value(&child_turn, "inProgress", vec![]);
            value["rootTurnId"] = json!(turn);
            self.notify("turn/started", json!({ "threadId": thread, "turn": value }))
                .await;
            self.speaking = None;
            let mut steps = VecDeque::from(agent.steps);
            if steps.is_empty() {
                steps.push_back(Step::Text {
                    chunks: vec![format!("Done: {}", agent.task)],
                });
            }
            running.push(Running {
                thread,
                turn: child_turn,
                steps,
                said: None,
            });
        }
        let mut wait = json!({
            "agentsStates": {},
            "id": self.item_id("call_"),
            "model": null,
            "prompt": null,
            "reasoningEffort": null,
            "receiverThreadIds": [],
            "senderThreadId": parent,
            "status": "inProgress",
            "tool": "wait",
            "type": "collabAgentToolCall",
        });
        self.item(turn, "item/started", &wait).await;
        let mut stopped = false;
        while !running.is_empty() && !self.interrupted {
            let mut at = 0;
            while at < running.len() && !self.interrupted {
                self.drain().await;
                let thread = running[at].thread.clone();
                let interrupted = self.interrupted_children.remove(&thread);
                let step = if interrupted {
                    None
                } else {
                    crate::script::next_step(&mut running[at].steps)
                };
                let Some(step) = step else {
                    let child = running.remove(at);
                    stopped |= interrupted;
                    let status = if interrupted {
                        "interrupted"
                    } else {
                        "completed"
                    };
                    self.child_ended(turn, &child.thread, &child.turn, status, child.said)
                        .await;
                    continue;
                };
                let child_turn = running[at].turn.clone();
                let parents = self.last_message.take();
                self.speaking = Some(thread);
                self.child_step(&child_turn, step).await;
                self.speaking = None;
                if let Some(said) = std::mem::replace(&mut self.last_message, parents) {
                    running[at].said = Some(said);
                }
                at += 1;
            }
        }
        // The parent's own turn was interrupted: its children end with it.
        for child in running {
            self.child_ended(turn, &child.thread, &child.turn, "interrupted", None)
                .await;
        }
        while stopped && !self.told && !self.interrupted && !self.eof {
            self.pump().await;
        }
        wait["status"] = json!("completed");
        self.item(turn, "item/completed", &wait).await;
    }

    /// One step of a subagent, on its thread.
    async fn child_step(&mut self, turn: &str, step: Step) {
        match step {
            Step::Text { chunks } => self.text(turn, &chunks).await,
            Step::Thinking { text } => self.reasoning(turn, &text).await,
            Step::Tool(tool) => self.tool(turn, &tool, None).await,
            Step::Ask(ask) => self.ask(turn, ask).await,
            Step::WaitFor { path } => {
                while !path.exists() && !self.stopping() {
                    self.pump().await;
                }
            }
            Step::Pause { ms } => {
                let until = tokio::time::Instant::now() + std::time::Duration::from_millis(ms);
                while tokio::time::Instant::now() < until && !self.stopping() {
                    self.pump().await;
                }
            }
            Step::Spawn { command } => crate::script::spawn_detached(&command),
            // Refused when the script loaded.
            Step::TurnEnd
            | Step::Exit { .. }
            | Step::Usage(_)
            | Step::AuthFailed { .. }
            | Step::Repeat { .. }
            | Step::Subagents { .. }
            | Step::Call(_)
            | Step::ToolServer(_)
            | Step::Context { .. }
            | Step::Title { .. }
            | Step::Stop { .. } => {}
        }
    }

    /// The turn playing now was interrupted: the agent's own, or the
    /// subagent's whose step plays.
    fn stopping(&self) -> bool {
        self.interrupted
            || self
                .speaking
                .as_ref()
                .is_some_and(|thread| self.interrupted_children.contains(thread))
    }

    /// A subagent's turn ends with `status`. One that finished is reported
    /// on the parent around its turn's end, as Codex does; one interrupted
    /// is not.
    async fn child_ended(
        &mut self,
        turn: &str,
        thread: &str,
        child_turn: &str,
        status: &str,
        said: Option<Value>,
    ) {
        let completed = status == "completed";
        let activity = json!({
            "agentPath": child_path(
                &self.children.get(thread).map(|child| child.nickname.clone()).unwrap_or_default()
            ),
            "agentThreadId": thread,
            "id": format!("subagent-completed-{child_turn}"),
            "kind": "completed",
            "model": null,
            "reasoningEffort": null,
            "type": "subAgentActivity",
        });
        if completed {
            self.item(turn, "item/started", &activity).await;
        }
        self.speaking = Some(thread.to_owned());
        self.status(None).await;
        let items = if completed {
            said.into_iter().collect()
        } else {
            vec![]
        };
        let mut done = self.turn_value(child_turn, status, items);
        done["rootTurnId"] = json!(turn);
        self.notify(
            "turn/completed",
            json!({ "threadId": thread, "turn": done }),
        )
        .await;
        self.speaking = None;
        if let Some(child) = self.children.get_mut(thread) {
            child.turn = None;
        }
        if completed {
            self.item(turn, "item/completed", &activity).await;
        }
    }

    /// A turn that names a collaboration mode changes the thread's settings
    /// first, and Codex reports the settings it now runs with.
    async fn settings(&mut self, mode: &Value) {
        let mut mode = mode.clone();
        if mode["settings"]["developer_instructions"].is_null() {
            mode["settings"]["developer_instructions"] = json!("# Plan Mode (scripted)\n");
        }
        let thread = self.thread_id();
        let settings = json!({
            "activePermissionProfile": null,
            "approvalPolicy": "never",
            "approvalsReviewer": "user",
            "collaborationMode": mode,
            "cwd": self.cwd,
            "disabledPluginIds": [],
            "effort": null,
            "model": self.model,
            "modelProvider": "openai",
            "multiAgentMode": "explicitRequestOnly",
            "personality": null,
            "sandboxPolicy": {
                "excludeSlashTmp": false,
                "excludeTmpdirEnvVar": false,
                "networkAccess": false,
                "type": "workspaceWrite",
                "writableRoots": [],
            },
            "serviceTier": null,
            "summary": null,
        });
        self.notify(
            "thread/settings/updated",
            json!({ "threadId": thread, "threadSettings": settings }),
        )
        .await;
    }

    /// Reasoning with its summary streamed as one part.
    async fn reasoning(&mut self, turn: &str, text: &str) {
        let id = self.item_id("rs_");
        let thread = self.on_thread();
        let mut item = json!({ "content": [], "id": id, "summary": [], "type": "reasoning" });
        self.item(turn, "item/started", &item).await;
        let at = json!({ "itemId": id, "summaryIndex": 0, "threadId": thread, "turnId": turn });
        self.notify("item/reasoning/summaryPartAdded", at.clone())
            .await;
        let mut delta = at;
        delta["delta"] = json!(text);
        self.notify("item/reasoning/summaryTextDelta", delta).await;
        item["summary"] = json!([text]);
        self.item(turn, "item/completed", &item).await;
    }

    /// What the turn that just completed on `thread` spent, and the thread
    /// with it.
    fn token_usage(&mut self, thread: &str) -> Value {
        let turns = self.spent.entry(thread.to_owned()).or_default();
        *turns += 1;
        let spent = self.account.tokens.unwrap_or(crate::script::TurnTokens {
            input: 1,
            output: 1,
            ..Default::default()
        });
        let tally = |turns: i64| {
            let of = |tokens: u64| tokens as i64 * turns;
            let input = of(spent.input + spent.cache_read + spent.cache_write);
            json!({
                "cachedInputTokens": of(spent.cache_read),
                "cacheWriteInputTokens": of(spent.cache_write),
                "inputTokens": input,
                "outputTokens": of(spent.output),
                "reasoningOutputTokens": of(spent.thinking),
                "totalTokens": input + of(spent.output),
            })
        };
        json!({ "last": tally(1), "total": tally(*turns), "modelContextWindow": 258400 })
    }

    /// Every window and the resets left, as Codex lists them when asked; a
    /// redeemed reset emptied the windows.
    fn listed_limits(&self) -> Value {
        let now = now_ms() / 1000;
        let redeemed = self.redeemed.read();
        let window = |name: &str| {
            let listed = self
                .account
                .limits
                .iter()
                .find(|window| window.name == name);
            listed.map_or(Value::Null, |window| {
                let minutes = if name == "five_hour" { 300 } else { 10080 };
                let used = match redeemed.is_empty() {
                    true => window.used_percent.round() as i64,
                    false => 0,
                };
                json!({
                    "resetsAt": now + window.resets_in_s.unwrap_or(minutes * 60),
                    "usedPercent": used,
                    "windowDurationMins": minutes,
                })
            })
        };
        let limits = json!({
            "credits": { "balance": "0", "hasCredits": false, "unlimited": false },
            "individualLimit": null,
            "limitId": "codex",
            "limitName": null,
            "normalModelSlug": null,
            "planType": "pro",
            "primary": window("five_hour"),
            "rateLimitReachedType": null,
            "secondary": window("seven_day"),
            "spendControlReached": false,
        });
        let left: Vec<Value> = self
            .account
            .resets
            .iter()
            .filter(|id| !redeemed.iter().any(|(gone, _)| gone == *id))
            .map(|id| {
                json!({
                    "id": id,
                    "resetType": "codexRateLimits",
                    "status": "available",
                    "grantedAt": now,
                    "expiresAt": now + 30 * 86400,
                    "title": "Full reset (Weekly + 5 hr)",
                    "description": "A free reset.",
                })
            })
            .collect();
        json!({
            "ordinaryUsageAllowed": true,
            "rateLimits": limits,
            "rateLimitsByLimitId": { "codex": limits },
            "rateLimitResetCredits": { "availableCount": left.len(), "credits": left },
            "accountId": null,
            "rateLimitUpsell": null,
        })
    }

    /// The account's usage limits, as Codex reports them between items:
    /// the first window as its primary, the second as its secondary.
    async fn rate_limits(&mut self, usage: &crate::script::Usage) {
        let now = now_ms() / 1000;
        let window = |at: usize| {
            usage.windows.get(at).map_or(Value::Null, |window| {
                json!({
                    "resetsAt": now + window.resets_in_s,
                    "usedPercent": window.used_percent.round() as i64,
                    "windowDurationMins": if window.name == "five_hour" { 300 } else { 10080 },
                })
            })
        };
        let reached = (usage.status == "rejected").then_some("primary");
        self.notify(
            "account/rateLimits/updated",
            json!({ "rateLimits": {
                "credits": { "balance": "0", "hasCredits": false, "unlimited": false },
                "individualLimit": null,
                "limitId": "codex",
                "limitName": null,
                "normalModelSlug": null,
                "planType": "pro",
                "primary": window(0),
                "rateLimitReachedType": reached,
                "secondary": window(1),
                "spendControlReached": null,
            }}),
        )
        .await;
    }

    /// A refused credential, as Codex reports it: reconnects that fail with
    /// 401, the thread's system error, and the error that ends the turn.
    async fn unauthorized(&mut self, turn: &str, message: &str) {
        let thread = self.thread_id();
        for attempt in 1..=2 {
            self.notify(
                "error",
                json!({
                    "error": {
                        "additionalDetails": message,
                        "codexErrorInfo": { "responseStreamDisconnected": { "httpStatusCode": 401 } },
                        "message": format!("Reconnecting... {attempt}/5"),
                        "misalignment": null,
                    },
                    "threadId": thread,
                    "turnId": turn,
                    "willRetry": true,
                }),
            )
            .await;
        }
        self.notify(
            "thread/status/changed",
            json!({ "status": { "type": "systemError" }, "threadId": thread }),
        )
        .await;
        self.notify(
            "error",
            json!({
                "error": {
                    "additionalDetails": null,
                    "codexErrorInfo": "other",
                    "message": message,
                    "misalignment": null,
                },
                "threadId": thread,
                "turnId": turn,
                "willRetry": false,
            }),
        )
        .await;
    }

    async fn text(&mut self, turn: &str, chunks: &[String]) {
        let id = self.item_id("msg_");
        let thread = self.on_thread();
        let mut item = json!({
            "delivery": null,
            "id": id,
            "memoryCitation": null,
            "phase": "final_answer",
            "questions": null,
            "text": "",
            "type": "agentMessage",
        });
        self.item(turn, "item/started", &item).await;
        for (at, chunk) in chunks.iter().enumerate() {
            if at > 0 && self.chunk_ms > 0 {
                let until =
                    tokio::time::Instant::now() + std::time::Duration::from_millis(self.chunk_ms);
                while tokio::time::Instant::now() < until && !self.stopping() {
                    self.pump().await;
                }
            }
            self.notify(
                "item/agentMessage/delta",
                json!({ "delta": chunk, "itemId": id, "threadId": thread, "turnId": turn }),
            )
            .await;
        }
        item["text"] = json!(chunks.concat());
        self.item(turn, "item/completed", &item).await;
        self.last_message = Some(item);
    }

    /// Send a server request and wait for its answer, or the turn's end.
    async fn request(&mut self, method: &str, params: Value) -> Option<Value> {
        let id = self.next_request;
        self.next_request += 1;
        self.pending.insert(id.to_string());
        self.send(json!({ "id": id, "method": method, "params": params }))
            .await;
        let answer = loop {
            if let Some(answer) = self.answers.remove(&id.to_string()) {
                break Some(answer);
            }
            if self.stopping() || self.eof {
                break None;
            }
            self.pump().await;
        };
        self.pending.remove(&id.to_string());
        let thread = self.on_thread();
        self.notify(
            "serverRequest/resolved",
            json!({ "requestId": id, "threadId": thread }),
        )
        .await;
        answer
    }

    /// A call: a command, or a file change when named `apply_patch`. With
    /// `approval` the call waits for the host's decision first.
    async fn tool(&mut self, turn: &str, tool: &Tool, approval: Option<()>) {
        let thread = self.on_thread();
        if let Some((server, name)) = tool
            .name
            .as_deref()
            .and_then(crate::mcp::ToolServers::split)
            && self.servers.configures(server)
        {
            let (server, name) = (server.to_owned(), name.to_owned());
            return self.server_tool(turn, &server, &name, tool).await;
        }
        if tool.name.as_deref() == Some("apply_patch") {
            let id = self.item_id("patch_");
            let changes = tool.input.clone().unwrap_or_else(|| {
                json!([{
                    "diff": "added\n",
                    "kind": { "type": "add" },
                    "path": format!("{}/new.txt", self.cwd),
                }])
            });
            let mut item = json!({
                "changes": changes,
                "id": id,
                "status": "inProgress",
                "type": "fileChange",
            });
            self.item(turn, "item/started", &item).await;
            self.run_tool(tool).await;
            let mut declined = false;
            if approval.is_some() {
                self.status(Some(&["waitingOnApproval"])).await;
                let answer = self
                    .request(
                        "item/fileChange/requestApproval",
                        json!({
                            "grantRoot": null,
                            "itemId": id,
                            "reason": null,
                            "startedAtMs": now_ms(),
                            "threadId": thread,
                            "turnId": turn,
                        }),
                    )
                    .await;
                let Some(answer) = answer else { return };
                self.status(Some(&[])).await;
                declined = !accepted(&answer);
            }
            item["status"] = json!(if declined {
                "declined"
            } else if tool.outcome.error {
                "failed"
            } else {
                "completed"
            });
            if self.edit_files && !declined && !tool.outcome.error {
                add_files(&item["changes"]);
            }
            self.item(turn, "item/completed", &item).await;
            return;
        }
        if tool.name.as_deref() == Some("image_gen") {
            let named = tool.input.as_ref().and_then(|input| input["path"].as_str());
            let path = std::path::Path::new(&self.cwd).join(named.unwrap_or("generated.png"));
            let mut item = json!({
                "id": self.item_id("ig_"),
                "status": "inProgress",
                "type": "imageGeneration",
            });
            self.item(turn, "item/started", &item).await;
            self.run_tool(tool).await;
            item["status"] = json!("completed");
            item["savedPath"] = json!(path);
            self.item(turn, "item/completed", &item).await;
            return;
        }
        let id = self.item_id("exec-");
        let command = tool
            .input
            .as_ref()
            .and_then(|input| input["command"].as_str().map(str::to_owned))
            .unwrap_or_else(|| {
                if tool.is_exploration() {
                    "cat README.md".into()
                } else {
                    "true".into()
                }
            });
        let action = if tool.is_exploration() {
            json!({ "command": command, "name": "README.md", "path": format!("{}/README.md", self.cwd), "type": "read" })
        } else {
            json!({ "command": command, "type": "unknown" })
        };
        let mut item = json!({
            "aggregatedOutput": null,
            "command": format!("/bin/zsh -lc '{command}'"),
            "commandActions": [action],
            "cwd": self.cwd,
            "durationMs": null,
            "exitCode": null,
            "id": id,
            "pluginId": null,
            "processId": null,
            "scriptPath": null,
            "source": "agent",
            "status": "inProgress",
            "type": "commandExecution",
        });
        let background = tool
            .input
            .as_ref()
            .is_some_and(|input| input["run_in_background"] == true);
        if background {
            item["processId"] = json!(format!("{}", 9000 + self.next_item));
            item["source"] = json!("unifiedExecStartup");
        }
        // Codex reports the wait for a command's approval before the call.
        if approval.is_some() {
            self.status(Some(&["waitingOnApproval"])).await;
        }
        self.item(turn, "item/started", &item).await;
        if approval.is_some() {
            let answer = self
                .request(
                    "item/commandExecution/requestApproval",
                    json!({
                        "availableDecisions": ["accept", "acceptForSession", "decline", "cancel"],
                        "command": item["command"],
                        "commandActions": item["commandActions"],
                        "cwd": self.cwd,
                        "environmentId": "local",
                        "itemId": id,
                        "kind": "command",
                        "proposedExecpolicyAmendment": command.split_whitespace().collect::<Vec<_>>(),
                        "reason": tool
                            .input
                            .as_ref()
                            .and_then(|input| input["reason"].as_str())
                            .unwrap_or("The script asks before running this."),
                        "startedAtMs": now_ms(),
                        "threadId": thread,
                        "turnId": turn,
                    }),
                )
                .await;
            let Some(answer) = answer else { return };
            if !accepted(&answer) {
                item["status"] = json!("declined");
                self.item(turn, "item/completed", &item).await;
                self.status(Some(&[])).await;
                return;
            }
            self.status(Some(&[])).await;
        }
        // A command run in the background runs on past its turn, under a
        // process id, until it is terminated.
        if background {
            self.terminals
                .push((self.on_thread(), turn.to_owned(), item));
            return;
        }
        // A command printing in pieces prints them while it runs; any other
        // prints its output once it is done.
        if tool.outcome.pieces.is_some() {
            for piece in tool.outcome.printed() {
                self.notify(
                    "item/commandExecution/outputDelta",
                    json!({ "delta": piece, "itemId": id, "threadId": thread, "turnId": turn }),
                )
                .await;
            }
        }
        let started = std::time::Instant::now();
        self.run_tool(tool).await;
        let output = tool.outcome.text();
        if tool.outcome.pieces.is_none() && !output.is_empty() {
            self.notify(
                "item/commandExecution/outputDelta",
                json!({ "delta": output, "itemId": id, "threadId": thread, "turnId": turn }),
            )
            .await;
        }
        item["aggregatedOutput"] = json!(output);
        item["durationMs"] = json!(started.elapsed().as_millis() as u64);
        item["exitCode"] = json!(if tool.outcome.error { 1 } else { 0 });
        item["status"] = json!(if tool.outcome.error {
            "failed"
        } else {
            "completed"
        });
        self.item(turn, "item/completed", &item).await;
    }

    async fn ask(&mut self, turn: &str, ask: Ask) {
        let thread = self.on_thread();
        match ask {
            Ask::Permission(tool) => self.tool(turn, &tool, Some(())).await,
            Ask::Question { questions } => {
                let item = self.item_id("call_");
                self.status(Some(&["waitingOnUserInput"])).await;
                let answer = self
                    .request(
                        "item/tool/requestUserInput",
                        json!({
                            "autoResolutionMs": null,
                            "isBlocking": true,
                            "itemId": item,
                            "questions": questions.iter().enumerate().map(|(index, q)| question(index, q)).collect::<Vec<_>>(),
                            "threadId": thread,
                            "turnId": turn,
                        }),
                    )
                    .await;
                if answer.is_some() {
                    self.status(Some(&[])).await;
                }
            }
            Ask::Grant { reason, paths } => {
                let item = self.item_id("exec-");
                let permissions = json!({
                    "fileSystem": if paths.is_empty() { Value::Null } else { json!({ "write": paths }) },
                    "network": if paths.is_empty() { json!({ "enabled": true }) } else { Value::Null },
                });
                self.status(Some(&["waitingOnApproval"])).await;
                let answer = self
                    .request(
                        "item/permissions/requestApproval",
                        json!({
                            "cwd": self.cwd,
                            "environmentId": "local",
                            "itemId": item,
                            "permissions": permissions,
                            "reason": reason,
                            "startedAtMs": now_ms(),
                            "threadId": thread,
                            "turnId": turn,
                        }),
                    )
                    .await;
                if answer.is_some() {
                    self.status(Some(&[])).await;
                }
            }
            Ask::Form {
                server,
                message,
                schema,
            } => {
                self.schema = Some(schema);
                let params = json!({
                    "_meta": null,
                    "message": message,
                    "mode": "form",
                    "requestedSchema": crate::script::SCHEMA_SLOT,
                    "serverName": server,
                    "threadId": thread,
                    "turnId": turn,
                });
                self.elicit(turn, &server, params).await;
            }
            Ask::Link {
                server,
                message,
                url,
            } => {
                let params = json!({
                    "_meta": null,
                    "elicitationId": self.item_id("elicit_"),
                    "message": message,
                    "mode": "url",
                    "serverName": server,
                    "threadId": thread,
                    "turnId": turn,
                    "url": url,
                });
                self.elicit(turn, &server, params).await;
            }
            // Codex proposes a plan as an item and ends the turn; the host
            // approves it by starting the next turn out of plan mode.
            Ask::Plan { markdown } => {
                let id = format!("{turn}-plan");
                let mut item = json!({ "id": id, "text": "", "type": "plan" });
                self.item(turn, "item/started", &item).await;
                self.notify(
                    "item/plan/delta",
                    json!({ "delta": markdown, "itemId": id, "threadId": thread, "turnId": turn }),
                )
                .await;
                item["text"] = json!(markdown);
                self.item(turn, "item/completed", &item).await;
            }
        }
    }

    /// A call to a tool server the launch configured, answered by it.
    async fn server_tool(&mut self, turn: &str, server: &str, name: &str, tool: &Tool) {
        let arguments = tool.input.clone().unwrap_or_else(|| json!({}));
        let mut item = json!({
            "appContext": null,
            "arguments": arguments,
            "durationMs": null,
            "error": null,
            "id": self.item_id("exec-"),
            "mcpAppUi": null,
            "pluginId": null,
            "readOnlyHint": null,
            "result": null,
            "server": server,
            "status": "inProgress",
            "tool": name,
            "type": "mcpToolCall",
        });
        self.item(turn, "item/started", &item).await;
        let started = std::time::Instant::now();
        self.run_tool(tool).await;
        let answer = self
            .servers
            .call(server, name, &arguments)
            .await
            .unwrap_or_else(|| Ok(tool.outcome.text()));
        item["durationMs"] = json!(started.elapsed().as_millis() as u64);
        match answer {
            Ok(text) => {
                item["result"] = json!({
                    "_meta": null,
                    "content": [{ "text": text, "type": "text" }],
                    "structuredContent": null,
                });
                item["status"] = json!("completed");
            }
            Err(error) => {
                item["error"] = json!({ "message": error });
                item["status"] = json!("failed");
            }
        }
        self.item(turn, "item/completed", &item).await;
    }

    /// A call held until its file exists keeps taking the host's frames
    /// while it runs; an interrupt of its turn stops waiting for it.
    async fn run_tool(&mut self, tool: &Tool) {
        let until = tool.outcome.until();
        while tokio::time::Instant::now() < until && !self.stopping() {
            self.pump().await;
        }
        let Some(path) = &tool.wait_for else { return };
        while !path.exists() && !self.stopping() {
            self.pump().await;
        }
    }

    /// A tool-server call that asks the host through its server.
    async fn elicit(&mut self, turn: &str, server: &str, params: Value) {
        let mut item = json!({
            "appContext": null,
            "arguments": {},
            "durationMs": null,
            "error": null,
            "id": self.item_id("exec-"),
            "mcpAppUi": null,
            "pluginId": null,
            "readOnlyHint": null,
            "result": null,
            "server": server,
            "status": "inProgress",
            "tool": "ask",
            "type": "mcpToolCall",
        });
        self.item(turn, "item/started", &item).await;
        // Codex asks to allow the call before the server's own ask reaches
        // the host, both as elicitations, on the thread making the call.
        let thread = self.on_thread();
        let approval = json!({
            "_meta": {
                "codex_approval_kind": "mcp_tool_call",
                "persist": ["session", "always"],
                "tool_description": "Ask the operator.",
                "tool_params": {},
                "tool_params_display": [],
            },
            "message": format!("Allow the {server} MCP server to run tool \"ask\"?"),
            "mode": "form",
            "requestedSchema": { "properties": {}, "type": "object" },
            "serverName": server,
            "threadId": thread,
            "turnId": turn,
        });
        self.status(Some(&["waitingOnApproval"])).await;
        let allowed = self
            .request("mcpServer/elicitation/request", approval)
            .await;
        let Some(allowed) = allowed else { return };
        self.status(Some(&[])).await;
        if allowed["result"]["action"] != "accept" {
            item["durationMs"] = json!(0);
            item["error"] = json!({ "message": "user rejected MCP tool call" });
            item["status"] = json!("failed");
            self.item(turn, "item/completed", &item).await;
            return;
        }
        self.status(Some(&["waitingOnApproval"])).await;
        let answer = self.request("mcpServer/elicitation/request", params).await;
        let Some(answer) = answer else { return };
        self.status(Some(&[])).await;
        let action = answer["result"]["action"].as_str().unwrap_or("cancel");
        let mut said = format!("elicitation {action}");
        if let Some(content) = answer["result"].get("content") {
            said.push(' ');
            said.push_str(&content.to_string());
        }
        item["durationMs"] = json!(0);
        item["result"] = json!({
            "_meta": null,
            "content": [{ "text": said, "type": "text" }],
            "structuredContent": null,
        });
        item["status"] = json!("completed");
        self.item(turn, "item/completed", &item).await;
    }
}

/// Where Codex says a subagent runs: a path of its own under `/root`.
/// Each past turn took a minute, the last one ending when the chat was last
/// used.
fn past_started_ms(chat: &PastChat, turn: usize) -> i64 {
    chat.last_used_at_ms - 60_000 * (chat.turns.len() - turn) as i64
}

fn past_turns(chat: &PastChat) -> Vec<Value> {
    (0..chat.turns.len())
        .map(|turn| {
            let started = past_started_ms(chat, turn) / 1000;
            json!({
                "completedAt": started + 60,
                "durationMs": 60_000,
                "error": null,
                "id": format!("past-{turn}"),
                "items": [],
                "itemsView": "notLoaded",
                "startedAt": started,
                "status": "completed",
            })
        })
        .collect()
}

fn past_items(chat: &PastChat, turn: usize) -> Vec<Value> {
    let Some((prompt, reply)) = chat.turns.get(turn) else {
        return Vec::new();
    };
    let started = past_started_ms(chat, turn);
    [
        json!({
            "clientId": null,
            "content": [{"text": prompt, "text_elements": [], "type": "text"}],
            "id": format!("past_user_{turn}"),
            "type": "userMessage",
        }),
        json!({
            "aggregatedOutput": "past output",
            "command": "ls",
            "commandActions": [],
            "cwd": chat.folder,
            "durationMs": 10,
            "exitCode": 0,
            "id": format!("past_command_{turn}"),
            "processId": null,
            "source": "agent",
            "status": "completed",
            "type": "commandExecution",
        }),
        json!({
            "id": format!("past_message_{turn}"),
            "memoryCitation": null,
            "phase": "final_answer",
            "text": reply,
            "type": "agentMessage",
        }),
    ]
    .into_iter()
    .map(|item| {
        json!({
            "completedAtMs": started + 60_000,
            "item": item,
            "startedAtMs": started,
            "turnId": format!("past-{turn}"),
        })
    })
    .collect()
}

fn child_path(nickname: &str) -> String {
    format!("/root/{}", nickname.to_lowercase())
}

fn key(id: &Value) -> String {
    match id {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn accepted(answer: &Value) -> bool {
    matches!(
        answer["result"]["decision"].as_str(),
        Some("accept" | "acceptForSession")
    ) || answer["result"]["decision"].is_object()
}

fn question(index: usize, question: &Question) -> Value {
    // A question with no options is answered in words alone.
    let options: Vec<Value> = question
        .options
        .iter()
        .map(|option| {
            json!({
                "description": option.description(),
                "label": option.label(),
            })
        })
        .collect();
    json!({
        "header": question.header,
        "id": format!("q{index}"),
        "isOther": question.other,
        "isSecret": question.secret,
        "options": options,
        "question": question.question,
    })
}

/// The thread's token tally.
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or_default()
}

/// Writes each file a patch adds, its diff being the new file's text.
fn add_files(changes: &Value) {
    for change in changes.as_array().into_iter().flatten() {
        if change["kind"]["type"] != "add" {
            continue;
        }
        let Some(path) = change["path"].as_str() else {
            continue;
        };
        let path = std::path::Path::new(path);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(error) = std::fs::write(path, change["diff"].as_str().unwrap_or_default()) {
            eprintln!("fake-codex: {}: {error}", path.display());
        }
    }
}

fn reaches_a_limit(steps: &[Step]) -> bool {
    steps.iter().any(|step| match step {
        Step::Usage(usage) => usage.status == "rejected",
        Step::Repeat { steps, .. } => reaches_a_limit(steps),
        _ => false,
    })
}
