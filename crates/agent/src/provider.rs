//! The provider child: how it is started for each kind, how its output
//! becomes facts, and how the interpreter's effects reach it.
//!
//! Claude is a plain child speaking stream-JSON on stdin and
//! stdout. Codex's app server and an ACP agent are plain children speaking
//! JSON-RPC on stdin and stdout, one message per line, on every platform.
//! Every child is started into the agent's [`Family`], so a kill reaches
//! whatever it started.
//!
//! Every kind's output is read the same way ([`read_output`]): line by line,
//! each line bytes up to [`MAX_LINE`], so one that is not UTF-8 still reaches
//! the interpreter, and one past the cap ends the reading rather than grow
//! the agent's memory without bound. When the reading ends, by the end of
//! the output or a line it cannot take, while the child still runs, the
//! child is asked to finish (SIGTERM on Unix): it can tell the agent nothing
//! more, and its exit then ends the incarnation.
//!
//! The child's exit is what ends the agent, never the end of its output: a
//! straggler the provider left behind can hold a pipe open forever, so after
//! the exit the output still buffered is collected for a moment and the
//! reader is then stopped, not joined ([`watch`]).

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use claude_protocol::stream as claude_stream;
use codex_protocol::client::{
    Capabilities, ClientInfo, InitializeParams, InjectedContent, InjectedItem,
};
use codex_protocol::items::{LocalImageInput, UserInput};
use codex_protocol::{ClientMessage, ClientRequest, RequestId};
use interpret::{Channel, Effect, Fact};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::ChildStdin;
use tokio::sync::{mpsc, oneshot};
use wire::{AgentSpec, Attachment};

use crate::{Family, dir};

/// How long output still in flight is collected after the child exits.
const TRAILING_OUTPUT: Duration = Duration::from_millis(300);
/// How long a provider that closed its output cleanly has to exit by itself
/// before it is asked to: one that closes stdout and then finishes its own
/// shutdown should end with its own exit code, not one amux caused.
const EXIT_GRACE: Duration = Duration::from_secs(2);
/// The longest line a provider's output may hold, ending included. One
/// Codex item can carry a turn's screenshots, tens of MiB; a line past this
/// is a provider gone wrong, and reading it whole would only grow the
/// agent's memory until something gave.
pub(crate) const MAX_LINE: usize = 128 * 1024 * 1024;

/// A child's exit code and the signal that ended it, from its status; both
/// None when waiting on it failed.
fn exit_status(status: Option<std::process::ExitStatus>) -> (Option<i32>, Option<i32>) {
    status.map_or((None, None), |status| {
        (status.code(), os::process::exit_signal(&status))
    })
}

/// What the provider did.
#[derive(Debug)]
pub enum ProviderEvent {
    Fact(Fact),
    /// The child exited: its exit code, or on Unix the signal that ended
    /// it.
    Exited {
        code: Option<i32>,
        signal: Option<i32>,
    },
    /// A write of the provider's own state into private/ failed. The state
    /// is what the next incarnation resumes from, so an incarnation that
    /// cannot record it ends rather than run on as if it had.
    WriteFailed {
        path: PathBuf,
        error: io::Error,
    },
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

/// A plain child's stdin, shared with the task that closes it.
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
    session: String,
    dir: PathBuf,
    events: mpsc::Sender<ProviderEvent>,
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
    // What the provider runs, builds above all, must not hold up amux
    // answering a device, nor the apps of whoever is at the machine.
    os::process::give_way(&mut command);
    let mut child = spawn(command).map_err(|source| ProviderError::Spawn {
        command: spec.provider_command.clone(),
        source,
    })?;
    let process = os::process::ProcessRef::of_child(&child).ok();
    if let Some(pid) = child.id() {
        let what = what.to_owned();
        os::process::set_apart(pid as os::Pid, move |error| {
            eprintln!("amux agent: {what} shares amux's own resource group: {error}");
        });
    }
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

/// Asked of Claude so a command's row can open on what it is for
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
        family: Family,
    ) -> Result<Self, ProviderError> {
        match wire::Kind::try_from(spec.kind) {
            Ok(wire::Kind::Claude) => Self::spawn_claude(spec, dir, events, family).await,
            Ok(wire::Kind::Codex) => Self::spawn_codex(spec, dir, events, family).await,
            Ok(wire::Kind::Acp) => Self::spawn_acp(spec, dir, events, family).await,
            Ok(wire::Kind::Unspecified) | Err(_) => {
                unreachable!("run refuses any other kind")
            }
        }
    }

    /// Claude: `claude -p` over stream-JSON, told to echo each
    /// user message so its reflection carries the uuid it was sent with,
    /// and to send its reply as it is written rather than whole.
    async fn spawn_claude(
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
        let (mut args, settings, withheld) = claude_launch(spec, dir, by_file)?;
        append_system_prompt(&mut args, DESCRIPTION_FIRST);
        if by_file {
            system_prompt_by_file(&mut args, dir)?;
        }
        if withheld {
            let _ = events
                .send(ProviderEvent::Fact(Fact {
                    channel: Channel::Agent,
                    payload: interpret::claude::tools_withheld_fact(),
                }))
                .await;
        }
        let (earlier_turns, up_to) = continued_chat(spec, dir, resume)?;
        if !earlier_turns.is_empty() {
            // Told before Claude says anything.
            let launch = interpret::Launch {
                earlier_turns,
                ..Default::default()
            };
            let _ = events.send(ProviderEvent::Fact(launch.fact())).await;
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
                "--allow-dangerously-skip-permissions",
                "--replay-user-messages",
            ])
            .args(claude_opening(spec, &session, resume, up_to))
            .args(["--settings", &settings])
            .current_dir(&spec.folder)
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

        let folder = PathBuf::from(&spec.folder);
        let reader = read_output(stdout, "Claude", MAX_LINE, events.clone(), move |line| {
            Fact {
                channel: Channel::Stream,
                payload: crate::notebook::annotate_stream(line, &folder),
            }
        });
        let (kill, killed) = oneshot::channel();
        tokio::spawn(watch(child, member, killed, reader, None, events.clone()));

        let mut provider = Self {
            input: Input::Stdin(
                Arc::new(tokio::sync::Mutex::new(Some(stdin))),
                Finish::Signal,
            ),
            process,
            family,
            kill: Some(kill),
            session,
            dir: dir.to_owned(),
            events,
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
    /// stdio://`), with the agent as its one client. The agent process
    /// tells the interpreter the thread the last incarnation saved and
    /// sends `initialize`; every message the server sends is a fact, and
    /// the interpreter writes everything after `initialize`, the thread's
    /// opening included.
    async fn spawn_codex(
        spec: &AgentSpec,
        dir: &Path,
        events: mpsc::Sender<ProviderEvent>,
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
            .current_dir(&spec.folder)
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
        let stdout = child.stdout.take().expect("stdout is piped");

        // Told before anything the server says, as the queue keeps order.
        let launch = interpret::Launch {
            conversation: thread,
            ..Default::default()
        };
        let _ = events.send(ProviderEvent::Fact(launch.fact())).await;
        let reader = read_output(stdout, "Codex", MAX_LINE, events.clone(), |line| Fact {
            channel: Channel::Rpc,
            payload: line,
        });
        let (kill, killed) = oneshot::channel();
        tokio::spawn(watch(child, member, killed, reader, None, events.clone()));

        let initialize = ClientMessage::request(
            RequestId::String(interpret::codex::INITIALIZE_REQUEST.into()),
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
        // A server that cannot take it ends the incarnation with its exit.
        let _ = write_line(&stdin, &codex_protocol::encode(&initialize)).await;

        Ok(Self {
            input: Input::Stdin(stdin, Finish::EndOfInput),
            process,
            family,
            kill: Some(kill),
            session: String::new(),
            dir: dir.to_owned(),
            events,
        })
    }

    /// An ACP agent: its command and arguments in the agent's folder, over
    /// stdio pipes, in the family and with the environment scrubbed as
    /// Claude's is. The agent process tells the interpreter what the
    /// session is opened with (the session the last incarnation saved, the
    /// blob folder, amux's tool server) and sends `initialize`, as it does
    /// for Codex; every line the agent writes is a fact, and the
    /// interpreter writes everything after `initialize`, the session's
    /// opening included. What the agent writes on stderr is kept in its log
    /// and reaches the interpreter as a fact of the agent process's own; it
    /// is never taken as a failure, as Grok writes an error there for every
    /// remote tool server it cannot reach at each start.
    ///
    /// A later process whose saved session id is there but cannot be read
    /// is not started: it would open a new session in place of the old
    /// one. One whose id is gone altogether opens a new session, unless
    /// the interpreter knows of a conversation, which it reopens.
    async fn spawn_acp(
        spec: &AgentSpec,
        dir: &Path,
        events: mpsc::Sender<ProviderEvent>,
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
        let launch = interpret::Launch {
            conversation: saved,
            // The files amux attaches live outside the working folder, in
            // the agent's blob folder, named by path in each prompt: an
            // agent that takes more folders may read them unasked, as
            // Claude is allowed to.
            folders: vec![blobs.display().to_string()],
            tool_server: tool_server(spec, dir),
            ..Default::default()
        };
        let program = crate::program::find(&spec.provider_command, &spec.provider_env);
        let mut command = tokio::process::Command::new(program);
        command
            .args(interpret::acp::launch_args(spec))
            .current_dir(&spec.folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(false);
        environment(&mut command, spec);
        for (key, value) in interpret::acp::launch_env(spec) {
            command.env(key, value);
        }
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

        // Told before anything the agent says, as the queue keeps order.
        let _ = events.send(ProviderEvent::Fact(launch.fact())).await;
        let reader = read_output(stdout, "the ACP agent", MAX_LINE, events.clone(), |line| {
            Fact {
                channel: Channel::Rpc,
                payload: line,
            }
        });
        let stderr_reader = tokio::spawn(acp_stderr(stderr, provider_log(dir)?, events.clone()));
        let (kill, killed) = oneshot::channel();
        tokio::spawn(watch(
            child,
            member,
            killed,
            reader,
            Some(stderr_reader),
            events.clone(),
        ));

        let stdin: Stdin = Arc::new(tokio::sync::Mutex::new(Some(stdin)));
        // An agent that cannot take it ends the incarnation with its exit.
        let initialize = crate::acp::initialize(interpret::acp::INITIALIZE_REQUEST);
        let _ = write_line(&stdin, &initialize).await;

        Ok(Self {
            input: Input::Stdin(stdin, Finish::Signal),
            process,
            family,
            kill: Some(kill),
            session: String::new(),
            dir: dir.to_owned(),
            events,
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
            } => {
                let uuid = interpret::claude::client_uuid(&id);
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
                takes,
            } => {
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
            Input::Closed => Err(closed()),
        }
    }

    /// The provider's conversation is now `session`: the one the next
    /// incarnation resumes, saved when it differs from the saved one, and,
    /// for Claude, the one later user messages name.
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

    /// Asks the provider to finish: the end of its input. Claude and an ACP
    /// agent are sent SIGTERM too on Unix, on which they clean up the
    /// commands they run: Claude does not exit on the end of its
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
                    let _ = process.ask_to_stop();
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
        if !self.family.kill_others()
            && let Some(process) = &self.process
        {
            let _ = process.kill();
        }
        if let Some(kill) = self.kill.take() {
            let _ = kill.send(());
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

/// The longest stderr line an ACP agent's interpreter is told of; its log
/// keeps the whole line.
const STDERR_LINE_CAP: usize = 2048;

/// Copies an ACP agent's stderr into its log, line by line, and tells the
/// interpreter of each line. A line is bounded as stdout's are; its end ends
/// nothing, as an agent writes there freely.
async fn acp_stderr(
    stderr: tokio::process::ChildStderr,
    log: std::fs::File,
    events: mpsc::Sender<ProviderEvent>,
) {
    let mut log = tokio::fs::File::from_std(log);
    let mut stderr = BufReader::new(stderr);
    loop {
        let line = match read_line(&mut stderr, MAX_LINE).await {
            Some(Ok(line)) => line,
            None => break,
            Some(Err(error)) => {
                eprintln!("amux agent: reading the ACP agent's stderr: {error}");
                break;
            }
        };
        let _ = log.write_all(&line).await;
        let _ = log.write_all(b"\n").await;
        let text = String::from_utf8_lossy(&line);
        let mut end = text.len().min(STDERR_LINE_CAP);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let fact = Fact {
            channel: Channel::Agent,
            payload: interpret::acp::stderr_fact(&text[..end]),
        };
        if events.send(ProviderEvent::Fact(fact)).await.is_err() {
            break;
        }
    }
    let _ = log.flush().await;
}

/// How a provider's output stopped being read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputEnd {
    /// The provider closed it: it may be finishing its own shutdown.
    Closed,
    /// It could not be read on (a line past the cap, a read error), or
    /// nothing listens to what it says any more.
    Broken,
}

/// Reads a provider's output, `what` naming it, until it ends or a line
/// cannot be read, lines bounded by `max` ([`MAX_LINE`]): each line becomes
/// the fact `fact` makes of it. The task ends with the reading, saying how,
/// which [`watch`] takes as the provider having no more to say.
fn read_output<R>(
    output: R,
    what: &'static str,
    max: usize,
    events: mpsc::Sender<ProviderEvent>,
    mut fact: impl FnMut(Vec<u8>) -> Fact + Send + 'static,
) -> tokio::task::JoinHandle<OutputEnd>
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut output = BufReader::new(output);
        loop {
            let line = match read_line(&mut output, max).await {
                Some(Ok(line)) => line,
                None => return OutputEnd::Closed,
                Some(Err(error)) => {
                    eprintln!("amux agent: reading {what}'s output: {error}");
                    return OutputEnd::Broken;
                }
            };
            if events.send(ProviderEvent::Fact(fact(line))).await.is_err() {
                return OutputEnd::Broken;
            }
        }
    })
}

/// Waits on a provider child until it exits, or is killed, and then says
/// so. A provider whose output has ended can tell the agent nothing more,
/// so its exit, with its own code, must end the incarnation: when the
/// output could not be read on, it is asked to finish at once; when it
/// closed the output itself, it first has [`EXIT_GRACE`] to exit by
/// itself. Where it can't be asked (Windows has no way to ask a windowless
/// process), it is ended instead, or the incarnation would wait on it
/// forever. After the exit, what its readers still hold is collected for a
/// moment; then they are stopped, as a straggler it left can hold a pipe
/// open forever.
async fn watch(
    mut child: tokio::process::Child,
    member: Option<os::process::Member>,
    mut killed: oneshot::Receiver<()>,
    mut reader: tokio::task::JoinHandle<OutputEnd>,
    stderr: Option<tokio::task::JoinHandle<()>>,
    events: mpsc::Sender<ProviderEvent>,
) {
    let mut reading = true;
    let grace = tokio::time::sleep(Duration::MAX);
    tokio::pin!(grace);
    let mut in_grace = false;
    let status = loop {
        tokio::select! {
            status = child.wait() => break status,
            _ = &mut killed => {
                let _ = child.start_kill();
                break child.wait().await;
            }
            end = &mut reader, if reading => {
                reading = false;
                if end.is_ok_and(|end| end == OutputEnd::Closed) {
                    grace.as_mut().reset(tokio::time::Instant::now() + EXIT_GRACE);
                    in_grace = true;
                } else {
                    ask_to_finish(&mut child);
                }
            }
            _ = &mut grace, if in_grace => {
                in_grace = false;
                ask_to_finish(&mut child);
            }
        }
    };
    if let Some(member) = member {
        member.release().await;
    }
    if reading
        && tokio::time::timeout(TRAILING_OUTPUT, &mut reader)
            .await
            .is_err()
    {
        reader.abort();
    }
    if let Some(mut stderr) = stderr
        && tokio::time::timeout(TRAILING_OUTPUT, &mut stderr)
            .await
            .is_err()
    {
        stderr.abort();
    }
    let (code, signal) = exit_status(status.ok());
    let _ = events.send(ProviderEvent::Exited { code, signal }).await;
}

/// Asks a running provider child to finish, or ends it where it can't be
/// asked.
fn ask_to_finish(child: &mut tokio::process::Child) {
    // A reaped child can't be pinned, so this never signals a reused pid.
    let Ok(process) = os::process::ProcessRef::of_child(child) else {
        return;
    };
    if process.ask_to_stop().is_err() {
        let _ = child.start_kill();
    }
}

fn closed() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "the provider's input is closed")
}

/// Claude's launch arguments from the spec, less any `--settings`, plus
/// amux's tool server, and the one settings value the agent passes
/// instead: the user's settings with the agent's merged over them; and
/// whether amux's tool server was left out because the organization
/// manages Claude's MCP servers, so Claude would refuse to start with it.
/// Claude runs amux's own tools, all but `attach`, without asking.
/// `by_file` writes the tool
/// server's configuration and the settings to files in private/ and
/// names those instead, as Claude takes either.
fn claude_launch(
    spec: &AgentSpec,
    dir: &Path,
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
    let mut args = interpret::claude::launch_args(spec);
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
    let user = crate::claude::launch::load_user_settings(Path::new(&spec.folder), &sources)
        .map_err(io::Error::other)?;
    // amux's tools by name, so one that asks first is left out. The files
    // amux attaches live in the agent's blob folder, outside the working
    // folder: without the read rule Claude asks to read a file the person
    // just attached, naming only its hash path. `//` makes the rule's path
    // absolute.
    let allow: Vec<String> = tools
        .iter()
        .flat_map(|_| crate::tools::unasked())
        // The person is asked by amux itself.
        .chain(spec.in_sandbox.then_some(wire::PROPOSE_SETUP_TOOL))
        .map(|tool| format!("mcp__{}__{tool}", interpret::AMUX_TOOL_SERVER))
        .chain([format!("Read(/{}/**)", rule_path(&dir.join(dir::BLOBS)))])
        .collect();
    let settings = crate::claude::launch::merged_settings(user, &allow);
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

/// Codex's global arguments: those its settings make, then amux's tool
/// server as configuration overrides in Codex's TOML (a JSON string or
/// array of strings is the same TOML value).
fn codex_args(spec: &AgentSpec, dir: &Path) -> Vec<String> {
    let mut args = interpret::codex::launch_args(spec);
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

/// What an agent that continues a chat a person had in Claude Code needs of
/// it: the turns its chat opens with, and the message to copy it up to.
/// Claude copies only at the first message, which may come long after, and
/// the copy holds what the history shows and nothing the chat gained since.
/// So its transcript is read once, at the agent's first start, and the last
/// message is saved beside the agent's own session; a later start before
/// that first message finds it there, its history drawn already. Nothing
/// for an agent with a conversation of its own to reopen (`resume`), or for
/// any other.
fn continued_chat(
    spec: &AgentSpec,
    dir: &Path,
    resume: bool,
) -> io::Result<(Vec<interpret::PastTurn>, Option<String>)> {
    let Some(fork) = spec.fork.as_ref().filter(|fork| fork.outside && !resume) else {
        return Ok(Default::default());
    };
    let saved = dir.join(dir::PRIVATE).join(dir::COPIED_UP_TO);
    match std::fs::read_to_string(&saved) {
        Ok(up_to) => return Ok((Vec::new(), Some(up_to))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    // Without a transcript to read Claude finds none to copy, and says so.
    let logged = crate::claude::history::config_root(&spec.provider_env)
        .and_then(|config| {
            crate::claude::history::find_session_file(
                &config,
                Path::new(&spec.folder),
                &fork.session,
            )
        })
        .map(std::fs::File::open)
        .transpose()?
        .map(|log| claude_protocol::session_log::turns(io::BufReader::new(log)))
        .unwrap_or_default();
    if let Some(up_to) = &logged.last_message {
        std::fs::write(&saved, up_to)?;
    }
    let turns = logged
        .turns
        .into_iter()
        .map(|turn| interpret::PastTurn {
            prompt: turn.prompt,
            reply: turn.reply,
            started_at_ms: turn.at_ms.try_into().unwrap_or(i64::MAX),
            ended_at_ms: turn.ended_at_ms.try_into().unwrap_or(i64::MAX),
        })
        .collect();
    Ok((turns, logged.last_message))
}

/// How Claude opens this agent's session: a later incarnation resumes it;
/// a forked agent's first copies its parent's conversation into it, Claude
/// closing the call the parent was making as interrupted, or a chat from
/// outside amux into it `up_to` a message; any other starts it new. Claude
/// finds the session to copy by its id from any folder, so a fork into a new
/// workspace finds it too.
fn claude_opening(
    spec: &AgentSpec,
    session: &str,
    resume: bool,
    up_to: Option<String>,
) -> Vec<String> {
    let mut args = Vec::new();
    match &spec.fork {
        Some(fork) if !resume => {
            args.extend([
                "--resume".to_owned(),
                fork.session.clone(),
                "--fork-session".to_owned(),
            ]);
            if let Some(up_to) = up_to {
                args.extend(["--resume-session-at".to_owned(), up_to]);
            }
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
    crate::claude::history::session_file(&config, Path::new(&spec.folder), session)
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
/// session sets, plus what this machine is given and the spec's additions, and the `PATH` its program was
/// found on where that isn't ours ([`crate::program::refreshed_path`]).
pub(crate) fn environment(command: &mut tokio::process::Command, spec: &AgentSpec) {
    for key in crate::claude::launch::CHILD_SESSION_ENV_SCRUB {
        command.env_remove(key);
    }
    // Before the spec's: what a person set for one agent is its own.
    command.envs(agent_dir::given::environment());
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

    /// A provider whose output holds a line past the cap is read up to it,
    /// then asked to finish (here a shell that would sleep on), and its exit
    /// is what ends it, with the signal that ended it.
    #[cfg(unix)] // Unix only by nature: SIGTERM; Windows has no way to ask a windowless process to finish
    #[tokio::test]
    async fn a_line_past_the_cap_ends_the_reading_and_the_provider_is_asked_to_finish() {
        let mut child = tokio::process::Command::new("sh")
            .args(["-c", "printf 'ab\\nabcdefgh\\n'; exec sleep 30"])
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (events, mut heard) = tokio::sync::mpsc::channel(8);
        let reader = super::read_output(stdout, "the test", 4, events.clone(), |line| {
            interpret::Fact {
                channel: interpret::Channel::Rpc,
                payload: line,
            }
        });
        let (_kill, killed) = tokio::sync::oneshot::channel();
        let watching = tokio::spawn(super::watch(child, None, killed, reader, None, events));
        let mut said = Vec::new();
        let exited = tokio::time::timeout(std::time::Duration::from_secs(20), async {
            loop {
                match heard.recv().await.expect("the watcher says the exit") {
                    super::ProviderEvent::Fact(fact) => said.push(fact.payload),
                    super::ProviderEvent::Exited { code, signal } => break (code, signal),
                    other => panic!("{other:?}"),
                }
            }
        })
        .await
        .expect("the provider was asked to finish");
        watching.await.unwrap();
        assert_eq!(said, [b"ab".to_vec()]);
        assert_eq!(exited, (None, Some(15)), "ended by SIGTERM");
    }

    /// Watches a provider whose output has already ended cleanly while it
    /// still runs: the fake provider, waiting on a line of input before it
    /// exits with code 3, its input closed after `input_for` (never, when
    /// None). Returns how it exited, and how long after the start that
    /// was told.
    async fn watched_after_output_ends(
        input_for: Option<std::time::Duration>,
    ) -> ((Option<i32>, Option<i32>), std::time::Duration) {
        use provider_fakes::dispatch;
        let dir = tempfile::tempdir().unwrap();
        let program = dispatch::program(dir.path(), dispatch::BINARY);
        let plan = dispatch::Plan::Answer {
            lines: 1,
            stdout: String::new(),
            stderr: String::new(),
            code: 3,
        };
        dispatch::install(
            &provider_fakes::binaries::path(dispatch::BINARY),
            &program,
            &plan,
        )
        .unwrap();
        let started = std::time::Instant::now();
        let mut child = tokio::process::Command::new(&program)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let closing = tokio::spawn(async move {
            match input_for {
                Some(after) => tokio::time::sleep(after).await,
                None => std::future::pending().await,
            }
            drop(input);
        });
        let (events, mut heard) = tokio::sync::mpsc::channel(8);
        // Output the provider closed: read to its end at once.
        let reader =
            super::read_output(tokio::io::empty(), "the test", 64, events.clone(), |line| {
                interpret::Fact {
                    channel: interpret::Channel::Rpc,
                    payload: line,
                }
            });
        let (_kill, killed) = tokio::sync::oneshot::channel();
        let watching = tokio::spawn(super::watch(child, None, killed, reader, None, events));
        let told = tokio::time::timeout(std::time::Duration::from_secs(20), heard.recv())
            .await
            .expect("the provider's exit is told");
        let Some(super::ProviderEvent::Exited { code, signal }) = told else {
            panic!("the watcher says the exit, not {told:?}");
        };
        let exited = (code, signal);
        watching.await.unwrap();
        closing.abort();
        (exited, started.elapsed())
    }

    /// A provider that closes its output and then finishes its own
    /// shutdown ends with its own exit code, not a signal amux sent.
    #[tokio::test]
    async fn a_provider_whose_output_ended_may_exit_by_itself() {
        let (exited, _) =
            watched_after_output_ends(Some(std::time::Duration::from_millis(300))).await;
        assert_eq!(exited, (Some(3), None));
    }

    /// One whose output ended and that lingers is asked to finish once its
    /// grace is over, or ended where it can't be asked, so the incarnation
    /// does not wait on it forever.
    #[tokio::test]
    async fn a_provider_whose_output_ended_and_that_lingers_is_ended_after_its_grace() {
        let (exited, after) = watched_after_output_ends(None).await;
        assert_ne!(exited, (Some(3), None), "it did not exit by itself");
        assert!(after >= super::EXIT_GRACE, "ended only after its grace");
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
            ..Default::default()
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
                            ..Default::default()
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
                    ..Default::default()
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
                ..Default::default()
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
                ..Default::default()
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
    /// Claude asks permission to read a file the person just
    /// attached, naming only its hash path.
    #[test]
    fn claude_may_read_the_attachments_amux_gives_it() {
        let dir = std::env::temp_dir().join(format!("amux-triage-blobs-{}", std::process::id()));
        let spec = wire::AgentSpec {
            folder: std::env::temp_dir().to_string_lossy().into_owned(),
            ..Default::default()
        };
        let (_, settings, _) = super::claude_launch(&spec, &dir, false).unwrap();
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
            folder: std::env::temp_dir().to_string_lossy().into_owned(),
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
        let (_, settings, withheld) = super::claude_launch(&spec, &dir, false).unwrap();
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
                "list_secrets",
                "request_with_secret",
                "run_with_secret",
                "start_agent",
                "stop_subagent",
                "list_hosts",
                "set_working_on"
            ]
            .map(|tool| format!("mcp__amux__{tool}"))
        );
    }

    /// A spec holding the person's own arguments and the chosen settings,
    /// with no install path, so no tool server is added to the launch.
    fn chosen(args: &[&str], settings: wire::AgentSettings) -> wire::AgentSpec {
        wire::AgentSpec {
            folder: std::env::temp_dir().to_string_lossy().into_owned(),
            provider_args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            config: Some(wire::EffectiveConfig {
                settings: Some(settings),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// Claude is launched with the person's own arguments, then the chosen
    /// model, permission and effort, so the chosen ones win where the
    /// person named the same flag; an agent to start planning is launched in
    /// plan, the permission kept in its settings.
    #[test]
    fn claude_is_launched_with_the_persons_arguments_then_the_chosen_settings() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(crate::dir::PRIVATE)).unwrap();
        let launched =
            |spec: &wire::AgentSpec| super::claude_launch(spec, dir.path(), false).unwrap().0;
        let settings = |permission: &str, mode: Option<&str>| wire::AgentSettings {
            model: Some("opus".into()),
            effort: Some("high".into()),
            permission: Some(permission.into()),
            mode: mode.map(str::to_owned),
        };
        assert_eq!(
            launched(&chosen(
                &["--verbose", "--model", "sonnet"],
                settings("acceptEdits", None)
            )),
            [
                "--verbose",
                "--model",
                "sonnet",
                "--model",
                "opus",
                "--permission-mode",
                "acceptEdits",
                "--effort",
                "high"
            ]
        );
        assert_eq!(
            launched(&chosen(&[], settings("acceptEdits", Some("plan")))),
            [
                "--model",
                "opus",
                "--permission-mode",
                "plan",
                "--effort",
                "high"
            ]
        );
        assert!(launched(&chosen(&[], wire::AgentSettings::default())).is_empty());
    }

    /// Codex is launched with the configuration its chosen permission and
    /// effort name; its model and mode go in the thread and turn the
    /// interpreter starts, and a permission it does not name sets nothing.
    #[test]
    fn codex_is_launched_with_the_configuration_its_settings_name() {
        let dir = tempfile::tempdir().unwrap();
        let settings = |permission: &str| wire::AgentSettings {
            model: Some("gpt-6-sol".into()),
            effort: Some("high".into()),
            permission: Some(permission.into()),
            mode: Some("plan".into()),
        };
        assert_eq!(
            super::codex_args(&chosen(&[], settings("auto")), dir.path()),
            [
                "--config",
                "approval_policy=\"on-request\"",
                "--config",
                "sandbox_mode=\"workspace-write\"",
                "--config",
                "approvals_reviewer=\"auto_review\"",
                "--config",
                "model_reasoning_effort=\"high\"",
            ]
        );
        assert_eq!(
            super::codex_args(&chosen(&[], settings("on-request/read-only")), dir.path()),
            ["--config", "model_reasoning_effort=\"high\""]
        );
    }

    /// Behind a `.cmd` shim, whose shell carries no line break and cuts a
    /// long line, Claude's settings, tool server and appended
    /// system prompt go as files in private/, each named in the value's
    /// place, with the values as they would have gone inline.
    #[test]
    fn behind_a_shim_the_launch_values_go_by_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(crate::dir::PRIVATE)).unwrap();
        let spec = wire::AgentSpec {
            folder: std::env::temp_dir().to_string_lossy().into_owned(),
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
            super::claude_launch(&spec, dir.path(), false).unwrap();
        let (mut args, settings, _) = super::claude_launch(&spec, dir.path(), true).unwrap();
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
