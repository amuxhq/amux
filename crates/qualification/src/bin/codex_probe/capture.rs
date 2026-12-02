//! The capture proxy standing in front of Codex, for a host that runs
//! Codex itself (amux's live lane puts this binary first on the PATH as
//! `codex`, with `CODEX_CAPTURE_PROXY` set).
//!
//! `codex app-server` runs as asked, over stdio as a host runs it, and the
//! proxy carries its lines, recording each as the corpus records it:
//! `stdin` for what the host sent, `stdout` for what the server sent. Every
//! other invocation runs Codex unrecorded, its exit the proxy's. Every line
//! carries the proxy's `process` id, so one capture directory can hold many
//! runs.

use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

pub(super) const PROXY_ENV: &str = "CODEX_CAPTURE_PROXY";
#[derive(Clone)]
struct Recorder {
    dir: PathBuf,
    process: String,
    started: Instant,
}

impl Recorder {
    /// One recorded line, written in a single append so proxies sharing the
    /// file never interleave.
    fn record(&self, direction: &str, line: &str) {
        let row = serde_json::json!({
            "us": self.started.elapsed().as_micros() as u64,
            "dir": direction,
            "line": line,
            "transport_id": "amux",
            "process": self.process,
        });
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("io.jsonl"))
        {
            let _ = file.write_all(format!("{row}\n").as_bytes());
        }
    }
}

pub(super) async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let real = std::env::var_os("CODEX_REAL_PATH").unwrap_or_else(|| "codex".into());
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.iter().any(|arg| arg == "app-server") {
        let status = std::process::Command::new(real).args(&args).status()?;
        std::process::exit(status.code().unwrap_or(1));
    }
    let dir =
        PathBuf::from(std::env::var_os("CODEX_CAPTURE_DIR").ok_or("CODEX_CAPTURE_DIR is not set")?);
    std::fs::create_dir_all(&dir)?;
    let process = format!(
        "{}-{}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    );
    let spawn = serde_json::json!({
        "us": 0,
        "transport_id": process,
        "process": process,
        "argv": args,
        "cwd": std::env::current_dir()?,
    });
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("spawn.jsonl"))?
        .write_all(format!("{spawn}\n").as_bytes())?;
    let recorder = Recorder {
        dir: dir.clone(),
        process: process.clone(),
        started: Instant::now(),
    };
    let status = stdio(real, args, recorder).await?;
    std::process::exit(status.code().unwrap_or(1));
}

async fn stdio(
    real: std::ffi::OsString,
    args: Vec<String>,
    recorder: Recorder,
) -> Result<std::process::ExitStatus, Box<dyn std::error::Error>> {
    let mut child = tokio::process::Command::new(real)
        .args(&args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()?;
    let mut to_server = child.stdin.take().ok_or("no stdin")?;
    let from_server = child.stdout.take().ok_or("no stdout")?;
    let input = tokio::spawn({
        let recorder = recorder.clone();
        async move {
            let mut lines = BufReader::new(tokio::io::stdin()).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                recorder.record("stdin", &line);
                if to_server
                    .write_all(format!("{line}\n").as_bytes())
                    .await
                    .is_err()
                {
                    break;
                }
            }
        }
    });
    let output = tokio::spawn(async move {
        let mut lines = BufReader::new(from_server).lines();
        let mut stdout = tokio::io::stdout();
        while let Ok(Some(line)) = lines.next_line().await {
            recorder.record("stdout", &line);
            if stdout
                .write_all(format!("{line}\n").as_bytes())
                .await
                .is_err()
            {
                break;
            }
            let _ = stdout.flush().await;
        }
    });
    let status = child.wait().await?;
    // The host may hold its end open until the server is gone.
    input.abort();
    let _ = output.await;
    Ok(status)
}
