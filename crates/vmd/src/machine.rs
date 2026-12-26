//! One machine: its files, its process, and carrying out the steps
//! `vm-core` picks.
//!
//! ```text
//! machines/<name>/
//!   made.json      how it was asked for, and its number on this server
//!   disk           the whole disk, a clone of an image's or a copy's
//!   kernel         what it boots, which its disk has the modules of
//!   disk.before    the disk as it was before a wake that isn't over
//!   tools          the disk amux and the agents are on, as it was at boot
//!   memory/        what it slept with: memory, state, made-on, used
//!   api, vsock     the running process's sockets
//! ```

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context as _, Result, bail};
use os::fs::{clone_file, exchange, sync_dir, write_durably};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest as _, Sha256};
use vm_core::{Answer, Memory, Process, Seen, Step, Want};

use crate::host::Place;
use crate::{firecracker, guest};

/// A machine that was loaded answers in under a second, unless a busy server
/// or a slow disk is late with its memory. Giving up costs its programs.
const WAKES_WITHIN: Duration = Duration::from_secs(30);
/// A disk to check, or a server busy with others, makes a start slow.
const STARTS_WITHIN: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub cpus: u32,
    pub memory_mib: u32,
}

/// How a machine was asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    pub number: u16,
    /// The copy it started from, or none for the plain image.
    pub copy: Option<String>,
    /// As it was asked for, so that asking again can be told from asking
    /// for something else.
    pub asked: Size,
    /// What it starts with next.
    pub size: Size,
    pub at_ms: i64,
    /// Where the profile that has it takes links.
    pub links_to: Option<PathBuf>,
}

/// What every machine on this server shares.
#[derive(Clone, Debug)]
pub struct Shared {
    pub machines: PathBuf,
    pub network: [u8; 2],
    pub firecracker: PathBuf,
    /// The server as a memory file depends on it ([`crate::host::fingerprint`]).
    pub fingerprint: String,
    /// Firecracker's user and group.
    pub user: (u32, u32),
}

pub struct Machine {
    pub name: String,
    pub dir: PathBuf,
    pub place: Place,
}

impl Machine {
    pub fn open(shared: &Shared, name: &str) -> Result<(Machine, Made)> {
        let dir = shared.machines.join(name);
        let made: Made = serde_json::from_slice(&fs::read(dir.join("made.json"))?)?;
        let place = Place {
            network: shared.network,
            number: made.number,
        };
        let name = name.to_owned();
        Ok((Machine { name, dir, place }, made))
    }

    /// Makes a machine whole or not at all, from the disk and kernel in the
    /// folder `from`.
    pub fn make(shared: &Shared, name: &str, made: &Made, from: &Path) -> Result<Machine> {
        let new = shared.machines.join(format!(".new-{name}"));
        clear(&new)?;
        fs::create_dir(&new)?;
        clone_file(&from.join("disk"), &new.join("disk"))
            .context("the disk could not be cloned")?;
        fs::hard_link(from.join("kernel"), new.join("kernel"))?;
        write_durably(&new.join("made.json"), &serde_json::to_vec(made)?)?;
        for own in [&new, &new.join("disk")] {
            shared.hand_over(own)?;
        }
        File::open(new.join("disk"))?.sync_all()?;
        sync_dir(&new)?;
        fs::rename(&new, shared.machines.join(name))?;
        sync_dir(&shared.machines)?;
        Ok(Machine::open(shared, name)?.0)
    }

    pub fn write_made(&self, made: &Made) -> Result<()> {
        Ok(write_durably(
            &self.dir.join("made.json"),
            &serde_json::to_vec(made)?,
        )?)
    }

    /// Has it start with what `made` says from now on. Its memory is of the
    /// size it had, and goes first: cut off in between, it starts from its
    /// disk at that size, and is asked again.
    pub fn resize(&self, made: &Made) -> Result<()> {
        self.drop_memory()?;
        self.write_made(made)
    }

    /// Has it start from its disk next. Its memory goes whole or not at all.
    pub fn drop_memory(&self) -> Result<()> {
        let old = self.file("memory.old");
        clear(&old)?;
        match fs::rename(self.file("memory"), &old) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            moved => moved?,
        }
        sync_dir(&self.dir)?;
        Ok(clear(&old)?)
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    pub fn has_disk(&self) -> bool {
        self.file("disk").exists() || self.file("disk.before").exists()
    }

    pub fn memory(&self) -> Memory {
        let memory = self.file("memory");
        if !memory.exists() {
            Memory::None
        } else if memory.join("used").exists() {
            Memory::Used
        } else {
            Memory::Ready
        }
    }

    /// When it went to sleep and the bytes its memory takes, for one that
    /// sleeps with its memory.
    pub fn asleep_with(&self) -> Option<(SystemTime, u64)> {
        use std::os::unix::fs::MetadataExt as _;

        if self.memory() != Memory::Ready || self.place.is_alive() {
            return None;
        }
        let meta = fs::metadata(self.file("memory/memory")).ok()?;
        Some((meta.modified().ok()?, meta.blocks() * 512))
    }

    pub fn process(&self) -> Result<Process> {
        if !self.place.is_alive() {
            return Ok(Process::None);
        }
        match firecracker::state(&self.file("api")) {
            Ok(state) => Ok(state),
            // It ended while it was asked, or it is no use to anyone.
            Err(_) => {
                self.place.end()?;
                Ok(Process::None)
            }
        }
    }

    /// Looks at everything the next step depends on. `asked` is when this
    /// machine was first seen running and not answering.
    pub fn look(
        &self,
        shared: &Shared,
        asked: &mut Option<Instant>,
        failed: Option<Step>,
    ) -> Result<Seen> {
        let process = self.process()?;
        let before = self.file("disk.before").exists();
        let answer = if process != Process::Running {
            *asked = None;
            Answer::NotYet
        } else if guest::answers(&self.file("vsock")) {
            *asked = None;
            Answer::Yes
        } else {
            let within = if before { WAKES_WITHIN } else { STARTS_WITHIN };
            if asked.get_or_insert_with(Instant::now).elapsed() > within {
                Answer::TooLate
            } else {
                Answer::NotYet
            }
        };
        Ok(Seen {
            process,
            memory: self.memory(),
            fits: fs::read_to_string(self.file("memory/made-on"))
                .is_ok_and(|on| on == shared.fingerprint),
            before,
            network: self.place.network_is_open(),
            answer,
            failed,
        })
    }

    pub fn take(
        &self,
        step: Step,
        shared: &Shared,
        made: &Made,
        tools: Option<&Path>,
    ) -> Result<()> {
        let disk = self.file("disk");
        let before = self.file("disk.before");
        let memory = self.file("memory");
        let api = self.file("api");
        match step {
            Step::KeepDisk => {
                let new = self.file("disk.new");
                clear(&new)?;
                clone_file(&disk, &new)?;
                shared.hand_over(&new)?;
                fs::rename(&new, &before)?;
                sync_dir(&self.dir)?;
            }
            Step::PutDiskBack => {
                fs::rename(&before, &disk)?;
                sync_dir(&self.dir)?;
            }
            Step::DropKept => {
                fs::remove_file(&before)?;
                sync_dir(&self.dir)?;
            }
            Step::DropMemory => self.drop_memory()?,
            Step::Boot => {
                let own = self.file("tools");
                // A server that has only just started may still be looking for
                // a newer one: the machine keeps the one it has.
                if let Some(tools) = tools {
                    clear(&own)?;
                    fs::hard_link(tools, &own)?;
                }
                let config = self.file("boot.json");
                fs::write(&config, self.boot_config(made).to_string())?;
                shared.hand_over(&config)?;
                self.spawn(shared, &["--config-file", text(&config)?])?;
            }
            Step::Spawn => self.spawn(shared, &[])?,
            Step::MarkUsed => {
                File::create(memory.join("used"))?.sync_all()?;
                sync_dir(&memory)?;
            }
            Step::Load => {
                firecracker::load(&api, &memory.join("state"), &memory.join("memory"))?;
            }
            Step::OpenNetwork => self.place.set_network(true)?,
            Step::ShutNetwork => self.place.set_network(false)?,
            Step::Wait => std::thread::sleep(Duration::from_millis(20)),
            Step::Pause => {
                // Its memory and its disk are of one moment either way. This
                // is for a start from the disk alone.
                if let Err(error) = guest::freeze(&self.file("vsock")) {
                    tracing::warn!(machine = self.name, "not frozen: {error:#}");
                }
                firecracker::set_running(&api, false)?;
            }
            Step::Resume => firecracker::set_running(&api, true)?,
            Step::Save => self.save(shared)?,
            Step::End => self.place.end()?,
        }
        Ok(())
    }

    fn spawn(&self, shared: &Shared, more: &[&str]) -> Result<()> {
        for socket in ["api", "vsock"] {
            clear(&self.file(socket))?;
        }
        self.place.make_network()?;
        let api = self.file("api");
        let args = [&["--api-sock", text(&api)?][..], more].concat();
        self.place
            .spawn(&shared.firecracker, &shared.machines, &self.dir, &args)
    }

    /// Writes the memory beside the last one and swaps the two. The new one
    /// starts as a clone of the last, because a machine that was loaded only
    /// has the pages it touched since.
    fn save(&self, shared: &Shared) -> Result<()> {
        let memory = self.file("memory");
        let new = self.file("memory.new");
        clear(&new)?;
        fs::create_dir(&new)?;
        shared.hand_over(&new)?;
        let had = memory.exists();
        if had {
            clone_file(&memory.join("memory"), &new.join("memory"))?;
            shared.hand_over(&new.join("memory"))?;
        }
        let saved = firecracker::save(&self.file("api"), &new.join("state"), &new.join("memory"));
        if let Err(error) = saved {
            clear(&new)?;
            return Err(error);
        }
        write_durably(&new.join("made-on"), shared.fingerprint.as_bytes())?;
        File::open(self.file("disk"))?.sync_all()?;
        sync_dir(&new)?;
        if had {
            exchange(&new, &memory)?;
        } else {
            fs::rename(&new, &memory)?;
        }
        sync_dir(&self.dir)?;
        // The running process still has the last file open, and is about to
        // end.
        Ok(clear(&new)?)
    }

    fn boot_config(&self, made: &Made) -> serde_json::Value {
        let id: String = Sha256::digest(self.name.as_bytes())[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let (inside, outside) = (self.place.inside(), self.place.outside());
        let name = &self.name;
        let args = format!(
            "root=/dev/vda rw console=ttyS0 quiet loglevel=3 reboot=k panic=1 net.ifnames=0 \
             systemd.show_status=no systemd.hostname={name} systemd.machine_id={id} \
             ip={inside}::{outside}:255.255.255.252:{name}:eth0:none:{outside}"
        );
        let drive = |id: &str, own: bool| {
            json!({
                "drive_id": id,
                "path_on_host": self.file(id),
                "is_root_device": own,
                "is_read_only": !own,
                // Without this the machine's flushes are ignored, and a power
                // cut loses what a database had made sure of.
                "cache_type": "Writeback",
                // Files deleted inside give their room back.
                "discard": own,
            })
        };
        json!({
            "boot-source": { "kernel_image_path": self.file("kernel"), "boot_args": args },
            "machine-config": {
                "vcpu_count": made.size.cpus,
                "mem_size_mib": made.size.memory_mib,
            },
            "drives": [drive("disk", true), drive("tools", false)],
            "network-interfaces": [{
                "iface_id": "eth0",
                "guest_mac": self.place.mac(),
                "host_dev_name": self.place.tap(),
            }],
            "vsock": { "guest_cid": 3, "uds_path": self.file("vsock") },
        })
    }

    /// Clones the machine's disk, awake or asleep, for others to start from.
    pub fn copy_to(&self, copies: &Path, name: &str) -> Result<()> {
        let new = copies.join(format!(".new-{name}"));
        clear(&new)?;
        fs::create_dir_all(&new)?;
        let running = self.process()? == Process::Running;
        if running {
            guest::freeze(&self.file("vsock"))?;
        }
        let cloned = clone_file(&self.file("disk"), &new.join("disk"));
        // It undoes its own freeze if this doesn't reach it.
        if running {
            guest::answers(&self.file("vsock"));
        }
        cloned?;
        fs::hard_link(self.file("kernel"), new.join("kernel"))?;
        File::open(new.join("disk"))?.sync_all()?;
        sync_dir(&new)?;
        fs::rename(&new, copies.join(name))?;
        Ok(sync_dir(copies)?)
    }

    /// Deletes the machine, whatever it is doing.
    pub fn delete(&self, shared: &Shared) -> Result<()> {
        self.place.end()?;
        self.place.remove_network();
        let gone = shared.machines.join(format!(".gone-{}", self.name));
        clear(&gone)?;
        fs::rename(&self.dir, &gone)?;
        sync_dir(&shared.machines)?;
        Ok(clear(&gone)?)
    }
}

impl Shared {
    /// Gives a file to Firecracker's user, and to nobody else.
    pub fn hand_over(&self, path: &Path) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt as _;

        let mode = if path.is_dir() { 0o700 } else { 0o600 };
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
        std::os::unix::fs::chown(path, Some(self.user.0), Some(self.user.1))
    }
}

fn text(path: &Path) -> Result<&str> {
    path.to_str().context("a path isn't text")
}

/// Removes a file or a folder, or nothing where there is none.
pub fn clear(path: &Path) -> io::Result<()> {
    let removed = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    match removed {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Carries a machine to what `want` says until it is there, or says why it
/// can't be.
pub fn drive(
    machine: &Machine,
    shared: &Shared,
    made: &Made,
    tools: Option<&Path>,
    want: impl Fn() -> Want,
    may_start: impl Fn() -> Result<()>,
) -> Result<()> {
    let mut asked = None;
    let mut failed = None;
    let mut booted = false;
    let mut allowed = false;
    loop {
        let seen = machine.look(shared, &mut asked, failed)?;
        let Some(step) = vm_core::next(want(), &seen) else {
            return Ok(());
        };
        if !allowed && seen.process == Process::None && want() == Want::Awake {
            may_start()?;
            allowed = true;
        }
        if step == Step::Boot && std::mem::replace(&mut booted, true) {
            bail!("the machine does not start");
        }
        if step != Step::Wait {
            tracing::debug!(machine = machine.name, ?step, "step");
        }
        match machine.take(step, shared, made, tools) {
            Ok(()) => failed = None,
            Err(error) if matches!(step, Step::Load | Step::Save | Step::Pause) => {
                tracing::warn!(machine = machine.name, ?step, "{error:#}");
                failed = Some(step);
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever stops a change of size, the memory of the old one is never
    /// there with the new one written down: it would wake with more than is
    /// counted.
    #[test]
    fn a_change_of_size_cut_off_leaves_no_memory_of_another() {
        let dir = std::env::temp_dir().join(format!("vmd-size-{}", std::process::id()));
        clear(&dir).unwrap();
        fs::create_dir_all(dir.join("memory")).unwrap();
        let machine = Machine {
            name: "one".into(),
            dir: dir.clone(),
            place: Place {
                network: [10, 213],
                number: 0,
            },
        };
        let size = |memory_mib| Size {
            cpus: 2,
            memory_mib,
        };
        let mut made = Made {
            number: 0,
            copy: None,
            asked: size(8192),
            size: size(4096),
            at_ms: 0,
            links_to: None,
        };
        // It can't be written over a folder.
        fs::create_dir_all(dir.join("made.json/in-the-way")).unwrap();
        assert_eq!(machine.memory(), Memory::Ready);
        machine.resize(&made).unwrap_err();
        assert_eq!(machine.memory(), Memory::None);

        clear(&dir.join("made.json")).unwrap();
        made.size = size(2048);
        machine.resize(&made).unwrap();
        let written = fs::read(dir.join("made.json")).unwrap();
        assert_eq!(serde_json::from_slice::<Made>(&written).unwrap(), made);
        clear(&dir).unwrap();
    }
}
