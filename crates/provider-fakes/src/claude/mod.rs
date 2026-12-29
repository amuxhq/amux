//! `fake-claude`: Claude (`claude -p`) speaking stream-JSON.
//!
//! Modelled on what Claude Code 2.1.282 and 2.1.283 do on the wire: a user
//! message's `uuid` is echoed on its `isReplay` reflection (with
//! `--replay-user-messages`) and names its `command_lifecycle` frames
//! (queued, started, completed or cancelled); a message written while a turn
//! runs is queued, and folded into that turn at its next tool result, so one
//! `result` closes the turn for all of them.
//! Asks are control requests (`can_use_tool` for permissions, questions and
//! plans, `elicitation` for a tool server's form) that block the turn until
//! the host's control response.
//! Subagents run as 2.1.325 runs one its parent waits on: each streams its
//! own conversation, prompt included, tagged with its id and the call that
//! started it (the frames `forwardSubagentText` asks for), and its end hands
//! its answer back as the call's result. One started in the background
//! (as 2.1.325 starts one unless asked otherwise) returns its call at once,
//! plays its steps while no turn runs, and its notification starts Claude's
//! follow-up turn.

pub mod support;

use std::collections::{BTreeMap, VecDeque};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader, Stdout};
use tokio::sync::mpsc;

use crate::claude::support::{Args, Ids, timestamp, uuid};
use crate::lines::Out;
use crate::script::{Ask, OfferedCommand, OfferedModel, Question, Script, Step, Subagent, Tool};
use crate::{DRIFT_EXIT, Mode};

/// The asks Claude can raise.
pub const RAISES: &[&str] = &["permission", "question", "plan", "form"];
/// The provider-specific steps Claude can play.
pub const PLAYS: &[&str] = &["usage", "auth_failed", "subagents", "background_subagents"];

pub fn main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if crate::claude::support::answered_version(&args) {
        return 0;
    }
    if args == ["auth", "login"] {
        let home = std::env::var_os("CLAUDE_CONFIG_DIR").unwrap_or_default();
        return crate::sign_in::main(&std::path::Path::new(&home).join("sign-in"), &args);
    }
    if let Some(refusal) = Args::parse(&args).managed_refusal() {
        eprintln!("Error: {refusal}");
        return 1;
    }
    let mode = match crate::mode_from_env() {
        Ok(mode) => mode,
        Err(error) => {
            eprintln!("fake-claude: {error}");
            return DRIFT_EXIT;
        }
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a tokio runtime");
    let code = runtime.block_on(async move {
        match mode {
            Mode::Playback(process) => {
                match crate::lines::play(
                    &process,
                    BufReader::new(tokio::io::stdin()),
                    tokio::io::stdout(),
                )
                .await
                {
                    Ok(code) => code.unwrap_or(0),
                    Err(error) => {
                        eprintln!("fake-claude: {error}");
                        DRIFT_EXIT
                    }
                }
            }
            Mode::Script(script) => {
                if let Err(error) = script.check("Claude", RAISES, PLAYS) {
                    eprintln!("fake-claude: {error}");
                    return DRIFT_EXIT;
                }
                Engine::new(script, Args::parse(&args)).run().await
            }
        }
    });
    // The stdin reader blocks in a thread the runtime would wait for on
    // drop, so a script's exit would wait for the host to close stdin.
    runtime.shutdown_background();
    code
}

/// A user message Claude has taken but not yet run.
#[derive(Clone, Debug)]
struct Queued {
    /// The host's uuid, when it sent one; lifecycle frames need it.
    uuid: Option<String>,
    message: Value,
    /// A turn Claude starts by itself on a background subagent's or
    /// command's notification: no message of the host's, so none is
    /// replayed.
    notification: bool,
}

struct Engine {
    out: Out<Stdout>,
    input: mpsc::UnboundedReceiver<Value>,
    eof: bool,
    steps: VecDeque<Step>,
    args: Args,
    /// The tool servers the launch configured.
    servers: crate::mcp::ToolServers,
    session: String,
    model: String,
    /// The effort this session chose, at launch or since; the model's
    /// default otherwise.
    effort: Option<String>,
    /// What the initialize answer offers.
    models: Vec<OfferedModel>,
    commands: Vec<OfferedCommand>,
    mode: String,
    cwd: String,
    ids: Ids,
    /// Messages that start turns of their own, in order.
    queue: VecDeque<Queued>,
    /// Messages written mid-turn, folded at the next tool result.
    folding: Vec<Queued>,
    /// Whether a turn is running.
    busy: bool,
    /// The command uuid that started the running turn.
    running: Option<String>,
    /// Command uuids folded into the running turn.
    absorbed: Vec<String>,
    /// The host interrupted the running turn. It ends with the turn: a
    /// subagent in the background plays on once no turn runs, as Claude
    /// spares one for a host that declares it stops each task itself.
    interrupting: bool,
    /// The interrupt refused a call whose permission it cancelled.
    refused_call: bool,
    answers: BTreeMap<String, Value>,
    turns: u32,
    last_text: String,
    /// The response being streamed, which each of its events names.
    streaming: Value,
    /// Content blocks the current model response has sent: Claude numbers
    /// a response's streamed blocks from zero, in the order its assistant
    /// frames carry them.
    blocks: u32,
    /// The tool servers each turn's init reports.
    server_states: Vec<crate::script::ServerState>,
    edit_files: bool,
    chunk_ms: u64,
    turn_ms: u64,
    /// The turn ended on a request the API refused: its status, and
    /// Claude's message.
    refused: Option<(u16, String)>,
    /// The turn playing ran into a spent limit.
    spent: bool,
    /// A form schema the next frame carries, as the script wrote it.
    schema: Option<crate::script::Schema>,
    /// The tasks the session's task tools made, by id, with their status.
    tasks: Vec<(String, String)>,
    /// Commands started in the background that have not finished.
    jobs: Vec<Job>,
    /// Initialize names no account.
    signed_out: bool,
    account: crate::script::Account,
    /// The subagent whose step is playing: the frames it writes carry its
    /// id and the call that started it.
    within: Option<Within>,
    /// The subagents running, by task id.
    subagents: Vec<Within>,
    /// Subagents the host stopped that have not yet handed back.
    stopped: Vec<String>,
    /// Subagents started in the background still at work, whose steps
    /// play while no turn runs, one of each in turn.
    background: VecDeque<Running>,
}

/// A subagent Claude runs for the call that started it.
#[derive(Clone, Debug)]
struct Within {
    /// Its task id, which its frames name as their `agent_id`.
    task: String,
    run: String,
    call: String,
    description: String,
    prompt: String,
}

/// A subagent of a [`Step::Subagents`] at work.
struct Running {
    within: Within,
    steps: VecDeque<Step>,
    request: String,
    message: String,
    tools: u64,
    last_text: String,
    started: tokio::time::Instant,
}

/// The kind of subagent Claude starts for a task.
const SUBAGENT_TYPE: &str = "general-purpose";

/// A command Claude runs in the background: it outlives its call and ends
/// when its gate file exists, or at once without one.
struct Job {
    task: String,
    /// The run Claude 2.1.312 names on each of the job's frames.
    run: String,
    call: String,
    description: String,
    gate: Option<std::path::PathBuf>,
}

impl Engine {
    fn new(script: Script, args: Args) -> Self {
        let (tx, input) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut lines = BufReader::new(tokio::io::stdin()).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                crate::script::log_input(&line);
                match serde_json::from_str::<Value>(&line) {
                    Ok(value) => {
                        if tx.send(value).is_err() {
                            break;
                        }
                    }
                    Err(error) => eprintln!("fake-claude: unreadable input {line}: {error}"),
                }
            }
        });
        let session = args
            .resume
            .clone()
            .filter(|_| !args.fork_session)
            .or_else(|| args.session_id.clone())
            .unwrap_or_else(uuid);
        let model = args
            .model
            .clone()
            .or_else(|| script.model.clone())
            .unwrap_or_else(|| "claude-fake-1".into());
        let args_effort = args.effort.clone();
        let mode = args
            .permission_mode
            .clone()
            .unwrap_or_else(|| "default".into());
        let cwd = std::env::current_dir()
            .map(|dir| dir.display().to_string())
            .unwrap_or_default();
        Self {
            out: Out::new(tokio::io::stdout()),
            input,
            eof: false,
            steps: script.steps.into(),
            servers: crate::mcp::ToolServers::from_claude(&args.mcp_config),
            args,
            session,
            models: OfferedModel::offered(&script.models, &model),
            commands: with_project_commands(script.commands, std::path::Path::new(&cwd)),
            effort: args_effort,
            model,
            mode,
            cwd,
            ids: Ids::default(),
            queue: VecDeque::new(),
            folding: Vec::new(),
            busy: false,
            running: None,
            absorbed: Vec::new(),
            interrupting: false,
            refused_call: false,
            answers: BTreeMap::new(),
            turns: 0,
            last_text: String::new(),
            streaming: Value::Null,
            blocks: 0,
            server_states: script.servers,
            edit_files: script.edit_files,
            chunk_ms: script.chunk_ms,
            turn_ms: script.turn_ms.unwrap_or(1),
            refused: None,
            spent: false,
            schema: None,
            tasks: Vec::new(),
            jobs: Vec::new(),
            signed_out: script.signed_out,
            account: script.account,
            within: None,
            subagents: Vec::new(),
            stopped: Vec::new(),
            background: VecDeque::new(),
        }
    }

    async fn run(mut self) -> i32 {
        // Claude resumes only a session whose transcript holds a
        // conversation.
        if let Some(session) = self
            .args
            .resume
            .as_ref()
            .filter(|session| !self.has_conversation(session))
        {
            eprintln!("No conversation found with session ID: {session}");
            return 1;
        }
        // Nor does it start a session under an id it already has.
        if let Some(session) = self
            .args
            .session_id
            .as_ref()
            .filter(|_| self.args.resume.is_none() && self.transcript().exists())
        {
            eprintln!("Error: Session ID {session} is already in use.");
            return 1;
        }
        loop {
            if let Some(next) = self.queue.pop_front() {
                if let Some(code) = self.turn(next).await {
                    return code;
                }
                continue;
            }
            if self.eof {
                return 0;
            }
            // So do a background subagent's steps.
            if let Some(agent) = self.background.pop_front() {
                self.background_step(agent).await;
                continue;
            }
            // A background command can end while no turn runs.
            if !self.jobs.is_empty() {
                self.pump().await;
                continue;
            }
            match self.input.recv().await {
                Some(frame) => self.handle(frame).await,
                None => self.eof = true,
            }
        }
    }

    async fn send(&mut self, frame: Value) {
        // A form schema waits for the frame that carries it.
        let carries = self
            .schema
            .as_ref()
            .is_some_and(|_| frame.to_string().contains(crate::script::SCHEMA_SLOT));
        let sent = match self.schema.take() {
            Some(schema) if carries => self.out.send_with_schema(&frame, &schema).await,
            kept => {
                self.schema = kept;
                self.out.send(&frame).await
            }
        };
        if sent.is_err() {
            // The host is gone; so is the reason to run.
            std::process::exit(0);
        }
    }

    /// Take whatever the host has written, without waiting.
    async fn drain(&mut self) {
        self.finish_jobs().await;
        loop {
            match self.input.try_recv() {
                Ok(frame) => self.handle(frame).await,
                Err(mpsc::error::TryRecvError::Empty) => return,
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    self.eof = true;
                    return;
                }
            }
        }
    }

    /// Wait for the next host frame, or for a moment to pass.
    async fn pump(&mut self) {
        self.finish_jobs().await;
        if self.eof {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            return;
        }
        tokio::select! {
            frame = self.input.recv() => match frame {
                Some(frame) => self.handle(frame).await,
                None => self.eof = true,
            },
            () = tokio::time::sleep(std::time::Duration::from_millis(20)) => {}
        }
    }

    async fn handle(&mut self, frame: Value) {
        match frame["type"].as_str() {
            Some("control_request") => self.control(frame).await,
            Some("control_response") => {
                let response = &frame["response"];
                if let Some(id) = response["request_id"].as_str() {
                    self.answers.insert(id.to_owned(), response.clone());
                }
                // Claude writes back each answer it reads, as it replays the
                // host's other input.
                self.send(frame).await;
            }
            Some("user") => self.user(frame).await,
            other => eprintln!("fake-claude: ignoring input of type {other:?}"),
        }
    }

    async fn control(&mut self, frame: Value) {
        let id = frame["request_id"].clone();
        let request = &frame["request"];
        let body = match request["subtype"].as_str().unwrap_or_default() {
            "initialize" => {
                let response = self.initialize();
                self.send(json!({
                    "type": "control_response",
                    "response": {
                        "subtype": "success",
                        "request_id": id,
                        "response": response,
                        "pending_permission_requests": [],
                        "pending_user_dialog_requests": [],
                    },
                }))
                .await;
                return;
            }
            "set_model" => {
                if let Some(model) = request["model"].as_str() {
                    self.model = model.to_owned();
                }
                None
            }
            "apply_flag_settings" => {
                if let Some(effort) = request["settings"].get("effortLevel") {
                    self.effort = effort.as_str().map(str::to_owned);
                }
                None
            }
            "generate_session_title" => Some(json!({ "title": "Fake session title" })),
            "get_settings" => Some(json!({
                "applied": { "model": self.model, "effort": self.applied_effort() },
            })),
            "get_usage" => Some(self.listed_limits()),
            "set_permission_mode" => {
                if let Some(mode) = request["mode"].as_str() {
                    self.mode = mode.to_owned();
                }
                Some(json!({ "mode": self.mode }))
            }
            "interrupt" => {
                if self.busy {
                    self.interrupting = true;
                }
                Some(json!({ "still_queued": self.still_queued() }))
            }
            // Claude stops the task by its id: the job list loses it and
            // its notification says it was stopped.
            "stop_task" => {
                let task = request["task_id"].as_str().unwrap_or_default().to_owned();
                if let Some(within) = self
                    .subagents
                    .iter()
                    .find(|within| within.task == task)
                    .cloned()
                {
                    self.stop_subagent(&within).await;
                    self.send(json!({
                        "type": "control_response",
                        "response": { "subtype": "success", "request_id": id, "response": {} },
                    }))
                    .await;
                    return;
                }
                let Some(at) = self.jobs.iter().position(|job| job.task == task) else {
                    let error = format!("No task found with ID: {task}");
                    self.send(json!({
                        "type": "control_response",
                        "response": { "subtype": "error", "request_id": id, "error": error },
                    }))
                    .await;
                    return;
                };
                let job = self.jobs.remove(at);
                self.send(json!({
                    "type": "control_response",
                    "response": { "subtype": "success", "request_id": id, "response": {} },
                }))
                .await;
                self.jobs_changed().await;
                self.send(json!({
                    "type": "system",
                    "subtype": "task_notification",
                    "run_id": job.run,
                    "task_id": job.task,
                    "tool_use_id": job.call,
                    "status": "stopped",
                    "output_file": format!("/tmp/claude/tasks/{}.output", job.task),
                    "summary": format!("Background command \"{}\" was stopped", job.description),
                    "session_id": self.session,
                    "uuid": uuid(),
                }))
                .await;
                return;
            }
            other => {
                let error = format!("Unsupported control request: {other}");
                self.send(json!({
                    "type": "control_response",
                    "response": { "subtype": "error", "request_id": id, "error": error },
                }))
                .await;
                return;
            }
        };
        let mut response = json!({ "subtype": "success", "request_id": id });
        if let Some(body) = body {
            response["response"] = body;
        }
        self.send(json!({ "type": "control_response", "response": response }))
            .await;
    }

    /// The effort the session runs at: its own choice, else the current
    /// model's default.
    fn applied_effort(&self) -> Option<String> {
        self.effort.clone().or_else(|| {
            self.models
                .iter()
                .find(|model| {
                    model.value == self.model
                        || model.resolved_model.as_deref() == Some(&self.model)
                })
                .and_then(|model| model.default_effort.clone())
        })
    }

    fn still_queued(&self) -> Vec<String> {
        self.queue
            .iter()
            .chain(&self.folding)
            .filter_map(|queued| queued.uuid.clone())
            .collect()
    }

    async fn user(&mut self, frame: Value) {
        let queued = Queued {
            uuid: frame["uuid"].as_str().map(str::to_owned),
            message: frame["message"].clone(),
            notification: false,
        };
        if let Some(uuid) = queued.uuid.clone() {
            self.lifecycle(&uuid, "queued").await;
        }
        if self.busy {
            self.folding.push(queued);
        } else {
            self.queue.push_back(queued);
        }
    }

    async fn lifecycle(&mut self, command: &str, state: &str) {
        let frame = json!({
            "type": "command_lifecycle",
            "command_uuid": command,
            "state": state,
            "session_id": self.session,
            "uuid": uuid(),
        });
        self.send(frame).await;
    }

    fn initialize(&self) -> Value {
        json!({
            "commands": self.commands.iter().map(|command| json!({
                "name": command.name,
                "description": command.description,
                "argumentHint": command.argument_hint,
            })).collect::<Vec<_>>(),
            "agents": [],
            // Signed out, Claude leaves out every field but the backend.
            "account": if self.signed_out {
                json!({ "apiProvider": "firstParty" })
            } else {
                json!({
                    "email": self.account.email.as_deref().unwrap_or("fake@example.com"),
                    "subscriptionType": "Claude Max",
                    "tokenSource": "claude.ai",
                    "apiProvider": "firstParty",
                })
            },
            "models": self.models.iter().map(|model| {
                let mut offered = json!({
                    "value": model.value,
                    "displayName": model.display_name(),
                    "description": model.description,
                });
                // Claude leaves the field out for a model that takes no effort.
                if !model.efforts.is_empty() {
                    offered["supportedEffortLevels"] = json!(model.efforts);
                }
                if let Some(resolved) = &model.resolved_model {
                    offered["resolvedModel"] = json!(resolved);
                }
                offered
            }).collect::<Vec<_>>(),
            "output_style": "default",
            "available_output_styles": ["default"],
            "current_permission_mode": self.mode,
            "fast_mode_state": "off",
        })
    }

    /// Where Claude keeps this session's transcript.
    fn transcript(&self) -> std::path::PathBuf {
        self.transcript_of(&self.session)
    }

    fn transcript_of(&self, session: &str) -> std::path::PathBuf {
        crate::playback::transcript_path(
            &crate::playback::claude_config_dir(),
            std::path::Path::new(&self.cwd),
            session,
        )
    }

    /// Whether a session's transcript has a user or assistant row, as
    /// Claude's resume asks.
    fn has_conversation(&self, session: &str) -> bool {
        std::fs::read_to_string(self.transcript_of(session)).is_ok_and(|rows| {
            rows.lines().any(|row| {
                serde_json::from_str::<Value>(row)
                    .is_ok_and(|row| row["type"] == "user" || row["type"] == "assistant")
            })
        })
    }

    /// The rows a copy begins with: the copied session's, up to the message
    /// it is copied to.
    fn copied_rows(&self) -> String {
        let Some(copied) = self.args.resume.as_ref().filter(|_| self.args.fork_session) else {
            return String::new();
        };
        let rows = std::fs::read_to_string(self.transcript_of(copied)).unwrap_or_default();
        let last = self.args.resume_session_at.as_deref();
        let mut kept = String::new();
        for row in rows.lines() {
            kept += row;
            kept.push('\n');
            let id = serde_json::from_str::<Value>(row).map(|row| row["uuid"].clone());
            if last.is_some() && id.is_ok_and(|id| id.as_str() == last) {
                break;
            }
        }
        kept
    }

    /// Claude writes a session's transcript once its first turn begins,
    /// with the prompt's row, below what it was copied from.
    fn begin_transcript(&self) {
        let path = self.transcript();
        if path.exists() {
            return;
        }
        let copied = self.copied_rows();
        let row = json!({ "type": "user", "sessionId": self.session, "cwd": self.cwd });
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, format!("{copied}{row}\n")));
        if let Err(error) = written {
            eprintln!("fake-claude: transcript: {error}");
        }
    }

    fn init_frame(&self) -> Value {
        json!({
            "type": "system",
            "subtype": "init",
            // 2.1.325 names the folder it started in and any it was given,
            // and says whether "ultrathink" does anything.
            "additional_directories": [],
            "original_cwd": self.cwd,
            "ultrathink_available": false,
            "ultrathink_typed_raises": false,
            "agents": [],
            "analytics_disabled": false,
            "apiKeySource": "none",
            "capabilities": ["interrupt_receipt_v1", "msg_lifecycle_v1"],
            "claude_code_version": crate::claude::support::VERSION,
            "cwd": self.cwd,
            "fast_mode_disabled_reason": "sdk_opt_in_required",
            "fast_mode_state": "off",
            "mcp_servers": self.server_states.iter().map(|server| json!({
                "name": server.name,
                "source": "user",
                "status": server.status,
            })).collect::<Vec<_>>(),
            "memory_paths": { "auto": format!("{}/memory", self.cwd) },
            "per_turn_effort_active": false,
            "product_feedback_disabled": false,
            "terminal_slash_commands": [],
            "view_mode": "default",
            "model": self.model,
            "output_style": "default",
            "permissionMode": self.mode,
            "plugins": [],
            "session_id": self.session,
            "skills": [],
            "slash_commands": [],
            "tools": ["Bash", "Read", "Edit", "Write", "AskUserQuestion", "ExitPlanMode"],
            "uuid": uuid(),
            // Claude names a socket of its own for other sessions' messages
            // in every init; nothing the fake plays listens on it.
            "messaging_socket_path": std::env::temp_dir()
                .join(format!("claude-{}.sock", self.session))
                .display()
                .to_string(),
        })
    }

    /// Run one turn from its first message. `Some(code)` ends the process.
    async fn turn(&mut self, first: Queued) -> Option<i32> {
        self.busy = true;
        self.turns += 1;
        self.interrupting = false;
        self.running = None;
        self.absorbed.clear();
        self.last_text.clear();
        // One model response per request: a new one after each tool's
        // result, as Claude makes a new API call to continue.
        let mut request = self.ids.next("req_fake");
        let mut message = self.ids.next("msg_fake");
        self.blocks = 0;
        if let Some(uuid) = first.uuid.clone() {
            self.lifecycle(&uuid, "started").await;
            self.running = Some(uuid);
        }
        // `/clear` runs no model turn: Claude announces the reset with an id
        // it makes up, then starts a new session under another and reports
        // that one in its init.
        let clear = first.message["content"] == "/clear";
        if clear {
            let frame = json!({
                "type": "conversation_reset",
                "new_conversation_id": uuid(),
                "uuid": uuid(),
                "session_id": self.session,
                "trigger": "clear",
            });
            self.send(frame).await;
            self.session = uuid();
        }
        let init = self.init_frame();
        self.send(init).await;
        if !clear {
            self.begin_transcript();
            if !first.notification {
                self.replay(&first).await;
            }
        }
        let mut calls = 0;
        let exit = if clear {
            None
        } else {
            loop {
                self.drain().await;
                if self.interrupting {
                    break None;
                }
                let Some(step) = crate::script::next_step(&mut self.steps) else {
                    break None;
                };
                match step {
                    Step::Text { chunks } => self.text(&request, &message, &chunks).await,
                    Step::Thinking { text } => {
                        // Claude shows thinking's text only when asked to
                        // summarize it; otherwise its blocks are empty.
                        let display = if text.is_empty() {
                            "updates"
                        } else {
                            "summarized"
                        };
                        let block =
                            json!({ "type": "thinking", "thinking": text, "signature": "" });
                        let mut frame = self.assistant(&request, &message, block);
                        frame["thinking_display"] = json!(display);
                        frame["thinking_duration_ms"] = json!(1);
                        self.send(frame).await;
                    }
                    Step::Tool(tool) => {
                        calls += 1;
                        let (id, input) = self.tool_use(&request, &message, &tool).await;
                        if input["run_in_background"] == json!(true) {
                            self.launch(&id, &tool, &input).await;
                        } else {
                            self.run_tool(&tool).await;
                            let outcome = self.outcome(&tool, &input).await;
                            self.tool_result(&id, &tool, &input, outcome).await;
                        }
                        self.fold().await;
                        request = self.ids.next("req_fake");
                        message = self.ids.next("msg_fake");
                        self.blocks = 0;
                    }
                    Step::Ask(ask) => {
                        calls += 1;
                        self.ask(&request, &message, ask).await;
                        if !self.interrupting {
                            self.fold().await;
                        }
                        request = self.ids.next("req_fake");
                        message = self.ids.next("msg_fake");
                        self.blocks = 0;
                    }
                    Step::WaitFor { path } => {
                        while !path.exists() && !self.interrupting {
                            self.pump().await;
                        }
                    }
                    Step::Spawn { command } => crate::script::spawn_detached(&command),
                    Step::Pause { ms } => {
                        let until =
                            tokio::time::Instant::now() + std::time::Duration::from_millis(ms);
                        while tokio::time::Instant::now() < until && !self.interrupting {
                            self.pump().await;
                        }
                    }
                    Step::TurnEnd => {
                        // Claude reports a spent limit as it refuses the
                        // request that ran into it.
                        if std::mem::take(&mut self.spent) {
                            let message = "You've hit your session limit".to_owned();
                            let frame = self.api_error(&request, "rate_limit", &message);
                            self.send(frame).await;
                            self.refused = Some((429, message));
                        }
                        break None;
                    }
                    Step::Exit { code } => break Some(code),
                    Step::Usage(usage) => {
                        self.spent = usage.status == "rejected";
                        self.rate_limit(&usage).await;
                    }
                    Step::AuthFailed { message } => {
                        let frame = self.api_error(&request, "authentication_failed", &message);
                        self.send(frame).await;
                        self.refused = Some((401, message));
                        break None;
                    }
                    Step::Repeat { .. } => unreachable!("next_step unrolls repeats"),
                    Step::Call(_)
                    | Step::ToolServer(_)
                    | Step::Context { .. }
                    | Step::Title { .. }
                    | Step::Stop { .. } => unreachable!("refused when the script loaded"),
                    Step::Subagents { agents } => {
                        calls += agents.len() as u32;
                        self.run_subagents(&request, &message, agents).await;
                        self.fold().await;
                        request = self.ids.next("req_fake");
                        message = self.ids.next("msg_fake");
                        self.blocks = 0;
                    }
                }
            }
        };
        if let Some(code) = exit {
            return Some(code);
        }
        if let Some((status, message)) = self.refused.take() {
            let prompts = self.prompts(&self.absorbed);
            self.failed(calls, status, &message, &prompts).await;
            for command in std::mem::take(&mut self.absorbed)
                .into_iter()
                .chain(self.running.take())
            {
                self.lifecycle(&command, "completed").await;
            }
            self.idle();
            return None;
        }
        // Commands folded into a finished turn complete before its result,
        // the one that started it after.
        let absorbed = std::mem::take(&mut self.absorbed);
        let prompts = self.prompts(&absorbed);
        let commands: Vec<String> = if self.interrupting {
            self.interrupted(calls, &prompts).await;
            self.running.take().into_iter().chain(absorbed).collect()
        } else {
            for command in &absorbed {
                self.lifecycle(command, "completed").await;
            }
            self.succeed(calls, &prompts).await;
            self.running.take().into_iter().collect()
        };
        for command in commands {
            self.lifecycle(&command, "completed").await;
        }
        // Messages waiting to fold when the turn ended run as the next turn.
        let folding = std::mem::take(&mut self.folding);
        for (index, queued) in folding.into_iter().enumerate() {
            self.queue.insert(index, queued);
        }
        self.idle();
        None
    }

    /// The turn is over, and so is any interrupt of it.
    fn idle(&mut self) {
        self.busy = false;
        self.interrupting = false;
    }

    /// The prompts the running turn answers: the one that started it, then
    /// those folded into it.
    fn prompts(&self, absorbed: &[String]) -> Vec<String> {
        self.running.iter().chain(absorbed).cloned().collect()
    }

    async fn replay(&mut self, queued: &Queued) {
        if !self.args.replay_user_messages {
            return;
        }
        let frame = json!({
            "type": "user",
            "message": queued.message,
            "parent_tool_use_id": null,
            "session_id": self.session,
            "timestamp": timestamp(),
            "uuid": queued.uuid.clone().unwrap_or_else(uuid),
            "isReplay": true,
        });
        self.send(frame).await;
    }

    /// Fold every message written since the last boundary
    /// into the running turn: their reflections, then their starts.
    async fn fold(&mut self) {
        self.drain().await;
        let folding = std::mem::take(&mut self.folding);
        for queued in &folding {
            self.replay(queued).await;
        }
        for queued in folding {
            if let Some(uuid) = queued.uuid {
                self.lifecycle(&uuid, "started").await;
                self.absorbed.push(uuid);
            }
        }
    }

    /// A call held until its file exists keeps taking the host's frames
    /// while it runs; an interrupt stops waiting for it.
    async fn run_tool(&mut self, tool: &Tool) {
        let until = tool.outcome.until();
        while tokio::time::Instant::now() < until && !self.cut_short() {
            self.pump().await;
        }
        let Some(path) = &tool.wait_for else { return };
        while !path.exists() && !self.cut_short() {
            self.pump().await;
        }
    }

    /// The turn was interrupted, or the subagent playing was stopped.
    fn cut_short(&self) -> bool {
        self.interrupting || self.within_stopped()
    }

    /// The subagent playing was stopped.
    fn within_stopped(&self) -> bool {
        self.within
            .as_ref()
            .is_some_and(|within| self.stopped.contains(&within.task))
    }

    /// Start a command in the background as Claude does: the job list
    /// gains it, its task starts, and the call's result only says it was
    /// launched. It ends in `finish_jobs`.
    async fn launch(&mut self, call: &str, tool: &Tool, input: &Value) {
        let job = Job {
            task: self.ids.next("bfake"),
            run: self.ids.next("run_fake"),
            call: call.to_owned(),
            description: input["description"]
                .as_str()
                .or(input["command"].as_str())
                .unwrap_or_default()
                .to_owned(),
            gate: tool.wait_for.clone(),
        };
        let started = json!({
            "type": "system",
            "subtype": "task_started",
            "run_id": job.run,
            "task_id": job.task,
            "tool_use_id": job.call,
            "description": job.description,
            "task_type": "local_bash",
            "is_backgrounded": true,
            "session_id": self.session,
            "uuid": uuid(),
        });
        let content = format!(
            "Command running in background with ID: {}. Output is being written to: /tmp/claude/tasks/{}.output",
            job.task, job.task
        );
        let sidecar = json!({
            "backgroundTaskId": job.task,
            "interrupted": false,
            "isImage": false,
            "noOutputExpected": false,
            "stderr": "",
            "stdout": "",
        });
        self.jobs.push(job);
        self.jobs_changed().await;
        self.send(started).await;
        self.user_result(call, json!(content), Ran::Done, sidecar)
            .await;
    }

    /// End every background command whose gate is open: the job list
    /// loses it, its task completes, and Claude says how it ended. One that
    /// ends while no turn runs starts Claude's follow-up turn on its
    /// notification, as Claude answers it, which plays the script's next
    /// steps; one that ends mid-turn is read by that turn.
    async fn finish_jobs(&mut self) {
        let (done, running): (Vec<Job>, Vec<Job>) = std::mem::take(&mut self.jobs)
            .into_iter()
            .partition(|job| job.gate.as_ref().is_none_or(|gate| gate.exists()));
        self.jobs = running;
        if done.is_empty() {
            return;
        }
        self.jobs_changed().await;
        for job in done {
            let updated = json!({
                "type": "system",
                "subtype": "task_updated",
                "run_id": job.run,
                "task_id": job.task,
                "patch": { "status": "completed", "end_time": now_s() * 1000 },
                "session_id": self.session,
                "uuid": uuid(),
            });
            self.send(updated).await;
            let summary = format!(
                "Background command \"{}\" completed (exit code 0)",
                job.description
            );
            let notified = json!({
                "type": "system",
                "subtype": "task_notification",
                "run_id": job.run,
                "task_id": job.task,
                "tool_use_id": job.call,
                "status": "completed",
                "output_file": format!("/tmp/claude/tasks/{}.output", job.task),
                "summary": summary,
                "session_id": self.session,
                "uuid": uuid(),
            });
            self.send(notified).await;
            if !self.busy {
                self.queue.push_back(Queued {
                    uuid: None,
                    message: json!({ "role": "user", "content": summary }),
                    notification: true,
                });
            }
        }
    }

    async fn jobs_changed(&mut self) {
        let tasks: Vec<Value> = self
            .jobs
            .iter()
            .map(|job| {
                json!({
                    "task_id": job.task,
                    "task_type": "local_bash",
                    "description": job.description,
                })
            })
            .collect();
        let frame = json!({
            "type": "system",
            "subtype": "background_tasks_changed",
            "tasks": tasks,
            "session_id": self.session,
            "uuid": uuid(),
        });
        self.send(frame).await;
    }

    /// Subagents the model starts together and waits for, as Claude
    /// 2.1.325 runs them: each call starts a task that streams the
    /// subagent's prompt, then the subagents take turns at their steps, and
    /// each one's end hands its last words back as its call's result.
    async fn run_subagents(&mut self, request: &str, message: &str, agents: Vec<Subagent>) {
        let mut running = Vec::new();
        for agent in agents {
            let background = agent.background;
            let description = agent.nickname.clone().unwrap_or_else(|| {
                agent
                    .task
                    .split_whitespace()
                    .take(5)
                    .collect::<Vec<_>>()
                    .join(" ")
            });
            let input = json!({
                "description": description,
                "prompt": agent.task,
                "subagent_type": SUBAGENT_TYPE,
            });
            let call = self.named_tool_use(request, message, "Agent", &input).await;
            let within = Within {
                task: self.ids.next("afake"),
                run: self.ids.next("run_fake"),
                call,
                description,
                prompt: agent.task,
            };
            self.send(json!({
                "type": "system",
                "subtype": "task_started",
                "task_id": within.task,
                "run_id": within.run,
                "tool_use_id": within.call,
                "description": within.description,
                "subagent_type": SUBAGENT_TYPE,
                "is_backgrounded": background,
                "spawn_depth": 1,
                "task_type": "local_agent",
                "prompt": within.prompt,
                "uuid": uuid(),
                "session_id": self.session,
            }))
            .await;
            self.within = Some(within.clone());
            let mut prompt = json!({
                "type": "user",
                "message": {
                    "role": "user",
                    "content": [{ "type": "text", "text": within.prompt }],
                },
                "parent_tool_use_id": null,
                "session_id": self.session,
                "uuid": uuid(),
                "timestamp": timestamp(),
            });
            self.tag(&mut prompt);
            self.within = None;
            self.send(prompt).await;
            self.subagents.push(within.clone());
            let agent = Running {
                within,
                steps: agent.steps.into(),
                request: self.ids.next("req_fake"),
                message: self.ids.next("msg_fake"),
                tools: 0,
                last_text: String::new(),
                started: tokio::time::Instant::now(),
            };
            if background {
                self.launched(&agent.within).await;
                self.background.push_back(agent);
            } else {
                running.push(agent);
            }
        }
        // One step of each in turn, so their frames interleave as parallel
        // subagents' do.
        while !running.is_empty() {
            let mut at = 0;
            while at < running.len() {
                let task = running[at].within.task.clone();
                let step = if self.interrupting || self.stopped.contains(&task) {
                    None
                } else {
                    crate::script::next_step(&mut running[at].steps)
                };
                match step {
                    Some(step) => {
                        self.within = Some(running[at].within.clone());
                        self.subagent_step(&mut running[at], step).await;
                        self.within = None;
                        at += 1;
                    }
                    None => {
                        let done = running.remove(at);
                        self.end_subagent(done).await;
                    }
                }
            }
        }
    }

    /// A background subagent's call returns as it starts, saying so.
    async fn launched(&mut self, within: &Within) {
        let text = format!(
            "Async agent launched successfully.\nagentId: {} (internal ID - do not mention to \
             user. Use SendMessage with to: '{}', summary: '<5-10 word recap>' to continue this \
             agent.)\nThe agent is working in the background. You will be notified \
             automatically when it completes.\noutput_file: /tmp/claude/tasks/{}.output",
            within.task, within.task, within.task
        );
        let sidecar = json!({
            "agentId": within.task,
            "canContinueAgent": true,
            "canReadOutputFile": true,
            "description": within.description,
            "isAsync": true,
            "outputFile": format!("/tmp/claude/tasks/{}.output", within.task),
            "prompt": within.prompt,
            "status": "async_launched",
        });
        self.user_result(
            &within.call,
            json!([{ "type": "text", "text": text }]),
            Ran::Done,
            sidecar,
        )
        .await;
    }

    /// One step of a background subagent, while no turn runs. A wait does
    /// not hold the session: until its file exists the step stays first and
    /// the host's frames are taken, so a prompt or a stop gets through. Its
    /// end notifies, and starts the follow-up turn on what it said.
    async fn background_step(&mut self, mut agent: Running) {
        let stopped = self.stopped.contains(&agent.within.task);
        let step = if stopped {
            None
        } else {
            crate::script::next_step(&mut agent.steps)
        };
        let Some(step) = step else {
            self.end_background(agent).await;
            return;
        };
        if let Step::WaitFor { path } = &step
            && !path.exists()
        {
            agent.steps.push_front(step);
            self.background.push_back(agent);
            self.pump().await;
            return;
        }
        self.within = Some(agent.within.clone());
        self.subagent_step(&mut agent, step).await;
        self.within = None;
        self.background.push_back(agent);
    }

    /// A background subagent's steps ran out, or it was stopped: its task
    /// ends and, when it finished, Claude starts a turn on its notification.
    async fn end_background(&mut self, agent: Running) {
        self.subagents
            .retain(|within| within.task != agent.within.task);
        let within = &agent.within;
        if let Some(at) = self.stopped.iter().position(|task| *task == within.task) {
            self.stopped.remove(at);
            return;
        }
        self.send(json!({
            "type": "system",
            "subtype": "task_updated",
            "task_id": within.task,
            "run_id": within.run,
            "patch": { "status": "completed", "end_time": now_s() * 1000 },
            "uuid": uuid(),
            "session_id": self.session,
        }))
        .await;
        self.send(json!({
            "type": "system",
            "subtype": "task_notification",
            "task_id": within.task,
            "run_id": within.run,
            "tool_use_id": within.call,
            "status": "completed",
            "output_file": format!("/tmp/claude/tasks/{}.output", within.task),
            "summary": agent.last_text,
            "usage": subagent_usage(&agent),
            "uuid": uuid(),
            "session_id": self.session,
        }))
        .await;
        self.queue.push_back(Queued {
            uuid: None,
            message: json!({ "role": "user", "content": agent.last_text }),
            notification: true,
        });
    }

    /// One step of a subagent's, written as its own.
    async fn subagent_step(&mut self, agent: &mut Running, step: Step) {
        let (request, message) = (agent.request.clone(), agent.message.clone());
        match step {
            Step::Text { chunks } => {
                // The turn's result says the parent's last words, not a
                // subagent's.
                let parents = std::mem::take(&mut self.last_text);
                self.text(&request, &message, &chunks).await;
                agent.last_text = std::mem::replace(&mut self.last_text, parents);
            }
            Step::Thinking { text } => {
                let block = json!({ "type": "thinking", "thinking": text, "signature": "" });
                let frame = self.assistant(&request, &message, block);
                self.send(frame).await;
            }
            Step::Tool(tool) => {
                agent.tools += 1;
                let (id, input) = self.tool_use(&request, &message, &tool).await;
                self.subagent_progress(agent, &tool, &input).await;
                self.run_tool(&tool).await;
                if self.cut_short() {
                    return;
                }
                let outcome = self.outcome(&tool, &input).await;
                self.tool_result(&id, &tool, &input, outcome).await;
                agent.request = self.ids.next("req_fake");
                agent.message = self.ids.next("msg_fake");
            }
            Step::Ask(ask) => {
                agent.tools += 1;
                self.ask(&request, &message, ask).await;
                agent.request = self.ids.next("req_fake");
                agent.message = self.ids.next("msg_fake");
            }
            Step::WaitFor { path } => {
                while !path.exists() && !self.cut_short() {
                    self.pump().await;
                }
            }
            Step::Pause { ms } => self.pause(ms).await,
            Step::Spawn { command } => crate::script::spawn_detached(&command),
            other => unreachable!("refused when the script loaded: {other:?}"),
        }
    }

    /// Claude's word on a subagent's progress, after each of its calls.
    async fn subagent_progress(&mut self, agent: &Running, tool: &Tool, input: &Value) {
        let (name, _) = claude_tool(tool, &self.cwd);
        let doing = input["description"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| name.clone());
        self.send(json!({
            "type": "system",
            "subtype": "task_progress",
            "task_id": agent.within.task,
            "run_id": agent.within.run,
            "tool_use_id": agent.within.call,
            "description": format!("Running {doing}"),
            "subagent_type": SUBAGENT_TYPE,
            "usage": subagent_usage(agent),
            "last_tool_name": name,
            "uuid": uuid(),
            "session_id": self.session,
        }))
        .await;
    }

    /// The host stopped a running subagent, as Claude does it: the task is
    /// killed and says it stopped at once; the subagent's call then returns
    /// interrupted.
    async fn stop_subagent(&mut self, within: &Within) {
        if self.stopped.contains(&within.task) {
            return;
        }
        self.stopped.push(within.task.clone());
        self.send(json!({
            "type": "system",
            "subtype": "task_updated",
            "task_id": within.task,
            "run_id": within.run,
            "patch": { "status": "killed", "end_time": now_s() * 1000 },
            "uuid": uuid(),
            "session_id": self.session,
        }))
        .await;
        self.send(json!({
            "type": "system",
            "subtype": "task_notification",
            "task_id": within.task,
            "run_id": within.run,
            "tool_use_id": within.call,
            "status": "stopped",
            "output_file": format!("/tmp/claude/tasks/{}.output", within.task),
            "summary": within.description,
            "uuid": uuid(),
            "session_id": self.session,
        }))
        .await;
    }

    /// A subagent's steps ran out, or it was stopped: its task ends and its
    /// call returns what it said last, or that it was interrupted. An
    /// interrupt of the turn it runs in cuts it with no notice, and its call
    /// returns refused, as Claude refuses every call an interrupt cuts.
    async fn end_subagent(&mut self, agent: Running) {
        self.subagents
            .retain(|within| within.task != agent.within.task);
        let within = &agent.within;
        if let Some(at) = self.stopped.iter().position(|task| *task == within.task) {
            self.stopped.remove(at);
            self.user_result(
                &within.call,
                json!(INTERRUPTED),
                Ran::Failed,
                json!(format!("Error: {INTERRUPTED}")),
            )
            .await;
            return;
        }
        if self.interrupting {
            self.user_result(
                &within.call,
                json!(REFUSED),
                Ran::Refused,
                json!("User rejected tool use"),
            )
            .await;
            self.refused_call = true;
            return;
        }
        self.send(json!({
            "type": "system",
            "subtype": "task_updated",
            "task_id": within.task,
            "run_id": within.run,
            "patch": { "status": "completed", "end_time": now_s() * 1000 },
            "uuid": uuid(),
            "session_id": self.session,
        }))
        .await;
        self.send(json!({
            "type": "system",
            "subtype": "task_notification",
            "task_id": within.task,
            "run_id": within.run,
            "tool_use_id": within.call,
            "status": "completed",
            "output_file": format!("/tmp/claude/tasks/{}.output", within.task),
            "summary": agent.last_text,
            "usage": subagent_usage(&agent),
            "uuid": uuid(),
            "session_id": self.session,
        }))
        .await;
        let handback = format!(
            "[Subagent hand-back] The text below is the final report of a subagent this session \
             delegated to. The report follows:\n  {}\nagentId: {} (use SendMessage with to: \
             '{}', summary: '<5-10 word recap>' to continue this agent)",
            agent.last_text, within.task, within.task
        );
        let sidecar = json!({
            "agentId": within.task,
            "agentType": SUBAGENT_TYPE,
            "canContinueAgent": true,
            "content": [{ "type": "text", "text": agent.last_text }],
            "prompt": within.prompt,
            "status": "completed",
            "totalDurationMs": agent.started.elapsed().as_millis() as u64,
            "totalTokens": 0,
            "totalToolUseCount": agent.tools,
        });
        self.user_result(
            &within.call,
            json!([{ "type": "text", "text": handback }]),
            Ran::Done,
            sidecar,
        )
        .await;
    }

    fn assistant(&mut self, request: &str, message: &str, block: Value) -> Value {
        self.blocks += 1;
        let mut frame = json!({
            "type": "assistant",
            "message": {
                "container": null,
                "content": [block],
                "context_management": null,
                "diagnostics": null,
                "id": message,
                "input_transformations": [],
                "model": self.model,
                "role": "assistant",
                "stop_details": null,
                "stop_reason": null,
                "stop_sequence": null,
                "type": "message",
                "usage": usage(),
            },
            "parent_tool_use_id": null,
            "request_id": request,
            "session_id": self.session,
            "timestamp": timestamp(),
            "uuid": uuid(),
        });
        self.tag(&mut frame);
        frame
    }

    /// A subagent's frame names it, the call that started it, its kind and
    /// its task, as Claude forwards a subagent's conversation.
    fn tag(&self, frame: &mut Value) {
        if let Some(within) = &self.within {
            frame["parent_tool_use_id"] = json!(within.call);
            frame["agent_id"] = json!(within.task);
            frame["subagent_type"] = json!(SUBAGENT_TYPE);
            frame["task_description"] = json!(within.description);
        }
    }

    async fn text(&mut self, request: &str, message: &str, chunks: &[String]) {
        let text: String = chunks.concat();
        let index = self.blocks;
        // Claude streams no partial messages of a subagent's.
        let partial = self.args.include_partial_messages && self.within.is_none();
        if partial {
            self.stream(json!({
                "type": "message_start",
                "message": {
                    "container": null,
                    "content": [],
                    "context_management": null,
                    "diagnostics": null,
                    "id": message,
                    "input_transformations": [],
                    "model": self.model,
                    "role": "assistant",
                    "stop_details": null,
                    "stop_reason": null,
                    "stop_sequence": null,
                    "type": "message",
                    "usage": usage(),
                },
            }))
            .await;
            self.stream(json!({
                "type": "content_block_start",
                "index": index,
                "content_block": { "type": "text", "text": "" },
            }))
            .await;
            for (at, chunk) in chunks.iter().enumerate() {
                if at > 0 && self.chunk_ms > 0 {
                    self.pause(self.chunk_ms).await;
                }
                self.stream(json!({
                    "type": "content_block_delta",
                    "index": index,
                    "delta": { "type": "text_delta", "text": chunk },
                }))
                .await;
            }
        }
        let frame = self.assistant(request, message, json!({ "type": "text", "text": text }));
        self.send(frame).await;
        if partial {
            self.stream(json!({ "type": "content_block_stop", "index": index }))
                .await;
        }
        self.last_text = text;
    }

    /// Stay busy for `ms`, still taking the host's frames.
    async fn pause(&mut self, ms: u64) {
        let until = tokio::time::Instant::now() + std::time::Duration::from_millis(ms);
        while tokio::time::Instant::now() < until && !self.cut_short() {
            self.pump().await;
        }
    }

    /// Every window, as Claude lists them when asked.
    fn listed_limits(&self) -> Value {
        let limits = &self.account.limits;
        let listed: Vec<Value> = limits
            .iter()
            .map(|window| {
                let resets = window.resets_in_s.map(|in_s| {
                    jiff::Timestamp::from_second(now_s() + in_s)
                        .expect("a time")
                        .to_string()
                });
                let scope = window.scope.as_ref().map(|model| {
                    json!({ "model": { "id": null, "display_name": model }, "surface": null })
                });
                json!({
                    "kind": window.name,
                    "group": if window.name == "five_hour" { "session" } else { "weekly" },
                    "percent": window.used_percent,
                    "severity": "normal",
                    "resets_at": resets,
                    "scope": scope,
                    "is_active": true,
                })
            })
            .collect();
        json!({
            "rate_limits": match limits.is_empty() {
                true => Value::Null,
                false => json!({ "limits": listed, "extra_usage": null }),
            },
        })
    }

    /// What the turn spent, by model.
    fn model_usage(&self) -> Value {
        let Some(spent) = self.account.tokens else {
            return json!({});
        };
        json!({ (self.model.clone()): {
            "inputTokens": spent.input,
            "cacheReadInputTokens": spent.cache_read,
            "cacheCreationInputTokens": spent.cache_write,
            "outputTokens": spent.output,
            "thinkingTokens": spent.thinking,
            "webSearchRequests": 0,
            "costUSD": spent.cost,
            "contextWindow": 200_000,
            "maxOutputTokens": 64_000,
        }})
    }

    /// The account's usage limits, as Claude reports them between frames.
    async fn rate_limit(&mut self, usage: &crate::script::Usage) {
        let now = now_s();
        // Claude names both windows every time; one the script leaves out
        // is barely used.
        let mut windows = serde_json::Map::new();
        for (name, resets_in_s) in [("five_hour", 5 * 3600), ("seven_day", 7 * 86400)] {
            windows.insert(
                name.to_owned(),
                json!({ "resetsAt": now + resets_in_s, "status": "allowed", "utilization": 0.01 }),
            );
        }
        // Claude 2.1.312 states each window's status; the report's own is
        // its first window's.
        for (at, window) in usage.windows.iter().enumerate() {
            windows.insert(
                window.name.clone(),
                json!({
                    "resetsAt": now + window.resets_in_s,
                    "status": if at == 0 { usage.status.as_str() } else { "allowed" },
                    "utilization": window.used_percent / 100.0,
                }),
            );
        }
        let first = usage.windows.first();
        let info = json!({
            "isUsingOverage": false,
            "overageDisabledReason": "org_level_disabled",
            "overageStatus": "rejected",
            "rateLimitType": first.map_or("five_hour", |window| window.name.as_str()),
            "resetsAt": now + first.map_or(0, |window| window.resets_in_s),
            "status": usage.status,
            "unifiedWindows": windows,
        });
        let frame = json!({
            "type": "rate_limit_event",
            "rate_limit_info": info,
            "session_id": self.session,
            "uuid": uuid(),
        });
        self.send(frame).await;
    }

    /// The error message Claude writes as the turn's reply when the API
    /// refuses its request, for the reason `error` names.
    fn api_error(&mut self, request: &str, error: &str, message: &str) -> Value {
        let id = self.ids.next("msg_fake");
        let mut frame = self.assistant(request, &id, json!({ "type": "text", "text": message }));
        frame["error"] = json!(error);
        frame["is_api_error_message"] = json!(true);
        frame["message"]["model"] = json!("<synthetic>");
        frame["message"]["stop_reason"] = json!("stop_sequence");
        frame["message"]["stop_sequence"] = json!("");
        self.last_text = message.to_owned();
        frame
    }

    /// A turn that ended on a request the API refused: an error result.
    async fn failed(&mut self, calls: u32, status: u16, message: &str, prompts: &[String]) {
        let mut frame = json!({
            "type": "result",
            "subtype": "success",
            "api_error_status": status,
            "credential_expires_at": credential_expires_at(),
            "duration_api_ms": 0,
            "duration_ms": 1,
            "fast_mode_disabled_reason": "sdk_opt_in_required",
            "fast_mode_state": "off",
            // Claude 2.1.289 also times each response.
            "first_content_frame_ms": 1,
            "time_to_request_ms": 1,
            "ttft_ms": 1,
            "ttft_stream_ms": 1,
            "is_error": true,
            "modelUsage": {},
            "model_usage_since_last_result": {},
            "result_index": 0,
            "safety_stops": 0,
            "subagent_stats": subagent_stats(),
            "num_turns": calls + 1,
            "permission_denials": [],
            "queued_turn_count": self.queue.len(),
            "result": message,
            "session_id": self.session,
            "stop_reason": "stop_sequence",
            "terminal_reason": "completed",
            "total_cost_usd": 0.0,
            "usage": result_usage(),
            "uuid": uuid(),
        });
        answered(&mut frame, prompts);
        self.send(frame).await;
    }

    async fn stream(&mut self, event: Value) {
        let mut frame = json!({
            "type": "stream_event",
            "event": event,
            "parent_tool_use_id": null,
            "session_id": self.session,
            "uuid": uuid(),
        });
        // Claude 2.1.312 names the API's message on each event of its
        // stream, and on its start how thinking shows.
        if frame["event"]["type"] == "message_start" {
            frame["ttft_ms"] = json!(1);
            frame["thinking_display"] = json!("updates");
            self.streaming = frame["event"]["message"]["id"].clone();
        }
        frame["api_message_id"] = self.streaming.clone();
        self.send(frame).await;
    }

    async fn tool_use(&mut self, request: &str, message: &str, tool: &Tool) -> (String, Value) {
        let (name, input) = claude_tool(tool, &self.cwd);
        let id = self.ids.next("toolu_fake");
        let block = json!({
            "type": "tool_use",
            "id": id,
            "name": name,
            "input": input,
            "caller": { "type": "direct" },
        });
        let mut frame = self.assistant(request, message, block);
        if self.within.is_none() {
            frame["wire_tool_inputs"] = json!({ id.clone(): input.clone() });
        }
        self.send(frame).await;
        (id, input)
    }

    /// What a call returns: a configured tool server's answer, or the
    /// script's output.
    async fn outcome(&mut self, tool: &Tool, input: &Value) -> Result<String, String> {
        let (name, _) = claude_tool(tool, &self.cwd);
        if let Some((server, tool_name)) = crate::mcp::ToolServers::split(&name)
            && let Some(answer) = self.servers.call(server, tool_name, input).await
        {
            return answer;
        }
        Ok(tool.outcome.text())
    }

    /// The tool's result row: its output, or the refusal or failure text.
    async fn tool_result(
        &mut self,
        id: &str,
        tool: &Tool,
        input: &Value,
        outcome: Result<String, String>,
    ) {
        let (name, _) = claude_tool(tool, &self.cwd);
        let (content, ran, sidecar) = match outcome {
            Ok(output) if tool.outcome.error => (
                output.clone(),
                Ran::Failed,
                json!(format!("Error: {output}")),
            ),
            Ok(output) => {
                if self.edit_files
                    && let Err(error) = crate::claude::support::apply_file_tool(&name, input)
                {
                    eprintln!("fake-claude: {name}: {error}");
                }
                match self.task_tool(&name, input) {
                    Some((said, sidecar)) => (said, Ran::Done, sidecar),
                    None => {
                        let sidecar = sidecar(&name, input, &output);
                        (output, Ran::Done, sidecar)
                    }
                }
            }
            Err(refusal) => (
                refusal.clone(),
                Ran::Refused,
                json!(format!("Error: {refusal}")),
            ),
        };
        self.user_result(id, json!(content), ran, sidecar).await;
    }

    async fn user_result(&mut self, id: &str, content: Value, ran: Ran, sidecar: Value) {
        let mut block = json!({ "type": "tool_result", "tool_use_id": id, "content": content });
        if ran != Ran::Done {
            block["is_error"] = json!(true);
        }
        // Claude 2.1.312 says how each call was decided: allowed by its
        // configuration, or refused by the person.
        let meta = if ran == Ran::Refused {
            json!({
                "id": id,
                "non_execution_kind": "permission-rule",
                "permission_decision": { "decision": "reject", "source": "user_reject" },
            })
        } else {
            json!({ "id": id, "permission_decision": { "decision": "accept", "source": "config" } })
        };
        let mut frame = json!({
            "type": "user",
            "message": { "role": "user", "content": [block] },
            "parent_tool_use_id": null,
            "session_id": self.session,
            "timestamp": timestamp(),
            "tool_result_meta": [meta],
            "tool_use_result": sidecar,
            "uuid": uuid(),
        });
        // A subagent's result has no sidecar.
        if self.within.is_some()
            && let Some(fields) = frame.as_object_mut()
        {
            fields.remove("tool_use_result");
        }
        self.tag(&mut frame);
        self.send(frame).await;
    }

    /// What a task tool says and returns, as Claude's do: a created task
    /// gets the next id; an update reports the status it changed.
    fn task_tool(&mut self, name: &str, input: &Value) -> Option<(String, Value)> {
        let text = |key: &str| input[key].as_str().unwrap_or_default().to_owned();
        match name {
            "TaskCreate" => {
                let id = (self.tasks.len() + 1).to_string();
                let subject = text("subject");
                self.tasks.push((id.clone(), "pending".into()));
                Some((
                    format!("Task #{id} created successfully: {subject}"),
                    json!({ "task": { "id": id, "subject": subject } }),
                ))
            }
            "TaskUpdate" => {
                let id = text("taskId");
                let to = text("status");
                let task = self.tasks.iter_mut().find(|(known, _)| *known == id)?;
                let from = std::mem::replace(&mut task.1, to.clone());
                Some((
                    format!("Updated task #{id} status"),
                    json!({
                        "statusChange": { "from": from, "to": to },
                        "success": true,
                        "taskId": id,
                        "updatedFields": ["status"],
                    }),
                ))
            }
            _ => None,
        }
    }

    /// Send a control request and wait for its response, or for the turn to
    /// be cut short.
    /// An allow that sets the permission mode (an approved plan's way out
    /// of plan mode) switches it, and Claude says so in a status message.
    async fn apply_mode(&mut self, answer: &Value) {
        let response = &answer["response"];
        if response["behavior"] != "allow" {
            return;
        }
        let set = response["updatedPermissions"]
            .as_array()
            .into_iter()
            .flatten()
            .rev()
            .filter(|update| update["type"] == "setMode")
            .find_map(|update| update["mode"].as_str());
        let Some(mode) = set else { return };
        self.mode = mode.to_owned();
        let status = json!({
            "type": "system",
            "subtype": "status",
            "status": null,
            "permissionMode": self.mode,
            "uuid": uuid(),
            "session_id": self.session,
        });
        self.send(status).await;
    }

    async fn request(&mut self, mut body: Value) -> Option<Value> {
        if let Some(within) = &self.within {
            body["agent_id"] = json!(within.task);
        }
        let id = uuid();
        let call = body["tool_use_id"].as_str().map(str::to_owned);
        self.send(json!({ "type": "control_request", "request_id": id, "request": body }))
            .await;
        loop {
            if let Some(answer) = self.answers.remove(&id) {
                self.apply_mode(&answer).await;
                return Some(answer);
            }
            // An interrupt cancels an open permission request, as Claude
            // does, and refuses the call it was for.
            if self.interrupting
                && let Some(call) = &call
            {
                self.send(json!({ "type": "control_cancel_request", "request_id": id }))
                    .await;
                self.user_result(
                    call,
                    json!(REFUSED),
                    Ran::Refused,
                    json!("User rejected tool use"),
                )
                .await;
                self.refused_call = true;
                return None;
            }
            if self.interrupting {
                return None;
            }
            // A stopped subagent's open request goes with it; its call has
            // no result, as a stopped subagent's running call has none.
            if self.within_stopped() {
                self.send(json!({ "type": "control_cancel_request", "request_id": id }))
                    .await;
                return None;
            }
            if self.eof {
                return None;
            }
            self.pump().await;
        }
    }

    async fn ask(&mut self, request: &str, message: &str, ask: Ask) {
        match ask {
            Ask::Permission(tool) => {
                let (id, input) = self.tool_use(request, message, &tool).await;
                let (name, _) = claude_tool(&tool, &self.cwd);
                let mut body = json!({
                    "subtype": "can_use_tool",
                    "tool_name": name,
                    "display_name": name,
                    "input": input,
                    "tool_use_id": id,
                    "permission_suggestions": [{
                        "type": "addRules",
                        "behavior": "allow",
                        "destination": "localSettings",
                        "rules": [{ "toolName": name }],
                    }],
                });
                // 2.1.325 says what a subagent's call is for and the folder
                // it would touch.
                if self.within.is_some() {
                    body["description"] =
                        json!(input["description"].as_str().unwrap_or(name.as_str()));
                    body["blocked_path"] = json!(self.cwd);
                }
                let answer = self.request(body).await;
                let Some(answer) = answer else { return };
                let outcome = match allowed(&answer) {
                    Ok(()) => {
                        self.run_tool(&tool).await;
                        Ok(tool.outcome.text())
                    }
                    Err(refusal) => Err(refusal),
                };
                self.tool_result(&id, &tool, &input, outcome).await;
            }
            Ask::Question { questions } => {
                let input =
                    json!({ "questions": questions.iter().map(question).collect::<Vec<_>>() });
                let id = self
                    .named_tool_use(request, message, "AskUserQuestion", &input)
                    .await;
                let answer = self
                    .request(json!({
                        "subtype": "can_use_tool",
                        "tool_name": "AskUserQuestion",
                        "display_name": "AskUserQuestion",
                        "input": input,
                        "tool_use_id": id,
                        "requires_user_interaction": true,
                    }))
                    .await;
                let Some(answer) = answer else { return };
                match allowed(&answer) {
                    Ok(()) => {
                        let updated = &answer["response"]["updatedInput"];
                        let answers = updated["answers"].clone();
                        let said = answers
                            .as_object()
                            .into_iter()
                            .flatten()
                            .map(|(question, answer)| {
                                format!(
                                    "\"{question}\"=\"{}\"",
                                    answer.as_str().unwrap_or_default()
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(", ");
                        let content = format!(
                            "Your questions have been answered: {said}. You can now continue with the user's answers in mind."
                        );
                        let sidecar =
                            json!({ "questions": input["questions"], "answers": answers });
                        self.user_result(&id, json!(content), Ran::Done, sidecar)
                            .await;
                    }
                    Err(refusal) => {
                        self.user_result(
                            &id,
                            json!(refusal),
                            Ran::Refused,
                            json!(format!("Error: {refusal}")),
                        )
                        .await;
                    }
                }
            }
            Ask::Plan { markdown } => {
                let input = json!({ "plan": markdown });
                let id = self
                    .named_tool_use(request, message, "ExitPlanMode", &input)
                    .await;
                let answer = self
                    .request(json!({
                        "subtype": "can_use_tool",
                        "tool_name": "ExitPlanMode",
                        "display_name": "ExitPlanMode",
                        "input": input,
                        "tool_use_id": id,
                        "requires_user_interaction": true,
                    }))
                    .await;
                let Some(answer) = answer else { return };
                match allowed(&answer) {
                    Ok(()) => {
                        let content = format!(
                            "User has approved your plan. You can now start coding.\n\n## Approved Plan:\n{markdown}"
                        );
                        let sidecar = json!({ "plan": markdown, "isAgent": false });
                        self.user_result(&id, json!(content), Ran::Done, sidecar)
                            .await;
                    }
                    Err(refusal) => {
                        self.user_result(
                            &id,
                            json!(refusal),
                            Ran::Refused,
                            json!(format!("Error: {refusal}")),
                        )
                        .await;
                    }
                }
            }
            Ask::Form {
                server,
                message: prompt,
                schema,
            } => {
                let name = format!("mcp__{server}__ask");
                let id = self
                    .named_tool_use(request, message, &name, &json!({}))
                    .await;
                // 2.1.325 lists the form's fields in the schema's order.
                let order = property_order(&schema);
                self.schema = Some(schema);
                let answer = self
                    .request(json!({
                        "subtype": "elicitation",
                        "mcp_server_name": server,
                        "message": prompt,
                        "mode": "form",
                        "property_order": order,
                        "requested_schema": crate::script::SCHEMA_SLOT,
                    }))
                    .await;
                let Some(answer) = answer else { return };
                let action = answer["response"]["action"]
                    .as_str()
                    .unwrap_or("cancel")
                    .to_owned();
                let mut said = format!("elicitation {action}");
                if let Some(content) = answer["response"].get("content") {
                    said.push(' ');
                    said.push_str(&content.to_string());
                }
                let blocks = json!([{ "type": "text", "text": said }]);
                self.user_result(&id, blocks.clone(), Ran::Done, blocks)
                    .await;
            }
            Ask::Link { .. } | Ask::Grant { .. } => {
                unreachable!("refused when the script loaded")
            }
        }
    }

    async fn named_tool_use(
        &mut self,
        request: &str,
        message: &str,
        name: &str,
        input: &Value,
    ) -> String {
        let tool = Tool {
            name: Some(name.to_owned()),
            class: crate::ToolClass::Consequential,
            input: Some(input.clone()),
            outcome: Default::default(),
            wait_for: None,
        };
        self.tool_use(request, message, &tool).await.0
    }

    async fn succeed(&mut self, calls: u32, prompts: &[String]) {
        let mut frame = json!({
            "type": "result",
            "subtype": "success",
            "api_error_status": null,
            "credential_expires_at": credential_expires_at(),
            "duration_api_ms": 1,
            "duration_ms": self.turn_ms,
            "fast_mode_disabled_reason": "sdk_opt_in_required",
            "fast_mode_state": "off",
            // Claude 2.1.289 also times each response.
            "first_content_frame_ms": 1,
            "time_to_request_ms": 1,
            "ttft_ms": 1,
            "ttft_stream_ms": 1,
            "is_error": false,
            "modelUsage": self.model_usage(),
            "model_usage_since_last_result": self.model_usage(),
            "result_index": 0,
            "safety_stops": 0,
            "subagent_stats": subagent_stats(),
            "num_turns": calls + 1,
            "permission_denials": [],
            "queued_turn_count": self.queue.len(),
            "result": self.last_text,
            "session_id": self.session,
            "stop_reason": "end_turn",
            "terminal_reason": "completed",
            "total_cost_usd": 0.0,
            "usage": result_usage(),
            "uuid": uuid(),
        });
        answered(&mut frame, prompts);
        self.send(frame).await;
    }

    /// Drop the rest of a cut turn's steps.
    fn skip_turn(&mut self) {
        while let Some(step) = crate::script::next_step(&mut self.steps) {
            if step == Step::TurnEnd {
                break;
            }
        }
    }

    /// An interrupt cuts the turn short the way Claude does: the
    /// interruption marker, then an error result.
    async fn interrupted(&mut self, calls: u32, prompts: &[String]) {
        self.skip_turn();
        let marker = if std::mem::take(&mut self.refused_call) {
            "[Request interrupted by user for tool use]"
        } else {
            "[Request interrupted by user]"
        };
        let frame = json!({
            "type": "user",
            "message": { "role": "user", "content": [{ "type": "text", "text": marker }] },
            "parent_tool_use_id": null,
            "session_id": self.session,
            "timestamp": timestamp(),
            "uuid": uuid(),
        });
        self.send(frame).await;
        let mut frame = json!({
            "type": "result",
            "subtype": "error_during_execution",
            "duration_api_ms": 1,
            "duration_ms": 1,
            "errors": [],
            "fast_mode_disabled_reason": "sdk_opt_in_required",
            "fast_mode_state": "off",
            "is_error": true,
            "modelUsage": {},
            "model_usage_since_last_result": {},
            "result_index": 0,
            "safety_stops": 0,
            "subagent_stats": subagent_stats(),
            "num_turns": calls + 1,
            "permission_denials": [],
            "queued_turn_count": self.queue.len(),
            "session_id": self.session,
            "stop_reason": null,
            "terminal_reason": if calls > 0 { "aborted_tools" } else { "aborted_streaming" },
            "total_cost_usd": 0.0,
            "usage": result_usage(),
            "uuid": uuid(),
        });
        answered(&mut frame, prompts);
        self.send(frame).await;
    }
}

/// A message's token tally: `context` tokens in, when the script names a
/// context in use.
fn usage() -> Value {
    json!({
        "cache_creation": { "ephemeral_1h_input_tokens": 0, "ephemeral_5m_input_tokens": 0 },
        "cache_creation_input_tokens": 0,
        "cache_read_input_tokens": 0,
        "inference_geo": "not_available",
        "input_tokens": 1,
        "output_tokens": 1,
        "service_tier": "standard",
        "speed": "standard",
    })
}

/// A turn's token tally, as its result carries it.
pub(crate) fn turn_usage() -> Value {
    let mut usage = usage();
    usage["iterations"] = json!([]);
    usage["output_tokens_details"] = json!({ "thinking_tokens": 0 });
    usage["server_tool_use"] = json!({ "web_fetch_requests": 0, "web_search_requests": 0 });
    usage
}

/// A turn result's usage: the turn's, and the fallback credit Claude
/// 2.1.289 reports on results alone.
fn result_usage() -> Value {
    let mut usage = turn_usage();
    usage["fallback_credit"] = Value::Null;
    usage
}

/// The names of a form schema's properties, in the order it lists them: a
/// parsed JSON value would sort them.
fn property_order(schema: &crate::script::Schema) -> Vec<String> {
    struct Keys(Vec<String>);
    impl<'de> serde::Deserialize<'de> for Keys {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            struct Visitor;
            impl<'de> serde::de::Visitor<'de> for Visitor {
                type Value = Keys;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("an object")
                }
                fn visit_map<A: serde::de::MapAccess<'de>>(
                    self,
                    mut map: A,
                ) -> Result<Keys, A::Error> {
                    let mut keys = Vec::new();
                    while let Some((key, _)) = map.next_entry::<String, serde::de::IgnoredAny>()? {
                        keys.push(key);
                    }
                    Ok(Keys(keys))
                }
            }
            deserializer.deserialize_map(Visitor)
        }
    }
    #[derive(serde::Deserialize)]
    struct Form {
        #[serde(default)]
        properties: Option<Keys>,
    }
    serde_json::from_str::<Form>(schema.text())
        .ok()
        .and_then(|form| form.properties)
        .map(|keys| keys.0)
        .unwrap_or_default()
}

/// When the session's sign-in lapses, which 2.1.325 says on each successful
/// result: two days from now.
fn credential_expires_at() -> String {
    (jiff::Timestamp::now() + jiff::SignedDuration::from_hours(48))
        .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

/// A running subagent's tally, as its task frames carry it.
fn subagent_usage(agent: &Running) -> Value {
    json!({
        "total_tokens": 0,
        "tool_uses": agent.tools,
        "duration_ms": agent.started.elapsed().as_millis() as u64,
    })
}

/// What a stopped subagent's call returns.
const INTERRUPTED: &str = "[Request interrupted by user for tool use]";

fn subagent_stats() -> Value {
    json!({
        "by_type": {},
        "completed": 0,
        "failed": 0,
        "killed": { "parent": 0, "system": 0, "user": 0 },
        "max_depth": 0,
        "refused": { "budget": 0, "concurrency_limit": 0, "depth_limit": 0 },
        "requested": { "background": 0, "foreground": 0, "unset": 0 },
        "spawned": 0,
        "spawned_by_subagents": 0,
        "started_in_background": 0,
    })
}

/// How a call ended: it ran, it ran and failed, or the person refused it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ran {
    Done,
    Failed,
    Refused,
}

/// What Claude answers a call the person refused.
const REFUSED: &str = "The user doesn't want to proceed with this tool use. The tool use was rejected (eg. if it was a file edit, the new_string was NOT written to the file). STOP what you are doing and wait for the user to tell you how to proceed.";

/// A result names the prompts its turn answered: the first, and all of
/// them.
fn answered(result: &mut Value, prompts: &[String]) {
    if let Some(first) = prompts.first() {
        result["user_message_uuid"] = json!(first);
        result["user_message_uuids"] = json!(prompts);
    }
}

/// The allow or the refusal text of a `can_use_tool` answer.
fn allowed(answer: &Value) -> Result<(), String> {
    let response = &answer["response"];
    if answer["subtype"] == "success" && response["behavior"] == "allow" {
        return Ok(());
    }
    Err(response["message"]
        .as_str()
        .filter(|message| !message.is_empty())
        .unwrap_or(REFUSED)
        .to_owned())
}

fn question(question: &Question) -> Value {
    json!({
        "question": question.question,
        "header": question.header,
        "multiSelect": question.multi_select,
        "options": question.options.iter().map(|option| {
            let mut offered = json!({
                "label": option.label(),
                "description": option.description(),
            });
            if let Some(preview) = option.preview() {
                offered["preview"] = json!(preview);
            }
            offered
        }).collect::<Vec<_>>(),
    })
}

fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or_default()
}

/// The script's commands, then the project's own: as Claude does, those
/// in `.claude/commands` of the folder it was started in, each named by its
/// file and described by its first line. Claude lists a project's commands
/// only when started inside that project.
fn with_project_commands(
    mut commands: Vec<OfferedCommand>,
    cwd: &std::path::Path,
) -> Vec<OfferedCommand> {
    let Ok(entries) = std::fs::read_dir(cwd.join(".claude").join("commands")) else {
        return commands;
    };
    let mut project: Vec<OfferedCommand> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path
                .extension()
                .is_some_and(|extension| extension == "md")
                .then(|| path.file_stem()?.to_str().map(str::to_owned))??;
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            Some(OfferedCommand {
                name,
                description: text.lines().next().unwrap_or_default().trim().to_owned(),
                argument_hint: String::new(),
            })
        })
        .filter(|command| commands.iter().all(|listed| listed.name != command.name))
        .collect();
    project.sort_by(|a, b| a.name.cmp(&b.name));
    commands.extend(project);
    commands
}

/// The Claude tool a scripted call names, with its input.
pub fn claude_tool(tool: &Tool, cwd: &str) -> (String, Value) {
    let name = tool.name.clone().unwrap_or_else(|| {
        if tool.is_exploration() {
            "Read".into()
        } else {
            "Bash".into()
        }
    });
    let input = tool.input.clone().unwrap_or_else(|| match name.as_str() {
        "Read" => json!({ "file_path": format!("{cwd}/README.md") }),
        "Bash" => json!({ "command": "true", "description": "Run a command" }),
        "Grep" => json!({ "pattern": "TODO" }),
        "Glob" => json!({ "pattern": "**/*" }),
        _ => json!({}),
    });
    (name, input)
}

/// The `tool_use_result` Claude writes beside a successful call's result.
pub fn sidecar(name: &str, input: &Value, output: &str) -> Value {
    match name {
        "Bash" => json!({
            "stdout": output,
            "stderr": "",
            "interrupted": false,
            "isImage": false,
            "noOutputExpected": false,
        }),
        "Read" => json!({
            "type": "text",
            "file": {
                "filePath": input["file_path"],
                "content": output,
                "numLines": output.lines().count(),
                "startLine": 1,
                "totalLines": output.lines().count(),
            },
        }),
        _ => json!(output),
    }
}
