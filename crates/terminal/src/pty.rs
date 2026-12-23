//! The shell on a pseudo-terminal: its output read on a thread of its own,
//! its input written on another, its exit waited for on a third, so the
//! emulator's loop never blocks on it.

use std::io::{self, Read as _, Write as _};

use os::process::ProcessRef;
use portable_pty::{CommandBuilder, MasterPty, PtyPair, PtySize, native_pty_system};
use tokio::sync::mpsc;

/// How much the reader takes in one read; the loop writes each into the
/// emulator whole.
const READ_BYTES: usize = 64 * 1024;

pub struct Pty {
    master: Box<dyn MasterPty + Send>,
    input: std::sync::mpsc::Sender<Vec<u8>>,
    shell: ProcessRef,
}

pub use terminal_core::ExitCode;

/// A pseudo-terminal nothing runs on yet.
pub fn open() -> io::Result<PtyPair> {
    native_pty_system()
        .openpty(PtySize::default())
        .map_err(|e| io::Error::other(format!("opening a pseudo-terminal: {e}")))
}

impl Pty {
    /// Starts `cmd` on a pseudo-terminal of `cols` × `rows`. Its output
    /// arrives on `output`, which a full channel holds back (so a flood
    /// waits on the emulator rather than filling memory), and closes when
    /// the terminal has no more; its exit arrives on `exited`.
    pub fn start(
        pair: PtyPair,
        cmd: CommandBuilder,
        cols: u16,
        rows: u16,
        output: mpsc::Sender<Vec<u8>>,
        exited: impl FnOnce(ExitCode) + Send + 'static,
    ) -> io::Result<Pty> {
        pair.master
            .resize(size(cols, rows))
            .map_err(io::Error::other)?;
        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| io::Error::other(format!("starting the shell: {e}")))?;
        drop(pair.slave);
        let shell = child
            .process_id()
            .ok_or_else(|| io::Error::other("the shell has no process id"))
            .and_then(ProcessRef::open)?;
        let mut reader = pair.master.try_clone_reader().map_err(io::Error::other)?;
        let mut writer = pair.master.take_writer().map_err(io::Error::other)?;

        std::thread::Builder::new()
            .name("pty-read".into())
            .spawn(move || {
                let mut buffer = vec![0u8; READ_BYTES];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => {
                            if output.blocking_send(buffer[..n].to_vec()).is_err() {
                                return;
                            }
                        }
                    }
                }
            })?;
        let (input, keys) = std::sync::mpsc::channel::<Vec<u8>>();
        std::thread::Builder::new()
            .name("pty-write".into())
            .spawn(move || {
                while let Ok(bytes) = keys.recv() {
                    if writer
                        .write_all(&bytes)
                        .and_then(|()| writer.flush())
                        .is_err()
                    {
                        return;
                    }
                }
            })?;
        std::thread::Builder::new()
            .name("pty-wait".into())
            .spawn(move || {
                let code = match child.wait() {
                    // Windows reports NTSTATUS codes past i32::MAX: kept as their bits.
                    Ok(status) if status.signal().is_none() => Some(status.exit_code() as i32),
                    _ => None,
                };
                exited(code);
            })?;
        Ok(Pty {
            master: pair.master,
            input,
            shell,
        })
    }

    pub fn write(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.input.send(bytes);
        }
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        if let Err(error) = self.master.resize(size(cols, rows)) {
            tracing::warn!(%error, "resizing the pseudo-terminal");
        }
    }

    /// Whether the shell itself has the terminal, rather than a command it
    /// started: what "at its prompt" means without the shell's marks. None
    /// where the system cannot say (Windows).
    pub fn shell_in_foreground(&self) -> Option<bool> {
        self.shell.in_foreground()
    }

    /// Ends the shell and what it runs: hangs up on it, as closing a
    /// terminal window does.
    pub fn end(&self) {
        if let Err(error) = self.shell.hang_up() {
            tracing::warn!(%error, "hanging up on the shell");
        }
    }

    /// Kills the shell and its process group outright: what [`Pty::end`]
    /// left.
    pub fn kill(&self) {
        if let Err(error) = self.shell.kill_group() {
            tracing::warn!(%error, "killing the shell");
        }
    }
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows: rows.max(1),
        cols: cols.max(1),
        pixel_width: 0,
        pixel_height: 0,
    }
}
