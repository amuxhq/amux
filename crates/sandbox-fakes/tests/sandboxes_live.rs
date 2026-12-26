//! The checks of `sandbox_fakes::checks` on a real provider's account, which
//! costs what the machines cost: `just live sandboxes <provider> <keys file>`.
//! The file has a line `<provider>: <key>`. Everything made is named
//! `amux-test-…` and deleted, whatever comes of it.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sandbox_fakes::checks::{Bench, check, check_refused};
use sandbox_providers::{Boat, SandboxProvider};

fn open(provider: &str, key: &str) -> Option<Arc<dyn SandboxProvider>> {
    match provider {
        "boat" => Some(Arc::new(Boat::new(key))),
        _ => None,
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|arg| !arg.starts_with("--"))
        .collect();
    let [provider, keys] = args.as_slice() else {
        eprintln!("usage: sandboxes_live <provider> <keys file>");
        return ExitCode::from(2);
    };
    let keys = std::fs::read_to_string(keys).unwrap_or_default();
    let key = keys
        .lines()
        .find_map(|line| line.strip_prefix(provider.as_str())?.strip_prefix(':'));
    let Some(key) = key else {
        eprintln!("the file has no key for {provider}");
        return ExitCode::from(2);
    };
    let (Some(real), Some(refused)) = (open(provider, key.trim()), open(provider, "not-a-key"))
    else {
        eprintln!("no adapter for {provider}");
        return ExitCode::from(2);
    };
    let refused = check_refused(refused.as_ref()).await;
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
    match refused.wrong() + found.wrong() {
        0 => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}
