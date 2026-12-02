//! Play a recording through a fake binary and compare every byte.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::PLAYBACK_ENV;
use crate::playback::{self, Channel, Process};

/// How long one recorded process may take to play back. Recordings replay
/// without their recorded pauses, so this only bounds a hang.
const PROCESS_DEADLINE: Duration = Duration::from_secs(60);

/// Where a fake parted from its recording.
#[derive(Debug, thiserror::Error)]
#[error("{recording} ({transport}): {detail}")]
pub struct Drift {
    pub recording: PathBuf,
    pub transport: String,
    pub detail: String,
}

/// Play every process of `recording` through the fake `binary` over stdio
/// and require the provider's bytes on every line the host reads.
pub async fn conformance(binary: &Path, recording: &Path) -> Result<(), Drift> {
    let processes = playback::load(recording).map_err(|error| Drift {
        recording: recording.to_owned(),
        transport: String::new(),
        detail: error.to_string(),
    })?;
    if processes.is_empty() {
        return Err(Drift {
            recording: recording.to_owned(),
            transport: String::new(),
            detail: "the recording has no provider process".into(),
        });
    }
    for process in &processes {
        let drift = |detail: String| Drift {
            recording: recording.to_owned(),
            transport: process.transport.clone(),
            detail,
        };
        tokio::time::timeout(PROCESS_DEADLINE, stdio(binary, recording, process))
            .await
            .map_err(|_| drift(format!("no end within {PROCESS_DEADLINE:?}")))?
            .map_err(drift)?;
    }
    Ok(())
}

async fn stdio(binary: &Path, recording: &Path, process: &Process) -> Result<(), String> {
    // The fake writes its transcript under Claude's configuration directory,
    // as Claude does; a scratch one keeps every replay out of the person's
    // own `~/.claude`.
    let config = tempfile::Builder::new()
        .prefix("fake-claude-config-")
        .tempdir()
        .map_err(|error| format!("scratch directory: {error}"))?;
    // Codex recordings taken on a Unix socket name it; hosts serve Codex
    // on stdio, so the fake listens there instead.
    let mut argv = process.argv.clone();
    if let Some(at) = argv.iter().position(|arg| arg == "--listen")
        && at + 1 < argv.len()
    {
        argv[at + 1] = "stdio://".into();
    }
    let mut child = tokio::process::Command::new(binary)
        .args(&argv)
        .env(
            PLAYBACK_ENV,
            playback::selector(recording, &process.transport),
        )
        .env("CLAUDE_CONFIG_DIR", config.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("spawning {}: {error}", binary.display()))?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    let mut stdout = BufReader::new(child.stdout.take().expect("piped stdout")).lines();
    for (index, event) in process.events.iter().enumerate() {
        match event.channel {
            Channel::Input => {
                let mut line = event.bytes.clone();
                line.push(b'\n');
                stdin
                    .write_all(&line)
                    .await
                    .map_err(|error| format!("event {index}: writing: {error}"))?;
            }
            Channel::Output => {
                let line = stdout
                    .next_line()
                    .await
                    .map_err(|error| format!("event {index}: reading: {error}"))?;
                let Some(line) = line else {
                    let stderr = stderr_of(child).await;
                    return Err(format!("event {index}: the fake closed stdout: {stderr}"));
                };
                if line.as_bytes() != event.bytes {
                    return Err(format!(
                        "event {index}: fake wrote\n  {line}\nrecording has\n  {}",
                        String::from_utf8_lossy(&event.bytes)
                    ));
                }
            }
            Channel::Exit => {
                return Err(format!("event {index}: corpora end with EOF, not an exit"));
            }
        }
    }
    drop(stdin);
    if let Some(extra) = stdout
        .next_line()
        .await
        .map_err(|error| format!("reading past the end: {error}"))?
    {
        return Err(format!("the fake wrote past the recording: {extra}"));
    }
    let status = child
        .wait()
        .await
        .map_err(|error| format!("waiting: {error}"))?;
    if !status.success() {
        return Err(format!("the fake exited {status}"));
    }
    Ok(())
}

async fn stderr_of(mut child: tokio::process::Child) -> String {
    let _ = child.wait().await;
    let mut text = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        use tokio::io::AsyncReadExt;
        let _ = stderr.read_to_string(&mut text).await;
    }
    text
}
