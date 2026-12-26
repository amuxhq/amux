//! Turning this on for a server, and off again.

use std::fs::{self, File, OpenOptions};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use sha2::Sha256;

use crate::host::{self, VM_USER, command};
use crate::image::{download, hex};
use crate::machine::clear;
use crate::service::{Config, Done, FIRECRACKER, Failed, free_space};

const FIRECRACKER_SHA256: &str = "400ed33374acad0ab938d0462bfcc4b86a972ea0ae36c8caaab2cf9dc9df5d4a";
/// Where everything this keeps is.
pub const ROOT: &str = "/var/lib/amuxvm";
/// Programs root runs: a copy of amux nobody else can change, and
/// Firecracker. Systems with SELinux run what is here and not what is in
/// `/var/lib`.
pub const PROGRAMS: &str = "/usr/local/libexec/amux";
const SERVICE: &str = "amux-vmd.service";
const UNIT: &str = "/etc/systemd/system/amux-vmd.service";
/// The networks machines may be given, the first that is free here.
const NETWORKS: [[u8; 2]; 4] = [[10, 213], [10, 147], [172, 29], [10, 61]];

/// The sandbox image this amux starts machines from, named by its digest so
/// that it never changes. None until one is published.
pub fn image() -> Option<&'static str> {
    let name = include_str!("../../../sandbox/image.txt").trim();
    (!name.is_empty()).then_some(name)
}

/// The names of the sandboxes on this server.
pub fn sandboxes() -> Result<Vec<String>> {
    let machines = Path::new(ROOT).join("store/machines");
    if !machines.exists() {
        return Ok(Vec::new());
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(machines)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    Ok(names)
}

/// What was found on a server that can hold sandboxes.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub free_memory_mib: u64,
    pub all_memory_mib: u64,
    pub free_disk: u64,
    /// What to offer, or what sandboxes have when they are on already.
    pub memory_mib: u64,
    pub disk_bytes: u64,
    pub on: bool,
}

/// Looks at whether this server can do it, or says the first thing that is
/// in the way and what to do about it.
pub fn check() -> Result<Found> {
    if !cfg!(target_arch = "x86_64") {
        bail!("Sandboxes need an x86-64 server for now.");
    }
    if command("id", &["-u"])?.trim() != "0" {
        // Spelled out, because root doesn't look where amux is installed.
        let amux = std::env::current_exe()?;
        bail!(
            "This needs root. Run: sudo {} setup sandboxes",
            amux.display()
        );
    }
    if !Path::new("/run/systemd/system").exists() {
        bail!("Sandboxes need a server that runs systemd.");
    }
    if !Path::new("/sys/fs/cgroup/cgroup.controllers").exists() {
        bail!(
            "This system is too old: it needs cgroup version 2, which has been the default since \
             Ubuntu 22.04, Debian 11 and Fedora 31."
        );
    }
    let _ = command("modprobe", &["-a", "kvm_intel", "kvm_amd", "tun"]);
    if let Err(error) = OpenOptions::new().read(true).write(true).open("/dev/kvm") {
        let processor = fs::read_to_string("/proc/cpuinfo")?;
        if processor.contains(" vmx") || processor.contains(" svm") {
            bail!(
                "This server's processor can run virtual machines, but /dev/kvm can't be opened: {error}. Look for virtualization in its firmware settings."
            );
        }
        bail!(
            "This server can't run virtual machines. If it is your own, turn virtualization on in \
             its firmware settings. If you rent it, it is probably a virtual machine itself: ask \
             for nested virtualization, or for a dedicated server."
        );
    }
    let memory = fs::read_to_string("/proc/meminfo")?;
    let of = |name: &str| {
        let line = memory.lines().find_map(|line| line.strip_prefix(name));
        line.and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok())
            .context("how much memory there is")
    };
    let (available, all_memory_mib) = (of("MemAvailable:")?, of("MemTotal:")? / 1024);
    let free_disk = free_space(Path::new("/var/lib"))?;
    if Path::new(ROOT).join("config.json").exists() {
        let config = Config::read(Path::new(ROOT))?;
        return Ok(Found {
            free_memory_mib: available / 1024,
            all_memory_mib,
            free_disk,
            memory_mib: config.memory_mib,
            disk_bytes: config.disk_bytes,
            on: true,
        });
    }
    let (memory_mib, disk_bytes) = vm_core::suggest(available / 1024, free_disk);
    if memory_mib < 1024 {
        bail!(
            "This server has {} MB of memory free. A sandbox needs more than 1 GB.",
            available / 1024
        );
    }
    if disk_bytes < 20 << 30 {
        bail!(
            "This server has {} GB of disk free. Sandboxes need 40 GB.",
            free_disk >> 30
        );
    }
    Ok(Found {
        free_memory_mib: available / 1024,
        all_memory_mib,
        free_disk,
        memory_mib,
        disk_bytes,
        on: false,
    })
}

/// What the person chose.
#[derive(Clone, Debug)]
pub struct Choices {
    pub memory_mib: u64,
    pub disk_bytes: u64,
    pub image: String,
    pub owner: u32,
    /// The amux to run as the service.
    pub amux: std::path::PathBuf,
}

/// Turns it on, or changes what is on to this amux. `said` hears each step.
pub async fn turn_on(choices: &Choices, said: impl Fn(&str)) -> Result<()> {
    let root = Path::new(ROOT);
    said("Installing what it needs");
    fs::create_dir_all(root)?;
    set_mode(root, 0o711)?;
    let clones = can_clone(root)?;
    install_programs(clones)?;
    if command("id", &["-u", VM_USER]).is_err() {
        let shell = if Path::new("/usr/sbin/nologin").exists() {
            "/usr/sbin/nologin"
        } else {
            "/bin/false"
        };
        command(
            "useradd",
            &[
                "--system",
                "--user-group",
                "--no-create-home",
                "--shell",
                shell,
                VM_USER,
            ],
        )?;
    }
    fs::create_dir_all(PROGRAMS)?;
    set_mode(Path::new(PROGRAMS), 0o755)?;
    place(&choices.amux, &Path::new(PROGRAMS).join("amux"))?;
    fetch_firecracker().await?;
    let _ = command("restorecon", &["-R", PROGRAMS]);

    if !root.join("config.json").exists() {
        said("Setting room aside");
        let leave_free = if clones {
            fs::create_dir_all(root.join("store"))?;
            free_space(root)?.saturating_sub(choices.disk_bytes)
        } else {
            clear(&root.join("pool"))?;
            make_pool(root, choices.disk_bytes)?;
            0
        };
        let config = Config {
            memory_mib: choices.memory_mib,
            disk_bytes: choices.disk_bytes,
            leave_free,
            network: free_network(&command("ip", &["-4", "route", "show", "table", "all"])?)?,
            image: choices.image.clone(),
            owner: choices.owner,
        };
        config.write(root)?;
    } else {
        mount_pool(root)?;
        let mut config = Config::read(root)?;
        config
            .resize(root, choices.memory_mib, choices.disk_bytes)
            .map_err(|failed| match failed {
                Failed::Refused(said) => anyhow::anyhow!(said),
                Failed::Later(error) => error,
                other => anyhow::anyhow!("{other:?}"),
            })?;
        config.image.clone_from(&choices.image);
        config.owner = choices.owner;
        config.write(root)?;
    }
    said("Starting");
    let unit = format!(
        "[Unit]
Description=Virtual machines for amux sandboxes
After=network-online.target nftables.service docker.service firewalld.service ufw.service
Wants=network-online.target
StartLimitIntervalSec=0

[Service]
ExecStart={PROGRAMS}/amux vmd
Restart=always
RestartSec=100ms
UMask=0077

[Install]
WantedBy=multi-user.target
"
    );
    fs::write(UNIT, unit)?;
    command("systemctl", &["daemon-reload"])?;
    command("systemctl", &["enable", "--quiet", SERVICE])?;
    command("systemctl", &["restart", SERVICE])?;
    Ok(())
}

/// Turns it off and removes everything it made: every sandbox here with it.
pub fn turn_off() -> Result<()> {
    let _ = command("systemctl", &["disable", "--now", "--quiet", SERVICE]);
    let _ = command("systemctl", &["stop", host::SLICE]);
    host::remove_rules();
    for entry in fs::read_dir("/sys/class/net")? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.starts_with(host::TAP) {
            command("ip", &["link", "delete", &name])?;
        }
    }
    let store = format!("{ROOT}/store");
    if let Ok(device) = command("findmnt", &["-n", "-o", "SOURCE", &store]) {
        command("umount", &[&store])?;
        // The kernel lets go of the file with the mount on some systems.
        let _ = command("losetup", &["--detach", device.trim()]);
    }
    clear(Path::new(ROOT))?;
    clear(Path::new(PROGRAMS))?;
    clear(Path::new(UNIT))?;
    clear(Path::new(vm_core::SOCKET))?;
    command("systemctl", &["daemon-reload"])?;
    if command("id", &["-u", VM_USER]).is_ok() {
        command("userdel", &[VM_USER])?;
    }
    Ok(())
}

/// Sets a mode, whatever this process creates files with.
pub fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

/// Installs the few programs this runs that a small system may be without.
/// XFS is only for a server whose own filesystem can't clone files.
fn install_programs(clones: bool) -> Result<()> {
    let needed = [
        ("ip", "iproute2", "iproute"),
        ("nft", "nftables", "nftables"),
        ("mkfs.ext4", "e2fsprogs", "e2fsprogs"),
        ("mkfs.xfs", "xfsprogs", "xfsprogs"),
        ("tar", "tar", "tar"),
        ("gzip", "gzip", "gzip"),
    ];
    let missing: Vec<_> = needed
        .iter()
        .filter(|(program, ..)| !(clones && *program == "mkfs.xfs"))
        .filter(|(program, ..)| command("sh", &["-c", &format!("command -v {program}")]).is_err())
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let common = || missing.iter().map(|(_, name, _)| *name);
    let has = |program: &str| command("sh", &["-c", &format!("command -v {program}")]).is_ok();
    let (program, start, names): (_, &[&str], Vec<&str>) = if has("apt-get") {
        command("apt-get", &["update", "-q"])?;
        ("apt-get", &["install", "-yq"], common().collect())
    } else if has("dnf") {
        let names = missing.iter().map(|(_, _, name)| *name).collect();
        ("dnf", &["install", "-yq"], names)
    } else if has("pacman") {
        (
            "pacman",
            &["-S", "--noconfirm", "--needed"],
            common().collect(),
        )
    } else {
        let names: Vec<_> = common().collect();
        bail!("Install these, then run this again: {}", names.join(", "));
    };
    let installed = command(program, &[start, &names].concat());
    if program == "pacman" {
        // Fetching only a new list and then one package is what Arch asks
        // people never to do.
        installed.context("Update this system with pacman -Syu, then run this again")?;
    } else {
        installed?;
    }
    Ok(())
}

/// Puts a program where root runs it from, in one step: the one there may be
/// running.
fn place(from: &Path, to: &Path) -> Result<()> {
    let new = to.with_extension("new");
    fs::copy(from, &new)?;
    set_mode(&new, 0o755)?;
    File::open(&new)?.sync_all()?;
    Ok(fs::rename(new, to)?)
}

async fn fetch_firecracker() -> Result<()> {
    let to = host::firecracker();
    if to.exists() {
        return Ok(());
    }
    let url = format!(
        "https://github.com/firecracker-microvm/firecracker/releases/download/\
         v{FIRECRACKER}/firecracker-v{FIRECRACKER}-x86_64.tgz"
    );
    let client = tls::https()
        .connect_timeout(Duration::from_secs(30))
        .build()?;
    let answer = client.get(&url).send().await?.error_for_status()?;
    let new = Path::new(PROGRAMS).join("new");
    clear(&new)?;
    fs::create_dir(&new)?;
    let file = new.join("release");
    download::<Sha256>(
        answer,
        &file,
        |bytes| hex(bytes) == FIRECRACKER_SHA256,
        |_| {},
    )
    .await?;
    let (file, into) = (file.to_str(), new.to_str());
    let (file, into) = (file.context("a path")?, into.context("a path")?);
    command(
        "tar",
        &[
            "-xzf",
            file,
            "--no-same-owner",
            "--strip-components=1",
            "-C",
            into,
        ],
    )?;
    place(&new.join(format!("firecracker-v{FIRECRACKER}-x86_64")), &to)?;
    Ok(clear(&new)?)
}

/// Whether files in `dir` can be cloned, found by trying.
fn can_clone(dir: &Path) -> Result<bool> {
    let (one, two) = (dir.join(".clone-a"), dir.join(".clone-b"));
    fs::write(&one, [1; 8192])?;
    let cloned = os::fs::clone_file(&one, &two).is_ok();
    clear(&one)?;
    clear(&two)?;
    Ok(cloned)
}

/// The first of the networks that nothing here has an address or a route
/// in, given what `ip route` says.
fn free_network(routes: &str) -> Result<[u8; 2]> {
    let taken: Vec<(u32, u32)> = routes
        .split_whitespace()
        .filter_map(|word| {
            let (address, bits) = word.split_once('/').unwrap_or((word, "32"));
            let bits: u32 = bits.parse().ok().filter(|bits| (1..=32).contains(bits))?;
            let address = u32::from(address.parse::<std::net::Ipv4Addr>().ok()?);
            Some((address, bits))
        })
        .collect();
    NETWORKS
        .into_iter()
        .find(|[a, b]| {
            let ours = u32::from_be_bytes([*a, *b, 0, 0]);
            taken.iter().all(|(address, bits)| {
                let shared = 32 - (*bits).min(16);
                address >> shared != ours >> shared
            })
        })
        .context("Every network sandboxes could have is in use on this server.")
}

/// Attaches and mounts the pool, unless it is.
pub fn mount_pool(root: &Path) -> Result<()> {
    let (pool, store) = (root.join("pool"), root.join("store"));
    let store = store.to_str().context("a path isn't text")?;
    if !pool.exists() || command("mountpoint", &["-q", store]).is_ok() {
        return Ok(());
    }
    // Read and written past the server's cache, which would hold
    // everything twice.
    let device = command(
        "losetup",
        &[
            "--find",
            "--show",
            "--direct-io=on",
            pool.to_str().context("a path isn't text")?,
        ],
    )?;
    command(
        "mount",
        &["-t", "xfs", "-o", "discard", device.trim(), store],
    )?;
    Ok(())
}

/// Makes the pool larger, with everything on it in use.
pub fn grow_pool(root: &Path, from: u64, to: u64) -> Done<()> {
    if to < from {
        return Err(Failed::Refused(
            "The room for sandboxes on this server can only be made larger.".into(),
        ));
    }
    let (pool, store) = (root.join("pool"), root.join("store"));
    let (pool, store) = (
        pool.to_str().context("a path isn't text")?,
        store.to_str().context("a path isn't text")?,
    );
    command("fallocate", &["-l", &to.to_string(), pool])?;
    File::open(pool)?.sync_all()?;
    let device = command("findmnt", &["-n", "-o", "SOURCE", store])?;
    command("losetup", &["--set-capacity", device.trim()])?;
    command("xfs_growfs", &[store])?;
    Ok(())
}

/// Makes a pool of `bytes`, all of it taken from the server now: one that
/// grew as it was used would fail for every machine at once when something
/// else filled the disk.
pub fn make_pool(root: &Path, bytes: u64) -> Result<()> {
    let pool = root.join("pool");
    let path = pool.to_str().context("a path isn't text")?;
    fs::create_dir_all(root.join("store"))?;
    // It holds every sandbox's disk.
    File::create(&pool)?;
    set_mode(&pool, 0o600)?;
    let made = command("fallocate", &["-l", &bytes.to_string(), path])
        .and_then(|_| command("mkfs.xfs", &["-q", "-m", "reflink=1", path]));
    if made.is_err() {
        fs::remove_file(&pool)?;
    }
    made?;
    mount_pool(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_network_in_use_is_passed_over() {
        let routes = "default via 192.168.1.1 dev eth0 proto dhcp src 192.168.1.5 metric 100\n\
                      192.168.1.0/24 dev eth0 proto kernel scope link src 192.168.1.5\n";
        assert_eq!(free_network(routes).unwrap(), NETWORKS[0]);
        let vpn = format!("{routes}10.213.7.0/24 dev wg0\n");
        assert_eq!(free_network(&vpn).unwrap(), NETWORKS[1]);
        let office = format!("{routes}10.0.0.0/8 via 192.168.1.2 dev eth0\n");
        assert_eq!(free_network(&office).unwrap(), NETWORKS[2]);
    }
}
