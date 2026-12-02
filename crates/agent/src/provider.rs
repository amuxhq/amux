//! The provider child: how it is started for each kind, how its output
//! becomes facts, and how the interpreter's effects reach it.
//!
//! Headless Claude is a plain child speaking stream-JSON on stdin and
//! stdout. Claude in a terminal runs on a pseudo-terminal amux types into;
//! its facts are hook payloads (on private/hooks.sock) and its transcript
//! rows. Codex's app server and an ACP agent are plain children speaking
//! JSON-RPC on stdin and stdout, one message per line, on every platform.
//! Every child is started into the agent's [`Family`], so a kill reaches
//! whatever it started.
//!
//! The child's exit is what ends the agent, never the end of its output: a
//! straggler the provider left behind can hold a terminal or a pipe open
//! forever, so after the exit the output still buffered is collected for a
//! moment and the reader is then abandoned, not joined.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use claude_protocol::stream as claude_stream;
use codex_protocol::client::{
    Capabilities, ClientInfo, InitializeParams, InjectedContent, InjectedItem, ThreadForkParams,
    ThreadResumeParams, ThreadStartParams,
};
use codex_protocol::items::{LocalImageInput, UserInput};
use codex_protocol::{ClientMessage, ClientNotification, ClientRequest, RequestId, ServerMessage};
use interpret::{Channel, Effect, Fact};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::ChildStdin;
use tokio::sync::{mpsc, oneshot};
use wire::{AgentSpec, Attachment};

use crate::tail::{Tail, Watch};
use crate::terminal::{self, KeyStep};
use crate::{Family, dir};

/// How long output still in flight is collected after the child exits.
const TRAILING_OUTPUT: Duration = Duration::from_millis(300);
/// How long terminal Claude's output must stay quiet after its input goes
/// live before it counts as ready, so a first screen that is its
/// folder-trust dialog is seen before anything is typed into it.
const FIRST_SCREEN_QUIET: Duration = Duration::from_millis(100);
/// The longest the first screen is waited for once input is live.
const FIRST_SCREEN_WAIT: Duration = Duration::from_millis(500);
/// The request ids of the agent's own Codex handshake; the interpreter's
/// requests are numbered amux-N.
const CODEX_INITIALIZE: &str = "agent-initialize";
const CODEX_THREAD: &str = interpret::codex::THREAD_REQUEST;
/// How long an ACP agent has to answer each request of its handshake:
/// long enough for an agent that loads a lot at its start, or reaches a
/// slow network for its sign-in.
pub const ACP_HANDSHAKE_WAIT: Duration = Duration::from_secs(60);
/// How long Codex's app server has to answer the agent's `initialize`, so a
/// server that runs but never answers does not leave the agent starting
/// for good. Codex answers in well under a second; the rest is room for a
/// slow machine's first start.
pub const CODEX_HANDSHAKE_WAIT: Duration = Duration::from_secs(60);
/// The longest line a provider's output may hold, ending included. One
/// Codex item can carry a turn's screenshots, tens of MiB; a line past this
/// is a provider gone wrong, and reading it whole would only grow the
/// agent's memory until something gave.
pub(crate) const MAX_LINE: usize = 128 * 1024 * 1024;
/// How long a resume keeps asking for a thread another Codex server still
/// writes. A killed agent's server is told to finish by its tether, but
/// Codex can take seconds to exit and holds the thread until it does.
const CODEX_WRITER_WAIT: Duration = Duration::from_secs(30);
/// The pause before asking again for a thread another server holds.
const CODEX_WRITER_RETRY: Duration = Duration::from_millis(250);

/// What the provider did.
#[derive(Debug)]
pub enum ProviderEvent {
    Fact(Fact),
    /// The child exited, with its code when it had one.
    Exited(Option<i32>),
    /// Terminal Claude's messaging socket and the token it takes, as its
    /// hooks report them.
    Messaging(crate::claude::hooks::MessagingCredentials),
    /// A write of the provider's own state into private/ failed. The state
    /// is what the next incarnation resumes from, so an incarnation that
    /// cannot record it ends rather than run on as if it had.
    WriteFailed {
        path: PathBuf,
        error: io::Error,
    },
    /// The provider runs but never got going, in these words: an ACP agent
    /// that did not answer its handshake in time. The host kills it and
    /// ends the incarnation as for one that could not be started.
    Unstarted(String),
}

/// Writes the provider's state to `path` in private/, and reports the
/// failure to the host when the write fails: the host ends the incarnation
/// the same way it does for a journal write that fails. Every write of
/// state the next incarnation resumes from goes through here; a write that
/// only helps a dump does not.
async fn persist(events: &mpsc::Sender<ProviderEvent>, path: &Path, bytes: impl AsRef<[u8]>) {
    if let Err(error) = std::fs::write(path, bytes) {
        let _ = events
            .send(ProviderEvent::WriteFailed {
                path: path.to_path_buf(),
                error,
            })
            .await;
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("starting {command}: {source}")]
    Spawn { command: String, source: io::Error },
    /// Terminal Claude is hosted on Unix only: ConPTY re-renders the child's
    /// output in its own escape sequences, and Claude's messaging socket and
    /// the fake's raw console mode are Unix-only. docs/ARCHITECTURE.md
    /// records the gap under "Windows, as a stated cost".
    #[error(
        "terminal Claude is not hosted on Windows in this build; headless Claude and Codex are"
    )]
    TerminalOnWindows,
    #[error(
        "terminal Claude needs Claude Code {} or later; this machine has {found}. Update Claude, or chat in amux",
        crate::claude::version::MIN_TERMINAL
    )]
    ClaudeTooOld { found: String },
    /// A later process of an ACP agent with a conversation whose saved id
    /// cannot be read: opening a new session would pass a fresh
    /// conversation off as the old one reopened.
    #[error(
        "the id of the agent's conversation, saved in {}, cannot be read, so the conversation cannot be reopened; amux does not start a new one in its place",
        Path::new(dir::PRIVATE).join(dir::PROVIDER_SESSION).display()
    )]
    SessionLost,
    #[error("{0}")]
    Io(#[from] io::Error),
}

/// A plain child's stdin, shared with the handshake that writes first.
type Stdin = Arc<tokio::sync::Mutex<Option<ChildStdin>>>;

/// How a plain child is asked to finish, beside the end of its input.
#[derive(Clone, Copy)]
enum Finish {
    /// The end of its input, and on Unix SIGTERM too.
    Signal,
    /// The end of its input alone.
    EndOfInput,
}

enum Input {
    Stdin(Stdin, Finish),
    /// Keystrokes for the typing task.
    Terminal(mpsc::UnboundedSender<Vec<KeyStep>>),
    Closed,
}

/// The running provider child.
pub struct Provider {
    input: Input,
    /// The plain child's own process, pinned so its pid can't be reused
    /// under the stop's signal or an uncontained agent's kill.
    process: Option<os::process::ProcessRef>,
    /// What the provider was started into: a kill ends all of it.
    family: Family,
    /// Tells the task waiting on a plain child that it was killed.
    kill: Option<oneshot::Sender<()>>,
    terminal: Option<pty_host::PtyHandle>,
    messaging: Option<crate::claude::hooks::MessagingCredentials>,
    session: String,
    dir: PathBuf,
    events: mpsc::Sender<ProviderEvent>,
    followers: Vec<Follower>,
    /// The transcript followed last, beside which Claude writes its
    /// subagents' files.
    transcript: Option<PathBuf>,
    subagents: crate::claude::subagents::Followers,
    /// What an ACP agent's prompts may carry, as its `initialize` answer
    /// said; None for the other kinds.
    takes: Option<Arc<std::sync::Mutex<crate::acp::Takes>>>,
    /// An ACP agent's: the request that opened its session, as the
    /// handshake sent it, which the interpreter has sent again once a
    /// person may have signed in ([`Effect::AcpReopen`]).
    acp_opening: Option<Arc<std::sync::Mutex<Option<Vec<u8>>>>>,
}

/// A plain child started into the agent's family: the child, its place in
/// the family (released once it has exited), and its process, pinned.
type Member = (
    tokio::process::Child,
    Option<os::process::Member>,
    Option<os::process::ProcessRef>,
);

/// Starts a plain child into `family`: `command` readied for it, then
/// started by `spawn`. `what` names the child if its tether can't be made
/// (Unix), in which case it is killed and the start fails.
fn start_member(
    family: &Family,
    mut command: tokio::process::Command,
    spec: &AgentSpec,
    what: &str,
    spawn: impl FnOnce(tokio::process::Command) -> io::Result<tokio::process::Child>,
) -> Result<Member, ProviderError> {
    family.prepare(&mut command);
    let mut child = spawn(command).map_err(|source| ProviderError::Spawn {
        command: spec.provider_command.clone(),
        source,
    })?;
    let process = os::process::ProcessRef::of_child(&child).ok();
    match family.join(&child) {
        Ok(member) => Ok((child, member, process)),
        Err(source) => {
            let _ = child.start_kill();
            Err(ProviderError::Spawn {
                command: format!("{what}'s tether"),
                source,
            })
        }
    }
}

/// Asked of headless Claude so a command's row can open on what it is for
/// while the model is still writing the command: Claude streams a call's
/// input in the order the model writes its fields, and by its own tool
/// definition's order the description comes last, after commands that can
/// take the model many seconds to write.
const DESCRIPTION_FIRST: &str = "When you call the Bash tool, write its \"description\" field before its \"command\" field in the input JSON.";

/// Adds `text` to the system prompt the agent's own arguments append, so
/// neither flag can displace the other, or appends it alone.
fn append_system_prompt(args: &mut Vec<String>, text: &str) {
    const FLAG: &str = "--append-system-prompt";
    for index in 0..args.len() {
        if args[index] == FLAG
            && let Some(value) = args.get_mut(index + 1)
        {
            *value = format!("{value}\n\n{text}");
            return;
        }
        if let Some(value) = args[index]
            .strip_prefix(FLAG)
            .and_then(|rest| rest.strip_prefix('='))
        {
            args[index] = format!("{FLAG}={value}\n\n{text}");
            return;
        }
    }
    args.extend([FLAG.to_owned(), text.to_owned()]);
}

impl Provider {
    pub async fn spawn(
        spec: &AgentSpec,
        dir: &Path,
        events: mpsc::Sender<ProviderEvent>,
        clock: Arc<dyn crate::clock::Clock>,
        family: Family,
    ) -> Result<Self, ProviderError> {
        match wire::Kind::try_from(spec.kind) {
            Ok(wire::Kind::ClaudeSdk) => Self::spawn_sdk(spec, dir, events, family).await,
            Ok(wire::Kind::ClaudePty) => Self::spawn_terminal(spec, dir, events, family).await,
            Ok(wire::Kind::Codex) => Self::spawn_codex(spec, dir, events, clock, family).await,
            Ok(wire::Kind::Acp) => Self::spawn_acp(spec, dir, events, clock, family).await,
            Ok(wire::Kind::Unspecified) | Err(_) => {
                unreachable!("run refuses any other kind")
            }
        }
    }

    /// Headless Claude: `claude -p` over stream-JSON, told to echo each
    /// user message so its reflection carries the uuid it was sent with,
    /// and to send its reply as it is written rather than whole.
    async fn spawn_sdk(
        spec: &AgentSpec,
        dir: &Path,
        events: mpsc::Sender<ProviderEvent>,
        family: Family,
    ) -> Result<Self, ProviderError> {
        let (session, resume) = claude_session(spec, dir)?;
        let program = crate::program::find(&spec.provider_command, &spec.provider_env);
        // A `.cmd` shim's shell can carry neither a line break nor a long
        // line: what Claude takes as a file goes as one.
        let by_file = crate::program::through_cmd(&program);
        let (mut args, settings, withheld) = claude_launch(spec, dir, false, by_file)?;
        append_system_prompt(&mut args, DESCRIPTION_FIRST);
        if by_file {
            system_prompt_by_file(&mut args, dir)?;
        }
        if withheld {
            let _ = events
                .send(ProviderEvent::Fact(Fact {
                    channel: Channel::Agent,
                    payload: interpret::claude_pty::tools_withheld_fact(),
                }))
                .await;
        }
        let mut command = tokio::process::Command::new(&program);
        command
            .args(&args)
            .args([
                "--print",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
                "--include-partial-messages",
                "--permission-prompt-tool",
                "stdio",
                "--replay-user-messages",
            ])
            .args(claude_opening(spec, &session, resume))
            .args(["--settings", &settings])
            .current_dir(&spec.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(provider_log(dir)?)
            .kill_on_drop(false);
        environment(&mut command, spec);
        // Claude finishes its turn after its input closes: in the family,
        // it ends when the agent dies instead.
        let (mut child, member, process) =
            start_member(&family, command, spec, "Claude", |mut command| {
                command.spawn()
            })?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");

        let lines = events.clone();
        let cwd = PathBuf::from(&spec.cwd);
        let reader = tokio::spawn(async move {
            let mut stdout = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = stdout.next_line().await {
                let fact = Fact {
                    channel: Channel::Stream,
                    payload: crate::notebook::annotate_stream(line, &cwd).into_bytes(),
                };
                if lines.send(ProviderEvent::Fact(fact)).await.is_err() {
                    break;
                }
            }
        });
        let (kill, killed) = oneshot::channel();
        let exited = events.clone();
        tokio::spawn(async move {
            let status = tokio::select! {
                status = child.wait() => status,
                _ = killed => {
                    let _ = child.start_kill();
                    child.wait().await
                }
            };
            if let Some(member) = member {
                member.release().await;
            }
            let _ = tokio::time::timeout(TRAILING_OUTPUT, reader).await;
            let code = status.ok().and_then(|status| status.code());
            let _ = exited.send(ProviderEvent::Exited(code)).await;
        });

        let mut provider = Self {
            input: Input::Stdin(
                Arc::new(tokio::sync::Mutex::new(Some(stdin))),
                Finish::Signal,
            ),
            process,
            family,
            kill: Some(kill),
            terminal: None,
            messaging: None,
            session,
            dir: dir.to_owned(),
            events,
            followers: Vec::new(),
            transcript: None,
            subagents: Default::default(),
            takes: None,
            acp_opening: None,
        };
        // Claude reports nothing until it is asked; its answer is what says
        // it takes input. amux's interrupt ends the turn and leaves
        // background work running on every kind; Claude spares background
        // subagents on an interrupt, as it spares background shells, only
        // for a host that says it can stop each task on its own. The two
        // forwarding options put every subagent's whole conversation in the
        // stream, nested subagents' included; without them Claude streams
        // only direct subagents' tool calls.
        let initialize = claude_stream::ControlRequest::new(
            "agent-initialize",
            claude_stream::ControlRequestBody::Initialize(
                claude_stream::control::InitializeRequestBody {
                    per_task_stop_affordance: Some(true),
                    forward_subagent_text: Some(true),
                    forward_nested_subagent_tool_calls: Some(true),
                    ..Default::default()
                },
            ),
        );
        provider
            .write_line(&claude_stream::encode(
                &claude_stream::Input::ControlRequest(initialize),
            ))
            .await?;
        Ok(provider)
    }

    /// Codex: one app server per agent, on stdio (`app-server --listen
    /// stdio://`), with the agent as its one client. The agent does the
    /// handshake (initialize, initialized, then thread/start or, for a later
    /// incarnation, thread/resume); every message the server sends the agent
    /// is a fact, and the interpreter writes everything after the handshake.
    ///
    /// The server has [`CODEX_HANDSHAKE_WAIT`] on `clock` to answer
    /// `initialize`; one that runs but never answers is reported unstarted,
    /// and the host kills it. When the server's output ends, or cannot be
    /// read on, while it still runs, it is asked to finish, and its exit
    /// then ends the incarnation.
    async fn spawn_codex(
        spec: &AgentSpec,
        dir: &Path,
        events: mpsc::Sender<ProviderEvent>,
        clock: Arc<dyn crate::clock::Clock>,
        family: Family,
    ) -> Result<Self, ProviderError> {
        let session_path = dir.join(dir::PRIVATE).join(dir::PROVIDER_SESSION);
        let thread = std::fs::read_to_string(&session_path)
            .ok()
            .map(|thread| thread.trim().to_owned())
            .filter(|thread| !thread.is_empty() && spec.incarnation > 1);
        let program = crate::program::find(&spec.provider_command, &spec.provider_env);
        let mut command = tokio::process::Command::new(program);
        command
            .args(codex_args(spec, dir))
            .args(["app-server", "--listen", "stdio://"])
            .current_dir(&spec.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(provider_log(dir)?)
            .kill_on_drop(false);
        environment(&mut command, spec);
        // In the family, the server and the commands it runs end when the
        // agent dies.
        let (mut child, member, process) =
            start_member(&family, command, spec, "Codex", |mut command| {
                command.spawn()
            })?;
        let stdin: Stdin = Arc::new(tokio::sync::Mutex::new(Some(
            child.stdin.take().expect("stdin is piped"),
        )));
        let mut stdout = BufReader::new(child.stdout.take().expect("stdout is piped"));

        let (initialized, on_initialized) = oneshot::channel();
        let (ended, on_ended) = oneshot::channel::<()>();
        let (held, mut on_held) = mpsc::unbounded_channel::<()>();
        let lines = events.clone();
        let writer_wait = tokio::time::Instant::now() + CODEX_WRITER_WAIT;
        let reader = tokio::spawn(async move {
            let mut initialized = Some(initialized);
            loop {
                let line = match read_line(&mut stdout, MAX_LINE).await {
                    Some(Ok(line)) => line,
                    None => break,
                    Some(Err(error)) => {
                        eprintln!("amux agent: reading Codex's output: {error}");
                        break;
                    }
                };
                let decoded = codex_protocol::decode(&line);
                // The previous incarnation's server still writes the thread:
                // ask again until it lets go, rather than hand the refusal
                // on, which ends the incarnation.
                if let Ok(ServerMessage::Response {
                    id: RequestId::String(id),
                    result: Err(error),
                    ..
                }) = &decoded
                    && (id == CODEX_THREAD || id == interpret::codex::RESUME_REQUEST)
                    && error.message.contains("active writer")
                    && tokio::time::Instant::now() < writer_wait
                    && held.send(()).is_ok()
                {
                    continue;
                }
                let answer = match decoded {
                    Ok(ServerMessage::Response { id, result, .. }) => Some((id, result.ok())),
                    Ok(ServerMessage::Unknown(unknown)) => unknown.id.map(|id| (id, None)),
                    _ => None,
                };
                match answer {
                    Some((RequestId::String(id), _)) if id == CODEX_INITIALIZE => {
                        if let Some(initialized) = initialized.take() {
                            let _ = initialized.send(());
                        }
                    }
                    // The thread the server made or resumed, or the one a
                    // `/clear` started, is the session the next incarnation
                    // resumes.
                    Some((RequestId::String(id), Some(result)))
                        if interpret::codex::starts_a_thread(&id) =>
                    {
                        if let Ok(answer) = codex_protocol::result::<
                            codex_protocol::server::ThreadResponse,
                        >(&result)
                        {
                            persist(&lines, &session_path, &answer.thread.id).await;
                        }
                    }
                    _ => {}
                }
                let fact = Fact {
                    channel: Channel::Rpc,
                    payload: line,
                };
                if lines.send(ProviderEvent::Fact(fact)).await.is_err() {
                    break;
                }
            }
            let _ = ended.send(());
        });
        let (kill, killed) = oneshot::channel();
        let exited = events.clone();
        tokio::spawn(async move {
            let mut killed = killed;
            let mut on_ended = Some(on_ended);
            let status = loop {
                tokio::select! {
                    status = child.wait() => break status,
                    _ = &mut killed => {
                        let _ = child.start_kill();
                        break child.wait().await;
                    }
                    // A server whose output has ended, or could not be read
                    // on, can tell the agent nothing more: it is asked to
                    // finish, and its exit, with its own code, ends the
                    // incarnation.
                    _ = async { on_ended.as_mut().expect("guarded").await },
                        if on_ended.is_some() =>
                    {
                        on_ended = None;
                        // A reaped child can't be pinned, so this never
                        // signals a reused pid.
                        if let Ok(process) = os::process::ProcessRef::of_child(&child) {
                            let _ = process.ask_to_finish();
                        }
                    }
                }
            };
            if let Some(member) = member {
                member.release().await;
            }
            let _ = tokio::time::timeout(TRAILING_OUTPUT, reader).await;
            let code = status.ok().and_then(|status| status.code());
            let _ = exited.send(ProviderEvent::Exited(code)).await;
        });

        let handshake = stdin.clone();
        let cwd = spec.cwd.clone();
        let model = spec
            .config
            .as_ref()
            .and_then(|config| config.settings.as_ref()?.model.clone());
        let fork = codex_fork(spec);
        let unanswered = events.clone();
        tokio::spawn(async move {
            let initialize = ClientMessage::request(
                RequestId::String(CODEX_INITIALIZE.into()),
                ClientRequest::Initialize(InitializeParams {
                    client_info: ClientInfo {
                        name: "amux".into(),
                        title: None,
                        version: crate::VERSION.into(),
                        extra: Default::default(),
                    },
                    capabilities: Some(Capabilities {
                        experimental_api: Some(true),
                        opt_out_notification_methods: interpret::codex::DROPPED_NOTIFICATIONS
                            .iter()
                            .map(|method| (*method).to_owned())
                            .collect(),
                        extra: Default::default(),
                    }),
                    extra: Default::default(),
                }),
            );
            let deadline = clock.sleep_until(
                clock
                    .now_ms()
                    .saturating_add(CODEX_HANDSHAKE_WAIT.as_millis() as i64),
            );
            // A server that ends first ends the incarnation with its exit.
            let answered = async {
                write_line(&handshake, &codex_protocol::encode(&initialize))
                    .await
                    .is_ok()
                    && on_initialized.await.is_ok()
            };
            let answered = tokio::select! {
                answered = answered => answered,
                () = deadline => {
                    let why = format!(
                        "Codex did not answer initialize within {} seconds",
                        CODEX_HANDSHAKE_WAIT.as_secs()
                    );
                    let _ = unanswered.send(ProviderEvent::Unstarted(why)).await;
                    return;
                }
            };
            if !answered {
                return;
            }
            // The resume leaves the turns out, as Codex's own app does: a
            // long thread's whole history can outgrow one message, and the
            // interpreter needs only the thread.
            let start = match thread {
                Some(thread_id) => ClientMessage::request(
                    RequestId::String(interpret::codex::RESUME_REQUEST.into()),
                    ClientRequest::ThreadResume(ThreadResumeParams {
                        thread_id,
                        cwd: Some(cwd),
                        model,
                        exclude_turns: Some(true),
                        ..Default::default()
                    }),
                ),
                // A forked agent's first thread is a copy of its parent's,
                // answered as a new thread is, so it is the conversation
                // the next incarnation resumes.
                None => match fork {
                    Some(fork) => ClientMessage::request(
                        RequestId::String(CODEX_THREAD.into()),
                        ClientRequest::ThreadFork(ThreadForkParams {
                            cwd: Some(cwd),
                            ..fork
                        }),
                    ),
                    None => ClientMessage::request(
                        RequestId::String(CODEX_THREAD.into()),
                        ClientRequest::ThreadStart(ThreadStartParams {
                            cwd: Some(cwd),
                            model,
                            ..Default::default()
                        }),
                    ),
                },
            };
            let initialized = ClientMessage::notification(ClientNotification::Initialized(()));
            let _ = write_line(&handshake, &codex_protocol::encode(&initialized)).await;
            let start = codex_protocol::encode(&start);
            let _ = write_line(&handshake, &start).await;
            while on_held.recv().await.is_some() {
                tokio::time::sleep(CODEX_WRITER_RETRY).await;
                if write_line(&handshake, &start).await.is_err() {
                    break;
                }
            }
        });

        Ok(Self {
            input: Input::Stdin(stdin, Finish::EndOfInput),
            process,
            family,
            kill: Some(kill),
            terminal: None,
            messaging: None,
            session: String::new(),
            dir: dir.to_owned(),
            events,
            followers: Vec::new(),
            transcript: None,
            subagents: Default::default(),
            takes: None,
            acp_opening: None,
        })
    }

    /// An ACP agent: its command and arguments in the agent's folder, over
    /// stdio pipes, in the family and with the environment scrubbed as headless
    /// Claude is. The agent does the handshake, as it does Codex's:
    /// `initialize`, then the session the interpreter's [`opening`] picks
    /// from that answer and the session saved by the last incarnation. Every
    /// line the agent writes is a fact, the answers to the handshake
    /// included; the interpreter writes everything after it. What the agent
    /// writes on stderr is kept in its log and reaches the interpreter as a
    /// fact of the agent process's own; it is never taken as a failure, as
    /// Grok writes an error there for every remote tool server it cannot
    /// reach at each start.
    ///
    /// Each handshake request has [`ACP_HANDSHAKE_WAIT`] on `clock` to be
    /// answered, so a command that runs but never answers does not leave
    /// the agent starting for good. A later process whose saved session id
    /// is there but cannot be read is not started: it would open a new
    /// session in place of the old one. One whose id is gone altogether
    /// opens a new session, which the interpreter refuses where it knows
    /// of a conversation.
    ///
    /// [`opening`]: interpret::acp::opening
    async fn spawn_acp(
        spec: &AgentSpec,
        dir: &Path,
        events: mpsc::Sender<ProviderEvent>,
        clock: Arc<dyn crate::clock::Clock>,
        family: Family,
    ) -> Result<Self, ProviderError> {
        let saved = saved_session(dir).filter(|_| spec.incarnation > 1);
        if spec.incarnation > 1
            && saved.is_none()
            && dir.join(dir::PRIVATE).join(dir::PROVIDER_SESSION).exists()
        {
            return Err(ProviderError::SessionLost);
        }
        let blobs = dir.join(dir::BLOBS);
        std::fs::create_dir_all(&blobs)?;
        let setup = crate::acp::SessionSetup {
            cwd: spec.cwd.clone(),
            // The files amux attaches live outside the working folder, in
            // the agent's blob folder, named by path in each prompt: an
            // agent that takes more folders may read them unasked, as
            // Claude is allowed to.
            folders: vec![blobs.display().to_string()],
            tool_server: tool_server(spec, dir),
        };
        let program = crate::program::find(&spec.provider_command, &spec.provider_env);
        let mut command = tokio::process::Command::new(program);
        command
            .args(&spec.provider_args)
            .current_dir(&spec.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(false);
        environment(&mut command, spec);
        // Antigravity's macOS sandbox denies reading `/var/db/xcode_select_link`,
        // which breaks every Apple `/usr/bin` shim (`git`, `cc`, `make`, …)
        // unless `DEVELOPER_DIR` is already in the environment. Resolve it
        // here (unsandboxed) when neither the spec nor this process sets it.
        if let Some(dir) = acp_developer_dir(
            spec,
            std::env::var_os("DEVELOPER_DIR").as_deref(),
            os::paths::developer_dir,
        ) {
            command.env("DEVELOPER_DIR", dir);
        }
        // An agent may run on after its input closes, and one npm installed
        // runs behind a `.cmd` shim as the shim's shell's child: in the
        // family, both end when the agent process dies.
        let (mut child, member, process) =
            start_member(&family, command, spec, "the ACP agent", |mut command| {
                command.spawn()
            })?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take().expect("stderr is piped");
        let takes = Arc::new(std::sync::Mutex::new(crate::acp::Takes::default()));

        let (initialized, on_initialized) = oneshot::channel();
        let (opened, on_opened) = oneshot::channel();
        let lines = events.clone();
        let read_takes = takes.clone();
        let reader = tokio::spawn(async move {
            let mut initialized = Some(initialized);
            let mut opened = Some(opened);
            let mut stdout = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = stdout.next_line().await {
                if opened.is_some()
                    && acp_session_answered(line.as_bytes())
                    && let Some(opened) = opened.take()
                {
                    let _ = opened.send(());
                }
                if initialized.is_some()
                    && let Some(answer) = acp_initialized(line.as_bytes())
                {
                    if let Some(init) = &answer {
                        let caps = init.agent_capabilities.as_ref();
                        *read_takes.lock().expect("never poisoned") = crate::acp::Takes::of(
                            caps.and_then(|caps| caps.prompt_capabilities.as_ref()),
                        );
                    }
                    if let Some(initialized) = initialized.take() {
                        let _ = initialized.send(answer);
                    }
                }
                let fact = Fact {
                    channel: Channel::Rpc,
                    payload: line.into_bytes(),
                };
                if lines.send(ProviderEvent::Fact(fact)).await.is_err() {
                    break;
                }
            }
        });
        let mut stderr_reader =
            tokio::spawn(acp_stderr(stderr, provider_log(dir)?, events.clone()));
        let (kill, killed) = oneshot::channel();
        let exited = events.clone();
        tokio::spawn(async move {
            let status = tokio::select! {
                status = child.wait() => status,
                _ = killed => {
                    let _ = child.start_kill();
                    child.wait().await
                }
            };
            if let Some(member) = member {
                member.release().await;
            }
            let _ = tokio::time::timeout(TRAILING_OUTPUT, reader).await;
            // A straggler the agent left can hold its stderr open forever.
            if tokio::time::timeout(TRAILING_OUTPUT, &mut stderr_reader)
                .await
                .is_err()
            {
                stderr_reader.abort();
            }
            let code = status.ok().and_then(|status| status.code());
            let _ = exited.send(ProviderEvent::Exited(code)).await;
        });

        let stdin: Stdin = Arc::new(tokio::sync::Mutex::new(Some(stdin)));
        let handshake = stdin.clone();
        let opening_sent: Arc<std::sync::Mutex<Option<Vec<u8>>>> = Arc::default();
        let sent = opening_sent.clone();
        let unanswered = events.clone();
        let fork = spec.fork.as_ref().map(|fork| fork.session.clone());
        let agent = if spec.provider.is_empty() {
            spec.provider_command.clone()
        } else {
            spec.provider.clone()
        };
        tokio::spawn(async move {
            let deadline = || {
                clock.sleep_until(
                    clock
                        .now_ms()
                        .saturating_add(ACP_HANDSHAKE_WAIT.as_millis() as i64),
                )
            };
            let late = |method: &str| {
                ProviderEvent::Unstarted(format!(
                    "{agent} did not answer {method} within {} seconds",
                    ACP_HANDSHAKE_WAIT.as_secs()
                ))
            };
            let initialize = crate::acp::initialize(interpret::acp::INITIALIZE_REQUEST);
            if write_line(&handshake, &initialize).await.is_err() {
                return;
            }
            // A refused or unreadable answer, or one in a version amux does
            // not speak, ends the incarnation in the interpreter, which
            // reads it too; so does an agent that ends first.
            let init = tokio::select! {
                answer = on_initialized => answer,
                () = deadline() => {
                    let _ = unanswered.send(late("initialize")).await;
                    return;
                }
            };
            let Ok(Some(init)) = init else {
                return;
            };
            if crate::acp::speaks("", &init).is_err() {
                return;
            }
            let opening = interpret::acp::opening_or_fork(&init, saved.as_deref(), fork.as_deref());
            let Some(request) =
                crate::acp::open_session(&opening, &setup, acp_takes_folders(&init))
            else {
                return;
            };
            *sent.lock().expect("never poisoned") = Some(request.clone());
            if write_line(&handshake, &request).await.is_err() {
                return;
            }
            let method = match opening {
                interpret::acp::Opening::Resume(_) => "session/resume",
                interpret::acp::Opening::Load(_) => "session/load",
                interpret::acp::Opening::Fork(_) => "session/fork",
                _ => "session/new",
            };
            tokio::select! {
                _ = on_opened => {}
                () = deadline() => {
                    let _ = unanswered.send(late(method)).await;
                }
            }
        });

        Ok(Self {
            input: Input::Stdin(stdin, Finish::Signal),
            process,
            family,
            kill: Some(kill),
            terminal: None,
            messaging: None,
            session: String::new(),
            dir: dir.to_owned(),
            events,
            followers: Vec::new(),
            transcript: None,
            subagents: Default::default(),
            takes: Some(takes),
            acp_opening: Some(opening_sent),
        })
    }

    /// Claude in a terminal. The agent reads its version first, refuses a
    /// Claude older than [`crate::claude::version::MIN_TERMINAL`], and reports it
    /// as the launch fact before anything Claude says. Its hooks report to private/hooks.sock; its
    /// messaging socket is private/messaging.sock.
    async fn spawn_terminal(
        spec: &AgentSpec,
        dir: &Path,
        events: mpsc::Sender<ProviderEvent>,
        family: Family,
    ) -> Result<Self, ProviderError> {
        if !wire::Kind::ClaudePty.hosted_on(wire::Platform::here()) {
            return Err(ProviderError::TerminalOnWindows);
        }
        let (session, resume) = claude_session(spec, dir)?;
        let program = crate::program::find(&spec.provider_command, &spec.provider_env);
        // A version that cannot be read starts anyway: a wrapper or an odd
        // banner is likelier than an old Claude.
        match crate::claude::version::probe_version(&program).await {
            Ok(version) if version < crate::claude::version::MIN_TERMINAL => {
                return Err(ProviderError::ClaudeTooOld {
                    found: version.to_string(),
                });
            }
            Ok(_) => {}
            Err(error) => eprintln!("amux agent: reading the Claude version: {error}"),
        }
        let launch = interpret::claude_pty::launch_fact();
        let _ = events
            .send(ProviderEvent::Fact(Fact {
                channel: Channel::Agent,
                payload: launch,
            }))
            .await;
        let private = dir.join(dir::PRIVATE);
        let (mut args, settings, withheld) = claude_launch(spec, dir, true, false)?;
        if withheld {
            let _ = events
                .send(ProviderEvent::Fact(Fact {
                    channel: Channel::Agent,
                    payload: interpret::claude_pty::tools_withheld_fact(),
                }))
                .await;
        }
        args.extend(claude_opening(spec, &session, resume));
        args.extend([
            "--settings".to_owned(),
            settings,
            "--messaging-socket-path".to_owned(),
            messaging_address(&private.join(dir::MESSAGING_SOCK))?
                .display()
                .to_string(),
        ]);
        let mut env: Vec<(std::ffi::OsString, std::ffi::OsString)> = spec
            .provider_env
            .iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect();
        env.push((
            crate::claude::hooks::HOOK_SOCKET_ENV.into(),
            socket_address(&private.join(dir::HOOKS_SOCK))?.into(),
        ));
        let process = pty_host::spawn(pty_host::PtySpawn {
            command: program,
            args,
            cwd: PathBuf::from(&spec.cwd),
            env,
            env_remove: crate::claude::launch::CHILD_SESSION_ENV_SCRUB
                .iter()
                .map(Into::into)
                .collect(),
            size: pty_host::PtySize::default(),
        })
        .map_err(|error| ProviderError::Spawn {
            command: spec.provider_command.clone(),
            source: io::Error::other(error),
        })?;
        let handle = process.handle.clone();
        let mut output = handle.output();
        let mut exit = process.exit;
        let forward = events.clone();
        tokio::spawn(async move {
            let agent_fact = |payload| {
                ProviderEvent::Fact(Fact {
                    channel: Channel::Agent,
                    payload,
                })
            };
            let mut ready = crate::ready::InputLive::default();
            // Only a first screen is the trust dialog; later output that
            // happens to read like it is not.
            let mut trust = Some(crate::ready::TrustDialog::default());
            // Input is live: when the first screen has settled (quiet, or
            // waited for long enough), Claude is ready.
            let mut settling: Option<(tokio::time::Instant, tokio::time::Instant)> = None;
            let status = loop {
                let settled = settling.map(|(quiet, cap)| quiet.min(cap));
                tokio::select! {
                    bytes = output.recv() => match bytes {
                        Some(bytes) => {
                            if trust.as_mut().is_some_and(|trust| trust.watch(&bytes)) {
                                trust = None;
                                let payload = interpret::claude_pty::trust_dialog_fact();
                                let _ = forward.send(agent_fact(payload)).await;
                            }
                            let now = tokio::time::Instant::now();
                            if ready.watch(&bytes) {
                                settling = Some((now + FIRST_SCREEN_QUIET, now + FIRST_SCREEN_WAIT));
                            } else if let Some((quiet, _)) = &mut settling {
                                *quiet = now + FIRST_SCREEN_QUIET;
                            }
                        }
                        None => break exit.wait().await,
                    },
                    () = tokio::time::sleep_until(settled.unwrap_or_else(tokio::time::Instant::now)),
                        if settled.is_some() =>
                    {
                        settling = None;
                        trust = None;
                        let payload = interpret::claude_pty::ready_fact();
                        let _ = forward.send(agent_fact(payload)).await;
                    }
                    status = exit.wait() => break status,
                }
            };
            let code = if status.signal().is_some() {
                None
            } else {
                Some(status.exit_code() as i32)
            };
            let _ = forward.send(ProviderEvent::Exited(code)).await;
        });
        Ok(Self {
            input: Input::Terminal(terminal::typist(handle.clone())),
            // The terminal's process is signalled through its group.
            process: None,
            family,
            kill: None,
            terminal: Some(handle),
            messaging: None,
            session,
            dir: dir.to_owned(),
            events,
            followers: Vec::new(),
            transcript: None,
            subagents: Default::default(),
            takes: None,
            acp_opening: None,
        })
    }

    /// Carries out an effect aimed at the provider.
    pub async fn perform(&mut self, effect: Effect) -> io::Result<()> {
        match effect {
            Effect::ProviderWrite(bytes) => self.write_line(&bytes).await,
            Effect::UserMessage {
                uuid,
                text,
                attachments,
            } => self.user_message(&uuid, &text, &attachments).await,
            Effect::Inject {
                id,
                text,
                attachments,
                via: interpret::Carrier::Stdin,
            } => {
                let uuid = interpret::claude_sdk::client_uuid(&id);
                // Files another agent sent were brought into this agent's
                // blobs by its daemon, so their elements name paths here.
                self.user_message(&uuid, &text, &attachments).await
            }
            Effect::CodexTurnInput {
                request,
                attachments,
            } => {
                let request = codex_turn_input(&request, &attachments, &self.dir.join(dir::BLOBS))?;
                self.write_line(&request).await
            }
            Effect::AcpPrompt {
                request,
                attachments,
            } => {
                let takes = self
                    .takes
                    .as_ref()
                    .map(|takes| *takes.lock().expect("never poisoned"))
                    .unwrap_or_default();
                let request = crate::acp::prompt_with_attachments(
                    &request,
                    &attachments,
                    &self.dir.join(dir::BLOBS),
                    takes,
                )?;
                self.write_line(&request).await
            }
            Effect::ProviderSession { id } => {
                self.adopt_session(&id).await;
                Ok(())
            }
            Effect::AcpReopen => {
                let request = self
                    .acp_opening
                    .as_ref()
                    .and_then(|sent| sent.lock().expect("never poisoned").clone());
                match request {
                    Some(request) => self.write_line(&request).await,
                    // The handshake has not sent it yet; it will.
                    None => Ok(()),
                }
            }
            Effect::FollowTranscript { path } => {
                let path = PathBuf::from(path);
                // A transcript is named by its session. A new one (a
                // `/clear`, or a resume Claude ran itself) is the session
                // the next incarnation resumes.
                if let Some(session) = path.file_stem().and_then(|stem| stem.to_str()) {
                    self.adopt_session(session).await;
                }
                self.transcript = Some(path.clone());
                self.follow(path);
                Ok(())
            }
            Effect::FollowSubagent { agent_id } => {
                if let Some(transcript) = &self.transcript {
                    self.subagents
                        .follow(&self.dir, transcript, &agent_id, &self.events);
                }
                Ok(())
            }
            Effect::DrainSubagent {
                agent_id,
                last_reply,
            } => {
                self.subagents.drain(&agent_id, last_reply, &self.events);
                Ok(())
            }
            Effect::Terminal(input) => {
                let text = match &input {
                    interpret::claude_pty::TerminalInput::Prompt { text, attachments }
                    | interpret::claude_pty::TerminalInput::SendNow { text, attachments } => {
                        self.with_attachments(text, attachments)
                    }
                    _ => String::new(),
                };
                let steps = terminal::steps(&input, &text)?;
                self.type_keys(steps)
            }
            Effect::Inject {
                text,
                attachments,
                via: interpret::Carrier::MessagingSocket,
                ..
            } => {
                let text = self.with_attachments(&text, &attachments);
                self.message_terminal(&text).await
            }
            other => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("this agent cannot carry out {other:?} yet"),
            )),
        }
    }

    /// The text a provider reads for a prompt: its attachments written in
    /// as elements naming their blobs.
    fn with_attachments(&self, text: &str, attachments: &[Attachment]) -> String {
        if attachments.is_empty() {
            return text.to_owned();
        }
        attachments::format(
            &attachments::Positioned {
                text: text.to_owned(),
                attachments: attachments.to_vec(),
            },
            &self.dir.join(dir::BLOBS),
        )
    }

    /// A headless user message's content: the text with its elements, or,
    /// when a person attached images, content blocks with each image's bytes
    /// as a native image block right after its element.
    fn content(&self, text: &str, attachments: &[Attachment]) -> claude_stream::MessageContent {
        use attachments::Piece;
        use claude_stream::{ContentBlock, ImageSource, ImageSourceType};

        let images = attachments
            .iter()
            .any(|attachment| !attachments::images(attachment).is_empty());
        if !images {
            return claude_stream::MessageContent::Text(self.with_attachments(text, attachments));
        }
        let text_block = |text: String| ContentBlock::Text {
            text,
            extensions: Default::default(),
        };
        let positioned = attachments::Positioned {
            text: text.to_owned(),
            attachments: attachments.to_vec(),
        };
        let mut blocks = Vec::new();
        let mut prose = String::new();
        let blobs = self.dir.join(dir::BLOBS);
        for piece in attachments::pieces(&positioned, &blobs) {
            match piece {
                Piece::Text(text) => prose.push_str(text),
                Piece::Element {
                    element,
                    attachment,
                    ..
                } => {
                    prose.push_str(&element);
                    for image in attachments::images(attachment) {
                        // The element names the file, so a model can still
                        // read an image whose bytes cannot be inlined, or
                        // are not an image Claude reads.
                        let path = blobs.join(interpret::to_hex(&image.hash));
                        let Ok(bytes) = std::fs::read(path) else {
                            continue;
                        };
                        let Some(media_type) = attachments::native_image(&bytes) else {
                            continue;
                        };
                        blocks.push(text_block(std::mem::take(&mut prose)));
                        blocks.push(ContentBlock::Image {
                            source: ImageSource {
                                r#type: ImageSourceType::Base64,
                                media_type: media_type.to_owned(),
                                data: base64::engine::general_purpose::STANDARD.encode(&bytes),
                                extensions: Default::default(),
                            },
                            extensions: Default::default(),
                        });
                    }
                }
            }
        }
        if !prose.is_empty() {
            blocks.push(text_block(prose));
        }
        claude_stream::MessageContent::Blocks(blocks)
    }

    fn type_keys(&self, steps: Vec<KeyStep>) -> io::Result<()> {
        match &self.input {
            Input::Terminal(keys) => keys.send(steps).map_err(|_| closed()),
            _ => Err(closed()),
        }
    }

    pub fn set_messaging(&mut self, messaging: crate::claude::hooks::MessagingCredentials) {
        self.messaging = Some(messaging);
    }

    /// An agent message for terminal Claude: onto its messaging socket,
    /// which queues it the way Claude queues a peer's message; pasted into
    /// the terminal when the socket is not known yet or refuses it.
    async fn message_terminal(&mut self, text: &str) -> io::Result<()> {
        if let Some(messaging) = &self.messaging {
            let sent = async {
                let mut socket = crate::claude::messaging::MessagingSocket::connect(
                    &messaging.socket_path,
                    &messaging.token,
                )
                .await?;
                socket.send(text).await
            }
            .await;
            match sent {
                Ok(_) => return Ok(()),
                Err(error) => {
                    eprintln!("amux agent: the messaging socket failed ({error}); pasting")
                }
            }
        }
        let steps = terminal::prompt(&terminal::pasted_message(text))?;
        self.type_keys(steps)
    }

    async fn user_message(
        &mut self,
        uuid: &str,
        text: &str,
        attachments: &[Attachment],
    ) -> io::Result<()> {
        let line = claude_stream::Input::User(claude_stream::UserInput {
            message: claude_stream::MessageParam {
                role: claude_stream::Role::User,
                content: self.content(text, attachments),
                extensions: Default::default(),
            },
            parent_tool_use_id: None,
            session_id: self.session.clone(),
            uuid: Some(uuid.to_owned()),
            extensions: Default::default(),
        });
        self.write_line(&claude_stream::encode(&line)).await
    }

    async fn write_line(&mut self, bytes: &[u8]) -> io::Result<()> {
        match &mut self.input {
            Input::Stdin(stdin, _) => write_line(stdin, bytes).await,
            Input::Terminal(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "terminal Claude takes keystrokes, not lines",
            )),
            Input::Closed => Err(closed()),
        }
    }

    /// Claude's session is now `session`: the one the next incarnation
    /// resumes, saved when it differs from the saved one, and the one later
    /// user messages name.
    async fn adopt_session(&mut self, session: &str) {
        let file = self.dir.join(dir::PRIVATE).join(dir::PROVIDER_SESSION);
        if std::fs::read_to_string(&file)
            .ok()
            .as_deref()
            .map(str::trim)
            != Some(session)
        {
            persist(&self.events, &file, session).await;
        }
        session.clone_into(&mut self.session);
    }

    /// Reads a transcript's rows as they are written. A transcript an
    /// earlier incarnation followed is read on from where it stopped, so a
    /// resumed session's old rows are not read twice; any other from its
    /// start. The position is kept in private/ after every row.
    fn follow(&mut self, path: PathBuf) {
        let file = self.dir.join(dir::PRIVATE).join(dir::TRANSCRIPT_CURSOR);
        let tail = Tail::new(file, path);
        let task = tokio::spawn(follow_transcript(
            tail.clone(),
            tail.watch(),
            self.events.clone(),
        ));
        self.followers.push(Follower { tail, task });
    }

    /// Stops following and returns the rows the followers had not read,
    /// the agent's own and then its subagents': the provider has exited, so
    /// its transcripts are complete, and rows it wrote just before exiting
    /// must not be lost to the poll interval.
    pub async fn finish_transcripts(&mut self) -> Vec<Fact> {
        let mut rows = Vec::new();
        for follower in std::mem::take(&mut self.followers) {
            follower.task.abort();
            let _ = follower.task.await;
            // A file that cannot be read on has no rows to add; its
            // follower said why when it ended.
            for row in follower.tail.unread().unwrap_or_default() {
                follower.tail.advance(&self.events, row.len() + 1).await;
                if row.is_empty() {
                    continue;
                }
                rows.push(Fact {
                    channel: Channel::Transcript,
                    payload: row,
                });
            }
        }
        rows.extend(self.subagents.finish(&self.events).await);
        rows
    }

    /// Asks the provider to finish: the end of its input for a plain child,
    /// a terminate signal for a terminal one. Headless Claude and an ACP
    /// agent are sent SIGTERM too on Unix, on which they clean up the
    /// commands they run: headless Claude does not exit on the end of its
    /// input while a background shell runs. Codex is not: at the end of its
    /// input it finishes what is running and exits, as it always has on
    /// Windows, and the agent's stop deadline kills one that does not. No
    /// console control event is sent on Windows: most programs take one as
    /// "exit now", a `.cmd` shim's shell answers it with a question, and it
    /// reaches every process on the console. The family is counted first,
    /// so what the provider leaves when it exits ends with the agent (or
    /// with the kill the grace's end brings).
    pub fn close(&mut self) {
        self.family.count();
        match std::mem::replace(&mut self.input, Input::Closed) {
            Input::Stdin(stdin, finish) => {
                tokio::spawn(async move { stdin.lock().await.take() });
                if let (Finish::Signal, Some(process)) = (finish, &self.process) {
                    let _ = process.ask_to_finish();
                }
            }
            Input::Terminal(_) => {
                if let Some(terminal) = &self.terminal {
                    let _ = terminal.signal_process_group(pty_host::ProcessGroupSignal::Terminate);
                }
            }
            Input::Closed => {}
        }
    }

    /// The provider and everything the agent started, now. The family is
    /// gone before this returns: the agent process exits right after a
    /// kill, which can drop the task waiting on the child before that task
    /// has killed it, and a member left running would hold the agent's
    /// folder (which Windows then can't remove) and the handles it
    /// inherited. An uncontained agent kills the provider alone. The task
    /// waiting on the child then sees it exit.
    pub fn kill(&mut self) {
        if !self.family.kill_others() {
            if let Some(terminal) = &self.terminal {
                let _ = terminal.signal_process_group(pty_host::ProcessGroupSignal::Kill);
            } else if let Some(process) = &self.process {
                let _ = process.kill();
            }
        }
        if let Some(kill) = self.kill.take() {
            let _ = kill.send(());
        }
    }
}

impl Drop for Provider {
    fn drop(&mut self) {
        for follower in &self.followers {
            follower.task.abort();
        }
    }
}

/// A Codex turn request with its attachments appended to `params.input`:
/// an image as a local image by its blob's path, anything else as the
/// element text the model reads, naming the file's path so the model can
/// open it.
fn codex_turn_input(
    request: &[u8],
    attachments: &[Attachment],
    blobs: &Path,
) -> io::Result<Vec<u8>> {
    let mut request = codex_protocol::decode_client(request)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if let ClientMessage::Request {
        request: ClientRequest::ThreadInjectItems(params),
        ..
    } = &mut request
    {
        // An injected message takes text only: each attachment's element
        // goes at its place, naming the file by its path here.
        for item in &mut params.items {
            let InjectedItem::Message(message) = item else {
                continue;
            };
            for content in &mut message.content {
                let InjectedContent::InputText(text) = content else {
                    continue;
                };
                text.text = attachments::format(
                    &attachments::Positioned {
                        text: std::mem::take(&mut text.text),
                        attachments: attachments.to_vec(),
                    },
                    blobs,
                );
            }
        }
        return Ok(codex_protocol::encode(&request));
    }
    let input = match &mut request {
        ClientMessage::Request {
            request: ClientRequest::TurnStart(params),
            ..
        } => &mut params.input,
        ClientMessage::Request {
            request: ClientRequest::TurnSteer(params),
            ..
        } => &mut params.input,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a Codex turn request that is neither a turn start nor a steer",
            ));
        }
    };
    for attachment in attachments {
        // Every attachment is introduced by its element, which names it: a
        // bare local image reaches the model as "Image #1", and it cannot
        // tell which attached file is which.
        input.push(UserInput::text(attachments::element_in(attachment, blobs)));
        // Codex reads only some image types and swaps any other for a note
        // the person never sees; the element names that file instead.
        for blob in attachments::images(attachment) {
            let path = blobs.join(interpret::to_hex(&blob.hash));
            if attachments::native_image_at(&path).is_some() {
                input.push(UserInput::LocalImage(LocalImageInput {
                    path: path.to_string_lossy().into_owned(),
                    extra: Default::default(),
                }));
            }
        }
    }
    Ok(codex_protocol::encode(&request))
}

/// An ACP agent's answer to the agent's `initialize`, when `line` is one:
/// what it says it offers, or None for a refusal or an answer that does
/// not read as one.
fn acp_initialized(line: &[u8]) -> Option<Option<acp_protocol::agent::InitializeResponse>> {
    let acp_protocol::AgentMessage::Response {
        id: acp_protocol::RequestId::String(id),
        result,
        ..
    } = acp_protocol::decode(line).ok()?
    else {
        return None;
    };
    (id == interpret::acp::INITIALIZE_REQUEST).then(|| {
        result
            .ok()
            .and_then(|result| acp_protocol::result(&result).ok())
    })
}

/// Whether `line` is an ACP agent's answer, of any kind, to the request
/// that opens its session.
fn acp_session_answered(line: &[u8]) -> bool {
    use interpret::acp::{LOAD_REQUEST, NEW_SESSION_REQUEST, RESUME_REQUEST};
    matches!(
        acp_protocol::decode(line),
        Ok(acp_protocol::AgentMessage::Response {
            id: acp_protocol::RequestId::String(id),
            ..
        }) if [NEW_SESSION_REQUEST, RESUME_REQUEST, LOAD_REQUEST].contains(&id.as_str())
    )
}

/// Whether an ACP agent takes more folders than its working one.
fn acp_takes_folders(init: &acp_protocol::agent::InitializeResponse) -> bool {
    init.agent_capabilities.as_ref().is_some_and(|caps| {
        // Antigravity writes each capability again in snake case.
        [&caps.session_capabilities, &caps.session_capabilities_again]
            .into_iter()
            .flatten()
            .any(|session| matches!(session.additional_directories, Some(Some(_))))
    })
}

/// The longest stderr line an ACP agent's interpreter is told of; its log
/// keeps the whole line.
const STDERR_LINE_CAP: usize = 2048;

/// Copies an ACP agent's stderr into its log, line by line, and tells the
/// interpreter of each line.
async fn acp_stderr(
    stderr: tokio::process::ChildStderr,
    log: std::fs::File,
    events: mpsc::Sender<ProviderEvent>,
) {
    let mut log = tokio::fs::File::from_std(log);
    let mut lines = BufReader::new(stderr).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let _ = log.write_all(line.as_bytes()).await;
        let _ = log.write_all(b"\n").await;
        let mut end = line.len().min(STDERR_LINE_CAP);
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        let fact = Fact {
            channel: Channel::Agent,
            payload: interpret::acp::stderr_fact(&line[..end]),
        };
        if events.send(ProviderEvent::Fact(fact)).await.is_err() {
            break;
        }
    }
    let _ = log.flush().await;
}

/// A followed transcript and the task reading it.
struct Follower {
    tail: Tail,
    task: tokio::task::JoinHandle<()>,
}

/// Sends a transcript's rows as `watch` says it grew, until the agent
/// stops reading or the file cannot be read on.
async fn follow_transcript(tail: Tail, mut watch: Watch, events: mpsc::Sender<ProviderEvent>) {
    loop {
        let rows = match tail.unread() {
            Ok(rows) => rows,
            Err(error) => {
                eprintln!(
                    "amux agent: following {} no further: {error}",
                    tail.path().display()
                );
                return;
            }
        };
        for row in rows {
            let length = row.len() + 1;
            if !row.is_empty() {
                let fact = Fact {
                    channel: Channel::Transcript,
                    payload: row,
                };
                // Sending is where an abort lands; the row counts as read
                // only once it is sent.
                if events.send(ProviderEvent::Fact(fact)).await.is_err() {
                    return;
                }
            }
            if !tail.advance(&events, length).await {
                return;
            }
        }
        watch.changed().await;
    }
}

fn closed() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "the provider's input is closed")
}

/// Claude's launch arguments from the spec, less any `--settings`, plus
/// amux's tool server, and the one settings value the agent passes
/// instead: the user's settings with the agent's merged over them; and
/// whether amux's tool server was left out because the organization
/// manages Claude's MCP servers, so Claude would refuse to start with it. Every
/// Claude accepts messages from other sessions at once, so a
/// bypass-permissions agent does not hold an agent message behind an
/// approval nobody is there to give, and runs amux's own tools, all but
/// `attach`, without asking; terminal Claude also reports its hook events to the agent
/// through the hook binary at the install path. `by_file` writes the tool
/// server's configuration and the settings to files in private/ and
/// names those instead, as Claude takes either.
fn claude_launch(
    spec: &AgentSpec,
    dir: &Path,
    hooks: bool,
    by_file: bool,
) -> io::Result<(Vec<String>, String, bool)> {
    let carried = |name: &str, value: String| -> io::Result<String> {
        if !by_file {
            return Ok(value);
        }
        let path = dir.join(dir::PRIVATE).join(name);
        std::fs::write(&path, value)?;
        Ok(path.display().to_string())
    };
    let mut args = spec.provider_args.clone();
    let managed_folder = spec
        .provider_env
        .get(crate::claude::launch::MANAGED_SETTINGS_PATH_ENV)
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os(crate::claude::launch::MANAGED_SETTINGS_PATH_ENV).map(PathBuf::from)
        });
    let mut tools = tool_server(spec, dir);
    let withheld = tools.is_some() && crate::claude::launch::managed_mcp(managed_folder.as_deref());
    if withheld {
        tools = None;
    }
    if let Some((command, server_args)) = &tools {
        let config = serde_json::json!({
            "mcpServers": {
                interpret::AMUX_TOOL_SERVER: { "command": command, "args": server_args },
            },
        });
        args.extend([
            "--mcp-config".to_owned(),
            carried(dir::CLAUDE_MCP_CONFIG, config.to_string())?,
        ]);
    }
    let sources = crate::claude::launch::take_settings_args(&mut args).map_err(io::Error::other)?;
    let user = crate::claude::launch::load_user_settings(Path::new(&spec.cwd), &sources)
        .map_err(io::Error::other)?;
    let config = spec.config.clone().unwrap_or_default();
    let managed = crate::claude::launch::ManagedSettings {
        hook_command: if hooks && !config.install_path.is_empty() {
            vec![
                config.install_path,
                "internal".into(),
                "hook".into(),
                "claude".into(),
            ]
        } else {
            Vec::new()
        },
        accept_cross_session: true,
        // amux's tools by name, so one that asks first is left out. The
        // files amux attaches live in the agent's blob folder, outside the
        // working folder: without the read rule Claude asks to read a file
        // the person just attached, naming only its hash path. `//` makes
        // the rule's path absolute.
        permissions_allow: tools
            .iter()
            .flat_map(|_| crate::tools::unasked())
            .map(|tool| format!("mcp__{}__{tool}", interpret::AMUX_TOOL_SERVER))
            .chain([format!("Read(/{}/**)", rule_path(&dir.join(dir::BLOBS)))])
            .collect(),
    };
    let settings = crate::claude::launch::merged_settings(user, &managed);
    Ok((
        args,
        carried(dir::CLAUDE_SETTINGS, settings.to_string())?,
        withheld,
    ))
}

/// Moves the system prompt the arguments append into a file in private/,
/// appended from there (`--append-system-prompt-file`, which headless
/// Claude takes): a `.cmd` shim's shell can't carry the line breaks it
/// holds.
fn system_prompt_by_file(args: &mut Vec<String>, dir: &Path) -> io::Result<()> {
    const FLAG: &str = "--append-system-prompt";
    let Some(at) = args
        .iter()
        .position(|arg| arg == FLAG || arg.starts_with(&format!("{FLAG}=")))
    else {
        return Ok(());
    };
    let text = match args[at].strip_prefix(&format!("{FLAG}=")) {
        Some(text) => text.to_owned(),
        None if at + 1 < args.len() => args.remove(at + 1),
        None => String::new(),
    };
    let path = dir.join(dir::PRIVATE).join(dir::CLAUDE_SYSTEM_PROMPT);
    std::fs::write(&path, text)?;
    args.splice(
        at..=at,
        [format!("{FLAG}-file"), path.display().to_string()],
    );
    Ok(())
}

/// An absolute path as Claude's permission rules name it: Claude matches
/// rules against paths in POSIX form, so on Windows `C:\Users\alice` is
/// `/c/Users/alice`. Written with the native separator, a Windows rule
/// matched no file and Claude asked before reading every attachment.
fn rule_path(path: &Path) -> String {
    use std::path::{Component, Prefix};
    let mut rule = String::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
                    rule.push('/');
                    rule.push(char::from(drive).to_ascii_lowercase());
                }
                _ => rule.push_str(&prefix.as_os_str().to_string_lossy().replace('\\', "/")),
            },
            Component::RootDir | Component::CurDir => {}
            Component::ParentDir => rule.push_str("/.."),
            Component::Normal(name) => {
                rule.push('/');
                rule.push_str(&name.to_string_lossy());
            }
        }
    }
    rule
}

/// Codex's global arguments: the spec's, then amux's tool server as
/// configuration overrides in Codex's TOML (a JSON string or array of
/// strings is the same TOML value).
fn codex_args(spec: &AgentSpec, dir: &Path) -> Vec<String> {
    let mut args = spec.provider_args.clone();
    if let Some((server, server_args)) = tool_server(spec, dir) {
        let key = format!("mcp_servers.{}", interpret::AMUX_TOOL_SERVER);
        args.extend([
            "--config".to_owned(),
            format!("{key}.command={}", serde_json::json!(server)),
            "--config".to_owned(),
            format!("{key}.args={}", serde_json::json!(server_args)),
        ]);
    }
    args
}

/// The provider's own id for this agent's conversation, as last saved.
fn saved_session(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join(dir::PRIVATE).join(dir::PROVIDER_SESSION))
        .ok()
        .map(|thread| thread.trim().to_owned())
        .filter(|thread| !thread.is_empty())
}

/// amux's tool server as the harness launches it: the install path's
/// `mcp` subcommand on this agent's directory, which is how it finds the
/// socket that identifies it. None without an install path.
fn tool_server(spec: &AgentSpec, dir: &Path) -> Option<(String, Vec<String>)> {
    let install_path = spec.config.as_ref()?.install_path.clone();
    (!install_path.is_empty()).then(|| {
        (
            install_path,
            vec![
                "internal".to_owned(),
                "mcp".to_owned(),
                dir.display().to_string(),
            ],
        )
    })
}

/// The path a Unix socket in the agent directory is bound and dialled at,
/// for a child that dials it with no knowledge of the short links long
/// paths need.
fn socket_address(path: &Path) -> io::Result<PathBuf> {
    crate::local_socket::unix_address(path)
}

/// Where terminal Claude binds its messaging socket. Claude binds it itself
/// and refuses a directory reached through a symbolic link, so a path too
/// long for a socket moves to a real private directory rather than behind
/// the link the agent's own sockets use.
fn messaging_address(path: &Path) -> io::Result<PathBuf> {
    crate::local_socket::unix_private_address(path)
}

async fn write_line(stdin: &Stdin, bytes: &[u8]) -> io::Result<()> {
    let mut stdin = stdin.lock().await;
    let Some(stdin) = stdin.as_mut() else {
        return Err(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "the provider's input is closed",
        ));
    };
    stdin.write_all(bytes).await?;
    stdin.write_all(b"\n").await?;
    stdin.flush().await
}

/// The next line `reader` holds, without its line ending (LF or CRLF); None
/// at the end of its input. A line is read whole up to `max` bytes, ending
/// included ([`MAX_LINE`] for a provider): one Codex message can carry a
/// turn's screenshots, tens of MiB of them. A longer line is an
/// `InvalidData` error, after which the reader is not read on. A line is
/// bytes, not text, so one that is not UTF-8 reaches the interpreter as it
/// was written rather than ending the reading.
pub(crate) async fn read_line(
    reader: &mut (impl tokio::io::AsyncBufRead + Unpin),
    max: usize,
) -> Option<io::Result<Vec<u8>>> {
    use tokio::io::AsyncReadExt as _;
    let mut line = Vec::new();
    let limit = u64::try_from(max).unwrap_or(u64::MAX).saturating_add(1);
    match (&mut *reader)
        .take(limit)
        .read_until(b'\n', &mut line)
        .await
    {
        Ok(0) => None,
        Ok(_) if line.len() > max => Some(Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("a line longer than {max} bytes"),
        ))),
        Ok(_) => {
            if line.last() == Some(&b'\n') {
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
            }
            Some(Ok(line))
        }
        Err(error) => Some(Err(error)),
    }
}

/// The provider's own session id for this agent, and whether this
/// incarnation continues it. The first incarnation makes one up; later ones
/// resume it.
fn provider_session(spec: &AgentSpec, dir: &Path) -> io::Result<(String, bool)> {
    let path = dir.join(dir::PRIVATE).join(dir::PROVIDER_SESSION);
    match std::fs::read_to_string(&path) {
        Ok(session) if !session.trim().is_empty() => {
            Ok((session.trim().to_owned(), spec.incarnation > 1))
        }
        Ok(_) => new_session(&path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => new_session(&path),
        Err(error) => Err(error),
    }
}

/// The fork of the parent's thread a forked Codex agent's first thread is,
/// on the agent's own model, effort and permission: a fork takes Codex's
/// configured default model rather than the parent's, and the parent's
/// approval and sandbox rather than the agent's, unless each is given.
fn codex_fork(spec: &AgentSpec) -> Option<ThreadForkParams> {
    use codex_protocol::thread::{ApprovalPolicy, ApprovalsReviewer, AskForApproval, SandboxMode};
    let fork = spec.fork.as_ref()?;
    let config = spec
        .config
        .clone()
        .unwrap_or_default()
        .settings
        .unwrap_or_default();
    let named = config
        .permission
        .as_deref()
        .and_then(wire::codex::permission);
    let effort = config.effort.map(|effort| {
        let mut overrides = serde_json::Map::new();
        overrides.insert(
            "model_reasoning_effort".to_owned(),
            serde_json::Value::String(effort),
        );
        overrides
    });
    Some(ThreadForkParams {
        thread_id: fork.session.clone(),
        model: config.model,
        approval_policy: named
            .map(|named| AskForApproval::Named(ApprovalPolicy::parse(named.approval_policy))),
        approvals_reviewer: named.map(|named| ApprovalsReviewer::parse(named.approvals_reviewer)),
        sandbox: named.map(|named| SandboxMode::parse(named.sandbox)),
        config: effort,
        exclude_turns: Some(true),
        ..Default::default()
    })
}

/// How Claude opens this agent's session: a later incarnation resumes it;
/// a forked agent's first copies its parent's conversation into it, Claude
/// closing the call the parent was making as interrupted; any other starts
/// it new. Claude finds the parent's session by its id from any folder, so
/// a fork into a new workspace finds it too.
fn claude_opening(spec: &AgentSpec, session: &str, resume: bool) -> Vec<String> {
    let mut args = Vec::new();
    match &spec.fork {
        Some(fork) if !resume => {
            args.extend([
                "--resume".to_owned(),
                fork.session.clone(),
                "--fork-session".to_owned(),
            ]);
            args.extend(["--session-id".to_owned(), session.to_owned()]);
        }
        _ => args.extend([
            if resume { "--resume" } else { "--session-id" }.to_owned(),
            session.to_owned(),
        ]),
    }
    args
}

/// Claude's session for this agent, and whether this incarnation resumes
/// it, in both modes. Claude writes a session's transcript at its first
/// message; one that ended before (at its folder-trust dialog, or stopped
/// before its first prompt) has none, and starts under the same id. One
/// stopped as it wrote its first message can hold only metadata, which
/// Claude neither resumes nor starts again under its id: a new id replaces
/// it.
fn claude_session(spec: &AgentSpec, dir: &Path) -> io::Result<(String, bool)> {
    let (session, resume) = provider_session(spec, dir)?;
    if !resume {
        return Ok((session, false));
    }
    match session_file(spec, &session) {
        crate::claude::history::SessionFile::Conversation => Ok((session, true)),
        crate::claude::history::SessionFile::Missing => {
            eprintln!(
                "amux agent: Claude's session {session} never began; starting it rather than resuming"
            );
            Ok((session, false))
        }
        crate::claude::history::SessionFile::Empty => {
            let (new, resume) = new_session(&dir.join(dir::PRIVATE).join(dir::PROVIDER_SESSION))?;
            eprintln!(
                "amux agent: Claude's session {session} holds no conversation; starting session {new} instead"
            );
            Ok((new, resume))
        }
    }
}

/// What Claude has for this session. Claude keeps its transcripts under
/// CLAUDE_CONFIG_DIR, as the spec or this process sets it, else ~/.claude;
/// with neither known, the session is taken to have one.
fn session_file(spec: &AgentSpec, session: &str) -> crate::claude::history::SessionFile {
    let Some(config) = crate::claude::history::config_root(&spec.provider_env) else {
        return crate::claude::history::SessionFile::Conversation;
    };
    crate::claude::history::session_file(&config, Path::new(&spec.cwd), session)
}

fn new_session(path: &Path) -> io::Result<(String, bool)> {
    let session = uuid::Uuid::new_v4().to_string();
    std::fs::write(path, &session)?;
    Ok((session, false))
}

/// The provider's log, appended to and only this user's: it holds what the
/// provider says of its account and its work.
fn provider_log(dir: &Path) -> io::Result<std::fs::File> {
    os::fs::create_private(
        &dir.join(dir::PRIVATE).join(dir::PROVIDER_LOG),
        os::fs::Create::Append,
    )
}

/// The child's environment: ours without the variables a parent Claude
/// session sets, plus the spec's additions, and the `PATH` its program was
/// found on where that isn't ours ([`crate::program::refreshed_path`]). A
/// terminal's provider (Unix only) needs no such `PATH`: there the `PATH`
/// it is found on is ours.
fn environment(command: &mut tokio::process::Command, spec: &AgentSpec) {
    for key in crate::claude::launch::CHILD_SESSION_ENV_SCRUB {
        command.env_remove(key);
    }
    command.envs(&spec.provider_env);
    if let Some(path) = crate::program::refreshed_path(&spec.provider_env) {
        command.env("PATH", path);
    }
}

/// `DEVELOPER_DIR` to pass to an ACP provider beyond `spec.provider_env`
/// and the inherited environment: macOS's active developer directory for
/// Antigravity, when neither the spec nor this process already sets one.
fn acp_developer_dir(
    spec: &AgentSpec,
    inherited: Option<&std::ffi::OsStr>,
    detect: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    if spec.provider != "antigravity" {
        return None;
    }
    if spec
        .provider_env
        .keys()
        .any(|key| os::paths::same_variable(key, "DEVELOPER_DIR"))
    {
        return None;
    }
    if inherited.is_some_and(|value| !value.is_empty()) {
        return None;
    }
    detect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use interpret::Channel;
    use tokio::sync::mpsc;

    use crate::provider::ProviderEvent;
    use crate::tail::{Tail, Watch};

    /// A transcript made after following began, in a folder that did not
    /// exist either, is read as it appears and as it grows, each row once,
    /// whole and in order however its writes split it, on the watcher's
    /// reports alone: the fallback is an hour.
    #[tokio::test]
    async fn a_transcript_made_after_following_began_is_read_as_it_is_written() {
        use std::io::Write as _;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("project").join("s1.jsonl");
        let tail = Tail::new(root.path().join("cursor"), path.clone());
        let watch = Watch::with_fallback(path.clone(), Duration::from_secs(3600));
        let (events, mut sent) = mpsc::channel(4);
        let follower = tokio::spawn(super::follow_transcript(tail, watch, events));
        let append = |text: &str| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .unwrap()
                .write_all(text.as_bytes())
                .unwrap();
        };
        let mut next = async || match tokio::time::timeout(patience::PATIENCE, sent.recv())
            .await
            .expect("a row in time")
            .expect("the follower running")
        {
            ProviderEvent::Fact(fact) => {
                assert_eq!(fact.channel, Channel::Transcript);
                String::from_utf8(fact.payload).unwrap()
            }
            other => panic!("not a row: {other:?}"),
        };

        std::fs::create_dir(root.path().join("project")).unwrap();
        append("{\"a\":");
        append("1}\n");
        assert_eq!(next().await, "{\"a\":1}");
        append("{\"b\":2}\n\n{\"c\"");
        assert_eq!(next().await, "{\"b\":2}", "an empty row is not sent");
        append(":3}\n");
        assert_eq!(next().await, "{\"c\":3}");
        follower.abort();
    }

    /// amux's line joins a prompt the agent's own arguments append, in
    /// either spelling of the flag, and stands alone otherwise.
    #[test]
    fn the_description_first_line_joins_an_appended_prompt() {
        let strings = |args: &[&str]| args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
        let mut args = strings(&["--model", "opus"]);
        super::append_system_prompt(&mut args, "B");
        assert_eq!(
            args,
            strings(&["--model", "opus", "--append-system-prompt", "B"])
        );
        let mut args = strings(&["--append-system-prompt", "A", "--model", "opus"]);
        super::append_system_prompt(&mut args, "B");
        assert_eq!(
            args,
            strings(&["--append-system-prompt", "A\n\nB", "--model", "opus"])
        );
        let mut args = strings(&["--append-system-prompt=A"]);
        super::append_system_prompt(&mut args, "B");
        assert_eq!(args, strings(&["--append-system-prompt=A\n\nB"]));
    }

    /// A provider's messages are its lines, LF- or CRLF-ended, the last
    /// one with or without an ending. One Codex message can carry a turn's
    /// screenshots, so a line tens of MiB long is read whole, and a line
    /// that is not UTF-8 is read as it was written.
    #[tokio::test]
    async fn a_line_is_read_whole_without_its_ending() {
        let big = "a".repeat(20 * 1024 * 1024);
        let mut bytes = format!("one\r\n{big}\n").into_bytes();
        // Not UTF-8: a lone continuation byte.
        bytes.extend([b'x', 0x80, b'\n']);
        bytes.extend(b"two");
        let mut reader = tokio::io::BufReader::new(&bytes[..]);
        let mut next = async || {
            super::read_line(&mut reader, super::MAX_LINE)
                .await
                .map(Result::unwrap)
        };
        assert_eq!(next().await.as_deref(), Some(&b"one"[..]));
        assert_eq!(next().await.map(|line| line.len()), Some(big.len()));
        assert_eq!(next().await.as_deref(), Some(&[b'x', 0x80][..]));
        assert_eq!(next().await.as_deref(), Some(&b"two"[..]));
        assert_eq!(next().await, None);
    }

    /// A line longer than the cap is refused rather than read on without
    /// bound; one exactly at the cap, ending included, is read.
    #[tokio::test]
    async fn a_line_past_the_cap_is_an_error() {
        let bytes = b"abcd\nabcde\n".to_vec();
        let mut reader = tokio::io::BufReader::new(&bytes[..]);
        let line = super::read_line(&mut reader, 5).await.unwrap().unwrap();
        assert_eq!(line, b"abcd");
        let error = super::read_line(&mut reader, 5).await.unwrap().unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }

    /// A file reaches Codex as its element naming where the file is, so the
    /// model can open it; an image goes as its element and then as a local
    /// image by the same path.
    #[test]
    fn codex_attachments_name_their_blob_paths() {
        let blob = |hash: u8, name: &str, mime: &str| wire::BlobRef {
            hash: vec![hash; 32],
            name: name.into(),
            mime: mime.into(),
            size: 3,
        };
        let attachments = [
            wire::Attachment {
                of: Some(wire::attachment::Of::File(blob(
                    0xcd,
                    "report.pdf",
                    "application/pdf",
                ))),
                ..Default::default()
            },
            wire::Attachment {
                of: Some(wire::attachment::Of::Image(blob(
                    0xab,
                    "chart.png",
                    "image/png",
                ))),
                ..Default::default()
            },
        ];
        let dir = tempfile::tempdir().unwrap();
        let blobs = dir.path();
        std::fs::write(blobs.join("ab".repeat(32)), b"\x89PNG\r\n\x1a\n").unwrap();
        let request = br#"{"id":"amux-1","method":"turn/start","params":{"threadId":"t1","input":[{"type":"text","text":"read these","text_elements":[]}]}}"#;
        let written = super::codex_turn_input(request, &attachments, blobs).unwrap();
        let written: serde_json::Value = serde_json::from_slice(&written).unwrap();
        let input = written["params"]["input"].as_array().unwrap();
        let file = blobs.join("cd".repeat(32));
        assert_eq!(
            input[1]["text"],
            attachments::element(&attachments[0], Some(&file))
        );
        assert!(
            input[1]["text"]
                .as_str()
                .unwrap()
                .contains(&format!("path=\"{}\"", file.display()))
        );
        assert_eq!(
            input[2]["text"],
            attachments::element(&attachments[1], Some(&blobs.join("ab".repeat(32))))
        );
        assert_eq!(input[3]["type"], "localImage");
        assert_eq!(
            input[3]["path"],
            blobs.join("ab".repeat(32)).display().to_string()
        );
    }

    /// A page review's screenshots go after its element as local images,
    /// and the element names each one's path.
    #[test]
    fn codex_sees_a_page_reviews_screenshots() {
        let blobs = tempfile::tempdir().unwrap();
        std::fs::write(blobs.path().join("ab".repeat(32)), b"\x89PNG\r\n\x1a\n").unwrap();
        let comment = |text: &str, image: Option<wire::BlobRef>| wire::PageComment {
            text: text.into(),
            element: Some(wire::PageElement {
                selector: "main".into(),
                ..Default::default()
            }),
            quote: String::new(),
            image,
        };
        let page = wire::Attachment {
            of: Some(wire::attachment::Of::Page(wire::PageReview {
                url: "http://localhost:5173/".into(),
                title: "Home".into(),
                comments: vec![
                    comment("words only", None),
                    comment(
                        "this gap",
                        Some(wire::BlobRef {
                            hash: vec![0xab; 32],
                            name: "region-2.png".into(),
                            mime: "image/png".into(),
                            size: 8,
                        }),
                    ),
                ],
            })),
            ..Default::default()
        };
        let request = br#"{"id":"amux-1","method":"turn/start","params":{"threadId":"t1","input":[{"type":"text","text":"fix","text_elements":[]}]}}"#;
        let written =
            super::codex_turn_input(request, std::slice::from_ref(&page), blobs.path()).unwrap();
        let written: serde_json::Value = serde_json::from_slice(&written).unwrap();
        let input = written["params"]["input"].as_array().unwrap();
        let path = blobs.path().join("ab".repeat(32)).display().to_string();
        assert_eq!(
            input[1]["text"],
            attachments::element_in(&page, blobs.path())
        );
        assert!(
            input[1]["text"]
                .as_str()
                .unwrap()
                .contains(&format!("image-path: {path}"))
        );
        assert_eq!(input[2]["type"], "localImage");
        assert_eq!(input[2]["path"], path);
        assert_eq!(input.len(), 3);
    }

    /// Codex gets a local image only for bytes it reads natively: an SVG
    /// labelled an image goes as the file its element names.
    #[test]
    fn codex_gets_a_local_image_only_for_bytes_it_reads() {
        let blobs = tempfile::tempdir().unwrap();
        let image = |hash: u8, bytes: &[u8], name: &str, mime: &str| {
            std::fs::write(blobs.path().join(interpret::to_hex(&[hash; 32])), bytes).unwrap();
            wire::Attachment {
                of: Some(wire::attachment::Of::Image(wire::BlobRef {
                    hash: vec![hash; 32],
                    name: name.into(),
                    mime: mime.into(),
                    size: bytes.len() as u64,
                })),
                ..Default::default()
            }
        };
        let attachments = [
            image(0xab, b"GIF89a a frame", "wave.gif", "image/gif"),
            image(0xcd, b"<svg/>", "logo.svg", "image/svg+xml"),
        ];
        let request = br#"{"id":"amux-1","method":"turn/start","params":{"threadId":"t1","input":[{"type":"text","text":"look","text_elements":[]}]}}"#;
        let written = super::codex_turn_input(request, &attachments, blobs.path()).unwrap();
        let written: serde_json::Value = serde_json::from_slice(&written).unwrap();
        let images: Vec<&str> = written["params"]["input"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|input| input["type"] == "localImage")
            .map(|input| input["path"].as_str().unwrap())
            .collect();
        assert_eq!(
            images,
            [blobs.path().join("ab".repeat(32)).display().to_string()]
        );
    }

    /// Codex is told each attached image's name, as it is told each file's:
    /// a bare local image by its hash path leaves the model calling them
    /// "Image #1", "Image #2", so it cannot answer which file is which.
    #[test]
    fn codex_is_told_each_attached_images_name() {
        let image = wire::Attachment {
            of: Some(wire::attachment::Of::Image(wire::BlobRef {
                hash: vec![0xab; 32],
                name: "red-copy.png".into(),
                mime: "image/png".into(),
                size: 3,
            })),
            ..Default::default()
        };
        let request = br#"{"id":"amux-1","method":"turn/start","params":{"threadId":"t1","input":[{"type":"text","text":"which is which?","text_elements":[]}]}}"#;
        let written =
            super::codex_turn_input(request, &[image], Path::new("/agents/a/blobs")).unwrap();
        let written: serde_json::Value = serde_json::from_slice(&written).unwrap();
        let texts: Vec<&str> = written["params"]["input"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|input| input["text"].as_str())
            .collect();
        assert!(
            texts.iter().any(|text| text.contains("red-copy.png")),
            "nothing Codex reads names the image: {texts:?}"
        );
    }

    /// A file another agent sent reaches Codex as its element at its place
    /// in the injected message, naming the copy in this agent's blobs: the
    /// sender's path is on another host.
    #[test]
    fn codex_reads_an_agents_file_at_its_path_here() {
        let file = wire::Attachment {
            of: Some(wire::attachment::Of::File(wire::BlobRef {
                hash: vec![0xcd; 32],
                name: "notes.txt".into(),
                mime: "text/plain".into(),
                size: 4,
            })),
            ..Default::default()
        };
        let request = serde_json::json!({
            "id": "amux-2",
            "method": "thread/inject_items",
            "params": {
                "threadId": "t1",
                "items": [{
                    "type": "message",
                    "role": "user",
                    "content": [{
                        "type": "input_text",
                        "text": format!(
                            "[message from agent lead]\nPlease read {}",
                            attachments::PLACEHOLDER
                        ),
                    }],
                }],
            },
        });
        let blobs = Path::new("/agents/helper/blobs");
        let written =
            super::codex_turn_input(request.to_string().as_bytes(), &[file], blobs).unwrap();
        let written: serde_json::Value = serde_json::from_slice(&written).unwrap();
        let text = written["params"]["items"][0]["content"][0]["text"]
            .as_str()
            .unwrap();
        assert!(
            text.starts_with("[message from agent lead]\nPlease read <amux-attachment")
                && text.contains(&blobs.join("cd".repeat(32)).display().to_string()),
            "the injected message does not name the file here: {text}"
        );
    }

    /// Claude may read the files amux attaches without asking: the agent's
    /// blob folder lies outside the working folder, so without a grant
    /// headless Claude asks permission to read a file the person just
    /// attached, naming only its hash path.
    #[test]
    fn claude_may_read_the_attachments_amux_gives_it() {
        let dir = std::env::temp_dir().join(format!("amux-triage-blobs-{}", std::process::id()));
        let spec = wire::AgentSpec {
            cwd: std::env::temp_dir().to_string_lossy().into_owned(),
            ..Default::default()
        };
        let (_, settings, _) = super::claude_launch(&spec, &dir, false, false).unwrap();
        let settings: serde_json::Value = serde_json::from_str(&settings).unwrap();
        let rule = format!("Read(/{}/**)", super::rule_path(&dir.join("blobs")));
        assert!(
            settings["permissions"]["allow"]
                .as_array()
                .is_some_and(|allow| allow.iter().any(|allowed| *allowed == rule)),
            "the settings do not let Claude read the blobs with {rule}: {settings}"
        );
    }

    /// amux's tools are allowed by name, all but `attach`: it reads any file
    /// the agent names into the blob folder Claude reads unasked, so it goes
    /// through Claude's own permission check like any other read.
    #[test]
    fn claude_asks_before_attaching_and_runs_the_other_tools_unasked() {
        let dir = std::env::temp_dir().join(format!("amux-allow-{}", std::process::id()));
        let spec = wire::AgentSpec {
            cwd: std::env::temp_dir().to_string_lossy().into_owned(),
            provider_env: [(
                crate::claude::launch::MANAGED_SETTINGS_PATH_ENV.to_owned(),
                dir.join("no-managed-settings").display().to_string(),
            )]
            .into(),
            config: Some(wire::EffectiveConfig {
                install_path: "/opt/amux".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let (_, settings, withheld) = super::claude_launch(&spec, &dir, false, false).unwrap();
        assert!(!withheld);
        let settings: serde_json::Value = serde_json::from_str(&settings).unwrap();
        let allow: Vec<&str> = settings["permissions"]["allow"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|rule| rule.as_str())
            .filter(|rule| rule.starts_with("mcp__"))
            .collect();
        assert_eq!(
            allow,
            [
                "start_subagent",
                "message_agent",
                "list_agents",
                "stop_subagent",
                "list_hosts",
                "set_working_on"
            ]
            .map(|tool| format!("mcp__amux__{tool}"))
        );
    }

    /// Behind a `.cmd` shim, whose shell carries no line break and cuts a
    /// long line, headless Claude's settings, tool server and appended
    /// system prompt go as files in private/, each named in the value's
    /// place, with the values as they would have gone inline.
    #[test]
    fn behind_a_shim_the_launch_values_go_by_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(crate::dir::PRIVATE)).unwrap();
        let spec = wire::AgentSpec {
            cwd: std::env::temp_dir().to_string_lossy().into_owned(),
            provider_args: vec!["--append-system-prompt".into(), "Be brief.".into()],
            provider_env: [(
                crate::claude::launch::MANAGED_SETTINGS_PATH_ENV.to_owned(),
                dir.path().join("no-managed-settings").display().to_string(),
            )]
            .into(),
            config: Some(wire::EffectiveConfig {
                install_path: "/opt/amux".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let (inline_args, inline_settings, _) =
            super::claude_launch(&spec, dir.path(), false, false).unwrap();
        let (mut args, settings, _) = super::claude_launch(&spec, dir.path(), false, true).unwrap();
        super::append_system_prompt(&mut args, super::DESCRIPTION_FIRST);
        super::system_prompt_by_file(&mut args, dir.path()).unwrap();

        let read = |path: &str| std::fs::read_to_string(path).unwrap();
        assert_eq!(read(&settings), inline_settings);
        let value = |args: &[String], flag: &str| {
            let at = args.iter().position(|arg| arg == flag).unwrap();
            args[at + 1].clone()
        };
        assert_eq!(
            read(&value(&args, "--mcp-config")),
            value(&inline_args, "--mcp-config")
        );
        assert!(!args.iter().any(|arg| arg == "--append-system-prompt"));
        assert_eq!(
            read(&value(&args, "--append-system-prompt-file")),
            format!("Be brief.\n\n{}", super::DESCRIPTION_FIRST)
        );
        assert!(
            args.iter().all(|arg| !arg.contains('\n')),
            "a line break left on the command line: {args:?}"
        );
    }

    /// Claude matches permission rules against POSIX paths, so a Windows
    /// path's drive becomes its first folder and its separators slashes.
    #[test]
    fn a_rule_names_a_path_as_claude_matches_it() {
        let cases: &[(&str, &str)] = if cfg!(windows) {
            &[
                (
                    r"C:\Users\RUNNER~1\AppData\blobs",
                    "/c/Users/RUNNER~1/AppData/blobs",
                ),
                (r"\\?\D:\agents\a\blobs", "/d/agents/a/blobs"),
            ]
        } else {
            &[("/agents/a/blobs", "/agents/a/blobs")]
        };
        for (path, rule) in cases {
            assert_eq!(super::rule_path(Path::new(path)), *rule, "{path}");
        }
    }

    /// Antigravity gets the host's active macOS developer directory when
    /// neither the spec nor the inherited environment sets `DEVELOPER_DIR`,
    /// so Apple's `/usr/bin` shims work inside Antigravity's sandbox; other
    /// ACP agents and an explicit `DEVELOPER_DIR` are left untouched.
    #[test]
    fn antigravity_gets_developer_dir_only_when_unset() {
        let detected = std::path::PathBuf::from("/Library/Developer/CommandLineTools");
        let spec = wire::AgentSpec {
            provider: "antigravity".into(),
            ..Default::default()
        };
        assert_eq!(
            super::acp_developer_dir(&spec, None, || Some(detected.clone())),
            Some(detected.clone())
        );
        assert_eq!(
            super::acp_developer_dir(&spec, Some(std::ffi::OsStr::new("")), || {
                Some(detected.clone())
            }),
            Some(detected.clone())
        );
        assert_eq!(
            super::acp_developer_dir(
                &spec,
                Some(std::ffi::OsStr::new(
                    "/Applications/Xcode.app/Contents/Developer"
                )),
                || panic!("should not detect when inherited"),
            ),
            None
        );

        let with_spec_env = wire::AgentSpec {
            provider: "antigravity".into(),
            provider_env: [("DEVELOPER_DIR".into(), "/custom/dev".into())].into(),
            ..Default::default()
        };
        assert_eq!(
            super::acp_developer_dir(&with_spec_env, None, || {
                panic!("should not detect when set in spec")
            }),
            None
        );

        let other = wire::AgentSpec {
            provider: "opencode".into(),
            ..Default::default()
        };
        assert_eq!(
            super::acp_developer_dir(&other, None, || {
                panic!("should not detect for other providers")
            }),
            None
        );
    }
}
