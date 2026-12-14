//! Finding the daemon: the installation config, the front door, and the
//! selected profile's client socket.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use client::Installation;
use settings::InstallationConfig;

/// How long a client waits for a daemon it did not find.
const WAIT_FOR_DAEMON: Duration = Duration::from_secs(30);
const RETRY: Duration = Duration::from_millis(200);

/// The installation config: the file named by `--config` or `AMUX_CONFIG`,
/// else the default file when it exists, else the defaults.
pub fn load_config(path: Option<&Path>) -> Result<InstallationConfig> {
    let config = read_config(path)?;
    crate::panics::installation(&config.root);
    let path = config
        .path
        .clone()
        .unwrap_or_else(InstallationConfig::default_path);
    for key in &config.ignored {
        eprintln!("amux: {}: ignoring unknown key `{key}`", path.display());
    }
    for name in config.experiments.unknown_names() {
        eprintln!(
            "amux: {}: ignoring unknown experiment `{name}`",
            path.display()
        );
    }
    Ok(config)
}

/// The installation config as a start reads it, saying nothing: the file
/// named, which must be there, or else the default file, whose absence is
/// the defaults.
pub fn read_config(path: Option<&Path>) -> Result<InstallationConfig> {
    let path = match path {
        Some(path) => path.to_owned(),
        None => {
            let default = InstallationConfig::default_path();
            if !default.exists() {
                return Ok(InstallationConfig::default());
            }
            default
        }
    };
    InstallationConfig::from_file(&path).with_context(|| format!("reading {}", path.display()))
}

/// The front door, if a daemon answers on it now. Its calls name the
/// terminal, as [`client_of`]'s do.
pub async fn front_door_now(config: &InstallationConfig) -> Option<Installation> {
    Installation::connect(&config.front_door(), client::Surface::Terminal)
        .await
        .ok()
}

/// The front door. A client that finds no daemon starts nothing: without a
/// supervisor the daemon belongs to whatever service manager runs it, so
/// the client says so and waits for it to come up.
pub async fn front_door(config: &InstallationConfig) -> Result<Installation> {
    let path = config.front_door();
    if let Some(door) = front_door_now(config).await {
        return Ok(door);
    }
    let path = path.display();
    match config.supervisor {
        false => eprintln!(
            "No amux daemon is answering on {path}. This install has no supervisor, so the \
             daemon belongs to the service manager that runs it; waiting for it to start \
             (`amux server start` starts one by hand)."
        ),
        // The install has a supervisor: start it when none runs, and it
        // starts the daemon. Never the daemon itself, which would run
        // beside the supervisor.
        true => {
            if crate::server::running_supervisor(&config.root)?.is_none() {
                crate::server::spawn_supervisor(config, None)?;
                eprintln!("Starting amux supervise; waiting for its daemon on {path}.");
            } else {
                eprintln!(
                    "No amux daemon is answering on {path}; waiting for amux supervise to start it."
                );
            }
        }
    }
    let deadline = Instant::now() + WAIT_FOR_DAEMON;
    loop {
        tokio::time::sleep(RETRY).await;
        if let Some(door) = front_door_now(config).await {
            return Ok(door);
        }
        if Instant::now() >= deadline {
            bail!(
                "no amux daemon answered on {path} within {}s",
                WAIT_FOR_DAEMON.as_secs()
            );
        }
    }
}

/// The profile a reference names — its id or its label — or, with none
/// given, the installation's first profile.
pub async fn select(door: &Installation, wanted: Option<&str>) -> Result<wire::Profile> {
    let listed = door.list_profiles().await.map_err(crate::refused)?;
    let Some(wanted) = wanted else {
        return listed
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("the installation has no profile"));
    };
    let wanted_id = uuid::Uuid::parse_str(wanted).ok();
    listed
        .iter()
        .find(|profile| wanted_id.is_some_and(|id| profile.id == id.as_bytes()))
        .or_else(|| listed.iter().find(|profile| profile.label == wanted))
        .cloned()
        .ok_or_else(|| {
            let known = listed
                .iter()
                .map(|profile| profile.label.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            anyhow!("no profile {wanted}; profiles: {known}")
        })
}

/// A profile's id as a person reads and types it.
pub fn profile_id(profile: &wire::Profile) -> String {
    uuid::Uuid::from_slice(&profile.id).map_or_else(|_| "unknown".to_owned(), |id| id.to_string())
}

/// The selected profile, as the front door describes it.
pub async fn profile(config: &InstallationConfig, profile: Option<&str>) -> Result<wire::Profile> {
    select(&front_door(config).await?, profile).await
}

/// A client of the node of a profile the front door described: its reads,
/// and acts addressed through it to the host that owns what they act on.
/// Its calls name the terminal, which is what a call naming no client
/// counts as, so the command line and the terminal client count as one.
pub async fn client_of(profile: &wire::Profile) -> Result<client::Client> {
    let socket = Path::new(&profile.socket_path);
    client::Client::connect(socket, client::Surface::Terminal)
        .await
        .with_context(|| format!("connecting to {}", socket.display()))
}

/// A client of the selected profile's node.
pub async fn client(config: &InstallationConfig, profile: Option<&str>) -> Result<client::Client> {
    client_of(&self::profile(config, profile).await?).await
}
