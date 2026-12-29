//! `amux setup sandboxes`: makes this computer a place sandboxes can run, or
//! stops it being one.

use std::io::{BufRead as _, IsTerminal as _, Write as _};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use client::EventStream;
use futures_util::StreamExt as _;
use node::held_here::Account;
use settings::InstallationConfig;
use vm_core::{Amounts, Root};
use wire::inventory_event::Of;
use wire::sandboxes_on_host::Standing;
use wire::{InventoryEvent, SandboxesOnHost};

pub mod leaving;
mod this_mac;

pub const START_ONE: &str =
    "Start one: amux new claude --sandbox --prompt \"Round the cart totals\"";

#[derive(Debug, clap::Args)]
pub struct Options {
    /// The memory all awake sandboxes may have between them, in GB.
    #[arg(long, value_name = "GB", value_parser = gigabytes)]
    memory: Option<u32>,
    /// The disk sandboxes may take, in GB.
    #[arg(long, value_name = "GB", value_parser = gigabytes)]
    disk: Option<u32>,
    /// The account whose sandboxes these are, for an administrator of this
    /// computer. Only an administrator changes them or turns them off then.
    #[arg(long = "for", value_name = "ACCOUNT")]
    account: Option<String>,
    /// Take what is suggested for anything not given, without asking.
    #[arg(long)]
    yes: bool,
    /// Delete every sandbox on this computer and all that was installed for
    /// them.
    #[arg(long, conflicts_with_all = ["memory", "disk", "account"])]
    off: bool,
    /// Begin, and leave the rest to go on by itself: how the computer's amux
    /// asks root for it.
    #[arg(long, hide = true, requires_all = ["memory", "disk"])]
    begin: bool,
    /// Go on as this amux, which the one that runs has checked: how it
    /// updates itself.
    #[arg(long, hide = true, conflicts_with_all = ["memory", "disk", "account", "off", "begin"])]
    update: bool,
    /// The channel whose releases root's part takes from the computer's amux.
    #[arg(long, hide = true)]
    channel: Option<String>,
}

/// `config` is the file named for this account's amux, if one was.
pub async fn run(options: Options, config: Option<&Path>) -> Result<()> {
    if cfg!(target_os = "macos") {
        return this_mac::run(options, config).await;
    }
    let is_root = vmd::is_root()?;
    if options.update {
        return vmd::update(version()?).await;
    }
    if options.off {
        if is_root {
            return turn_off(options.yes);
        }
        let config = crate::connect::load_config(config)?;
        let agreed = !options.yes && agrees_to_all(&config).await?;
        let args = std::env::args_os().skip(1);
        return as_root(args.chain(agreed.then(|| "--yes".into())));
    }
    if options.begin && is_root {
        println!("{}", node::held_here::GRANTED);
        let begun = begin(&options);
        // Whoever asked reads one stream, `sudo`'s own words being on the
        // other.
        return begun.inspect_err(|error| println!("{error:#}"));
    }
    let amounts = amounts(&options)?;
    if !is_root {
        return on_to_root(&options, amounts, config).await;
    }
    let (owner, account) = match &options.account {
        Some(name) => (number_of(name)?, name.clone()),
        // Who ran sudo is who amux runs as here.
        None => match (std::env::var("SUDO_UID"), std::env::var("SUDO_USER")) {
            (Ok(id), Ok(name)) => (id.parse()?, name),
            _ => (0, "root".to_owned()),
        },
    };
    let choices = vmd::Choices {
        amounts,
        image: vm_core::image().to_owned(),
        owner,
        account,
        by_administrator: options.account.is_some(),
        amux: std::env::current_exe()?,
        version: version()?,
        channel: options.channel.clone(),
    };
    let changed = vmd::turn_on(&choices, |said| println!("{said}…")).await?;
    println!("✓ This computer can run sandboxes. {START_ONE}");
    if changed {
        println!("  The first one can start in a few minutes.");
    }
    Ok(())
}

/// Which amux this is.
pub fn version() -> Result<semver::Version> {
    Ok(node::version().parse()?)
}

/// How much sandboxes are to have: what was given, and otherwise what they
/// have already or what suits this computer, asking where there is somebody to
/// ask. Nothing of it takes root, so it comes before a password is asked for.
fn amounts(options: &Options) -> Result<Amounts> {
    let computer = node::held_here::facts();
    let state = node::held_here::state(Path::new(vm_core::ROOT))?;
    let before = state.filter(|state| state.stage == vm_core::Stage::On);
    let before = before.map(|state| state.amounts);
    // What sandboxes have already is in the way of nothing.
    if before.is_none()
        && let Some(why) = computer.obstacle()
    {
        bail!("this computer can't hold sandboxes. {why}.");
    }
    let suggested = before.unwrap_or_else(|| computer.suggest());
    let ask = !options.yes && std::io::stdin().is_terminal();
    let choose = |what: String, given: Option<u32>, suggested| match given {
        Some(gb) => Ok(gb),
        None if ask => choose(&what, suggested),
        None => Ok(suggested),
    };
    let amounts = Amounts {
        memory_gb: choose(
            format!(
                "Memory for all sandboxes together, in GB ({} in this computer)",
                computer.all_memory_mib / 1024
            ),
            options.memory,
            suggested.memory_gb,
        )?,
        disk_gb: choose(
            format!("Disk for them, in GB ({} free)", computer.free_disk >> 30),
            options.disk,
            suggested.disk_gb,
        )?,
    };
    match amounts.refused(&computer, before.map_or(0, |had| had.disk_gb)) {
        Some(why) => bail!(why),
        None => Ok(amounts),
    }
}

/// Goes on as root with what was chosen, or says what an administrator is to
/// run where this account isn't one.
async fn on_to_root(options: &Options, amounts: Amounts, config: Option<&Path>) -> Result<()> {
    if options.account.is_some() {
        bail!("only an administrator sets this up for an account: run it with sudo");
    }
    let account = Account::this()?;
    if account.root("sudo").await == Root::Somebody {
        let command = vm_core::administrators_command(&account.name, amounts);
        bail!(
            "{} isn't an administrator here. Somebody who is runs this, once:\n  {command}",
            account.name
        );
    }
    let args = ["setup", "sandboxes", "--yes"].map(str::to_owned);
    let args = args.into_iter().chain([
        format!("--memory={}", amounts.memory_gb),
        format!("--disk={}", amounts.disk_gb),
        format!(
            "--channel={}",
            crate::connect::load_config(config)?.channel_name()
        ),
    ]);
    as_root(args.map(Into::into))
}

fn number_of(account: &str) -> Result<u32> {
    let told = std::process::Command::new("id")
        .args(["-u", "--", account])
        .output()?;
    if !told.status.success() {
        bail!("there is no account called {account} here");
    }
    Ok(String::from_utf8_lossy(&told.stdout).trim().parse()?)
}

/// Runs this program again through `sudo`, by its whole path: root doesn't
/// look where amux is installed.
fn as_root(args: impl Iterator<Item = std::ffi::OsString>) -> Result<()> {
    use std::os::unix::process::CommandExt as _;

    let error = std::process::Command::new("sudo")
        .arg("--")
        .arg(std::env::current_exe()?)
        .args(args)
        .exec();
    Err(error).context("this needs root, and sudo could not be run")
}

/// Starts the setup apart from everything that asked for it, and leaves once
/// it is at work: it takes minutes, and the amux that asked may be updated or
/// stopped meanwhile. A scope of its own keeps it from going with that amux's
/// service. A unit would run this program itself, which systems with SELinux
/// don't let one do out of a person's home folder.
fn begin(options: &Options) -> Result<()> {
    let mut setup = std::process::Command::new("systemd-run");
    setup
        .args(["--scope", "--quiet", "--collect"])
        .args(["--unit", "amux-sandboxes-setup", "--"])
        .arg(std::env::current_exe()?)
        .args(["setup", "sandboxes", "--yes"]);
    for (name, given) in [("--memory", options.memory), ("--disk", options.disk)] {
        setup.args(given.map(|gb| format!("{name}={gb}")));
    }
    let channel = options.channel.iter();
    setup.args(channel.map(|channel| format!("--channel={channel}")));
    setup
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // systemd answers nobody whose folder it can't enter.
        .current_dir("/");
    os::process::own_session(&mut setup);
    let mut setup = setup.spawn().context("systemd-run")?;
    for _ in 0..200 {
        if node::held_here::at_work(Path::new(vm_core::ROOT)) {
            return Ok(());
        }
        // One that ended before anybody saw it at work wrote down how.
        if let Some(ended) = setup.try_wait()? {
            if ended.success() || Path::new(vm_core::ROOT).join(vm_core::STATE).exists() {
                return Ok(());
            }
            bail!("it couldn’t be started");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    bail!("it didn’t start")
}

/// Asks for a number of GB until there is one, with `suggested` for an empty
/// answer.
fn choose(what: &str, suggested: u32) -> Result<u32> {
    loop {
        print!("{what} [{suggested}]: ");
        std::io::stdout().flush()?;
        let mut typed = String::new();
        if std::io::stdin().lock().read_line(&mut typed)? == 0 {
            bail!("nothing was changed");
        }
        match typed.trim() {
            "" => return Ok(suggested),
            typed => match gigabytes(typed) {
                Ok(gb) => return Ok(gb),
                Err(why) => println!("{why}"),
            },
        }
    }
}

/// What a person typed for a number of GB, which may say so: "12GB".
fn gigabytes(typed: &str) -> Result<u32, String> {
    let lower = typed.trim().to_ascii_lowercase();
    let number = lower.trim_end_matches('b').trim_end_matches('g').trim_end();
    let number = number.parse();
    number.map_err(|_| "That takes a whole number of GB, such as 12.".to_owned())
}

/// What turning it off deletes, as far as root knows, for its person to say yes
/// to; none where there is nothing.
fn goes(sandboxes: Result<Vec<String>>) -> Option<String> {
    match sandboxes.as_deref() {
        Ok([]) => None,
        Ok([_]) => Some("the sandbox on this computer and all the work in it".to_owned()),
        Ok(all) => Some(format!("{} sandboxes and all the work in them", all.len())),
        Err(why) => Some(format!(
            "every sandbox on this computer, which amux couldn't look for ({why:#}), and all the \
             work in them"
        )),
    }
}

/// Has whoever is there say yes to losing what they were told of.
fn confirm() -> Result<()> {
    print!("Continue? [y/N] ");
    std::io::stdout().flush()?;
    let mut typed = String::new();
    std::io::stdin().lock().read_line(&mut typed)?;
    if !typed.trim().eq_ignore_ascii_case("y") {
        bail!("Nothing was removed.");
    }
    Ok(())
}

/// Lists the sandboxes on this computer with work that isn't pushed, as the
/// apps do, and has whoever is there say yes to losing them all. False where
/// there are none this account's amux knows of, or it doesn't answer.
async fn agrees_to_all(config: &InstallationConfig) -> Result<bool> {
    let Some(door) = crate::connect::front_door_now(config).await else {
        return Ok(false);
    };
    let mut found = Vec::new();
    for profile in door.list_profiles().await.map_err(crate::refused)? {
        let client = crate::connect::client_of(&profile).await?;
        let me = client.admin().get_device_identity().await;
        let me = me.map_err(crate::refused)?.host_id;
        let (said, fleet) = crate::in_sandboxes::now(&client).await?;
        found.push((said, fleet, me));
    }
    let Some((deletes, losses)) = app_core::sandboxes::once::turning_off(&found) else {
        return Ok(false);
    };
    println!("{deletes}");
    for loses in losses {
        println!("  {loses}");
    }
    confirm()?;
    Ok(true)
}

fn turn_off(yes: bool) -> Result<()> {
    if let Some(these) = goes(vmd::sandboxes()).filter(|_| !yes) {
        println!("This deletes {these} that isn't pushed.");
        confirm()?;
    }
    vmd::turn_off()?;
    println!("✓ Sandboxes are off, and everything they had on this computer is gone.");
    Ok(())
}

/// How the computer `me` stands with sandboxes, the next time its entry says so.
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

/// Waits until amux says of the computer `me` that its sandboxes are off.
async fn is_off(client: &client::Client, me: &[u8]) -> Result<()> {
    let mut news = client.inventory().subscribe().await?;
    while matches!(next(&mut news, me).await?.standing, Some(Standing::Held(_))) {}
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::gigabytes;

    #[test]
    fn a_number_of_gb_may_say_that_it_is() {
        for typed in ["12", "12GB", " 12 gb", "12G"] {
            assert_eq!(gigabytes(typed), Ok(12), "{typed}");
        }
        for typed in ["lots", "-1", "1.5", "GB"] {
            assert_eq!(
                gigabytes(typed).unwrap_err(),
                "That takes a whole number of GB, such as 12."
            );
        }
    }
}
