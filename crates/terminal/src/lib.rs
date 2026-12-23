//! `amux internal terminal <dir>`: one shell on a pseudo-terminal, its
//! screen emulated here (libghostty-vt), served to views and the daemon on
//! one local socket. What the terminal does with each is
//! [`terminal_core`]'s to decide; this is the process around it.
//!
//! The directory holds the terminal's `spec` (written by the daemon before
//! starting it), its `lock` (held for the process's life, which is how the
//! daemon tells a live terminal from a dead one), its `sock`, its log, and
//! the shell integration scripts it hands the shell. Everything else, the
//! screen and its history included, lives in this process's memory: a
//! terminal is gone when its process is.
//!
//! Each connection to the socket says first what it is
//! ([`wire::TerminalConnect`]): the daemon's control
//! connection, or a view (an attach the daemon pipes through unread).

#[macro_use(eprintln)]
extern crate os;

use std::io;
use std::path::PathBuf;

pub mod host;
pub mod pty;
pub mod shell;

pub use host::{Options, run};
use portable_pty::PtyPair;
pub use terminal_core::{Timing, grid};

/// Runs the terminal in `dir` until its shell exits. Its wire id comes from
/// `spec.id` (falling back to the directory name when absent).
pub async fn serve(dir: PathBuf, pty: PtyPair, options: Options) -> io::Result<pty::ExitCode> {
    let dir = std::path::absolute(&dir)?;
    let Some(_lock) = agent_dir::lock(&dir)? else {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            format!("{} is already running", dir.display()),
        ));
    };
    let spec = agent_dir::terminal::read_spec(&dir)?;
    let id = if spec.id.is_empty() {
        dir.file_name()
            .map(|n| n.as_encoded_bytes().to_vec())
            .unwrap_or_default()
    } else {
        spec.id.clone()
    };
    let listener =
        agent_dir::local_socket::LocalListener::bind(&dir.join(agent_dir::terminal::SOCK))?;
    tracing::info!(dir = %dir.display(), root = %spec.root, "the terminal starts");
    run(&dir, id, spec, listener, pty, options).await
}

/// `amux internal terminal <dir>`: contains itself (so on Windows the shell
/// and all it runs die with this process; on Unix the shell leads the
/// pseudo-terminal's session, which hangs up when this process's end of it
/// closes), points its standard error at its log, and serves. Answers the
/// process exit code.
pub fn main(dir: PathBuf) -> i32 {
    // Before the job, which would end Windows' console host with this process.
    // Left alone, that ends what is on the console, and so the PowerShell of
    // Microsoft's store with all it runs: that one is never in our job.
    let pty = match pty::open() {
        Ok(pty) => pty,
        Err(error) => {
            eprintln!("amux terminal: {error}");
            return 1;
        }
    };
    let _family = match os::process::Family::contain_self() {
        Ok(family) => Some(family),
        Err(error) => {
            eprintln!("amux terminal: what this terminal starts is not contained: {error}");
            None
        }
    };
    let claimed =
        os::fs::create_private(&dir.join(agent_dir::terminal::LOG), os::fs::Create::Append)
            .and_then(|log| os::process::redirect_stderr(&log));
    if let Err(error) = claimed {
        eprintln!("amux terminal: writing to its log: {error}");
    }
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .with_ansi(false)
        .with_writer(std::io::stderr)
        // A failed write would be reported on standard error, which just
        // refused it, and std panics there.
        .log_internal_errors(false)
        .init();
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("amux terminal: {error}");
            return 1;
        }
    };
    let code = match runtime.block_on(serve(dir, pty, Options::default())) {
        Ok(_) => 0,
        Err(error) => {
            eprintln!("amux terminal: {error}");
            1
        }
    };
    // The PTY's reader can stay blocked on a straggler holding the slave.
    runtime.shutdown_background();
    code
}
