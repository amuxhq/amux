//! The supervisor pipe: the one thing a daemon knows about being
//! supervised.
//!
//! The daemon writes `prepared` once it has opened its stores and looked
//! at every agent directory without writing, and waits for `go`. Before
//! `go` nothing it did needs undoing if the supervisor rolls the binary
//! back; after it the daemon is ordinary running. Before it stops a daemon the
//! supervisor writes whether that is for good (`stop`) or another is to start
//! (`restart`), which a signal can't say. End of file on the pipe means the supervisor is gone, and the daemon shuts down so that whoever
//! restarts the supervisor gets a fresh daemon under it. A daemon with no
//! pipe has no supervisor and goes at once.

use std::io;

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

pub const PREPARED: &str = "prepared";
pub const GO: &str = "go";
const STOP: &str = "stop";
const RESTART: &str = "restart";

/// How a supervised daemon comes to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// Somebody stopped amux, or the computer goes down.
    ForGood,
    /// The next one starts at once, as after an update.
    Restart,
    /// Its supervisor is gone.
    SupervisorGone,
}

/// The line that says it to the daemon.
pub(crate) fn stops(for_good: bool) -> &'static str {
    match for_good {
        true => STOP,
        false => RESTART,
    }
}

type Reader = BufReader<Box<dyn AsyncRead + Send + Unpin>>;

pub struct ActivationPipe {
    reader: Reader,
    writer: Box<dyn AsyncWrite + Send + Unpin>,
}

impl ActivationPipe {
    pub fn new(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
    ) -> Self {
        Self {
            reader: BufReader::new(Box::new(reader)),
            writer: Box::new(writer),
        }
    }

    /// Writes `prepared` and waits for `go`.
    pub async fn activate(&mut self) -> Result<(), ActivationError> {
        self.writer
            .write_all(format!("{PREPARED}\n").as_bytes())
            .await
            .map_err(ActivationError::Io)?;
        self.writer.flush().await.map_err(ActivationError::Io)?;
        let mut line = String::new();
        if self
            .reader
            .read_line(&mut line)
            .await
            .map_err(ActivationError::Io)?
            == 0
        {
            return Err(ActivationError::SupervisorGone);
        }
        match line.trim_end() {
            GO => Ok(()),
            other => Err(ActivationError::Unexpected(other.to_owned())),
        }
    }

    /// Resolves when the supervisor says that it stops this daemon, or is
    /// gone: end of file, or a read error.
    pub async fn ends(mut self) -> Ending {
        let mut line = String::new();
        loop {
            line.clear();
            match self.reader.read_line(&mut line).await {
                Ok(0) | Err(_) => return Ending::SupervisorGone,
                Ok(_) => match line.trim_end() {
                    STOP => return Ending::ForGood,
                    RESTART => return Ending::Restart,
                    _ => {}
                },
            }
        }
    }
}

/// The pipe's ends as the supervisor named them in the environment, taken
/// before the runtime starts.
#[derive(Debug)]
pub struct InheritedPipe {
    read: std::fs::File,
    write: std::fs::File,
}

/// Names the pipe's two ends, `<read>,<write>`: descriptors on Unix, handle
/// values on Windows. Only a supervisor sets it.
pub const PIPE_ENV: &str = "AMUX_SUPERVISOR_PIPE";

impl InheritedPipe {
    /// Takes the pipe a supervisor handed this process, if one did, and
    /// removes it from the environment so nothing the daemon starts sees it
    /// or inherits its ends.
    ///
    /// # Safety
    ///
    /// Call before any other thread exists: it changes the environment.
    pub unsafe fn take() -> io::Result<Option<Self>> {
        let Some(value) = std::env::var_os(PIPE_ENV) else {
            return Ok(None);
        };
        // SAFETY: the caller promises no other thread reads the
        // environment yet.
        unsafe { std::env::remove_var(PIPE_ENV) };
        let value = value.to_string_lossy();
        let bad = || io::Error::other(format!("{PIPE_ENV}={value} is not <read>,<write>"));
        let (read, write) = value.split_once(',').ok_or_else(bad)?;
        let read: u64 = read.parse().map_err(|_| bad())?;
        let write: u64 = write.parse().map_err(|_| bad())?;
        Ok(Some(Self {
            read: own(read)?,
            write: own(write)?,
        }))
    }

    /// The pipe, on the current runtime.
    pub fn into_pipe(self) -> io::Result<ActivationPipe> {
        let (read, write) = os::process::async_pipe(self.read, self.write)?;
        Ok(ActivationPipe::new(read, write))
    }
}

/// Owns an end the supervisor handed over, no longer inheritable, so the
/// daemon's own children never hold it.
fn own(raw: u64) -> io::Result<std::fs::File> {
    // SAFETY: the supervisor handed the end to this process alone, named in
    // the environment, which `take` reads once before any other thread
    // exists.
    unsafe { os::process::file_from_inherited(raw) }
}

#[derive(Debug, thiserror::Error)]
pub enum ActivationError {
    #[error("the supervisor went away before activation")]
    SupervisorGone,
    #[error("the supervisor answered {0:?}, not go")]
    Unexpected(String),
    #[error("the supervisor pipe: {0}")]
    Io(io::Error),
}
