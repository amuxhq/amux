//! Recordings played back verbatim, for conformance.
//!
//! A live recording is the provider's side of a real
//! session: every line it wrote on stdout, and every one the host wrote to
//! its stdin, in the order they happened. Played
//! back, a fake binary becomes that provider for one of its processes: it
//! writes each recorded output where the real one did and checks each host
//! input against the recording byte for byte, so the recording is a script
//! the fake can play and the fake's transports are the provider's.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// One channel a provider process speaks on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    /// What the host wrote to stdin.
    Input,
    /// What the provider wrote to stdout.
    Output,
    /// The provider process ended here with the exit code in the bytes,
    /// as when a provider dies mid-turn. Host-side fixtures write it as
    /// `{"dir":"exit","line":"<code>"}`; recorded corpora end with the
    /// host closing the provider's input instead.
    Exit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub channel: Channel,
    pub bytes: Vec<u8>,
}

/// One provider process of a recording.
#[derive(Clone, Debug)]
pub struct Process {
    pub transport: String,
    pub argv: Vec<String>,
    pub events: Vec<Event>,
}

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("reading {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path} line {line}: {reason}")]
    Malformed {
        path: PathBuf,
        line: usize,
        reason: String,
    },
    #[error("{0} has no transport {1:?}")]
    NoTransport(PathBuf, String),
}

/// The processes of a recording, in the order they ran.
pub fn load(dir: &Path) -> Result<Vec<Process>, LoadError> {
    let io = dir.join("io.jsonl");
    let text = std::fs::read_to_string(&io).map_err(|source| LoadError::Read {
        path: io.clone(),
        source,
    })?;
    let spawn = dir.join("spawn.jsonl");
    let spawns = std::fs::read_to_string(&spawn).unwrap_or_default();
    let mut processes: Vec<Process> = Vec::new();
    for (index, line) in spawns
        .lines()
        .filter(|line| !line.trim().is_empty())
        .enumerate()
    {
        let malformed = |reason: String| LoadError::Malformed {
            path: spawn.clone(),
            line: index + 1,
            reason,
        };
        let value: Value =
            serde_json::from_str(line).map_err(|error| malformed(error.to_string()))?;
        let argv = value
            .get("argv")
            .or_else(|| value.get("args"))
            .and_then(Value::as_array)
            .map(|args| {
                args.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        processes.push(Process {
            transport: transport_of(&value),
            argv,
            events: Vec::new(),
        });
    }
    for (index, line) in text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .enumerate()
    {
        let malformed = |reason: String| LoadError::Malformed {
            path: io.clone(),
            line: index + 1,
            reason,
        };
        let value: Value =
            serde_json::from_str(line).map_err(|error| malformed(error.to_string()))?;
        let dir = value.get("dir").and_then(Value::as_str).unwrap_or_default();
        let recorded = value
            .get("line")
            .and_then(Value::as_str)
            .ok_or_else(|| malformed("no line".into()))?;
        let transport = transport_of(&value);
        let channel = match dir {
            "exit" => Channel::Exit,
            "stdin" => Channel::Input,
            _ => Channel::Output,
        };
        let bytes = match recorded.strip_prefix("hex:") {
            Some(hex) => decode_hex(hex).ok_or_else(|| malformed("bad hex".into()))?,
            None => recorded.as_bytes().to_vec(),
        };
        if channel == Channel::Exit && recorded.trim().parse::<i32>().is_err() {
            return Err(malformed("an exit code that is not a number".into()));
        }
        let event = Event { channel, bytes };
        match processes.iter_mut().find(|p| p.transport == transport) {
            Some(found) => found.events.push(event),
            None => processes.push(Process {
                transport,
                argv: Vec::new(),
                events: vec![event],
            }),
        }
    }
    processes.retain(|process| !process.events.is_empty());
    Ok(processes)
}

/// The exit code an exit event carries.
pub fn exit_code(event: &Event) -> i32 {
    String::from_utf8_lossy(&event.bytes)
        .trim()
        .parse()
        .unwrap_or(1)
}

/// The recorded process with this transport id.
pub fn process(dir: &Path, transport: &str) -> Result<Process, LoadError> {
    load(dir)?
        .into_iter()
        .find(|process| process.transport == transport)
        .ok_or_else(|| LoadError::NoTransport(dir.to_owned(), transport.to_owned()))
}

/// The playback selector a fake reads: `<recording dir>#<transport id>`.
pub fn selector(dir: &Path, transport: &str) -> String {
    format!("{}#{transport}", dir.display())
}

pub fn parse_selector(selector: &str) -> (PathBuf, String) {
    match selector.rsplit_once('#') {
        Some((dir, transport)) => (PathBuf::from(dir), transport.to_owned()),
        None => (PathBuf::from(selector), String::new()),
    }
}

/// The process a spawn or I/O line belongs to: its transport, and the
/// process it names where the recorder numbers them. A recording of an
/// ACP agent that was stopped and started again holds both processes on
/// the one transport, `process` telling them apart (`agy-resume`).
fn transport_of(value: &Value) -> String {
    let transport = value
        .get("transport_id")
        .and_then(Value::as_str)
        .unwrap_or("stdio");
    match value.get("process").and_then(Value::as_str) {
        Some(process) => format!("{transport}/{process}"),
        None => transport.to_owned(),
    }
}

fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(hex.get(index..index + 2)?, 16).ok())
        .collect()
}

/// Where a Claude session's transcript lives, as Claude lays it out: the
/// configuration directory's `projects/<cwd with every non-alphanumeric
/// character replaced by '-'>/<session id>.jsonl`.
pub fn transcript_path(config_dir: &Path, cwd: &Path, session: &str) -> PathBuf {
    let slug: String = cwd
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    config_dir
        .join("projects")
        .join(slug)
        .join(format!("{session}.jsonl"))
}

/// Claude's configuration directory: `CLAUDE_CONFIG_DIR`, else `~/.claude`.
pub fn claude_config_dir() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".claude")
        })
}
