//! The checks of `sandbox_fakes::checks` on a real provider's account, which
//! costs what the machines cost: `just live sandboxes <provider> <keys file>`.
//! The file has a line `<provider>: <key>`, `fly:` for Sprites, and for a
//! person's own `device:` where its service's socket is on this computer. Everything
//! made is named `amux-test-…` and deleted, whatever comes of it. With a
//! third word, what the provider answers is kept in the file it names
//! (`sandbox_fakes::tape`). With `--usage` it makes no machine, and only asks
//! what the account charged since yesterday.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sandbox_core::provider::Since;
use sandbox_fakes::checks::{Bench, Found, check, check_refused};
use sandbox_fakes::tape::Recorder;
use sandbox_providers::{Boat, E2b, SandboxProvider, Sprites};

/// Opened where it answers, or at `through`, which passes on what it hears.
fn open(provider: &str, key: &str, through: Option<&str>) -> Option<Arc<dyn SandboxProvider>> {
    Some(match (provider, through) {
        ("boat", None) => Arc::new(Boat::new(key)),
        ("boat", Some(at)) => Arc::new(Boat::at(&format!("{at}/api/v1"), key)),
        ("e2b", None) => Arc::new(E2b::new(key)),
        ("e2b", Some(at)) => Arc::new(E2b::at(at, at, key)),
        #[cfg(unix)] // out of scope on Windows: holding sandboxes
        ("device", None) => sandbox_fakes::own_computer::at(key),
        ("sprites", None) => Arc::new(Sprites::new(key)),
        ("sprites", Some(at)) => Arc::new(Sprites::at(&format!("{at}/v1"), key)),
        _ => return None,
    })
}

/// Where `path` is answered.
fn real(path: &str) -> &'static str {
    match path {
        _ if path.starts_with("/api/v1/") => "https://boat.dev",
        _ if path.starts_with("/v1/") => "https://api.sprites.dev",
        _ if path.starts_with("/files") || path.starts_with("/process.") => {
            "https://sandbox.e2b.app"
        }
        _ => "https://api.e2b.app",
    }
}

/// Writes what was recorded to `file`.
fn keep(recorder: Option<&Recorder>, file: Option<&String>) {
    if let (Some(recorder), Some(file)) = (recorder, file) {
        let tape = serde_json::to_string_pretty(&recorder.tape()).expect("JSON");
        std::fs::write(file, tape + "\n").expect("the tape is kept");
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let only_usage = std::env::args().any(|arg| arg == "--usage");
    let args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|arg| !arg.starts_with("--"))
        .collect();
    let (provider, keys, tape) = match args.as_slice() {
        [provider, keys] => (provider, keys, None),
        [provider, keys, tape] => (provider, keys, Some(tape)),
        _ => {
            eprintln!("usage: sandboxes_live <provider> <keys file> [<tape>]");
            return ExitCode::from(2);
        }
    };
    let recorder = match tape {
        Some(_) => Some(Arc::new(Recorder::start(real).await)),
        None => None,
    };
    let through = recorder.as_ref().map(|recorder| &*recorder.at);
    let keys = std::fs::read_to_string(keys).unwrap_or_default();
    let named = match provider.as_str() {
        "sprites" => "fly",
        other => other,
    };
    let key = keys
        .lines()
        .find_map(|line| line.strip_prefix(named)?.strip_prefix(':'));
    let Some(key) = key else {
        eprintln!("the file has no line {named}:");
        return ExitCode::from(2);
    };
    let (Some(real), Some(refused)) = (
        open(provider, key.trim(), through),
        open(provider, "not-a-key", through),
    ) else {
        eprintln!("no adapter for {provider}");
        return ExitCode::from(2);
    };
    let watched = |adapter| match &recorder {
        Some(recorder) => recorder.around(adapter),
        None => adapter,
    };
    let (real, refused) = (watched(real), watched(refused));
    if only_usage {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |now| now.as_millis() as u64);
        let day_ago = now - 24 * 60 * 60_000;
        let since = Since {
            today: now - 6 * 60 * 60_000,
            week: day_ago,
            month: day_ago,
        };
        let refused = refused.usage(since).await;
        println!("another key: {refused:?}");
        println!("{:?}\n{:?}", real.sizes().await, real.usage(since).await);
        keep(recorder.as_deref(), tape);
        return ExitCode::SUCCESS;
    }
    // A computer takes no key: who may ask is who is paired with it.
    let refused = match provider.as_str() {
        "device" => Found::default(),
        _ => check_refused(refused.as_ref()).await,
    };
    println!("{refused}\n");
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let bench = Bench {
        mark: format!("test-{}", now.map_or(0, |now| now.as_secs())),
        patience: Duration::from_secs(5 * 60),
        look: Duration::from_secs(2),
        real: true,
    };
    let found = check(real.as_ref(), &bench).await;
    println!("{found}");
    keep(recorder.as_deref(), tape);
    match refused.wrong() + found.wrong() {
        0 => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}
