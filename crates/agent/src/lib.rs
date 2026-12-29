//! The agent process: `amux internal agent <dir>` hosts one provider for one agent.
//!
//! It takes `<dir>/lock` for its lifetime, reads the newest `spec.<n>`,
//! listens on `ctl.sock` and `private/agent.sock`, starts the provider child and runs the kind's
//! interpreter, writing every step to `journal/`. The daemon dials
//! `ctl.sock`, gets a Hello and then a Nudge whenever the journal grows,
//! and sends inputs and stops, each input answered with the interpreter's
//! verdict. The agent dials the daemon for one thing, on `tools.sock`: a
//! child its own tool server asked it for on `private/agent.sock`, and the
//! list of the secrets it may ask for.
//!
//! The lifecycle rules (grace, drain, stop modes, the one-shot exit) are the
//! agent core's (the `agent-core` crate); the host module drives it. The
//! clock it runs on is injected, so tests drive every deadline by hand.

#![deny(unsafe_op_in_unsafe_fn)]

#[macro_use(eprintln)]
extern crate os;

mod acp;
pub mod asks;
pub mod catalogue;
pub mod chats;
pub mod claude;
mod dir;
mod dump;
mod family;
pub use family::Family;
pub mod git;
mod host;
mod notebook;
mod program;
mod provider;
mod requests;
pub mod script;
pub mod sign_in;
mod tools;

use std::path::PathBuf;
use std::sync::Arc;

pub use agent_core::{ExitCause, Spawn};
pub use agent_dir::{
    Clock, ManualClock, SystemClock, clock, ctl, local_socket, read_frame, read_message,
    write_frame, write_message,
};
use interpret::acp::Acp;
use interpret::claude::Claude;
use interpret::codex::Codex;

pub use crate::dir::{BLOBS, CTL_SOCK, JOURNAL, LOCK, PRIVATE};
pub use crate::dump::RECORD;
pub use crate::requests::{Websites, client};
pub use crate::tools::{
    NOT_RUNNING, NOT_TAKING_SPAWNS, RETRY_WINDOW, TOOLS_SOCK, ToolsError, serve_tools,
    serve_tools_on,
};

/// The version this agent reports in its Hello and stamps on what it writes.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error("another agent process holds {0}")]
    Locked(PathBuf),
    #[error("{0} holds no spec")]
    NoSpec(PathBuf),
    #[error("agents of kind {0} are unknown")]
    UnknownKind(i32),
    #[error("reading the agent directory: {0}")]
    Dir(std::io::Error),
    #[error("listening: {0}")]
    Socket(std::io::Error),
    #[error("writing the journal: {0}")]
    Journal(std::io::Error),
}

/// The size a journal segment is cut at.
pub const JOURNAL_SEGMENT_BYTES: u64 = 1024 * 1024;

/// Runs the agent in `dir` until it exits, starting what it starts into
/// `family`: this process's, which [`main`] makes first. Its journal is cut
/// into segments of `segment_bytes`, and what it asks of `websites` with a
/// person's key goes there.
pub async fn run(
    dir: PathBuf,
    clock: impl Clock,
    segment_bytes: u64,
    family: Family,
    websites: Websites,
) -> Result<ExitCause, AgentError> {
    let dir = std::path::absolute(&dir).map_err(AgentError::Dir)?;
    let _lock = dir::lock(&dir)
        .map_err(AgentError::Dir)?
        .ok_or_else(|| AgentError::Locked(dir.join(dir::LOCK)))?;
    let (_, spec) = dir::newest_spec(&dir)
        .map_err(AgentError::Dir)?
        .ok_or_else(|| AgentError::NoSpec(dir.clone()))?;
    os::fs::create_private_dir(&dir.join(dir::PRIVATE)).map_err(AgentError::Dir)?;
    let clock: Arc<dyn Clock> = Arc::new(clock);
    let trimming = tokio::spawn(trim_logs(dir.clone()));
    let ended = match wire::Kind::try_from(spec.kind) {
        Ok(wire::Kind::Claude) => {
            host::run::<Claude>(dir, spec, clock, segment_bytes, family, websites).await
        }
        Ok(wire::Kind::Codex) => {
            host::run::<Codex>(dir, spec, clock, segment_bytes, family, websites).await
        }
        Ok(wire::Kind::Acp) => {
            host::run::<Acp>(dir, spec, clock, segment_bytes, family, websites).await
        }
        Ok(wire::Kind::Unspecified) | Err(_) => Err(AgentError::UnknownKind(spec.kind)),
    };
    trimming.abort();
    ended
}

/// How often the agent's logs are held to their cap.
const LOG_TRIM_EVERY: std::time::Duration = std::time::Duration::from_secs(30);

/// Keeps the agent's own log and its provider's under their cap. Others
/// write both (this process's standard error, and the provider's), so they
/// are trimmed now and then, not on each write.
async fn trim_logs(dir: PathBuf) {
    let logs = [
        dir.join(agent_dir::AGENT_LOG),
        dir.join(dir::PRIVATE).join(dir::PROVIDER_LOG),
    ];
    loop {
        for log in &logs {
            if let Err(error) = log_file::trim(log, log_file::AGENT_CAP) {
                eprintln!("amux agent: trimming {}: {error}", log.display());
            }
        }
        tokio::time::sleep(LOG_TRIM_EVERY).await;
    }
}

/// `amux internal agent <dir>`: runs the agent on the wall clock and returns the
/// process exit code. The process contains itself first, so everything it
/// starts is its [`Family`], and points its standard error at its log. The
/// runtime is shut down without waiting for its blocking threads, since a
/// reader of the provider's output can stay blocked for as long as a
/// straggler the provider left behind holds the pipe.
pub fn main(dir: PathBuf, websites: Websites) -> i32 {
    let family = Family::contain_self();
    claim_stderr(&dir);
    // One agent hosts one provider on a single event loop (blocking work
    // runs on `spawn_blocking`), so a current-thread runtime avoids spawning
    // `num_cpus` idle worker threads and stacks per agent process.
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("amux agent: {error}");
            return 1;
        }
    };
    let code = match runtime.block_on(run(
        dir,
        SystemClock,
        JOURNAL_SEGMENT_BYTES,
        family,
        websites,
    )) {
        Ok(_) => 0,
        Err(error) => {
            eprintln!("amux agent: {error}");
            1
        }
    };
    runtime.shutdown_background();
    code
}

/// Points this process's standard error at the agent's log, appending, so
/// what it says, a panic among it, lands there whatever its starter handed
/// it, and nothing it starts inherits the starter's handle.
fn claim_stderr(dir: &std::path::Path) {
    let claimed = os::fs::create_private(&dir.join(agent_dir::AGENT_LOG), os::fs::Create::Append)
        .and_then(|log| os::process::redirect_stderr(&log));
    if let Err(error) = claimed {
        eprintln!("amux agent: writing to its log: {error}");
    }
}
