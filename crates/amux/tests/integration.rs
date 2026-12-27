//! Every integration suite of the `amux` crate, one module each, in one
//! test binary: one link per crate instead of one per suite.

mod support;

mod agent_process;
mod attach;
mod browser;
mod cli_words;
mod in_sandboxes;
mod new_worktree;
mod overlap;
mod pairing;
mod process;
mod relay;
mod secrets;
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
mod ssh_add;
mod supervise_cli;
mod system_journeys;
#[cfg(windows)] // Windows only by nature: Windows' installer
mod windows_install;
