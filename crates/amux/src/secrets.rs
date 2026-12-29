//! `amux secret`: the keys and passwords a person saved for their agents to
//! ask for. A key is typed or piped in, never an argument, which other
//! programs could read; it is locked here and nothing prints it again.

use std::collections::BTreeMap;
use std::io::{IsTerminal as _, Read as _};
use std::path::Path;

use anyhow::{Result, anyhow, bail};
use app_core::secrets::once::{NOT_SHARED, about, opened_by, waits, websites};
use client::Client;
use client::secrets::{Key, NotDone, Said, VaultName};
use uuid::Uuid;
use wire::{GiveSecret, RunCommand, SavedSecret, SubscribeSecretsResponse, WantedSecret};

use crate::pairing::Typed;

/// `amux secret add`. One of that name there already has its key replaced, and
/// keeps what isn't said otherwise.
pub async fn add(client: &Client, name: &str, description: String, sites: &[String]) -> Result<()> {
    let name = name.trim();
    if name.is_empty() {
        bail!("a secret needs a name");
    }
    let websites = websites(&sites.join(" "))
        .map_err(|wrong| anyhow!("{wrong} isn't a website. One looks like api.example.com"))?;
    let secrets = client.secrets();
    let now = secrets.now().await.map_err(crate::refused)?;
    // All of it before the key is asked for.
    let there = match (now.secrets.iter()).any(|saved| is_called(saved, name)) {
        true => Some(named(&now, name)?),
        false => None,
    };
    let Some(vault) = &now.save_to else {
        if now.not_shared {
            bail!("{NOT_SHARED}");
        }
        bail!(
            "none of your devices can open a secret yet. Save the first one in the amux app on \
             a Mac, an iPhone or an Android phone"
        );
    };
    let vault = VaultName::read(vault)?;
    let was = there.map(about);
    if let Some(was) = &was {
        eprintln!("{} is saved already. This replaces its key.", was.name);
    }
    let key = key(name).await?;
    let mut said = Said {
        name: name.to_owned(),
        description: description.trim().to_owned(),
        websites,
    };
    let done = match was {
        Some(was) => {
            said.name = was.name;
            if said.description.is_empty() {
                said.description = was.description;
            }
            if said.websites.is_empty() {
                said.websites = was.websites;
            }
            format!("✓ Replaced the key of {}", said.name)
        }
        None => format!("✓ Saved {name}"),
    };
    let replaces = there.map(|there| there.id.clone());
    let saved = secrets.save(vault, said, key, replaces).await;
    saved.map_err(not_done)?;
    println!("{done}");
    Ok(())
}

/// The key as it is typed, or all that is piped in.
async fn key(name: &str) -> Result<Key> {
    let typed = if std::io::stdin().is_terminal() {
        let mut typed = Typed::new();
        loop {
            match typed.key("Paste the key:").await? {
                Some(key) if key.is_empty() => {}
                key => break key.unwrap_or_default(),
            }
        }
    } else {
        let mut piped = String::new();
        std::io::stdin().read_to_string(&mut piped)?;
        // What `echo` ends a key with is no part of it. The last line of a
        // file of several is ended as the program that reads it expects.
        if piped.lines().count() == 1 {
            piped.truncate(piped.trim_end().len());
        }
        piped
    };
    if typed.trim().is_empty() {
        bail!("{name} was not saved: there was no key");
    }
    Ok(Key::new(typed))
}

/// `amux secret list`.
pub async fn list(client: &Client) -> Result<()> {
    let now = client.secrets().now().await.map_err(crate::refused)?;
    match (
        now.not_shared,
        now.secrets.is_empty() && now.listed.is_empty(),
    ) {
        (true, _) => println!("{NOT_SHARED}"),
        (false, true) => println!("No secrets yet."),
        (false, false) => print!("{}", table(&now)),
    }
    Ok(())
}

fn for_what(websites: &[String]) -> String {
    match websites.is_empty() {
        true => "for commands".to_owned(),
        false => websites.join(", "),
    }
}

fn table(now: &SubscribeSecretsResponse) -> String {
    let names: Vec<String> = now.secrets.iter().map(|saved| about(saved).name).collect();
    let mut rows: Vec<[String; 4]> = (now.secrets.iter().zip(&names))
        .map(|(saved, name)| {
            let same = |other: &&String| other.eq_ignore_ascii_case(name);
            let about = about(saved);
            let opens: Vec<&str> = opened_by(now, saved).map(|it| it.name.as_str()).collect();
            [
                match name.as_str() {
                    // One a newer amux wrote.
                    "" => id(saved),
                    // Devices that changed one while apart each made another.
                    name if names.iter().filter(same).count() > 1 => {
                        format!("{name} ({})", id(saved))
                    }
                    name => name.to_owned(),
                },
                for_what(&about.websites),
                match opens.is_empty() {
                    true => "no device can open it".to_owned(),
                    false => format!("opens on {}", opens.join(", ")),
                },
                about.description,
            ]
        })
        .collect();
    // A sandbox has these to go by, and no secret.
    rows.extend(now.listed.iter().map(|one| {
        let websites = for_what(&one.websites);
        let opens = "opens on your devices".to_owned();
        [one.name.clone(), websites, opens, one.description.clone()]
    }));
    rows.sort_by_cached_key(|[name, ..]| name.to_lowercase());
    let width = |column: usize| rows.iter().map(|row| row[column].chars().count()).max();
    let [first, second, third] = [0, 1, 2].map(|column| width(column).unwrap_or(0));
    let line = |[name, sites, opens, description]: &[String; 4]| {
        let line = format!("{name:first$}   {sites:second$}   {opens:third$}   {description}");
        format!("{}\n", line.trim_end())
    };
    rows.iter().map(line).collect()
}

/// `amux secret run`. It becomes the program, so whoever typed it sees what
/// that prints and can type to it. Before that, ending it takes the request
/// back from every device.
pub async fn run(client: &Client, env: &[String], command: Vec<String>) -> Result<()> {
    let secrets = env
        .iter()
        .map(|one| wanted(one))
        .collect::<Result<Vec<_>>>()?;
    let folder = std::env::current_dir()?;
    let name = &command[0];
    let here = os::paths::Lookup::new(&BTreeMap::new());
    let program = match Path::new(name).components().count() {
        0 | 1 => here.find(name.as_ref()),
        _ => here.find(folder.join(name).as_os_str()),
    };
    let asked = RunCommand {
        command,
        folder: folder.display().to_string(),
        ..RunCommand::default()
    };
    // This is a terminal of the person's: whatever starts here is the usual.
    let program = program.as_deref();
    let asked = secret_core::command(asked, &secrets, None, program, program)?;
    let program =
        program.ok_or_else(|| anyhow!("there is no program {} here", asked.command[0]))?;
    let mut asked = asked;
    asked.script = agent::script::named_by(&asked, program).await;
    let now = client.secrets().now().await.map_err(crate::refused)?;
    let names: Vec<_> = secrets.iter().map(|one| one.name.as_str()).collect();
    // Beside what the program prints, which may be read by another.
    eprintln!("{}", waits(&now, &names));
    let given = client.secrets().for_command(asked.clone(), secrets).await;
    let given = given.map_err(|why| {
        match why.uncertain() || why.code() == Some(wire::ErrorCode::Unavailable) {
            true => anyhow!("amux stopped before this was allowed, so nothing was run"),
            false => crate::refused(why),
        }
    })?;
    eprintln!(
        "✓ Allowed{}",
        match given.allowed_on.as_str() {
            "" => String::new(),
            on => format!(" on {on}"),
        }
    );
    let mut starts = std::process::Command::new(program);
    starts.args(&asked.command[1..]);
    for one in given.given {
        let key = String::from_utf8(one.key).map_err(|_| anyhow!("{} isn’t text", one.name))?;
        starts.env(one.placeholder, key);
    }
    let why = os::process::run_in_place(starts);
    Err(anyhow!("{} did not start: {why}", asked.command[0]))
}

/// `VARIABLE=SECRET`.
fn wanted(given: &str) -> Result<WantedSecret> {
    let (variable, name) = given.split_once('=').ok_or_else(|| {
        anyhow!("{given} names no secret. It is written as VARIABLE=SECRET, such as TOKEN=Fly")
    })?;
    Ok(WantedSecret {
        placeholder: variable.trim().to_owned(),
        name: name.trim().to_owned(),
        give: GiveSecret::Variable.into(),
        ..WantedSecret::default()
    })
}

/// `amux secret rm`.
pub async fn rm(client: &Client, wanted: &str, force: bool) -> Result<()> {
    let now = client.secrets().now().await.map_err(crate::refused)?;
    let saved = named(&now, wanted)?;
    if !force {
        if !std::io::stdin().is_terminal() {
            bail!("deleting asks first; pass --force to delete without asking");
        }
        let asks = format!(
            "Delete {wanted}? No agent can use it any more. The key itself still works until you \
             delete it where you made it."
        );
        if !Typed::new().yes(&asks).await? {
            println!("Not deleted.");
            return Ok(());
        }
    }
    let deleted = client.secrets().delete(&saved.id).await;
    deleted.map_err(crate::refused)?;
    println!("✓ Deleted {wanted}");
    Ok(())
}

fn is_called(saved: &SavedSecret, name: &str) -> bool {
    about(saved).name.eq_ignore_ascii_case(name)
}

/// The one of that name or id.
fn named<'a>(now: &'a SubscribeSecretsResponse, wanted: &str) -> Result<&'a SavedSecret> {
    let by_id = Uuid::parse_str(wanted).ok();
    let is_it = |saved: &&SavedSecret| match by_id {
        Some(id) => saved.id == id.as_bytes(),
        None => is_called(saved, wanted),
    };
    let found: Vec<_> = now.secrets.iter().filter(is_it).collect();
    match found[..] {
        [] => bail!("there is no secret called {wanted}"),
        [one] => Ok(one),
        _ => {
            let ids: Vec<_> = found.iter().map(|one| id(one)).collect();
            bail!(
                "more than one secret is called {wanted}; name it by id: {}",
                ids.join(" or ")
            )
        }
    }
}

fn id(saved: &SavedSecret) -> String {
    Uuid::from_slice(&saved.id).unwrap_or_default().to_string()
}

fn not_done(why: NotDone) -> anyhow::Error {
    match why {
        NotDone::Rpc(error) => crate::refused(error),
        why => why.into(),
    }
}

#[cfg(test)]
mod tests {
    use prost::Message as _;
    use wire::shared_secret::About;
    use wire::{SecretDevice, SharedSecret};

    use super::*;

    fn saved(id: u8, vault: u8, name: &str, websites: &[&str], description: &str) -> SavedSecret {
        let about = About {
            name: name.to_owned(),
            websites: websites.iter().map(|&at| at.to_owned()).collect(),
            key_saved_at_ms: 1,
        };
        SavedSecret {
            id: vec![id; 16],
            secret: Some(SharedSecret {
                vault: vec![vault; 32],
                about: about.encode_to_vec(),
                locked: vec![1],
                description: description.to_owned(),
            }),
        }
    }

    fn device(name: &str, opens: u8) -> SecretDevice {
        SecretDevice {
            name: name.to_owned(),
            opens_vaults: vec![vec![opens; 32]],
            ..SecretDevice::default()
        }
    }

    #[test]
    fn each_secret_is_a_line_and_two_of_a_name_are_told_apart() {
        let now = SubscribeSecretsResponse {
            secrets: vec![
                saved(1, 1, "Sentry", &["sentry.io"], "The shop's errors"),
                saved(2, 1, "Release key", &[], ""),
                saved(3, 2, "sentry", &["sentry.io", "eu.sentry.io"], ""),
            ],
            devices: vec![device("studio", 1), device("iPhone", 1)],
            ..SubscribeSecretsResponse::default()
        };
        assert_eq!(
            table(&now),
            "\
Release key                                     for commands              opens on studio, iPhone
Sentry (01010101-0101-0101-0101-010101010101)   sentry.io                 opens on studio, iPhone   The shop's errors
sentry (03030303-0303-0303-0303-030303030303)   sentry.io, eu.sentry.io   no device can open it
"
        );
        let one = |wanted| named(&now, wanted).map(|saved| saved.id[0]);
        assert_eq!(one("release KEY").unwrap(), 2);
        assert_eq!(one("03030303-0303-0303-0303-030303030303").unwrap(), 3);
        let several = one("Sentry").unwrap_err().to_string();
        assert!(several.contains("by id: 01010101-"), "{several}");
        assert!(one("Stripe").is_err());
    }
}
