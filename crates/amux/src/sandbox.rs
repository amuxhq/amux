//! `amux internal sandbox apply`: tells this machine how it should be, as a
//! sandbox. A device runs it through the machine's provider, at the first
//! start and after every wake, with a `SandboxConfig` on its input.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use sandbox_guest::{clean, programs, told};
use settings::InstallationConfig;
use tokio::io::AsyncReadExt as _;
use wire::sandbox_config::Work;

use crate::{connect, server};

/// The most a config may be. Anything larger goes over the link.
const MOST: u64 = 4 << 20;
/// How far behind the clock may be and be left alone: it stands still while a
/// machine sleeps.
const BEHIND: i64 = 2_000;
/// How far ahead: a config may have been on its way for so long.
const AHEAD: i64 = 5 * 60_000;

pub async fn apply(config: &InstallationConfig, named: Option<&Path>) -> Result<()> {
    let mut input = Vec::new();
    let mut stdin = tokio::io::stdin().take(MOST + 1);
    stdin.read_to_end(&mut input).await?;
    if input.len() as u64 > MOST {
        bail!("the config is over {MOST} bytes");
    }
    let given = told::read(&input).context("reading the config on standard input")?;
    if told::needs_newer(&given) {
        eprintln!("the amux in the sandbox is older than the device's");
        std::process::exit(node::sandboxed::TOO_OLD);
    }
    let id = node::HostId::from_slice(&given.sandbox_id).context("the config names no sandbox")?;

    if !node::sandboxed::is_here(&config.root, &given)? {
        bail!("the machine is up without this sandbox's disk");
    }

    set_clock(given.sent_at_ms);
    node::sandboxed::make(&config.root, id, &given)
        .with_context(|| format!("making the sandbox in {}", config.root.display()))?;
    // Before its daemon starts: until that links, every device shows the chat
    // as starting.
    let missing = programs::install_wanted(&given);
    if let (Some(why), Some(Work::MakeCopy(_))) = (missing.first(), &given.work) {
        // Others would start from its disk: the machine is no good, whatever
        // the script comes to there.
        bail!("{why}");
    }
    // Any other is tried again with the chat there, which then says why.
    for why in missing {
        eprintln!("{why}");
    }
    server::start(config, named).await?;
    let door = connect::front_door_now(config)
        .await
        .context("amux started and then did not answer")?;
    door.apply_sandbox(given).await?;
    Ok(())
}

/// `amux internal sandbox whose`: says what sandbox this machine is, for a
/// device that never heard of it.
pub fn whose(config: &InstallationConfig) -> Result<()> {
    let said = node::sandboxed::whose(&config.root)?;
    println!("{}", said.context("no sandbox was made here")?);
    Ok(())
}

/// `amux internal sandbox clean`: has this machine be nobody's sandbox any
/// more, and leaves nothing of its person's on the disk.
pub async fn clean(config: &InstallationConfig) -> Result<()> {
    clean::begin(&config.root)?;
    server::stop(config).await?;
    let root = config.root.clone();
    tokio::task::spawn_blocking(move || clean::clean(&root)).await??;
    Ok(())
}

/// Sets this machine's clock to the sender's, where it is well off.
fn set_clock(sent_at_ms: i64) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_millis() as i64;
    if (-AHEAD..BEHIND).contains(&(sent_at_ms - now)) {
        return;
    }
    let to = format!("@{}.{:03}", sent_at_ms / 1000, sent_at_ms % 1000);
    let set = std::process::Command::new("date")
        .args(["--utc", "--set", &to])
        .output();
    if !set.is_ok_and(|set| set.status.success()) {
        eprintln!("the clock is off and could not be set");
    }
}
