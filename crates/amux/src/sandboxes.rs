//! `amux setup sandboxes`: makes this Linux server a place sandboxes can
//! run, or stops it being one.

use std::io::{BufRead as _, IsTerminal as _, Write as _};

use anyhow::{Context as _, Result, bail};

const GIB: u64 = 1 << 30;

#[derive(Debug, clap::Args)]
pub struct Options {
    /// The memory all awake sandboxes may have between them, in GB.
    #[arg(long, value_name = "GB")]
    memory: Option<u64>,
    /// The disk sandboxes may take, in GB.
    #[arg(long, value_name = "GB")]
    disk: Option<u64>,
    /// Take what is suggested for anything not given, without asking.
    #[arg(long)]
    yes: bool,
    /// Delete every sandbox on this server and all that was installed for
    /// them.
    #[arg(long, conflicts_with_all = ["memory", "disk"])]
    off: bool,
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
    let found = vmd::check()?;
    let ask = !options.yes && std::io::stdin().is_terminal();
    let memory = match options.memory {
        Some(gb) => gb,
        None => choose(
            "Memory for sandboxes",
            found.memory_mib / 1024,
            found.free_memory_mib / 1024,
            ask,
        )?,
    };
    let disk = match options.disk {
        Some(gb) => gb,
        None => choose(
            "Disk for sandboxes",
            found.disk_bytes / GIB,
            found.free_disk / GIB,
            ask,
        )?,
    };
    if memory == 0 || disk < 20 {
        bail!("Sandboxes need at least 1 GB of memory and 20 GB of disk.");
    }
    if memory * 1024 > found.all_memory_mib {
        bail!(
            "This server has {} GB of memory.",
            found.all_memory_mib / 1024
        );
    }
    let taken = if found.on { found.disk_bytes } else { 0 };
    if disk * GIB >= found.free_disk + taken {
        bail!("This server has {} GB of disk free.", found.free_disk / GIB);
    }
    let image = options
        .image
        .or_else(|| vmd::image().map(str::to_owned))
        .context("This build of amux has no sandbox image. Install a released one.")?;
    let choices = vmd::Choices {
        memory_mib: memory * 1024,
        disk_bytes: disk * GIB,
        image,
        // Who ran sudo is who amux runs as here.
        owner: match std::env::var("SUDO_UID") {
            Ok(id) => id.parse()?,
            Err(_) => 0,
        },
        amux: std::env::current_exe()?,
    };
    vmd::turn_on(&choices, |said| println!("{said}…")).await?;
    println!(
        "Sandboxes are on, with {memory} GB of memory and {disk} GB of disk. The first one can \
         start once the sandbox image is here, in a few minutes.\n\
         Pair this server with your other devices, if you haven't: amux pair"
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

/// Asks for a number of GB, with `suggested` for an empty answer.
fn choose(what: &str, suggested: u64, free: u64, ask: bool) -> Result<u64> {
    if !ask {
        return Ok(suggested);
    }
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
