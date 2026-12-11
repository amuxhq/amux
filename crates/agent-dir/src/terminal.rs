//! A terminal's directory, `terminals/<id>/`: the contract between a
//! terminal process (`amux internal terminal <dir>`) and its daemon.
//!
//! The daemon writes `spec` and starts the process, which holds `lock` for
//! its life (the same lock as an agent's, naming its pid), listens on
//! `sock` and writes its standard error to `terminal.log`. Everything else a
//! terminal has (its screen, scrollback, commands and views) lives in the
//! process's memory. The daemon removes the directory once the process
//! ends, and its startup sweep removes one whose process is gone.
//!
//! Every connection to `sock` starts with a `TerminalConnect`: the daemon's
//! control connection, or a view the daemon pipes from a client's
//! `AttachTerminal` call unread. Frames are varint-delimited protobuf
//! messages, as on an agent's `ctl.sock` ([`crate::ctl`]).

use std::io;
use std::path::Path;

use prost::Message;
use wire::experimental::TerminalSpec;

/// The spec the daemon writes before starting the process.
pub const SPEC: &str = "spec";
/// The terminal process listens; the daemon is its only client.
pub const SOCK: &str = "sock";
/// What the terminal process writes to standard error.
pub const LOG: &str = "terminal.log";
/// Where the process writes the shell integration it starts the shell with.
pub const SHELL: &str = "shell";

pub fn write_spec(dir: &Path, spec: &TerminalSpec) -> io::Result<()> {
    os::fs::replace_atomically(&dir.join(SPEC), &spec.encode_to_vec())
}

pub fn read_spec(dir: &Path) -> io::Result<TerminalSpec> {
    let bytes = std::fs::read(dir.join(SPEC))?;
    TerminalSpec::decode(bytes.as_slice())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}
