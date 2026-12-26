//! The terminal's loop: it owns the shell's pseudo-terminal and the socket's
//! connections, steps [`TerminalCore`] with what each says and does what the
//! core asks for.
//!
//! Everything runs on one task, which owns the core and the emulator in it
//! (libghostty-vt's handles are single-threaded). Each connection has a
//! reader task, which turns its messages into [`In`]s, and a writer task,
//! which the loop feeds through a channel and which closes the connection
//! when the loop drops its sender.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agent_dir::local_socket::{Closer, LocalListener, LocalStream};
use agent_dir::{read_message, write_message};
use portable_pty::PtyPair;
use prost::Message;
use terminal_core::{ConnId, In, Now, Out, TerminalCore, Timing};
use tokio::io::{ReadHalf, WriteHalf};
use tokio::sync::mpsc;
use tokio::time::Instant;
use wire::{
    AttachTerminalResponse, TerminalConnect, TerminalControlEvent, TerminalOpen, TerminalSpec,
    terminal_connect,
};

use crate::pty::{ExitCode, Pty};
use crate::shell;

/// How a terminal runs beyond its spec.
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub timing: Timing,
    /// Set in the shell's environment, after amux's own.
    pub env: Vec<(String, String)>,
}

/// What reaches the loop: a connection opening, with the way to answer it,
/// which is the loop's alone; or anything else.
enum Heard {
    View(
        ConnId,
        TerminalOpen,
        mpsc::UnboundedSender<AttachTerminalResponse>,
    ),
    Daemon(ConnId, mpsc::UnboundedSender<TerminalControlEvent>),
    In(In),
}

/// The core, and what its outputs act on.
struct Host {
    core: TerminalCore,
    started: Instant,
    pty: Pty,
    views: HashMap<ConnId, mpsc::UnboundedSender<AttachTerminalResponse>>,
    daemons: HashMap<ConnId, mpsc::UnboundedSender<TerminalControlEvent>>,
    out: Vec<Out>,
    ended: Option<ExitCode>,
}

/// Runs the terminal described by `spec` until its shell exits, serving
/// views and the daemon on `listener`. Answers the shell's exit status.
pub async fn run(
    dir: &Path,
    id: Vec<u8>,
    mut spec: TerminalSpec,
    listener: LocalListener,
    pty: PtyPair,
    options: Options,
) -> io::Result<ExitCode> {
    let Options { timing, env } = options;
    let (heard_tx, mut heard) = mpsc::unbounded_channel();
    let (output_tx, mut output) = mpsc::channel(16);
    if spec.shell.is_empty() {
        spec.shell = os::paths::interactive_shell()
            .to_string_lossy()
            .into_owned();
    }
    // A shell shows its folder as it was given it.
    let root = os::fs::plain(PathBuf::from(&spec.root));
    spec.root = root.display().to_string();
    let (mut cmd, _) = shell::command(&spec.shell, &root, &dir.join(agent_dir::terminal::SHELL))?;
    for (name, value) in agent_dir::given::environment().into_iter().chain(env) {
        cmd.env(name, value);
    }
    let started = Instant::now();
    let core = TerminalCore::new(now(started), id, spec, timing).map_err(io::Error::other)?;
    let (cols, rows) = core.size();
    let exited = heard_tx.clone();
    let pty = Pty::start(pty, cmd, cols, rows, output_tx, move |code| {
        let _ = exited.send(Heard::In(In::Exited(code)));
    })?;
    tokio::spawn(accept(listener, heard_tx));
    let mut host = Host {
        core,
        started,
        pty,
        views: HashMap::new(),
        daemons: HashMap::new(),
        out: Vec::new(),
        ended: None,
    };
    let mut output_ended = false;
    loop {
        let wake = host.core.wake_at();
        let heard = tokio::select! {
            biased;
            heard = heard.recv() => match heard {
                Some(heard) => Some(heard),
                None => return Ok(None),
            },
            bytes = output.recv(), if !output_ended => {
                match bytes {
                    Some(bytes) => host.step(In::Bytes(bytes)),
                    None => {
                        output_ended = true;
                        host.step(In::OutputEnded);
                    }
                }
                None
            }
            () = until(started, wake) => None,
        };
        // Take what else is ready before drawing, so a burst of output is one
        // frame rather than one per read; and before what was heard, so a
        // close finds running a command that has already said it started.
        for _ in 0..64 {
            match output.try_recv() {
                Ok(bytes) => host.step(In::Bytes(bytes)),
                Err(_) => break,
            }
        }
        if let Some(heard) = heard {
            host.hear(heard);
        }
        host.step(In::Due);
        if let Some(code) = host.ended {
            // Give the writers a moment to deliver the last frames.
            tokio::time::sleep(Duration::from_millis(100)).await;
            return Ok(code);
        }
    }
}

fn now(started: Instant) -> Now {
    Now {
        ms: started.elapsed().as_millis() as u64,
        unix_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as u64),
    }
}

/// Waits for the core's time `at`, or for ever.
async fn until(started: Instant, at: Option<u64>) {
    match at {
        Some(at) => tokio::time::sleep_until(started + Duration::from_millis(at)).await,
        None => std::future::pending().await,
    }
}

impl Host {
    fn hear(&mut self, heard: Heard) {
        let input = match heard {
            Heard::View(id, open, tx) => {
                self.views.insert(id, tx);
                In::ViewOpened(id, open)
            }
            Heard::Daemon(id, tx) => {
                self.daemons.insert(id, tx);
                In::DaemonOpened(id)
            }
            Heard::In(input) => input,
        };
        self.step(input);
    }

    /// Steps the core with `input` and does what it asks for. A question of
    /// the core's is answered before anything else is heard.
    fn step(&mut self, input: In) {
        let mut next = Some(input);
        while let Some(input) = next.take() {
            self.core.step(now(self.started), input, &mut self.out);
            for out in self.out.drain(..) {
                match out {
                    Out::ToView(id, message) => {
                        if let Some(tx) = self.views.get(&id) {
                            let _ = tx.send(message);
                        }
                    }
                    Out::ToDaemon(id, event) => {
                        if let Some(tx) = self.daemons.get(&id) {
                            let _ = tx.send(event);
                        }
                    }
                    Out::Close(id) => {
                        self.views.remove(&id);
                        self.daemons.remove(&id);
                    }
                    Out::WritePty(bytes) => self.pty.write(bytes),
                    Out::Resize { cols, rows } => self.pty.resize(cols, rows),
                    Out::AskForeground => {
                        next = Some(In::Foreground(self.pty.shell_in_foreground()));
                    }
                    Out::HangUp => self.pty.end(),
                    Out::Kill => self.pty.kill(),
                    Out::Ended(code) => self.ended = Some(code),
                }
            }
        }
    }
}

async fn accept(mut listener: LocalListener, heard: mpsc::UnboundedSender<Heard>) {
    let mut next = 1u64;
    loop {
        let Ok(stream) = listener.accept().await else {
            continue;
        };
        tokio::spawn(serve(stream, ConnId(next), heard.clone()));
        next += 1;
    }
}

async fn serve(stream: LocalStream, id: ConnId, heard: mpsc::UnboundedSender<Heard>) {
    let closer = stream.closer();
    let (mut read, write) = tokio::io::split(stream);
    let first: Option<TerminalConnect> = read_message(&mut read).await.ok().flatten();
    match first.and_then(|c| c.of) {
        Some(terminal_connect::Of::Control(_)) => {
            let (tx, rx) = mpsc::unbounded_channel();
            tokio::spawn(write_all(rx, write, closer));
            if heard.send(Heard::Daemon(id, tx)).is_err() {
                return;
            }
            relay(&mut read, |m| In::FromDaemon(id, m), &heard).await;
            let _ = heard.send(Heard::In(In::DaemonGone(id)));
        }
        Some(terminal_connect::Of::View(open)) => {
            let (tx, rx) = mpsc::unbounded_channel();
            tokio::spawn(write_all(rx, write, closer));
            if heard.send(Heard::View(id, open, tx)).is_err() {
                return;
            }
            relay(&mut read, |m| In::FromView(id, m), &heard).await;
            let _ = heard.send(Heard::In(In::ViewGone(id)));
        }
        None => closer.close(),
    }
}

async fn relay<M: Message + Default>(
    read: &mut ReadHalf<LocalStream>,
    wrap: impl Fn(M) -> In,
    heard: &mpsc::UnboundedSender<Heard>,
) {
    while let Ok(Some(message)) = read_message::<_, M>(read).await {
        if heard.send(Heard::In(wrap(message))).is_err() {
            return;
        }
    }
}

async fn write_all<M: Message>(
    mut rx: mpsc::UnboundedReceiver<M>,
    mut write: WriteHalf<LocalStream>,
    closer: Closer,
) {
    while let Some(message) = rx.recv().await {
        if write_message(&mut write, &message).await.is_err() {
            break;
        }
    }
    closer.close();
}
