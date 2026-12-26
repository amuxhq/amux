//! `amux setup sandboxes`: makes this Linux server a place sandboxes can
//! run, or stops it being one.

use std::io::{BufRead as _, IsTerminal as _, Write as _};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use vm_core::Amounts;

#[derive(Debug, clap::Args)]
pub struct Options {
    /// The memory all awake sandboxes may have between them, in GB.
    #[arg(long, value_name = "GB")]
    memory: Option<u32>,
    /// The disk sandboxes may take, in GB.
    #[arg(long, value_name = "GB")]
    disk: Option<u32>,
    /// Take what is suggested for anything not given, without asking.
    #[arg(long)]
    yes: bool,
    /// Delete every sandbox on this server and all that was installed for
    /// them.
    #[arg(long, conflicts_with_all = ["memory", "disk"])]
    off: bool,
    /// Begin, and leave the rest to go on by itself: how the server's amux
    /// asks root for it.
    #[arg(long, hide = true, requires_all = ["memory", "disk"])]
    begin: bool,
    /// The sandbox image to start from, for trying one before it is
    /// published.
    #[arg(long, hide = true)]
    image: Option<String>,
}

pub async fn run(options: Options) -> Result<()> {
    if !vmd::is_root()? {
        return as_root();
    }
    if options.off {
        return turn_off(options.yes);
    }
    if options.begin {
        println!("{}", node::own_server::GRANTED);
        let begun = begin(&options);
        // Whoever asked reads one stream, `sudo`'s own words being on the
        // other.
        return begun.inspect_err(|error| println!("{error:#}"));
    }
    let mut server = node::own_server::facts();
    let image = options
        .image
        .or_else(|| vm_core::image().map(str::to_owned));
    server.has_image = image.is_some();
    let before = vmd::amounts();
    // What sandboxes have already is in the way of nothing.
    if before.is_none()
        && let Some(why) = server.obstacle()
    {
        bail!("This server can’t hold sandboxes. {why}.");
    }
    let image = image.context("This build of amux has no sandbox image")?;
    let suggested = before.unwrap_or_else(|| server.suggest());
    let ask = !options.yes && std::io::stdin().is_terminal();
    let choose = |what, given: Option<u32>, suggested, free| match given {
        Some(gb) => Ok(gb),
        None if ask => choose(what, suggested, free),
        None => Ok(suggested),
    };
    let amounts = Amounts {
        memory_gb: choose(
            "Memory for sandboxes",
            options.memory,
            suggested.memory_gb,
            server.free_memory_mib / 1024,
        )?,
        disk_gb: choose(
            "Disk for sandboxes",
            options.disk,
            suggested.disk_gb,
            server.free_disk >> 30,
        )?,
    };
    if let Some(why) = amounts.refused(&server, before.map_or(0, |had| had.disk_gb)) {
        bail!(why);
    }
    // Who ran sudo is who amux runs as here.
    let (owner, account) = match (std::env::var("SUDO_UID"), std::env::var("SUDO_USER")) {
        (Ok(id), Ok(name)) => (id.parse()?, name),
        _ => (0, "root".to_owned()),
    };
    let choices = vmd::Choices {
        amounts,
        image,
        owner,
        account,
        by_administrator: false,
        amux: std::env::current_exe()?,
    };
    vmd::turn_on(&choices, |said| println!("{said}…")).await?;
    println!(
        "Sandboxes are on, with {} GB of memory and {} GB of disk. The first one can start once \
         the sandbox image is here, in a few minutes.\n\
         Pair this server with your other devices, if you haven't: amux pair",
        amounts.memory_gb, amounts.disk_gb
    );
    Ok(())
}

/// Runs this same command again through `sudo`, by its whole path: root
/// doesn't look where amux is installed.
fn as_root() -> Result<()> {
    use std::os::unix::process::CommandExt as _;

    let error = std::process::Command::new("sudo")
        .arg(std::env::current_exe()?)
        .args(std::env::args_os().skip(1))
        .exec();
    Err(error).context("This needs root, and sudo could not be run")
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
    setup
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // systemd answers nobody whose folder it can't enter.
        .current_dir("/");
    os::process::own_session(&mut setup);
    let mut setup = setup.spawn().context("systemd-run")?;
    for _ in 0..200 {
        if node::own_server::at_work(Path::new(vm_core::ROOT)) {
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

/// Asks for a number of GB, with `suggested` for an empty answer.
fn choose(what: &str, suggested: u32, free: u64) -> Result<u32> {
    print!("{what}, in GB ({free} free) [{suggested}]: ");
    std::io::stdout().flush()?;
    let mut typed = String::new();
    std::io::stdin().lock().read_line(&mut typed)?;
    match typed.trim() {
        "" => Ok(suggested),
        typed => typed
            .parse()
            .with_context(|| format!("{typed:?} isn't a number of GB")),
    }
}

fn turn_off(yes: bool) -> Result<()> {
    let sandboxes = vmd::sandboxes()?;
    if !sandboxes.is_empty() && !yes {
        let these = match sandboxes.len() {
            1 => "the sandbox on this server and all the work in it".to_owned(),
            count => format!("{count} sandboxes and all the work in them"),
        };
        println!("This deletes {these} that isn't pushed.");
        print!("Continue? [y/N] ");
        std::io::stdout().flush()?;
        let mut typed = String::new();
        std::io::stdin().lock().read_line(&mut typed)?;
        if !typed.trim().eq_ignore_ascii_case("y") {
            bail!("Nothing was removed.");
        }
    }
    vmd::turn_off()?;
    println!("Sandboxes are off, and everything they had on this server is gone.");
    Ok(())
}
