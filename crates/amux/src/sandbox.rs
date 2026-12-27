//! `amux internal sandbox apply`: tells this machine how it should be, as a
//! sandbox. A device runs it through the machine's provider, at the first
//! start and after every wake, with a `SandboxConfig` on its input.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use settings::InstallationConfig;
use settings::edit::edit;
use tokio::io::AsyncReadExt as _;
use wire::sandbox_config::Work;

use crate::{connect, server};

/// The most a config may be. Anything larger goes over the link.
const MOST: u64 = 4 << 20;
/// How far the clock may be off and be left alone: it stands still while a
/// machine sleeps.
const CLOCK_OFF: i64 = 2_000;

pub async fn apply(config: &InstallationConfig, named: Option<&Path>) -> Result<()> {
    let mut input = Vec::new();
    let mut stdin = tokio::io::stdin().take(MOST + 1);
    stdin.read_to_end(&mut input).await?;
    if input.len() as u64 > MOST {
        bail!("the config is over {MOST} bytes");
    }
    let given = node::sandboxed::read(&input).context("reading the config on standard input")?;
    let id = node::HostId::from_slice(&given.sandbox_id).context("the config names no sandbox")?;

    if !node::sandboxed::is_here(&config.root, &given)? {
        bail!("the machine is up without this sandbox's disk");
    }

    set_clock(given.sent_at_ms);
    let config = &locks_in_memory(config)?;
    let held = node::sandboxed::kept(&config.root)?;
    if held.is_some_and(|held| held.sandbox_id != given.sandbox_id) {
        // The disk is a copy of another sandbox's. Nothing of who that was
        // may answer for this one.
        server::stop(config).await?;
        node::sandboxed::forget(&config.root)
            .with_context(|| format!("clearing {}", config.root.display()))?;
    }
    node::sandboxed::make(&config.root, id, &given)
        .with_context(|| format!("making the sandbox in {}", config.root.display()))?;
    let missing = node::sandboxed::install_programs(&given);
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

/// `config` with its locks where no provider swaps the disk under a running
/// amux, as the machine's own file says from now on: whatever here asks
/// whether amux runs then hears the same.
fn locks_in_memory(config: &InstallationConfig) -> Result<InstallationConfig> {
    let locks = node::sandboxed::locks();
    if config.locks.as_ref() == Some(&locks) {
        return Ok(config.clone());
    }
    let path = config.path.clone();
    let path = path.unwrap_or_else(InstallationConfig::default_path);
    let named = locks.display().to_string().into();
    let (edited, _) = edit(&crate::config::read(&path)?, &[("locks", Some(named))])?;
    crate::config::write(&path, &edited)?;
    Ok(InstallationConfig::from_file(&path)?)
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
    node::sandboxed::clean::begin(&config.root)?;
    server::stop(config).await?;
    let root = config.root.clone();
    let left = tokio::task::spawn_blocking(move || node::sandboxed::clean::clean(&root)).await??;
    if !left.is_empty() {
        eprintln!("{}", left.join("\n"));
        std::process::exit(sandbox_core::setup::UNCLEAN);
    }
    Ok(())
}

/// Sets this machine's clock to the sender's, where it is well off.
fn set_clock(sent_at_ms: i64) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_millis() as i64;
    if sent_at_ms - now < CLOCK_OFF {
        return;
    }
    let to = format!("@{}.{:03}", sent_at_ms / 1000, sent_at_ms % 1000);
    let set = std::process::Command::new("date")
        .args(["--utc", "--set", &to])
        .output();
    if !set.is_ok_and(|set| set.status.success()) {
        eprintln!("the clock is behind and could not be set");
    }
}
