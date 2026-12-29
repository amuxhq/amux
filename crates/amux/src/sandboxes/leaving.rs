//! The sandboxes on this computer as amux is uninstalled with its data.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use node::own_server::Account;
use settings::InstallationConfig;
use vm_core::Stage;

use crate::{connect, server, verbs};

/// Deleting many gigabytes, and on Linux all root installed.
const GONE_WITHIN: Duration = Duration::from_secs(120);

pub struct Leaving {
    /// What the person is told before they say yes.
    pub said: Vec<String>,
    /// Where they are, and who turns them off; none where only an
    /// administrator may.
    here: Option<(PathBuf, client::Client)>,
}

/// The sandboxes of the installation `config` describes, if it has any or
/// could have. Those that sleep are woken to say what they hold, and amux is
/// started for it where it doesn't run.
pub async fn find(
    config: &InstallationConfig,
    config_path: Option<&Path>,
) -> Result<Option<Leaving>> {
    let on_mac = cfg!(target_os = "macos");
    let root = match on_mac {
        true => config.root.join("sandboxes"),
        // Root's service is the account's, and so its ordinary amux's.
        false if config_path.is_none() => vm_core::ROOT.into(),
        false => return Ok(None),
    };
    let state = node::own_server::state(&root).context("looking for sandboxes")?;
    let uid = Account::this()?.uid;
    let Some(state) = state.filter(|state| state.owner == uid && state.stage == Stage::On) else {
        return Ok(None);
    };
    if state.by_administrator {
        let said = vec![format!(
            "Sandboxes stay on this computer, as an administrator set them up. They turn them off \
             with: sudo {}/amux setup sandboxes --off",
            vmd::PROGRAMS
        )];
        return Ok(Some(Leaving { said, here: None }));
    }
    if connect::front_door_now(config).await.is_none() {
        server::start(config, config_path)
            .await
            .context("starting amux to turn its sandboxes off")?;
    }
    let door = connect::front_door_now(config).await;
    let door = door.context("amux started and then did not answer")?;
    let (mut going, mut agents, mut asks) = (Vec::new(), Vec::new(), None);
    for profile in door.list_profiles().await.map_err(crate::refused)? {
        let client = connect::client_of(&profile).await?;
        let me = client.admin().get_device_identity().await;
        let me = me.map_err(crate::refused)?.host_id;
        let would = client.sandboxes().would_lose(&me).await;
        going.extend(would.map_err(crate::refused)?);
        agents.extend(verbs::inventory(&client).await?.1);
        asks = Some(client);
    }
    let asks = asks.context("amux has no profile")?;
    Ok(Some(Leaving {
        said: app_core::sandboxes::once::go_with_amux(on_mac, &going, &agents),
        here: Some((root, asks)),
    }))
}

impl Leaving {
    /// Turns them off, and waits until nothing of them is left.
    pub async fn turn_off(self) -> Result<()> {
        let Some((root, client)) = self.here else {
            return Ok(());
        };
        let me = client.admin().get_device_identity().await;
        let me = me.map_err(crate::refused)?.host_id;
        let off = client.host(&me).turn_off_sandboxes().await;
        off.map_err(crate::refused)
            .context("turning its sandboxes off")?;
        let deadline = Instant::now() + GONE_WITHIN;
        while root.exists() {
            if Instant::now() >= deadline {
                bail!(
                    "its sandboxes are still in {} after {} s",
                    root.display(),
                    GONE_WITHIN.as_secs()
                );
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // The person's other devices hear that they went before amux does.
        super::is_off(&client, &me).await?;
        println!("Turned sandboxes off and deleted them.");
        Ok(())
    }
}
