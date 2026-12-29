//! The same on a Mac. No root is needed there, and the amux that runs holds
//! the sandboxes itself, so it is asked, as the apps ask it.

use std::io::{IsTerminal as _, Write as _};
use std::path::Path;

use anyhow::{Result, bail};
use client::EventStream;
use futures_util::StreamExt as _;
use vm_core::Amounts;
use wire::inventory_event::Of;
use wire::sandboxes_on_host::Standing;
use wire::{InventoryEvent, SandboxesOnHost};

use super::{Options, choose, confirm};
use crate::connect;

pub async fn run(options: Options, config: Option<&Path>) -> Result<()> {
    if options.account.is_some() {
        bail!("a Mac’s sandboxes are always for whoever runs amux there");
    }
    let config = connect::load_config(config)?;
    let client = connect::client(&config, None).await?;
    let me = client.admin().get_device_identity().await;
    let me = me.map_err(crate::refused)?.host_id;
    let host = client.host(&me);
    let mut news = client.inventory().subscribe().await?;
    let stands = next(&mut news, &me).await?;
    let (had, suggested) = match &stands.standing {
        Some(Standing::Held(held)) => {
            let had = Amounts {
                memory_gb: held.memory_gb,
                disk_gb: held.disk_gb,
            };
            (Some(had), had)
        }
        Some(Standing::Offered(offered)) => {
            let suggested = Amounts {
                memory_gb: offered.memory_gb,
                disk_gb: offered.disk_gb,
            };
            (None, suggested)
        }
        Some(Standing::Cannot(why)) => bail!("this Mac can’t hold sandboxes. {why}."),
        _ => bail!("this Mac’s sandboxes are another account’s"),
    };
    if options.off {
        if had.is_none() {
            bail!("sandboxes aren’t on here");
        }
        confirm(
            names(&config.root.join("sandboxes/store/machines")),
            options.yes,
        )?;
        host.turn_off_sandboxes().await.map_err(crate::refused)?;
        println!("✓ Sandboxes are off, and everything they had on this Mac is gone.");
        return Ok(());
    }
    let ask = !options.yes && std::io::stdin().is_terminal();
    let amount = |given: Option<u32>, what: String, suggested| match given {
        Some(gb) => Ok(gb),
        None if ask => choose(&what, suggested),
        None => Ok(suggested),
    };
    let most = stands.most_memory_gb;
    let amounts = Amounts {
        memory_gb: amount(
            options.memory,
            format!("Memory for all sandboxes together, in GB ({most} in this Mac)"),
            suggested.memory_gb,
        )?,
        disk_gb: amount(
            options.disk,
            format!("Disk for them, in GB ({} free)", stands.free_disk_gb),
            suggested.disk_gb,
        )?,
    };
    match had {
        Some(had) if had == amounts => {}
        Some(_) => (host
            .change_sandboxes(amounts.memory_gb, amounts.disk_gb)
            .await)
            .map_err(crate::refused)?,
        None => (host
            .set_up_sandboxes(amounts.memory_gb, amounts.disk_gb)
            .await)
            .map_err(crate::refused)?,
    }
    get_ready(&mut news, &me).await?;
    println!("✓ This Mac can run sandboxes. Start one: amux new --sandbox \"What to do\"");
    Ok(())
}

/// The names of the sandboxes in the folder `machines`.
fn names(machines: &Path) -> Result<Vec<String>> {
    let entries = match std::fs::read_dir(machines) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    entries
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect()
}

/// How this Mac stands with sandboxes, the next time its entry says so.
async fn next(news: &mut EventStream<InventoryEvent>, me: &[u8]) -> Result<SandboxesOnHost> {
    while let Some(event) = news.next().await {
        if let Some(Of::Host(host)) = event?.of
            && host.host_id() == me
            && let Some(stands) = host.sandboxes
        {
            return Ok(stands);
        }
    }
    bail!("the amux daemon went away")
}

/// Says how far it is until a sandbox can start.
async fn get_ready(news: &mut EventStream<InventoryEvent>, me: &[u8]) -> Result<()> {
    let is_seen = std::io::stdout().is_terminal();
    let mut said = String::new();
    loop {
        let words = match next(news, me).await?.standing {
            Some(Standing::Held(held)) if !held.problem.is_empty() => format!("{}.", held.problem),
            Some(Standing::Held(held)) if held.getting_ready => match held.downloaded_percent {
                Some(percent) => format!("Getting this Mac ready… {percent}%"),
                None => "Getting this Mac ready…".to_owned(),
            },
            Some(Standing::Held(_)) => break,
            Some(Standing::Offered(offered)) if !offered.failed.is_empty() => {
                bail!("{}", offered.failed)
            }
            _ => continue,
        };
        if words != said {
            match is_seen {
                true => print!("\r\x1b[2K{words}"),
                false => println!("{words}"),
            }
            std::io::stdout().flush()?;
            said = words;
        }
    }
    if is_seen && !said.is_empty() {
        print!("\r\x1b[2K");
    }
    Ok(())
}
