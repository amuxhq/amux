//! The host half of `TerminalService`: the terminals of this host's folders,
//! each an `amux internal terminal` process the daemon starts and dials, as it
//! does an agent's.
//!
//! A terminal's process outlives the daemon: a restart, an update or a
//! crash leaves the shell running, and the next daemon's sweep finds its
//! folder under `terminals/` and dials it again. A folder whose process is
//! gone (its lock free) is removed. Nothing about a terminal is stored: the
//! daemon keeps what each one last said of itself in memory, and the
//! process keeps the rest.
//!
//! A terminal belongs to a canonical folder on this host; calls address a
//! folder directly (with an optional agent for opener metadata or capture).
//! The daemon is the process's only client: one control connection it keeps
//! (summaries, ending, renaming, capturing) and one connection per view it
//! pipes unread.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use agent_dir::local_socket::{self, LocalStream};
use agent_dir::{read_message, write_message};
use store::AgentRow;
use tokio::io::{ReadHalf, WriteHalf};
use tokio::sync::{mpsc, oneshot, watch};
use wire::{
    Attachment, ErrorCode, InlineText, PutBlobRequest, TerminalClosed, TerminalConnect,
    TerminalControlAnswer, TerminalControlEvent, TerminalControlHello, TerminalControlRequest,
    TerminalOpen, TerminalSize, TerminalSpec, TerminalState, TerminalSummary, attachment,
    terminal_connect, terminal_control_event, terminal_control_request,
};

use crate::api::Caller;
use crate::changes::own_agent;
use crate::create::Starts;
use crate::grpc::wire_error;
use crate::handle::Host;

/// The folder of a profile's terminals, beside `agents/`.
pub const TERMINALS: &str = "terminals";

/// How long a new terminal has to answer on its socket.
const START_PATIENCE: Duration = Duration::from_secs(10);
/// How long a hung-up shell has before it is killed, and its process gone.
const END_PATIENCE: Duration = Duration::from_secs(8);
/// How long a command must have run for its end, with nobody watching, to
/// be pushed: long enough that the person has turned to something else.
pub const PUSH_AFTER_MS: u64 = 30_000;
/// The file in a terminal's folder naming the agent it was last opened
/// from, which a push about it names.
const OPENER: &str = "opener";
/// How many times a terminal's push is tried.
const PUSH_TRIES: u32 = 3;
/// Output up to this long goes into the chat as text; longer, as a file.
const INLINE_TEXT: usize = 8 * 1024;

/// A person's call about the terminals of a folder on this host.
pub struct Asked {
    /// The canonical folder path on this host.
    pub root: String,
    /// The own agent named by the call, when one was supplied (for push
    /// opener metadata or capture target).
    pub row: Option<AgentRow>,
    surface: analytics::Client,
}

/// Resolves `folder` on `host`: empty or `"~"` expands to the host's home
/// directory, `"~/..."` expands relative to home, and other paths must be
/// absolute. Existing paths are canonicalized in plain form; non-existent
/// paths are normalized and converted to plain form so trailing slashes and
/// verbatim prefixes do not split keys.
fn resolve_folder(home: Option<&Path>, folder: &str) -> Result<String, wire::Error> {
    let trimmed = folder.trim();
    let expanded = if trimmed.is_empty() || trimmed == "~" {
        home.map(Path::to_path_buf)
            .or_else(os::paths::home_dir)
            .ok_or_else(|| {
                wire_error(
                    ErrorCode::FailedPrecondition,
                    "this host has no home folder for a terminal",
                )
            })?
    } else if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        let base = home
            .map(Path::to_path_buf)
            .or_else(os::paths::home_dir)
            .ok_or_else(|| {
                wire_error(
                    ErrorCode::FailedPrecondition,
                    "this host has no home folder for a terminal",
                )
            })?;
        base.join(rest)
    } else {
        let path = PathBuf::from(trimmed);
        if !path.is_absolute() {
            return Err(wire_error(
                ErrorCode::InvalidArgument,
                format!("{trimmed:?} is not an absolute path"),
            ));
        }
        path
    };
    let resolved = crate::plain_paths::canonical(&expanded)
        .unwrap_or_else(|_| crate::plain_paths::plain(normalize_path(&expanded)));
    Ok(resolved.to_string_lossy().into_owned())
}

/// Lexical normalization for paths that do not exist on disk (so `canonical`
/// cannot run): collapses `.`, strips trailing separators, and resolves `..`
/// against preceding normal components.
fn normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// What `caller`'s call naming `folder` (and optional `agent_id`) is answered
/// for. Terminals are keyed directly by canonical `folder` (monorepo
/// subdirectories keep distinct terminal lists).
pub async fn asked(
    host: &impl Starts,
    caller: &Caller,
    folder: &str,
    agent: Option<&[u8]>,
) -> Result<Asked, wire::Error> {
    let Caller::Person { surface, .. } = caller else {
        return Err(wire_error(
            ErrorCode::PermissionDenied,
            "terminals are a person's: agents do not drive them",
        ));
    };
    if !host.runs_agents() {
        return Err(wire_error(
            ErrorCode::FailedPrecondition,
            "this device runs no agents, and runs no terminals",
        ));
    }
    let home = host.roots().home.clone();
    let folder = folder.to_owned();
    let root = os::task::aside(move || resolve_folder(home.as_deref(), &folder))
        .await
        .map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))??;
    let row = match agent.filter(|bytes| !bytes.is_empty()) {
        Some(agent) => Some(own_agent(host, agent).await?),
        None => None,
    };
    Ok(Asked {
        root,
        row,
        surface: *surface,
    })
}

impl Asked {
    /// What the caller's view is called when it gave no name: the app it
    /// uses, as a person names it.
    pub fn device(&self) -> String {
        use analytics::Client;
        match self.surface {
            Client::Terminal => "the terminal",
            Client::Mac => "Mac",
            Client::Windows => "Windows",
            Client::Ios => "iPhone",
            Client::Android => "Android",
            Client::Browser => "the browser",
            Client::Other => "another app",
        }
        .into()
    }
}

/// The refusal of a call naming a terminal this folder does not have.
pub fn not_there() -> wire::Error {
    wire_error(
        ErrorCode::NotFound,
        "no such terminal in this folder: it may have ended",
    )
}

/// Whether the terminal says of itself what renaming it to `name` asked: an
/// empty name gives it back the one amux makes up.
pub fn renamed(summary: &TerminalSummary, name: &str) -> bool {
    let want = name.trim();
    summary.named == !want.is_empty() && (want.is_empty() || summary.name == want)
}

/// What a terminal answered a capture with, as the attachment the person
/// sends: the output as text, or as a file kept with the agent when it is
/// long.
pub async fn captured(
    host: &impl Host,
    asked: &Asked,
    answer: TerminalControlAnswer,
) -> Result<Attachment, wire::Error> {
    let row = asked.row.as_ref().ok_or_else(|| {
        wire_error(
            ErrorCode::InvalidArgument,
            "capturing terminal output requires an agent",
        )
    })?;
    if !answer.error.is_empty() {
        return Err(wire_error(ErrorCode::InvalidArgument, answer.error));
    }
    let card = answer.capture.unwrap_or_default();
    let name = file_name(&card.command);
    let mut text = answer.text;
    let of = if text.len() <= INLINE_TEXT {
        attachment::Of::Text(InlineText { name, text })
    } else {
        // What does not fit an attachment keeps its end, where a command's
        // failure is.
        let limit = wire::ATTACHMENT_SIZE_LIMIT;
        if text.len() > limit {
            let mut cut = text.len() - limit;
            while !text.is_char_boundary(cut) {
                cut += 1;
            }
            text.drain(..cut);
        }
        let file = PutBlobRequest {
            agent_id: row.agent.agent.clone(),
            name,
            mime: "text/plain".into(),
            bytes: text.into_bytes(),
        };
        let blob = crate::blobs::write(host, file).await;
        attachment::Of::File(blob.map_err(|error| error.to_wire())?)
    };
    Ok(Attachment {
        of: Some(of),
        terminal_capture: Some(card),
        ..Default::default()
    })
}

/// A capture's file name: its command's first word, else "terminal".
fn file_name(command: &str) -> String {
    let word: String = command
        .split_whitespace()
        .next()
        .unwrap_or("terminal")
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(40)
        .collect();
    let word = if word.is_empty() {
        "terminal".to_owned()
    } else {
        word
    };
    format!("{word}-output.txt")
}

/// One profile's terminals.
pub(crate) struct Terminals {
    dir: PathBuf,
    /// This is a sandbox's.
    sandboxed: bool,
    install_path: PathBuf,
    terminals: Mutex<BTreeMap<uuid::Uuid, Arc<Terminal>>>,
    /// Bumped on every change to any terminal: one appearing, one ending,
    /// a summary moving.
    changed: watch::Sender<u64>,
    /// How long a command runs before its unwatched end is pushed.
    push_after: Duration,
    finished: mpsc::UnboundedSender<Finished>,
    me: Weak<Terminals>,
}

/// The agent a terminal was last opened from: a push about the terminal
/// names it, so tapping the push opens that agent's chat and the terminal
/// on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Opener {
    pub host_id: Vec<u8>,
    pub agent_id: Vec<u8>,
    pub name: String,
}

impl Opener {
    fn write(&self, dir: &Path) -> io::Result<()> {
        let text = format!(
            "{}\n{}\n{}\n",
            crate::blobs::hex(&self.host_id),
            crate::blobs::hex(&self.agent_id),
            self.name
        );
        std::fs::write(dir.join(OPENER), text)
    }

    fn read(dir: &Path) -> Option<Opener> {
        let text = std::fs::read_to_string(dir.join(OPENER)).ok()?;
        let mut lines = text.lines();
        let unhex = |text: &str| -> Option<Vec<u8>> {
            (0..text.len())
                .step_by(2)
                .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
                .collect()
        };
        Some(Opener {
            host_id: unhex(lines.next()?)?,
            agent_id: unhex(lines.next()?)?,
            name: lines.next().unwrap_or_default().to_owned(),
        })
    }
}

/// A long command that finished with nobody watching.
#[derive(Clone, Debug)]
pub(crate) struct Finished {
    pub opener: Opener,
    pub push: daemon_core::payload::TerminalFinished,
    /// When it started, which tells one command's push from another's.
    pub started_at_ms: u64,
}

/// One terminal, as the daemon knows it.
pub(crate) struct Terminal {
    pub id: uuid::Uuid,
    dir: PathBuf,
    /// The workspace's root: the folder it was started in.
    pub root: String,
    /// When it was made: its spec is written once, before it starts.
    made: std::time::SystemTime,
    summary: Mutex<TerminalSummary>,
    requests: mpsc::UnboundedSender<(
        TerminalControlRequest,
        oneshot::Sender<TerminalControlAnswer>,
    )>,
    opener: Mutex<Option<Opener>>,
    /// A person asked for it to end, or its workspace is going: what it was
    /// running did not finish on its own.
    ending: AtomicBool,
}

impl Terminal {
    /// The terminal was made or opened from `opener`'s chat.
    pub fn opened_by(&self, opener: Opener) {
        let mut held = self.opener.lock().unwrap();
        if held.as_ref() == Some(&opener) {
            return;
        }
        if let Err(error) = opener.write(&self.dir) {
            tracing::warn!(id = %self.id, %error, "noting the agent a terminal was opened from");
        }
        *held = Some(opener);
    }

    pub fn summary(&self) -> TerminalSummary {
        self.summary.lock().unwrap().clone()
    }

    pub fn sock(&self) -> PathBuf {
        self.dir.join(agent_dir::terminal::SOCK)
    }

    /// Asks the terminal's process; none when it has gone.
    pub async fn ask(&self, of: terminal_control_request::Of) -> Option<TerminalControlAnswer> {
        self.request(of)?.await.ok()
    }

    /// Ends the terminal if its shell waits at its prompt with no view, which
    /// its process decides. None when the process lives and its answer was
    /// lost, so nobody knows which it did.
    pub async fn close(&self) -> Option<TerminalClosed> {
        match self
            .ask(terminal_control_request::Of::Close(
                wire::TerminalControlClose {},
            ))
            .await
        {
            Some(answer) => Some(answer.closed()),
            None => (!agent_dir::locked(&self.dir)).then_some(TerminalClosed::Gone),
        }
    }

    fn request(
        &self,
        of: terminal_control_request::Of,
    ) -> Option<oneshot::Receiver<TerminalControlAnswer>> {
        if matches!(of, terminal_control_request::Of::End(_)) {
            self.ending.store(true, Ordering::Relaxed);
        }
        let (tx, rx) = oneshot::channel();
        let request = TerminalControlRequest {
            id: 0,
            of: Some(of),
        };
        self.requests.send((request, tx)).ok()?;
        Some(rx)
    }
}

impl Terminals {
    /// The terminals under `profile_dir`, each live one dialled and each
    /// dead one's folder removed.
    /// A command's end is told to `finished` when it ran `push_after` or
    /// longer and no view watched it end.
    pub(crate) fn start(
        profile_dir: &Path,
        sandboxed: bool,
        install_path: PathBuf,
        push_after: Duration,
        finished: mpsc::UnboundedSender<Finished>,
    ) -> Arc<Terminals> {
        let dir = profile_dir.join(TERMINALS);
        let terminals = Arc::new_cyclic(|me| Terminals {
            dir,
            sandboxed,
            install_path,
            terminals: Mutex::new(BTreeMap::new()),
            changed: watch::Sender::new(0),
            push_after,
            finished,
            me: me.clone(),
        });
        terminals.sweep();
        terminals
    }

    fn sweep(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            let Some(folder) = dir.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
                continue;
            };
            if !agent_dir::locked(&dir) {
                tracing::info!(id = %folder, "removing an ended terminal's folder");
                let _ = std::fs::remove_dir_all(&dir);
                continue;
            }
            match agent_dir::terminal::read_spec(&dir) {
                Ok(spec) => {
                    let Ok(id) = uuid::Uuid::from_slice(&spec.id) else {
                        tracing::warn!(id = %folder, "a running terminal's spec has no valid id");
                        continue;
                    };
                    tracing::info!(%id, "dialling a terminal still running");
                    self.adopt(id, dir, spec.root);
                }
                Err(error) => {
                    tracing::warn!(id = %folder, %error, "a running terminal's spec does not read")
                }
            }
        }
    }

    /// Takes in the terminal in `dir`, whose process runs: dials it from a
    /// task of its own for as long as it lives.
    fn adopt(&self, id: uuid::Uuid, dir: PathBuf, root: String) -> Arc<Terminal> {
        let (requests, rx) = mpsc::unbounded_channel();
        let terminal = Arc::new(Terminal {
            id,
            dir: dir.clone(),
            root,
            made: std::fs::metadata(dir.join(agent_dir::terminal::SPEC))
                .and_then(|spec| spec.modified())
                .unwrap_or(std::time::UNIX_EPOCH),
            summary: Mutex::new(TerminalSummary {
                id: id.as_bytes().to_vec(),
                ..Default::default()
            }),
            requests,
            opener: Mutex::new(Opener::read(&dir)),
            ending: AtomicBool::new(false),
        });
        self.terminals.lock().unwrap().insert(id, terminal.clone());
        tokio::spawn(control(self.me.clone(), terminal.clone(), rx));
        self.bump();
        terminal
    }

    /// Tells of a command that ended between `before` and `now`, when it
    /// ran long enough and no view watched it end.
    fn notice_end(&self, terminal: &Terminal, before: &TerminalSummary, now: &TerminalSummary) {
        let started = before.running_since_ms;
        let ended = before.state == TerminalState::Running as i32
            && started > 0
            && (now.state != TerminalState::Running as i32 || now.running_since_ms != started);
        if !ended || now.views > 0 || terminal.ending.load(Ordering::Relaxed) {
            return;
        }
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64);
        let duration_ms = now_ms.saturating_sub(started).max(0) as u64;
        if duration_ms < self.push_after.as_millis() as u64 {
            return;
        }
        let Some(opener) = terminal.opener.lock().unwrap().clone() else {
            return;
        };
        // The summary after a command says its status; one that ran into
        // the next command's start between summaries does not.
        let exit_code = if now.state == TerminalState::Running as i32 {
            None
        } else {
            now.exit_code
        };
        let _ = self.finished.send(Finished {
            opener,
            push: daemon_core::payload::TerminalFinished {
                terminal: terminal.id.to_string(),
                command: before.command.clone(),
                exit_code,
                duration_ms,
            },
            started_at_ms: started as u64,
        });
    }

    fn bump(&self) {
        self.changed.send_modify(|n| *n += 1);
    }

    pub(crate) fn changes(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// How every terminal here stands.
    pub(crate) fn summaries(&self) -> Vec<TerminalSummary> {
        let terminals = self.terminals.lock().unwrap();
        terminals
            .values()
            .map(|terminal| terminal.summary())
            .collect()
    }

    /// The terminals of the workspace at `root`, oldest first.
    pub(crate) fn of(&self, root: &str) -> Vec<Arc<Terminal>> {
        let mut of: Vec<_> = self
            .terminals
            .lock()
            .unwrap()
            .values()
            .filter(|t| t.root == root)
            .cloned()
            .collect();
        of.sort_by_key(|t| t.made);
        of
    }

    /// The terminal `id` of the workspace at `root`.
    pub(crate) fn get(&self, root: &str, id: &[u8]) -> Option<Arc<Terminal>> {
        let id = uuid::Uuid::from_slice(id).ok()?;
        self.terminals
            .lock()
            .unwrap()
            .get(&id)
            .filter(|t| t.root == root)
            .cloned()
    }

    /// Starts a terminal in the workspace at `root`, at `size`, and waits
    /// for its first word.
    pub(crate) async fn create(
        &self,
        root: &str,
        size: Option<TerminalSize>,
    ) -> io::Result<TerminalSummary> {
        let id = uuid::Uuid::new_v4();
        let dir = self.dir.join(&id.simple().to_string()[..12]);
        os::fs::create_private_dir(&self.dir)?;
        os::fs::create_private_dir(&dir)?;
        if self.sandboxed {
            crate::sandboxed::links::for_terminal(&dir)?;
        }
        let spec = TerminalSpec {
            root: root.to_owned(),
            shell: String::new(),
            size,
            scrollback_lines: 0,
            id: id.as_bytes().to_vec(),
        };
        agent_dir::terminal::write_spec(&dir, &spec)?;
        let child = match spawn(&self.install_path, &dir) {
            Ok(child) => child,
            Err(error) => {
                let _ = std::fs::remove_dir_all(&dir);
                return Err(error);
            }
        };
        let (exited_tx, exited) = oneshot::channel();
        tokio::spawn(async move {
            let mut child = child;
            let _ = exited_tx.send(child.wait().await.ok());
        });
        if let Err(error) = listening(&dir, exited).await {
            let log =
                std::fs::read_to_string(dir.join(agent_dir::terminal::LOG)).unwrap_or_default();
            let _ = std::fs::remove_dir_all(&dir);
            let last = log.lines().last().unwrap_or_default();
            return Err(io::Error::new(
                error.kind(),
                format!("the terminal did not start: {error} {last}"),
            ));
        }
        let terminal = self.adopt(id, dir, root.to_owned());
        let mut changes = self.changes();
        let first = tokio::time::timeout(START_PATIENCE, async {
            loop {
                let summary = terminal.summary();
                if summary.state != TerminalState::Unspecified as i32 {
                    return summary;
                }
                if changes.changed().await.is_err() {
                    return summary;
                }
            }
        })
        .await;
        Ok(first.unwrap_or_else(|_| terminal.summary()))
    }

    /// Opens a view of `terminal`: a connection the caller pipes.
    pub(crate) async fn view(terminal: &Terminal, open: TerminalOpen) -> io::Result<LocalStream> {
        let mut stream = local_socket::connect(&terminal.sock()).await?;
        write_message(
            &mut stream,
            &TerminalConnect {
                of: Some(terminal_connect::Of::View(open)),
            },
        )
        .await?;
        Ok(stream)
    }

    /// Ends every terminal in the exact folder `root` and waits, blocking, for
    /// their processes to go.
    pub(crate) fn end_workspace_blocking(&self, root: &str) {
        Self::end_blocking(self.of(root));
    }

    /// Ends every terminal in `root` or any subdirectory under it and waits,
    /// blocking, for their processes to go: the workspace directory is about
    /// to be removed.
    pub(crate) fn end_under_blocking(&self, root: &str) {
        let matching: Vec<_> = self
            .terminals
            .lock()
            .unwrap()
            .values()
            .filter(|terminal| Path::new(&terminal.root).starts_with(root))
            .cloned()
            .collect();
        Self::end_blocking(matching);
    }

    /// Whether a terminal is open in `root` or any subdirectory under it.
    pub(crate) fn any_under(&self, root: &str) -> bool {
        self.terminals
            .lock()
            .unwrap()
            .values()
            .any(|terminal| Path::new(&terminal.root).starts_with(root))
    }

    /// Ends every terminal of the profile, as
    /// [`Terminals::end_workspace_blocking`] does a workspace's: the
    /// profile is about to be removed.
    pub(crate) fn end_all_blocking(&self) {
        Self::end_blocking(self.terminals.lock().unwrap().values().cloned().collect());
    }

    fn end_blocking(ending: Vec<Arc<Terminal>>) {
        for terminal in &ending {
            terminal.request(terminal_control_request::Of::End(
                wire::TerminalControlEnd {},
            ));
        }
        let deadline = std::time::Instant::now() + END_PATIENCE;
        for terminal in ending {
            while agent_dir::locked(&terminal.dir) && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    fn ended(&self, terminal: &Terminal) {
        tracing::info!(id = %terminal.id, "a terminal ended");
        let removed = {
            let mut terminals = self.terminals.lock().unwrap();
            match terminals.get(&terminal.id) {
                Some(t) if std::ptr::eq(t.as_ref(), terminal) => terminals.remove(&terminal.id),
                _ => None,
            }
        };
        if removed.is_some() {
            self.bump();
            // The process drops its lock a moment before it exits, and its
            // working directory is this folder, which Windows refuses to
            // delete until it has gone.
            let dir = terminal.dir.clone();
            tokio::task::spawn_blocking(move || {
                crate::install::remove_or_leave(
                    &dir,
                    crate::install::REMOVAL_PATIENCE,
                    "an ended terminal's folder",
                )
            });
        }
    }
}

/// Starts `amux internal terminal <dir>` detached from the daemon, as an
/// agent is: its own process group (on Windows its own console, with no
/// window), so the daemon's death does not reach it.
fn spawn(install_path: &Path, dir: &Path) -> io::Result<os::process::AsyncBackground> {
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(agent_dir::terminal::LOG))?;
    let mut command = tokio::process::Command::new(install_path);
    os::process::background(&mut command, os::process::Detach::Group, dir);
    command
        .args(["internal", "terminal"])
        .arg(dir)
        .kill_on_drop(false);
    let given = os::process::Given {
        stderr: os::process::Stream::File(log),
        ..os::process::Given::default()
    };
    Ok(os::process::spawn_background(&mut command, given)?.child)
}

type Pending = HashMap<u64, oneshot::Sender<TerminalControlAnswer>>;

/// Keeps `terminal`'s control connection for as long as its process lives,
/// dialling again when the connection drops with the process still there.
async fn control(
    terminals: Weak<Terminals>,
    terminal: Arc<Terminal>,
    mut requests: mpsc::UnboundedReceiver<(
        TerminalControlRequest,
        oneshot::Sender<TerminalControlAnswer>,
    )>,
) {
    let mut next_id = 1u64;
    let mut wait = Duration::from_millis(50);
    loop {
        if !agent_dir::locked(&terminal.dir) {
            break;
        }
        let Some((mut read, mut write)) = dial(&terminal.sock()).await else {
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(Duration::from_secs(1));
            continue;
        };
        wait = Duration::from_millis(50);
        let mut pending = Pending::new();
        // Read on a task of its own: a read given up part way, for a
        // request to send, would lose its place in the stream.
        let (heard, mut events) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok(Some(event)) = read_message::<_, TerminalControlEvent>(&mut read).await {
                if heard.send(event).is_err() {
                    return;
                }
            }
        });
        let exited = loop {
            tokio::select! {
                request = requests.recv() => {
                    let Some((mut request, answer)) = request else { return };
                    request.id = next_id;
                    next_id += 1;
                    pending.insert(request.id, answer);
                    if write_message(&mut write, &request).await.is_err() {
                        break false;
                    }
                }
                event = events.recv() => {
                    let Some(event) = event else { break false };
                    match event.of {
                        Some(terminal_control_event::Of::Summary(summary)) => {
                            let before = std::mem::replace(&mut *terminal.summary.lock().unwrap(), summary.clone());
                            if let Some(terminals) = terminals.upgrade() {
                                terminals.bump();
                                terminals.notice_end(&terminal, &before, &summary);
                            }
                        }
                        Some(terminal_control_event::Of::Answer(answer)) => {
                            if let Some(tx) = pending.remove(&answer.id) {
                                let _ = tx.send(answer);
                            }
                        }
                        Some(terminal_control_event::Of::Exited(_)) => break true,
                        None => {}
                    }
                }
            }
        };
        if exited {
            // The process lets go of its lock as it exits.
            let deadline = tokio::time::Instant::now() + END_PATIENCE;
            while agent_dir::locked(&terminal.dir) && tokio::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            break;
        }
    }
    if let Some(terminals) = terminals.upgrade() {
        terminals.ended(&terminal);
    }
}

/// Waits for a new terminal's socket to answer: it appears once the
/// process has read its spec and started its shell.
async fn listening(
    dir: &Path,
    mut exited: oneshot::Receiver<Option<std::process::ExitStatus>>,
) -> io::Result<()> {
    let sock = dir.join(agent_dir::terminal::SOCK);
    let deadline = tokio::time::Instant::now() + START_PATIENCE;
    loop {
        match local_socket::connect(&sock).await {
            Ok(stream) => {
                stream.close();
                return Ok(());
            }
            // No socket yet, or one bound and not yet listening.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) => {}
            Err(error) => return Err(error),
        }
        if let Ok(status) = exited.try_recv() {
            return Err(io::Error::other(format!("it exited ({status:?})")));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "it did not listen in time",
            ));
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn dial(sock: &Path) -> Option<(ReadHalf<LocalStream>, WriteHalf<LocalStream>)> {
    let mut stream = local_socket::connect(sock).await.ok()?;
    write_message(
        &mut stream,
        &TerminalConnect {
            of: Some(terminal_connect::Of::Control(TerminalControlHello {})),
        },
    )
    .await
    .ok()?;
    Some(tokio::io::split(stream))
}

/// Pushes each long command that ended unwatched to the person's phones,
/// as the core pushes an agent's notice, naming the agent the terminal was
/// opened from.
pub(crate) async fn push_finished(
    runtime: Weak<crate::runtime::ProfileRuntime>,
    mut finished: mpsc::UnboundedReceiver<Finished>,
) {
    while let Some(finished) = finished.recv().await {
        let Some(runtime) = runtime.upgrade() else {
            return;
        };
        let recipients = phones(&runtime).await;
        let push = daemon_core::payload::Push {
            host_id: finished.opener.host_id,
            agent_id: finished.opener.agent_id,
            revision: finished.started_at_ms,
            name: finished.opener.name,
            notice: Vec::new(),
            terminal: Some(finished.push),
            set_up: None,
            key: None,
            recipients,
        };
        send_push(&runtime, push);
    }
}

/// The hosts that want notifications, as the core pushes to them.
pub(crate) async fn phones(
    runtime: &crate::runtime::ProfileRuntime,
) -> Vec<daemon_core::payload::PushRecipient> {
    let hosts = runtime.read_store(|store| store.trusted_hosts()).await;
    let hosts = hosts.ok().and_then(Result::ok).unwrap_or_default();
    hosts
        .into_iter()
        .filter_map(|host| {
            host.push_key
                .map(|push_key| daemon_core::payload::PushRecipient {
                    host_id: host.host_id,
                    push_key,
                })
        })
        .collect()
}

/// Sends a push of the node's own, to whom it names, in a few tries.
pub(crate) fn send_push(
    runtime: &crate::runtime::ProfileRuntime,
    push: daemon_core::payload::Push,
) {
    if push.recipients.is_empty() {
        return;
    }
    let sender = runtime.push.clone();
    let cloud = runtime.edge().and_then(|edge| edge.push_cloud());
    tokio::spawn(async move {
        for tried in 1..=PUSH_TRIES {
            match sender.send(&push, cloud.clone()).await {
                Ok(()) => return,
                Err(error) => {
                    tracing::warn!(%error, tried, "a push failed");
                    tokio::time::sleep(Duration::from_secs(5 * u64::from(tried))).await;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_folder_rejects_relative_paths() {
        let home = tempfile::tempdir().unwrap();
        let error = resolve_folder(Some(home.path()), "relative/path").unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidArgument);
        let error = resolve_folder(Some(home.path()), "./here").unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidArgument);
    }

    #[test]
    fn resolve_folder_expands_home_and_normalizes_missing_paths() {
        let home = tempfile::tempdir().unwrap();
        let canonical_home = crate::plain_paths::canonical(home.path()).unwrap();

        assert_eq!(
            resolve_folder(Some(home.path()), "").unwrap(),
            canonical_home.to_string_lossy()
        );
        assert_eq!(
            resolve_folder(Some(home.path()), "~").unwrap(),
            canonical_home.to_string_lossy()
        );

        let a = resolve_folder(Some(home.path()), "~/missing/sub/").unwrap();
        let b = resolve_folder(Some(home.path()), "~/missing/sub").unwrap();
        let c = resolve_folder(Some(home.path()), "~/missing/other/../sub/.").unwrap();
        assert_eq!(a, b);
        assert_eq!(b, c);
    }
}
