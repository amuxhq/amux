//! Turning this on for a computer, and off again.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use semver::Version;
use sha2::Sha256;
use tonic::transport::Endpoint;
pub use vm_core::ROOT;
use vm_core::{Amounts, Stage, State};
use wire::DescribeMachinesRequest;

use crate::host::{self, VM_USER, command};
use crate::image::{client, download, hex};
use crate::machine::clear;
use crate::service::{Config, FIRECRACKER, Failed};
use crate::update::version_of;

const FIRECRACKER_SHA256: &str = "400ed33374acad0ab938d0462bfcc4b86a972ea0ae36c8caaab2cf9dc9df5d4a";
/// Programs root runs: a copy of amux nobody else can change, and
/// Firecracker. Systems with SELinux run what is here and not what is in
/// `/var/lib`.
pub const PROGRAMS: &str = "/usr/local/libexec/amux";
const STABLE: &str = "stable";
/// How long a newer amux has to answer before the one before it is back.
const ANSWERS_WITHIN: Duration = Duration::from_secs(60);
pub const SERVICE: &str = "amux-vmd.service";
const UNIT: &str = "/etc/systemd/system/amux-vmd.service";
/// The networks machines may be given, the first that is free here.
const NETWORKS: [[u8; 2]; 4] = [[10, 213], [10, 147], [172, 29], [10, 61]];

/// The names of the sandboxes on this computer. Those on a pool that isn't
/// mounted, its service being off, are there all the same.
pub fn sandboxes() -> Result<Vec<String>> {
    sandboxes_in(Path::new(ROOT))
}

fn sandboxes_in(root: &Path) -> Result<Vec<String>> {
    mount_pool(root)?;
    let machines = root.join("store/machines");
    if !machines.exists() {
        return Ok(Vec::new());
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(machines)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    Ok(names)
}

/// What sandboxes on this computer have, once they were turned on.
pub fn amounts() -> Option<Amounts> {
    Some(Config::read(Path::new(ROOT)).ok()?.amounts())
}

/// Whether this process may do what turning it on takes.
pub fn is_root() -> Result<bool> {
    Ok(command("id", &["-u"])?.trim() == "0")
}

/// Whether virtual machines run here, which only root can try: the
/// processor's word for it is no more than that where they are turned off.
fn try_machines() -> Result<()> {
    let _ = command("modprobe", &["-a", "kvm_intel", "kvm_amd", "tun"]);
    let kvm = OpenOptions::new().read(true).write(true).open("/dev/kvm");
    kvm.map(drop).map_err(|error| {
        anyhow::anyhow!(
            "virtual machines are turned off, most likely in its firmware settings ({error})"
        )
    })
}

/// Writes what everybody on the computer may read of its sandboxes.
pub fn say(root: &Path, state: &State) -> Result<()> {
    let (to, new) = (root.join(vm_core::STATE), root.join("state.new"));
    fs::write(&new, serde_json::to_vec_pretty(state)?)?;
    set_mode(&new, 0o644)?;
    File::open(&new)?.sync_all()?;
    Ok(fs::rename(new, to)?)
}

/// What the person chose.
#[derive(Clone, Debug)]
pub struct Choices {
    pub amounts: Amounts,
    pub image: String,
    /// The account they are for, by number and by name.
    pub owner: u32,
    pub account: String,
    /// Somebody else sets this up for that account.
    pub by_administrator: bool,
    /// The amux to run as the service, and which that is.
    pub amux: PathBuf,
    pub version: Version,
    /// The channel whose releases the service takes. None keeps what it is.
    pub channel: Option<String>,
}

/// Turns it on, or changes what is on to this amux, and answers whether there
/// was anything to do. `said` hears each step.
/// One of these is at work at a time, and holds [`vm_core::AT_WORK`] while it
/// is, so that everybody can tell a setup under way from one cut off.
pub async fn turn_on(choices: &Choices, said: impl Fn(&str)) -> Result<bool> {
    turn_on_in(Path::new(ROOT), choices, said).await
}

async fn turn_on_in(root: &Path, choices: &Choices, said: impl Fn(&str)) -> Result<bool> {
    let _at_work = alone(root)?;
    let before = decided(root)?;
    if let Some(config) = before.as_ref().filter(|at| at.owner != choices.owner) {
        bail!(
            "Sandboxes on this computer are {}’s, and it can’t have them for two accounts.",
            config.account
        );
    }
    // What an administrator set up stays theirs, whoever of them runs this.
    let by_administrator =
        choices.by_administrator || before.as_ref().is_some_and(|at| at.by_administrator);
    let state = |stage| State {
        owner: choices.owner,
        account: choices.account.clone(),
        by_administrator,
        amounts: choices.amounts,
        stage,
    };
    let installed = match installed(Path::new(PROGRAMS), &choices.account) {
        Ok(installed) => installed,
        Err(error) => {
            if before.is_none() {
                say(root, &state(Stage::Failed(format!("{error:#}"))))?;
            }
            return Err(error);
        }
    };
    let mut choices = Choices {
        by_administrator,
        ..choices.clone()
    };
    if let Some(config) = &before
        && installed.is_some_and(|installed| installed > choices.version)
    {
        // A newer amux took over since, and this one was only asked for the
        // rest.
        choices.amux = running();
        choices.image.clone_from(&config.image);
    }
    let choices = &choices;
    if let Some(config) = &before
        && is_as_chosen(config, choices)?
    {
        return Ok(false);
    }
    // What is on stays on, whatever comes of changing it.
    if before.is_none() {
        say(root, &state(Stage::SettingUp))?;
    }
    let first = before.is_none();
    let mut done = install(root, before, choices, said).await;
    if first {
        if done.is_ok() && !answers(&choices.version).await {
            done = Err(anyhow::anyhow!(
                "amux {} was started there and doesn’t answer",
                choices.version
            ));
        }
        if let Err(error) = &done {
            // The disk it took with it: there may be too little left to try
            // again, which is what would be said in place of what went wrong.
            // All there is came with this setup, as there was nothing before.
            if let Err(error) = take_away(root) {
                tracing::warn!("a setup that failed isn't all gone: {error:#}");
            }
            say(root, &state(Stage::Failed(format!("{error:#}"))))?;
        }
    }
    done.map(|()| true)
}

/// What was decided for the sandboxes here; none where there never were any.
///
/// None is what a first setup starts from, and one that fails takes away all
/// it finds. So what can't be read is not none, and neither is what is missing
/// beside the disk that sandboxes have.
fn decided(root: &Path) -> Result<Option<Config>> {
    if root.join("config.json").try_exists()? {
        let config = Config::read(root);
        let config = config.context("what was decided for the sandboxes here can’t be read")?;
        return Ok(Some(config));
    }
    // A first setup that was cut off or failed left what nobody used: it
    // writes down what was decided before any sandbox is made.
    let state = fs::read(root.join(vm_core::STATE)).ok();
    let state = state.and_then(|state| serde_json::from_slice::<State>(&state).ok());
    if state.is_none_or(|state| state.stage == Stage::On) {
        for disk in ["pool", "store/machines"] {
            if root.join(disk).try_exists()? {
                bail!(
                    "what was decided for the sandboxes here is gone, and their disk is not. To \
                     delete them all and begin again, run this first: sudo amux setup sandboxes \
                     --off"
                );
            }
        }
    }
    Ok(None)
}

/// Refuses to go near the programs root runs from the folder `programs` while
/// anybody else can put others in their place, or could have: as an agent of
/// `account`'s can once somebody made `/usr/local` that account's own. It
/// comes before any of them is run or written over, which for a link planted
/// there would write to whatever that names.
fn programs_are_roots(programs: &Path, account: &str) -> Result<()> {
    let found = |at: &Path| match fs::symlink_metadata(at) {
        Ok(about) => Ok(Some(about)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    };
    let mut others = Vec::new();
    // As they are named: resolved, a link would hide who can change it.
    for dir in programs.ancestors() {
        let Some(about) = found(dir)? else { continue };
        if about.is_symlink() {
            bail!(
                "{} is a link, and the program root runs goes in there. Put a folder of root’s \
                 own in its place first.",
                dir.display()
            );
        }
        if others_change(&about, account)? {
            others.push(dir.display().to_string());
        }
    }
    if !others.is_empty() {
        let dirs = others.join(" ");
        bail!(
            "accounts other than root can change {}, where the program root runs goes. Make it \
             root’s own first: sudo chown root: {dirs} && sudo chmod go-w {dirs}",
            others.join(" and ")
        )
    }
    if found(programs)?.is_none() {
        return Ok(());
    }
    for entry in fs::read_dir(programs)? {
        let about = entry?.metadata()?;
        // Put there while others could.
        if about.is_symlink() || others_change(&about, account)? {
            let programs = programs.display();
            bail!(
                "not all that is in {programs} was put there by root. Delete it, and setting up \
                 again puts back what belongs there: sudo rm -r {programs}"
            );
        }
    }
    Ok(())
}

/// Whether anybody but root can write to it.
fn others_change(about: &Metadata, account: &str) -> Result<bool> {
    let writes = |bit| about.mode() & bit != 0;
    let group = about.gid();
    Ok(about.uid() != 0
        || writes(0o002)
        || (writes(0o020) && group != 0 && has_members(group, account)?))
}

/// The same for this computer's.
pub fn check_programs(account: &str) -> Result<()> {
    programs_are_roots(Path::new(PROGRAMS), account)
}

/// The version of the amux in `programs`, if there is one. That takes running
/// it.
fn installed(programs: &Path, account: &str) -> Result<Option<Version>> {
    programs_are_roots(programs, account)?;
    Ok(version_of(&programs.join("amux")))
}

/// Whether anybody is in the group, this account by its own included. Some
/// systems let one that nobody is in write to `/usr/local`.
fn has_members(group: u32, account: &str) -> Result<bool> {
    let group = group.to_string();
    let named = command("getent", &["group", &group])?;
    let its = command("id", &["-G", account])?;
    let members = named.trim().rsplit(':').next().unwrap_or_default();
    Ok(!members.is_empty() || its.split_whitespace().any(|id| id == group))
}

/// The amux that is the service.
fn running() -> PathBuf {
    Path::new(PROGRAMS).join("amux")
}

/// Where a newer one is copied to and checked.
pub fn newer() -> PathBuf {
    Path::new(PROGRAMS).join("newer")
}

/// The version that was tried and didn't come up.
pub fn rejected() -> PathBuf {
    Path::new(PROGRAMS).join("rejected")
}

/// Has the amux at [`newer`], which was checked, take over, in a folder that
/// was ([`check_programs`]) before anything was put there. The service
/// couldn't do so itself: it ends on the way.
pub fn begin_updating() -> Result<()> {
    begin("amux-sandboxes-update", &newer(), "--update")
}

/// Makes the program this is the service, with everything else as it is. When
/// it doesn't come up all of the one before is back, and it isn't tried again:
/// a service that is down could be handed no better one.
pub async fn update(version: Version) -> Result<()> {
    let root = Path::new(ROOT);
    let _at_work = alone(root)?;
    let config = Config::read(root)?;
    check_programs(&config.account)?;
    // What a later version writes for itself, the one before may not read.
    let before = Before::keep([
        running(),
        UNIT.into(),
        root.join("config.json"),
        root.join(vm_core::STATE),
    ]);
    let before = match before {
        Ok(before) => before,
        Err(error) => {
            clear(&newer())?;
            return Err(error);
        }
    };
    let choices = Choices {
        amounts: config.amounts(),
        image: vm_core::image().to_owned(),
        owner: config.owner,
        account: config.account.clone(),
        by_administrator: config.by_administrator,
        amux: newer(),
        version: version.clone(),
        channel: None,
    };
    let mut updated = install(root, Some(config), &choices, |_| {}).await;
    let mut rejects = None;
    if updated.is_ok() && !answers(&version).await {
        updated = Err(anyhow::anyhow!("amux {version} didn’t start"));
        rejects = Some(version);
    }
    if updated.is_ok() {
        before.let_go()?;
        clear(&newer())?;
    } else {
        go_back(before, &newer(), rejects, &rejected(), || {
            logged(command("systemctl", &["daemon-reload"]).map(drop));
            logged(command("systemctl", &["restart", SERVICE]).map(drop));
        });
    }
    updated
}

/// Has the version before back and running, and only then writes down which
/// one isn't to be tried again. Each step is taken whatever became of those
/// ahead of it: a full disk is no reason to stay on a version that doesn't
/// start.
fn go_back(
    before: Before,
    newer: &Path,
    rejects: Option<Version>,
    rejected: &Path,
    restart: impl FnOnce(),
) {
    logged(before.put_back());
    restart();
    // Ahead of the word on it, which this makes room for.
    logged(clear(newer).map_err(Into::into));
    if let Some(version) = rejects {
        logged(fs::write(rejected, version.to_string()).map_err(Into::into));
    }
}

fn logged(done: Result<()>) {
    if let Err(error) = done {
        tracing::error!("going back to the amux before: {error:#}");
    }
}

/// Copies of files, each beside its own, to have them all as they were: a copy
/// takes the place of the file by its name alone, which a full disk doesn't
/// stop.
struct Before(Vec<PathBuf>);

impl Before {
    fn keep(files: impl Into<Vec<PathBuf>>) -> Result<Self> {
        let before = Before(files.into());
        let kept = before.0.iter().try_for_each(|file| {
            let copy = Self::of(file);
            // With the mode it has.
            fs::copy(file, &copy)?;
            File::open(copy)?.sync_all()
        });
        if let Err(error) = kept {
            before.let_go()?;
            return Err(error).context("there is no going back from an update here");
        }
        Ok(before)
    }

    fn of(file: &Path) -> PathBuf {
        file.with_extension("before")
    }

    /// All that can be, whatever becomes of one.
    fn put_back(self) -> Result<()> {
        let mut put = Ok(());
        for file in &self.0 {
            put = put.and(fs::rename(Self::of(file), file));
        }
        Ok(put?)
    }

    fn let_go(&self) -> Result<()> {
        for file in &self.0 {
            clear(&Self::of(file))?;
        }
        Ok(())
    }
}

/// Whether the service that was just started answers, as this version.
async fn answers(version: &Version) -> bool {
    let is_up = async || {
        let service = Endpoint::from_static("http://amux-vmd");
        let service = service.connect_with_connector(tower::service_fn(|_| async {
            let connected = tokio::net::UnixStream::connect(vm_core::SOCKET).await;
            connected.map(hyper_util::rt::TokioIo::new)
        }));
        let mut calls = wire::machine_service_client(service.await.ok()?);
        let told = calls.describe_machines(DescribeMachinesRequest {}).await;
        (told.ok()?.into_inner().version == version.to_string()).then_some(())
    };
    let up = async {
        while is_up().await.is_none() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::time::timeout(ANSWERS_WITHIN, up).await.is_ok()
}

/// Whether everything is on already as it is asked for, by the same amux.
fn is_as_chosen(config: &Config, choices: &Choices) -> Result<bool> {
    let running = running();
    let channel = choices.channel.as_ref();
    Ok(config.amounts() == choices.amounts
        && channel.is_none_or(|channel| *channel == config.channel)
        && config.image == choices.image
        && config.by_administrator == choices.by_administrator
        && command("systemctl", &["is-active", "--quiet", SERVICE]).is_ok()
        && running.exists()
        && fs::read(running)? == fs::read(&choices.amux)?)
}

/// Makes what is here what was chosen. `before` is what was decided before,
/// and none of a first setup.
async fn install(
    root: &Path,
    before: Option<Config>,
    choices: &Choices,
    said: impl Fn(&str),
) -> Result<()> {
    let disk_bytes = u64::from(choices.amounts.disk_gb) << 30;
    let memory_mib = u64::from(choices.amounts.memory_gb) << 10;
    try_machines()?;
    said("Installing what it needs");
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
    // Before the program changes, as this can fail for want of a network.
    fetch_firecracker().await?;
    place(&choices.amux, &running())?;
    let _ = command("restorecon", &["-R", PROGRAMS]);

    let config = if let Some(mut config) = before {
        mount_pool(root)?;
        config
            .give(root, memory_mib, disk_bytes)
            .map_err(|failed| match failed {
                Failed::Refused(said) => anyhow::anyhow!(said),
                Failed::Later(error) => error,
                other => anyhow::anyhow!("{other:?}"),
            })?;
        config.image.clone_from(&choices.image);
        config.by_administrator = choices.by_administrator;
        if let Some(channel) = &choices.channel {
            config.channel.clone_from(channel);
        }
        config
    } else {
        said("Setting room aside");
        if clones {
            fs::create_dir_all(root.join("store"))?;
        } else {
            clear(&root.join("pool"))?;
            make_pool(root, vm_core::first_pool(disk_bytes))?;
        }
        Config {
            memory_mib,
            disk_bytes,
            network: free_network(&command("ip", &["-4", "route", "show", "table", "all"])?)?,
            image: choices.image.clone(),
            owner: choices.owner,
            account: choices.account.clone(),
            by_administrator: choices.by_administrator,
            channel: choices.channel.clone().unwrap_or_else(|| STABLE.to_owned()),
        }
    };
    config.write(root)?;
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
TimeoutStopSec=60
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

/// Holds [`vm_core::AT_WORK`] for as long as what it answers is kept.
fn alone(root: &Path) -> Result<File> {
    fs::create_dir_all(root)?;
    set_mode(root, 0o711)?;
    let at_work = File::create(root.join(vm_core::AT_WORK))?;
    set_mode(&root.join(vm_core::AT_WORK), 0o644)?;
    // Whoever only looks whether it is held holds it for a moment too.
    for _ in 0..20 {
        if at_work.try_lock().is_ok() {
            return Ok(at_work);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    bail!("Sandboxes are being set up or turned off here already.")
}

/// Has the service that asks for it turned off. It couldn't do so itself: it
/// ends with its unit.
pub fn begin_turning_off(account: &str) -> Result<()> {
    check_programs(account)?;
    begin("amux-sandboxes-off", &running(), "--off")
}

fn begin(unit: &str, amux: &Path, what: &str) -> Result<()> {
    let amux = amux.to_str().context("a path isn't text")?;
    let run = ["--quiet", "--collect", "--unit", unit, amux];
    let asked = ["setup", "sandboxes", what, "--yes"];
    command("systemd-run", &[&run[..], &asked].concat())?;
    Ok(())
}

/// Turns it off and removes everything it made: every sandbox here with it.
pub fn turn_off() -> Result<()> {
    let root = Path::new(ROOT);
    let _at_work = alone(root)?;
    // First, so that nobody takes them for being on while they go.
    clear(&root.join(vm_core::STATE))?;
    take_away(root)?;
    Ok(clear(root)?)
}

/// Removes everything a setup makes but what is written down of it, and the
/// lock whoever does this holds: those who wait for that then ask what the
/// disk has free.
fn take_away(root: &Path) -> Result<()> {
    let _ = command("systemctl", &["disable", "--now", "--quiet", SERVICE]);
    let _ = command("systemctl", &["stop", host::SLICE]);
    host::remove_rules();
    for entry in fs::read_dir("/sys/class/net")? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.starts_with(host::TAP) {
            command("ip", &["link", "delete", &name])?;
        }
    }
    let store = root.join("store");
    let store = store.to_str().context("a path isn't text")?;
    if let Ok(device) = command("findmnt", &["-n", "-o", "SOURCE", store]) {
        command("umount", &[store])?;
        // The kernel lets go of the file with the mount on some systems.
        let _ = command("losetup", &["--detach", device.trim()]);
    }
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_name() != vm_core::STATE && entry.file_name() != vm_core::AT_WORK {
            clear(&entry.path())?;
        }
    }
    clear(Path::new(PROGRAMS))?;
    clear(Path::new(UNIT))?;
    // Of an update that was cut off.
    clear(&Before::of(Path::new(UNIT)))?;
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
/// XFS is only for a computer whose own filesystem can't clone files.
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
    let new = Path::new(PROGRAMS).join("new");
    clear(&new)?;
    fs::create_dir(&new)?;
    let file = new.join("release");
    download::<Sha256>(
        client()?.get(&url),
        &file,
        |bytes| hex(bytes) == FIRECRACKER_SHA256,
        |_| {},
    )
    .await
    .map_err(|error| match error.downcast_ref::<reqwest::Error>() {
        Some(sent) if !sent.is_status() => {
            anyhow::anyhow!("github.com couldn’t be reached: {}", error.root_cause())
        }
        _ => error,
    })?;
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
        .context("Every network sandboxes could have is in use on this computer.")
}

/// Attaches and mounts the pool, unless it is, and has what is in it be as large
/// as it is: growing it may have been cut off once the file had grown.
pub fn mount_pool(root: &Path) -> Result<()> {
    let (pool, store) = (root.join("pool"), root.join("store"));
    let store = store.to_str().context("a path isn't text")?;
    if !pool.exists() {
        return Ok(());
    }
    if command("mountpoint", &["-q", store]).is_err() {
        attach(&pool, store)?;
    }
    // What is there can be used all the same.
    if let Err(error) = fill_pool(store) {
        tracing::warn!("the pool may be smaller than its file: {error:#}");
    }
    Ok(())
}

fn attach(pool: &Path, store: &str) -> Result<()> {
    // Read and written past the computer's cache, which would hold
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

/// Has the filesystem at `store` be as large as the file it is in. It stays as
/// it is where it is so already.
fn fill_pool(store: &str) -> Result<()> {
    let device = command("findmnt", &["-n", "-o", "SOURCE", store])?;
    command("losetup", &["--set-capacity", device.trim()])?;
    command("xfs_growfs", &[store])?;
    Ok(())
}

/// How large the pool is; none where machines are on the computer's own disk.
pub fn pool_size(root: &Path) -> Option<u64> {
    Some(root.join("pool").metadata().ok()?.len())
}

/// Makes the pool larger, with everything on it in use.
pub fn grow_pool(root: &Path, to: u64) -> Result<()> {
    let (pool, store) = (root.join("pool"), root.join("store"));
    let (pool, store) = (
        pool.to_str().context("a path isn't text")?,
        store.to_str().context("a path isn't text")?,
    );
    command("fallocate", &["-l", &to.to_string(), pool])?;
    File::open(pool)?.sync_all()?;
    fill_pool(store)
}

/// Makes a pool of `bytes`, all of it taken from the computer now, as each part
/// is that it grows by ([`vm_core::pool`]): a file with holes would fail for
/// every machine at once when something else filled the disk.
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

    /// Cut off once its file had grown, a pool is as large as that however
    /// the service finds it next: mounted still, or not.
    #[test]
    fn a_pool_cut_off_as_it_grew_is_filled_when_it_is_next_mounted() {
        let root = a_folder_of_ours("pool-cut-off");
        let (bin, ran) = (root.join("bin"), root.join("ran"));
        fs::create_dir_all(&bin).unwrap();
        fs::write(root.join("pool"), "").unwrap();
        for program in ["mountpoint", "losetup", "mount", "findmnt", "xfs_growfs"] {
            let answers = match program {
                "mountpoint" => format!("[ -e {}/mounted ]", root.display()),
                "mount" => format!("touch {}/mounted", root.display()),
                "xfs_growfs" => String::new(),
                _ => "echo /dev/loop7".to_owned(),
            };
            let script = format!(
                "#!/bin/sh\necho {program} \"$1\" >> {}\n{answers}\n",
                ran.display()
            );
            fs::write(bin.join(program), script).unwrap();
            set_mode(&bin.join(program), 0o755).unwrap();
        }
        let path = std::env::var("PATH").unwrap();
        // SAFETY: each test has a process of its own, and this one no other
        // thread yet that reads it.
        unsafe { std::env::set_var("PATH", format!("{}:{path}", bin.display())) };
        let store = root.join("store").display().to_string();
        let fills = format!("findmnt -n\nlosetup --set-capacity\nxfs_growfs {store}\n");
        for first in [
            "mountpoint -q\nlosetup --find\nmount -t\n",
            "mountpoint -q\n",
        ] {
            mount_pool(&root).unwrap();
            assert_eq!(fs::read_to_string(&ran).unwrap(), format!("{first}{fills}"));
            fs::remove_file(&ran).unwrap();
        }
        clear(&root).unwrap();
    }

    /// One that can't be mounted isn't one with nothing on it.
    #[test]
    fn sandboxes_that_cannot_be_looked_for_are_not_none() {
        let root = std::env::temp_dir().join(format!("vmd-pool-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        assert!(sandboxes_in(&root).unwrap().is_empty());
        fs::write(root.join("pool"), "torn").unwrap();
        let found = sandboxes_in(&root);
        clear(&root).unwrap();
        found.unwrap_err();
    }

    /// Setting up again beside the disk of sandboxes whose settings are torn or
    /// gone ends there, and the disk stays. It would be a first setup
    /// otherwise, which fails here and takes everything away.
    #[tokio::test]
    async fn setting_up_without_the_settings_there_were_deletes_no_sandbox() {
        let root = std::env::temp_dir().join(format!("vmd-decided-{}", std::process::id()));
        let choices = Choices {
            amounts: Amounts {
                memory_gb: 4,
                disk_gb: 40,
            },
            image: "image".to_owned(),
            owner: 1000,
            account: "ada".to_owned(),
            by_administrator: false,
            amux: PathBuf::new(),
            version: Version::new(0, 11, 0),
            channel: None,
        };
        let state = |stage| State {
            owner: 1000,
            account: "ada".to_owned(),
            by_administrator: false,
            amounts: choices.amounts,
            stage,
        };
        for (torn, disk) in [(true, "pool"), (false, "pool"), (false, "store/machines")] {
            fs::create_dir_all(root.join("store")).unwrap();
            fs::write(root.join(disk), "every sandbox").unwrap();
            say(&root, &state(Stage::On)).unwrap();
            if torn {
                fs::write(root.join("config.json"), "{").unwrap();
            }
            let done = turn_on_in(&root, &choices, |_| {}).await;
            let kept = fs::read_to_string(root.join(disk));
            let says = fs::read(root.join(vm_core::STATE)).unwrap();
            clear(&root).unwrap();
            assert_eq!(kept.unwrap(), "every sandbox");
            done.unwrap_err();
            let says: State = serde_json::from_slice(&says).unwrap();
            assert_eq!(says.stage, Stage::On, "they are as they were");
        }

        // A first setup that was cut off is gone on with.
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("pool"), "half made").unwrap();
        for stage in [Stage::SettingUp, Stage::Failed("no power".to_owned())] {
            say(&root, &state(stage)).unwrap();
            assert_eq!(decided(&root).unwrap(), None);
        }
        clear(&root).unwrap();
    }

    #[test]
    fn what_was_there_before_is_all_back_with_no_room_left_on_the_disk() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = std::env::temp_dir().join(format!("vmd-before-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let inode = |path: &Path| fs::metadata(path).unwrap().ino();
        let files = [("amux", 0o755), ("config.json", 0o600)];
        let paths = files.map(|(name, _)| dir.join(name));
        for (path, (name, mode)) in paths.iter().zip(files) {
            fs::write(path, format!("the old {name}")).unwrap();
            set_mode(path, mode).unwrap();
        }
        let before = Before::keep(paths.clone()).unwrap();
        for path in &paths {
            fs::remove_file(path).unwrap();
            fs::write(path, "new").unwrap();
        }
        let copies = paths.each_ref().map(|path| inode(&Before::of(path)));
        // Nothing can be written there, as on a full disk.
        let rejected = dir.join("full/rejected");
        let newer = dir.join("newer");
        fs::write(&newer, "new").unwrap();
        let mut ran = String::new();
        let rejects = Some(Version::new(0, 12, 0));
        go_back(before, &newer, rejects, &rejected, || {
            ran = fs::read_to_string(&paths[0]).unwrap();
        });
        assert_eq!(ran, "the old amux", "it is back before it is started");
        assert!(!newer.exists() && !rejected.exists());
        let now = paths.each_ref().map(|path| inode(path));
        assert_eq!(now, copies, "putting them back needs no room");
        for (path, (name, mode)) in paths.iter().zip(files) {
            assert_eq!(fs::read_to_string(path).unwrap(), format!("the old {name}"));
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                mode
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn one_that_cannot_be_put_back_keeps_no_other_from_it() {
        let dir = std::env::temp_dir().join(format!("vmd-one-lost-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let files = ["first", "lost", "last"].map(|name| dir.join(name));
        for file in &files {
            fs::write(file, "old").unwrap();
        }
        let before = Before::keep(files.clone()).unwrap();
        for file in &files {
            fs::write(file, "new").unwrap();
        }
        fs::remove_file(Before::of(&files[1])).unwrap();
        let put = before.put_back();
        let now = files.map(|file| fs::read_to_string(file).unwrap());
        clear(&dir).unwrap();
        put.unwrap_err();
        assert_eq!(now, ["old", "new", "old"]);
    }

    /// A folder whoever runs this can write to, by a name with no link in it.
    fn a_folder_of_ours(name: &str) -> PathBuf {
        let temporary = fs::canonicalize(std::env::temp_dir()).unwrap();
        let dir = temporary.join(format!("vmd-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        set_mode(&dir, 0o777).unwrap();
        dir
    }

    #[test]
    fn a_folder_others_can_write_to_takes_no_program_of_roots() {
        programs_are_roots(Path::new("/usr/not-there/amux"), "ada").unwrap();
        let dir = a_folder_of_ours("roots");
        let refused = programs_are_roots(&dir.join("libexec/amux"), "ada");
        clear(&dir).unwrap();
        let refused = refused.unwrap_err().to_string();
        assert!(
            refused.contains(&format!("chown root: {}", dir.display())),
            "{refused}"
        );
    }

    /// Where it leads may be root's own, and whoever can change the link can
    /// have it lead elsewhere.
    #[test]
    fn a_link_on_the_way_to_the_programs_is_not_followed() {
        let dir = a_folder_of_ours("link");
        std::os::unix::fs::symlink("/usr", dir.join("local")).unwrap();
        let refused = programs_are_roots(&dir.join("local/not-there"), "ada");
        clear(&dir).unwrap();
        let refused = refused.unwrap_err().to_string();
        assert!(refused.contains("local is a link"), "{refused}");
    }

    #[test]
    fn an_amux_others_could_have_put_there_is_never_run() {
        let dir = a_folder_of_ours("planted");
        let ran = dir.join("ran");
        let planted = format!("#!/bin/sh\ntouch {}\necho amux 99.0.0\n", ran.display());
        fs::write(dir.join("amux"), planted).unwrap();
        set_mode(&dir.join("amux"), 0o755).unwrap();
        let found = installed(&dir, "ada");
        let ran = ran.exists();
        clear(&dir).unwrap();
        found.unwrap_err();
        assert!(!ran, "it was run before it was looked at");
    }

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
