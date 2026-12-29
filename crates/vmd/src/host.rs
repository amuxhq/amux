//! What a machine needs of the computer: a process of its own, a network of
//! its own, and to be on the hardware its memory was saved on.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{fs, io};

use anyhow::{Context as _, Result, bail};
use futures_util::future::BoxFuture;
use semver::Version;
use vm_core::{Pressure, Process};

use crate::image::{self, make_filesystem};
use crate::machine::{First, Host, Machine};
use crate::service::{Config, Done};
use crate::setup::{self, set_mode};
use crate::update::{self, Parts};
use crate::{firecracker, tools};

/// The user Firecracker runs as, which owns nothing else.
pub const VM_USER: &str = "amux-vm";
pub const SLICE: &str = "amuxvm.slice";
/// Every machine's network interface starts with this, and no other does.
pub const TAP: &str = "amuxvm";

/// The computers machines ask for names when this one's own can't be reached
/// from them, as a resolver on the loopback can't.
const PUBLIC_DNS: &str = "1.1.1.1";

/// The one Firecracker machines run. Another version is another file, so an
/// update doesn't pull it from under them.
pub fn firecracker() -> PathBuf {
    Path::new(crate::setup::PROGRAMS).join(format!("firecracker-{}", crate::service::FIRECRACKER))
}

/// Runs a program and answers what it printed.
pub fn command(program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("{program} could not be run"))?;
    if !output.status.success() {
        bail!(
            "{program} {}: {}",
            args.first().unwrap_or(&""),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Where a machine is on this computer. Its number is its own for as long as
/// it exists, since its memory remembers its address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// The first two numbers of the network all machines share.
    pub network: [u8; 2],
    pub number: u16,
}

/// Four addresses for each machine.
pub const PLACES: u16 = 1 << 14;

impl Place {
    fn address(self, last: u16) -> String {
        let at = self.number * 4 + last;
        let [a, b] = self.network;
        format!("{a}.{b}.{}.{}", at >> 8, at & 255)
    }

    pub fn inside(self) -> String {
        self.address(2)
    }

    pub fn outside(self) -> String {
        self.address(1)
    }

    pub fn tap(self) -> String {
        format!("{TAP}{}", self.number)
    }

    pub fn mac(self) -> String {
        let [high, low] = self.number.to_be_bytes();
        format!("06:61:6d:78:{high:02x}:{low:02x}")
    }

    fn unit(self) -> String {
        format!("amux-vm-{}.service", self.number)
    }

    /// Makes the machine's interface, shut. The address machines know this
    /// side by never changes, so that one that wakes finds it at once.
    pub fn make_network(self) -> Result<()> {
        let tap = self.tap();
        if Path::new("/sys/class/net").join(&tap).exists() {
            return Ok(());
        }
        command(
            "ip",
            &["tuntap", "add", &tap, "mode", "tap", "user", VM_USER],
        )?;
        command("ip", &["link", "set", &tap, "address", "06:61:6d:78:ff:ff"])?;
        let address = format!("{}/30", self.outside());
        command("ip", &["address", "add", &address, "dev", &tap])?;
        Ok(())
    }

    pub fn network_is_open(self) -> bool {
        let flags = Path::new("/sys/class/net").join(self.tap()).join("flags");
        fs::read_to_string(flags)
            .ok()
            .and_then(|flags| u32::from_str_radix(flags.trim().trim_start_matches("0x"), 16).ok())
            .is_some_and(|flags| flags & 1 == 1)
    }

    pub fn set_network(self, open: bool) -> Result<()> {
        let state = if open { "up" } else { "down" };
        command("ip", &["link", "set", &self.tap(), state])?;
        Ok(())
    }

    pub fn remove_network(self) {
        let _ = command("ip", &["link", "delete", &self.tap()]);
    }

    fn group(self) -> PathBuf {
        Path::new("/sys/fs/cgroup").join(SLICE).join(self.unit())
    }

    /// Its process's folder in `/proc`.
    fn process(self) -> Option<PathBuf> {
        let processes = fs::read_to_string(self.group().join("cgroup.procs")).ok()?;
        Some(Path::new("/proc").join(processes.lines().next()?))
    }

    /// What it has of the computer's memory, in MiB. Pages it only read from
    /// its memory file are not among that: the kernel takes them when it needs
    /// them.
    pub fn holds_mib(self) -> Option<u64> {
        let stat = fs::read_to_string(self.group().join("memory.stat")).ok()?;
        Some(number(&stat, "anon ")? >> 20)
    }

    /// Empties the parts of `memory`, a clone of the machine's last memory
    /// file, that it gave back since it was loaded. The next save leaves out
    /// what the process doesn't have, and what it doesn't have it either
    /// still reads from the file it loaded, or gave back.
    pub fn drop_given_back(self, memory: &Path) -> Result<()> {
        let process = self.process().context("it has no process")?;
        let maps = fs::read_to_string(process.join("maps"))?;
        let file = fs::File::options().write(true).open(memory)?;
        for part in given_back(&maps, file.metadata()?.len()) {
            os::fs::punch_hole(&file, part)?;
        }
        Ok(())
    }

    /// Whether the machine's process, or anything it left, is alive.
    pub fn is_alive(self) -> bool {
        let events = self.group().join("cgroup.events");
        fs::read_to_string(events).is_ok_and(|events| events.contains("populated 1"))
    }

    /// Starts Firecracker as a unit of its own, so that it outlives this
    /// service. It can reach its own folder, the shared images and KVM.
    pub fn spawn(
        self,
        firecracker: &Path,
        machines: &Path,
        dir: &Path,
        args: &[&str],
    ) -> Result<()> {
        let unit = format!("--unit={}", self.unit());
        let slice = format!("--slice={SLICE}");
        let user = format!("--property=User={VM_USER}");
        // As the computer goes down, the service puts it to sleep first.
        let after = format!("--property=Before={}", setup::SERVICE);
        let hidden = format!("--property=TemporaryFileSystem={}", machines.display());
        let own = format!("--property=BindPaths={}", dir.display());
        let mut all = vec![
            "--quiet",
            "--collect",
            "--service-type=exec",
            &unit,
            &slice,
            &after,
            &user,
            "--property=SupplementaryGroups=kvm",
            "--property=KillSignal=SIGKILL",
            // Firecracker finds the memory in use by asking what is present,
            // which misses what was swapped out.
            "--property=MemorySwapMax=0",
            "--property=UMask=0077",
            "--property=NoNewPrivileges=yes",
            "--property=ProtectSystem=strict",
            "--property=ProtectHome=yes",
            "--property=PrivateTmp=yes",
            "--property=DevicePolicy=closed",
            "--property=DeviceAllow=/dev/kvm rw",
            "--property=DeviceAllow=/dev/net/tun rw",
            &hidden,
            &own,
        ];
        let program = firecracker.to_str().context("a path isn't text")?;
        all.push(program);
        all.extend(args);
        command("systemd-run", &all)?;
        Ok(())
    }

    /// Ends the process, as pulling the plug would.
    pub fn end(self) -> Result<()> {
        // As the computer goes down, stopping it would wait for this service to
        // have ended.
        let how: &[&str] = match is_going_down() {
            true => &["kill", "--signal=KILL"],
            false => &["stop"],
        };
        let _ = command("systemctl", &[how, &[&*self.unit()]].concat());
        let started = Instant::now();
        while self.is_alive() {
            if started.elapsed() > Duration::from_secs(30) {
                bail!("the machine's process does not end");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }
}

/// The parts of a memory file of `size` that a process which loaded it no
/// longer reads from it, by the process's `maps`. Memory that is given back
/// is mapped anew, from no file. None where it reads from no memory file at
/// all, as one that booted: emptying what it does need would break it.
fn given_back(maps: &str, size: u64) -> Vec<Range<u64>> {
    let mut read: Vec<Range<u64>> = maps
        .lines()
        .filter_map(|line| {
            let path = line[line.find('/')?..].trim_end_matches(" (deleted)");
            if Path::new(path).file_name()? != "memory" {
                return None;
            }
            let mut fields = line.split_whitespace();
            let (start, end) = fields.next()?.split_once('-')?;
            let hex = |digits: &str| u64::from_str_radix(digits, 16).ok();
            let at = hex(fields.nth(1)?)?;
            Some(at..at + hex(end)?.checked_sub(hex(start)?)?)
        })
        .collect();
    if read.is_empty() {
        return Vec::new();
    }
    read.sort_by_key(|part| part.start);
    read.push(size..size);
    let mut done = 0;
    let mut given = Vec::new();
    for part in read {
        if part.start > done {
            given.push(done..part.start);
        }
        done = done.max(part.end);
    }
    given
}

/// The number after `name` in one of the kernel's lists of them.
fn number(list: &str, name: &str) -> Option<u64> {
    let line = list.lines().find_map(|line| line.strip_prefix(name))?;
    line.split_whitespace().next()?.parse().ok()
}

/// How many of a group's processes the kernel ended for want of memory, by the
/// group's own `memory.events`. Those of machines that are gone still count.
fn ended_in(events: &str) -> u64 {
    let count = events
        .lines()
        .find_map(|line| line.strip_prefix("oom_kill "));
    count.and_then(|count| count.parse().ok()).unwrap_or(0)
}

/// What a memory file depends on. One saved on anything else starts from
/// its disk instead.
pub fn fingerprint(firecracker: &str) -> Result<String> {
    let processor = fs::read_to_string("/proc/cpuinfo")?;
    let mut found = format!(
        "firecracker {firecracker}\n{}",
        fs::read_to_string("/proc/version")?
    );
    for line in processor.lines().take_while(|line| !line.is_empty()) {
        let name = line.split(':').next().unwrap_or_default().trim();
        if [
            "vendor_id",
            "cpu family",
            "model",
            "stepping",
            "microcode",
            "flags",
        ]
        .contains(&name)
        {
            found.push_str(line);
            found.push('\n');
        }
    }
    Ok(found)
}

/// Whether the computer is being shut down or started again.
pub fn is_going_down() -> bool {
    let said = Command::new("systemctl").arg("is-system-running").output();
    // It fails with every answer but one.
    said.is_ok_and(|said| said.stdout.trim_ascii() == b"stopping")
}

const FORWARD: &str = "/proc/sys/net/ipv4/ip_forward";

/// The name server machines ask, by what the computer itself uses now.
fn resolver_now() -> String {
    let resolvers = ["/run/systemd/resolve/resolv.conf", "/etc/resolv.conf"]
        .iter()
        .find_map(|path| fs::read_to_string(path).ok());
    resolver(&resolvers.unwrap_or_default())
}

/// What the computer lets machines do now: every rule that names them, whichever
/// firewall has it, and whether it passes anything on at all. Whatever starts a
/// firewall anew takes other programs' rules away with its own.
fn rules_now() -> String {
    let nft = command("nft", &["--stateless", "list", "ruleset"]);
    let iptables = command("iptables", &["-w", "-S", "FORWARD"]);
    let forwards = fs::read_to_string(FORWARD);
    let all = [nft.unwrap_or_default(), iptables.unwrap_or_default()].concat();
    let theirs = all.lines().filter(|line| line.contains(TAP));
    let theirs: Vec<&str> = theirs.map(str::trim).collect();
    format!("{}{}", forwards.unwrap_or_default(), theirs.join("\n"))
}

/// Lets machines out to the internet and nowhere else: not to this computer,
/// not to the network it is on, and not to each other. The computer may reach
/// them. Names they ask `resolver` for.
fn set_rules(network: [u8; 2], resolver: &str) -> Result<()> {
    fs::write(FORWARD, "1")?;
    let mut nft = Command::new("nft")
        .args(["-f", "-"])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("nft could not be run")?;
    std::io::Write::write_all(
        &mut nft.stdin.take().context("no pipe")?,
        rules(network, resolver).as_bytes(),
    )?;
    let output = nft.wait_with_output()?;
    if !output.status.success() {
        bail!("nft: {}", String::from_utf8_lossy(&output.stderr));
    }
    let_through_other_firewalls();
    Ok(())
}

/// A packet has to be let through by every firewall there is. Docker and ufw
/// drop what they don't know, and firewalld refuses it.
fn let_through_other_firewalls() {
    let any = format!("{TAP}+");
    for way in ["-i", "-o"] {
        let rule = ["FORWARD", way, &any, "-j", "ACCEPT"];
        let with = |action: &'static str| [&["-w", action][..], &rule[..]].concat();
        if command("iptables", &with("-C")).is_err() {
            let _ = command("iptables", &with("-I"));
        }
    }
    if command("firewall-cmd", &["--state"]).is_ok() {
        let _ = command(
            "firewall-cmd",
            &["--zone=trusted", &format!("--add-interface={any}")],
        );
    }
}

pub fn remove_rules() {
    let _ = command("nft", &["delete", "table", "inet", TAP]);
    let any = format!("{TAP}+");
    for way in ["-i", "-o"] {
        let _ = command(
            "iptables",
            &["-w", "-D", "FORWARD", way, &any, "-j", "ACCEPT"],
        );
    }
    let _ = command(
        "firewall-cmd",
        &["--zone=trusted", &format!("--remove-interface={any}")],
    );
}

/// The first name server a machine can reach through this one.
fn resolver(resolv_conf: &str) -> String {
    resolv_conf
        .lines()
        .filter_map(|line| line.trim().strip_prefix("nameserver"))
        .filter_map(|address| address.trim().parse::<std::net::Ipv4Addr>().ok())
        .find(|address| !address.is_loopback())
        .map_or(PUBLIC_DNS.to_owned(), |address| address.to_string())
}

fn rules([a, b]: [u8; 2], resolver: &str) -> String {
    format!(
        r#"table inet {TAP}
delete table inet {TAP}
table inet {TAP} {{
  chain names {{
    type nat hook prerouting priority dstnat; policy accept;
    iifname "{TAP}*" ip daddr {a}.{b}.0.0/16 meta l4proto {{ tcp, udp }} th dport 53 dnat ip to {resolver}
  }}
  chain out {{
    type nat hook postrouting priority srcnat; policy accept;
    ip saddr {a}.{b}.0.0/16 oifname != "{TAP}*" masquerade
  }}
  chain through {{
    type filter hook forward priority filter - 10; policy accept;
    iifname "{TAP}*" jump from
    oifname "{TAP}*" ct state established,related accept
    oifname "{TAP}*" drop
  }}
  chain here {{
    type filter hook input priority filter - 10; policy accept;
    iifname "{TAP}*" ct state established,related accept
    iifname "{TAP}*" ct status dnat accept
    iifname "{TAP}*" drop
  }}
  chain from {{
    ip saddr != {a}.{b}.0.0/16 drop
    meta nfproto != ipv4 drop
    ct state established,related accept
    ct status dnat accept
    ip daddr {{ 0.0.0.0/8, 10.0.0.0/8, 100.64.0.0/10, 127.0.0.0/8, 169.254.0.0/16, 172.16.0.0/12, 192.168.0.0/16, 224.0.0.0/3 }} drop
  }}
}}
"#
    )
}

/// A Linux computer, as machines see it.
pub struct Computer {
    pub network: [u8; 2],
    pub firecracker: PathBuf,
    pub machines: PathBuf,
    /// Firecracker's user and group.
    pub user: (u32, u32),
    pub net: Mutex<Net>,
}

/// What machines were last given of the computer's network.
#[derive(Default)]
pub struct Net {
    resolver: String,
    /// The rules there were once theirs were set.
    rules: String,
}

impl Net {
    /// Sets what machines need of the computer's network, unless it is as this
    /// last left it: a laptop is taken to another network, and other programs
    /// set the firewall up anew.
    fn keep(&mut self, network: [u8; 2]) -> Result<()> {
        let resolver = resolver_now();
        if self.resolver == resolver && self.rules == rules_now() {
            return Ok(());
        }
        set_rules(network, &resolver)?;
        tracing::info!(resolver, "set the machines' network");
        *self = Net {
            resolver,
            rules: rules_now(),
        };
        Ok(())
    }
}

impl Computer {
    /// Has this computer ready to run what is in `store`.
    pub fn ready(store: &Path, network: [u8; 2]) -> Result<Self> {
        // Firecracker's user passes through these to its own machine's
        // folder, and can list neither.
        let machines = store.join("machines");
        set_mode(store, 0o711)?;
        set_mode(&machines, 0o711)?;
        set_of_slice(&["CPUWeight=20"])?;
        let mut net = Net::default();
        net.keep(network)?;
        let id = |flag| command("id", &[flag, VM_USER]);
        Ok(Computer {
            network,
            firecracker: firecracker(),
            machines,
            user: (id("-u")?.trim().parse()?, id("-g")?.trim().parse()?),
            net: Mutex::new(net),
        })
    }

    fn place(&self, machine: &Machine) -> Place {
        Place {
            network: self.network,
            number: machine.number,
        }
    }
}

impl Host for Computer {
    fn address(&self, machine: &Machine) -> String {
        self.place(machine).inside()
    }

    fn is_alive(&self, machine: &Machine) -> bool {
        self.place(machine).is_alive()
    }

    fn spawn(&self, machine: &Machine, first: First<'_>) -> Result<()> {
        let place = self.place(machine);
        place.make_network()?;
        let (api, config) = (machine.file("api"), machine.file("boot.json"));
        let mut args = vec!["--api-sock", text(&api)?];
        if let First::Boot(made) = first {
            fs::write(
                &config,
                firecracker::boot_config(machine, place, made).to_string(),
            )?;
            self.hand_over(&config)?;
            args.extend(["--config-file", text(&config)?]);
        }
        place.spawn(&self.firecracker, &self.machines, &machine.dir, &args)
    }

    fn end(&self, machine: &Machine) -> Result<()> {
        self.place(machine).end()
    }

    fn state(&self, machine: &Machine) -> Result<Process> {
        firecracker::state(&machine.file("api"))
    }

    fn set_running(&self, machine: &Machine, running: bool) -> Result<()> {
        firecracker::set_running(&machine.file("api"), running)
    }

    fn save(&self, machine: &Machine, folder: &Path) -> Result<()> {
        let (state, memory) = (folder.join("state"), folder.join("memory"));
        firecracker::save(&machine.file("api"), &state, &memory)
    }

    fn load(&self, machine: &Machine, folder: &Path) -> Result<()> {
        let (state, memory) = (folder.join("state"), folder.join("memory"));
        firecracker::load(&machine.file("api"), &state, &memory)
    }

    fn held_mib(&self, machine: &Machine) -> Option<u64> {
        self.place(machine).holds_mib()
    }

    fn before_save(&self, machine: &Machine, memory: &Path) -> Result<()> {
        self.place(machine).drop_given_back(memory)
    }

    fn network_is_open(&self, machine: &Machine) -> bool {
        self.place(machine).network_is_open()
    }

    fn set_network(&self, machine: &Machine, open: bool) -> Result<()> {
        self.place(machine).set_network(open)
    }

    fn forget(&self, machine: &Machine) {
        self.place(machine).remove_network();
    }

    fn hand_over(&self, path: &Path) -> io::Result<()> {
        set_mode(path, if path.is_dir() { 0o700 } else { 0o600 })?;
        std::os::unix::fs::chown(path, Some(self.user.0), Some(self.user.1))
    }

    fn keep_network(&self) -> Result<()> {
        let mut net = self.net.lock().unwrap_or_else(PoisonError::into_inner);
        net.keep(self.network)
    }

    fn free_memory(&self) -> Result<(u64, Pressure)> {
        let free = number(&fs::read_to_string("/proc/meminfo")?, "MemAvailable:");
        let free = free.context("how much memory is free")?;
        Ok((free / 1024, Pressure::None))
    }

    /// Past the first of these the kernel slows them down and takes what they
    /// can do without, and past the second it ends one of them. Without that
    /// it would choose among all that runs here.
    fn hold_to(&self, mib: u64) -> Result<()> {
        let (high, most) = (mib, mib + 1024);
        set_of_slice(&[
            &format!("MemoryHigh={high}M"),
            &format!("MemoryMax={most}M"),
        ])
    }

    fn image<'a>(
        &'a self,
        images: &'a Path,
        name: &'a str,
        downloaded: &'a (dyn Fn(Option<u32>) + Send + Sync),
    ) -> BoxFuture<'a, Result<PathBuf>> {
        Box::pin(image::ready(images, name, downloaded))
    }

    fn tools<'a>(&'a self, tools: &'a Path, _: &'a Path) -> BoxFuture<'a, Result<PathBuf>> {
        Box::pin(async move {
            let amux = std::env::current_exe()?;
            let make = |from: &Path, disk: &Path, mib| {
                make_filesystem(from, disk, &format!("{mib}M"), tools::LABEL)
            };
            tools::ready(tools, &amux, &tools::X86_64, make).await
        })
    }

    fn ended_for_memory(&self) -> u64 {
        // There is no such group until the first machine starts.
        let events = fs::read_to_string(format!("/sys/fs/cgroup/{SLICE}/memory.events"));
        ended_in(&events.unwrap_or_default())
    }

    fn take_up<'a>(
        &'a self,
        version: &'a Version,
        config: &'a Config,
        parts: Parts,
    ) -> BoxFuture<'a, Done<()>> {
        Box::pin(update::take_up(version, config, parts))
    }

    fn begin_turning_off(&self, _: &Path, account: &str) -> Result<()> {
        setup::begin_turning_off(account)
    }
}

/// Sets what all machines have together, until the computer restarts.
fn set_of_slice(properties: &[&str]) -> Result<()> {
    let set = ["set-property", "--runtime", SLICE];
    command("systemctl", &[&set[..], properties].concat())?;
    Ok(())
}

fn text(path: &Path) -> Result<&str> {
    path.to_str().context("a path isn't text")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_place_is_still_inside_its_network() {
        let place = Place {
            network: [10, 213],
            number: PLACES - 1,
        };
        assert_eq!(place.inside(), "10.213.255.254");
        assert_eq!(place.outside(), "10.213.255.253");
        assert!(place.tap().len() < 16, "the kernel's limit on a name");
    }

    /// As Linux writes it: 3 GB below the gap for devices and 1 GB above, with
    /// two parts given back, one of them the end of the lower 3 GB.
    #[test]
    fn only_what_is_read_from_no_file_any_more_was_given_back() {
        const GB: u64 = 1 << 30;
        let maps = "\
55d0c0a00000-55d0c0c00000 r-xp 00001000 fd:01 1234  /usr/lib/amuxvm/firecracker-1.19.0
7f0000000000-7f0040000000 rw-p 00000000 07:00 99    /var/lib/amuxvm/store/machines/a/memory/memory (deleted)
7f0040000000-7f0080000000 rw-p 00000000 00:00 0
7f0080000000-7f00b0000000 rw-p 80000000 07:00 99    /memory/memory (deleted)
7f00b0000000-7f00c0000000 rw-p 00000000 00:00 0
7f0100000000-7f0140000000 rw-p c0000000 07:00 99    /memory/memory
7ffc00000000-7ffc00021000 rw-p 00000000 00:00 0     [stack]
";
        let given = given_back(maps, 4 * GB);
        assert_eq!(given, [GB..2 * GB, 0xb000_0000..3 * GB]);
        let booted = maps.replace("/memory", "/other");
        assert!(given_back(&booted, 4 * GB).is_empty());
    }

    #[test]
    fn what_the_kernel_ended_is_counted_once_and_not_what_it_considered() {
        let events = "low 0\nhigh 0\nmax 14\noom 3\noom_kill 2\noom_group_kill 1\n";
        assert_eq!(ended_in(events), 2);
        assert_eq!(ended_in(""), 0);
    }

    #[test]
    fn a_resolver_on_the_loopback_is_passed_over() {
        let both = "# made\nnameserver 127.0.0.53\nnameserver ::1\nnameserver 192.168.1.1\n";
        assert_eq!(resolver(both), "192.168.1.1");
        assert_eq!(resolver("nameserver 127.0.0.1\n"), PUBLIC_DNS);
    }
}
