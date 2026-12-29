//! Whether a computer can hold sandboxes, what to offer them of it, and what is
//! written down for everybody on it once somebody asked for them.
//!
//! All of it is told from what anybody may read there, so a person sees what
//! would come of it before they are asked to let root do it.

use serde::{Deserialize, Serialize};

const GIB: u64 = 1 << 30;
/// Less than this starts none.
pub const LEAST_MEMORY_GB: u32 = 2;
pub const LEAST_DISK_GB: u32 = 20;

/// Everything of a sandbox computer's is in here, below what anybody may read.
pub const ROOT: &str = "/var/lib/amuxvm";

/// Locked, in there, by whoever is setting them up.
pub const AT_WORK: &str = "setup.lock";
/// The file there that [`State`] is in.
pub const STATE: &str = "state.json";

/// What was found on a computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Computer {
    /// It is a Mac, and what is only asked of Linux doesn't matter.
    pub mac: Option<Mac>,
    pub is_x86_64: bool,
    pub is_container: bool,
    pub has_systemd: bool,
    pub has_cgroup_2: bool,
    /// Its processor says that it runs virtual machines.
    pub runs_machines: bool,
    /// It is one itself, on somebody else's computer more often than not.
    pub is_a_machine: bool,
    pub all_memory_mib: u64,
    pub free_disk: u64,
    /// This build of amux names a sandbox image to start machines from.
    pub has_image: bool,
}

/// What only a Mac is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mac {
    pub is_apple_silicon: bool,
    /// Its macOS has all that machines are made of: 15 is the first.
    pub is_new_enough: bool,
}

impl Computer {
    /// Reads what `/proc/cpuinfo` and `/proc/meminfo` say into the rest.
    pub fn reading(self, processor: &str, memory: &str) -> Self {
        let flags = processor.lines().find(|line| line.starts_with("flags"));
        let has = |flag: &str| {
            let mut flags = flags.into_iter().flat_map(str::split_whitespace);
            flags.any(|at| at == flag)
        };
        let mib = |name: &str| {
            let line = memory.lines().find_map(|line| line.strip_prefix(name));
            let kib = line.and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok());
            kib.unwrap_or(0) / 1024
        };
        Computer {
            runs_machines: has("vmx") || has("svm"),
            is_a_machine: has("hypervisor"),
            all_memory_mib: mib("MemTotal:"),
            ..self
        }
    }

    /// The first thing in the way of sandboxes here, as a sentence for the
    /// person. What only root can find out, that virtual machines are turned
    /// off in the firmware, may still come after it.
    pub fn obstacle(&self) -> Option<String> {
        let offer = self.suggest();
        let system = match self.mac {
            Some(mac) => self.macs_obstacle(mac),
            None => self.linuxes_obstacle(),
        };
        Some(match () {
            () if system.is_some() => return system,
            () if offer.memory_gb < LEAST_MEMORY_GB => format!(
                "It has {} GB of memory, and sandboxes need 8 GB",
                whole_gb(self.all_memory_mib)
            ),
            () if offer.disk_gb < LEAST_DISK_GB => format!(
                "It has {} GB of disk free, and sandboxes need 40 GB",
                self.free_disk / GIB
            ),
            () if !self.has_image => "This build of amux has no sandbox image".to_owned(),
            () => return None,
        })
    }

    fn macs_obstacle(&self, mac: Mac) -> Option<String> {
        Some(match () {
            () if !mac.is_apple_silicon => "It needs a Mac with Apple silicon".to_owned(),
            () if !mac.is_new_enough => "It needs macOS 15 or later".to_owned(),
            () if !self.runs_machines => {
                "It’s a virtual machine itself, and they need a whole Mac".to_owned()
            }
            () => return None,
        })
    }

    fn linuxes_obstacle(&self) -> Option<String> {
        Some(match () {
            () if !self.is_x86_64 => "It needs an x86-64 processor for now".to_owned(),
            () if self.is_container => "It’s a container, and they need a whole machine".to_owned(),
            () if !self.has_systemd => "It doesn’t run systemd".to_owned(),
            () if !self.has_cgroup_2 => {
                "Its Linux is too old. Ubuntu 22.04, Debian 11 or Fedora 31 are new enough"
                    .to_owned()
            }
            () if !self.runs_machines && self.is_a_machine => {
                "The company you rent it from would have to allow virtual machines in it".to_owned()
            }
            () if !self.runs_machines => {
                "Its processor doesn’t offer virtual machines. That may be turned off in its \
                 firmware settings"
                    .to_owned()
            }
            () => return None,
        })
    }

    /// What to offer someone turning this on. It goes by what the computer
    /// has: sandboxes take only what they use, and what is free now says
    /// little about tomorrow. It never comes to more than half of the disk
    /// that is free.
    pub fn suggest(&self) -> Amounts {
        let all = whole_gb(self.all_memory_mib);
        let (memory_gb, disk_gb) = match all {
            0..32 => (all * 3 / 8, 60),
            32..64 => (all / 2, 100),
            _ => (all / 2, 200),
        };
        let half = (self.free_disk / 2 / GIB) as u32 / 10 * 10;
        Amounts {
            memory_gb,
            disk_gb: disk_gb.min(half),
        }
    }
}

/// The memory a computer was sold with. Its system says a little less, for
/// what the hardware keeps.
fn whole_gb(mib: u64) -> u32 {
    (mib.div_ceil(1024) as u32).next_multiple_of(4)
}

/// The sizes one sandbox may have where sandboxes have `given_gb` between
/// them, smallest first, and which of them is the usual one on a computer
/// with `all_mib` of memory.
pub fn sizes(given_gb: u32, all_mib: u64) -> (Vec<u32>, u32) {
    let given = given_gb.max(LEAST_MEMORY_GB);
    let doubles = (1..).map(|power| 1 << power).take_while(|gb| *gb < given);
    let sizes = doubles.chain([given]).collect();
    let usual = if whole_gb(all_mib) <= 16 { 4 } else { 8 };
    (sizes, usual.min(given))
}

/// What a person allows all the sandboxes on a computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Amounts {
    /// What all awake ones may have between them.
    pub memory_gb: u32,
    pub disk_gb: u32,
}

impl Amounts {
    /// Why a computer doesn't give these, where sandboxes were given `had_gb` of
    /// its disk before.
    pub fn refused(self, computer: &Computer, had_gb: u32) -> Option<String> {
        let all = (computer.all_memory_mib / 1024) as u32;
        let free = (computer.free_disk / GIB) as u32;
        let it = computer.mac.map_or("computer", |_| "Mac");
        Some(match () {
            () if self.memory_gb < LEAST_MEMORY_GB => {
                format!("Sandboxes need at least {LEAST_MEMORY_GB} GB of memory.")
            }
            () if self.disk_gb < LEAST_DISK_GB => {
                format!("Sandboxes need at least {LEAST_DISK_GB} GB of disk.")
            }
            () if self.memory_gb > all => format!("This {it} has {all} GB of memory."),
            () if self.disk_gb > had_gb && self.disk_gb >= free + had_gb => {
                format!("This {it} has {free} GB of disk free.")
            }
            () => return None,
        })
    }
}

/// What somebody who is an administrator of a computer runs there to have it
/// hold sandboxes for `account`, or changes what those may have with. It
/// brings an amux of its own: the account's copy could have been changed by
/// the agents that account runs.
pub fn administrators_command(account: &str, amounts: Amounts) -> String {
    let Amounts { memory_gb, disk_gb } = amounts;
    format!(
        "curl -fsSL https://amux.sh/install | sudo sh -s -- sandboxes --for {account} \
         --memory {memory_gb} --disk {disk_gb}"
    )
}

/// How the account amux runs as gets root to do something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Root {
    /// It is root, or `sudo` doesn't ask it.
    Free,
    /// `sudo` asks for its password.
    Password,
    /// Not known to be able to. `sudo` may still know it by name.
    Somebody,
}

/// The groups `sudo` listens to, on the systems people run computers with.
const MAY: [&str; 4] = ["sudo", "wheel", "admin", "google-sudoers"];

/// Whether `sudo` is worth asking. It writes to the computer's administrator
/// about an account it doesn't know.
pub fn may_sudo<'a>(mut groups: impl Iterator<Item = &'a str>) -> bool {
    groups.any(|group| MAY.contains(&group))
}

/// What is written down where anybody on the computer may read it, from the
/// moment somebody asked for sandboxes: [`STATE`] in [`ROOT`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// The account they are for, by number and by name.
    pub owner: u32,
    pub account: String,
    /// Somebody else set them up for it, and changes them.
    pub by_administrator: bool,
    pub amounts: Amounts,
    pub stage: Stage,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stage {
    SettingUp,
    On,
    /// They could not be set up, and why.
    Failed(String),
}

impl State {
    /// The state as it is, given whether anybody is still at work on it: a
    /// setup that was cut off wrote nothing about it.
    pub fn seen(mut self, at_work: bool) -> Self {
        if self.stage == Stage::SettingUp && !at_work {
            self.stage = Stage::Failed("it stopped halfway".to_owned());
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rented computer with room for five, as its files say it.
    fn computer() -> Computer {
        let processor = "processor\t: 0\nflags\t\t: fpu vme svm avx2\n";
        let memory = "MemTotal:       65536000 kB\nMemFree: 1 kB\n";
        Computer {
            mac: None,
            is_x86_64: true,
            is_container: false,
            has_systemd: true,
            has_cgroup_2: true,
            runs_machines: false,
            is_a_machine: false,
            all_memory_mib: 0,
            free_disk: 310 * GIB,
            has_image: true,
        }
        .reading(processor, memory)
    }

    #[test]
    fn the_first_thing_in_the_way_is_said() {
        assert_eq!(computer().obstacle(), None);
        let without = |change: fn(&mut Computer)| {
            let mut computer = computer();
            change(&mut computer);
            computer.obstacle().unwrap_or_default()
        };
        for (change, says) in [
            (
                (|at| at.is_x86_64 = false) as fn(&mut Computer),
                "x86-64 processor",
            ),
            (|at| at.is_container = true, "a container"),
            (|at| at.has_systemd = false, "systemd"),
            (|at| at.has_cgroup_2 = false, "too old"),
            (|at| at.runs_machines = false, "firmware"),
            (
                |at| (at.runs_machines, at.is_a_machine) = (false, true),
                "The company you rent it from",
            ),
            (|at| at.all_memory_mib = 3900, "4 GB of memory"),
            (|at| at.free_disk = 39 * GIB, "39 GB of disk free"),
            (|at| at.has_image = false, "no sandbox image"),
        ] {
            let said = without(change);
            assert!(said.contains(says), "{said:?} doesn’t say {says:?}");
        }
        // One that is rented and allows it is as good as any.
        assert_eq!(without(|at| at.is_a_machine = true), "");
    }

    /// What Linux needs is not asked of a Mac, and the rest is.
    #[test]
    fn a_mac_is_asked_what_a_mac_needs() {
        let a_mac = Mac {
            is_apple_silicon: true,
            is_new_enough: true,
        };
        let at = |mac, runs_machines, has_image| Computer {
            mac: Some(mac),
            is_x86_64: false,
            has_systemd: false,
            has_cgroup_2: false,
            runs_machines,
            has_image,
            ..computer()
        };
        let said = |computer: Computer| computer.obstacle().unwrap_or_default();
        assert_eq!(said(at(a_mac, true, true)), "");
        assert!(said(at(a_mac, true, false)).contains("no sandbox image"));
        assert!(said(at(a_mac, false, true)).contains("a whole Mac"));
        let old = Mac {
            is_new_enough: false,
            ..a_mac
        };
        assert!(said(at(old, true, true)).contains("macOS 15"));
        let intel = Mac {
            is_apple_silicon: false,
            ..a_mac
        };
        assert!(said(at(intel, true, true)).contains("Apple silicon"));
        let too_much = Amounts {
            memory_gb: 1000,
            disk_gb: 100,
        };
        let refused = too_much.refused(&at(a_mac, true, true), 0);
        assert!(refused.unwrap().starts_with("This Mac has"));
    }

    /// `svm_lock` or a model called "vmx" is not the flag.
    #[test]
    fn only_the_processors_own_flag_counts() {
        let said = "model name\t: vmx svm\nflags\t\t: fpu svm_lock hypervisor\n";
        let read = computer().reading(said, "");
        assert!(!read.runs_machines && read.is_a_machine);
    }

    /// As each is sold, and as its system says it.
    #[test]
    fn what_is_offered_goes_by_what_the_computer_has() {
        for (all_mib, free_disk_gb, memory_gb, disk_gb) in [
            (16 << 10, 412, 6, 60),
            (15_700, 412, 6, 60),
            (32 << 10, 412, 16, 100),
            (62 << 10, 412, 32, 200),
            (128 << 10, 2000, 64, 200),
            (8 << 10, 100, 3, 50),
            (32 << 10, 90, 16, 40),
        ] {
            let mut at = computer();
            at.all_memory_mib = all_mib;
            at.free_disk = free_disk_gb * GIB;
            let offered = Amounts { memory_gb, disk_gb };
            assert_eq!(at.suggest(), offered, "{all_mib} and {free_disk_gb}");
            assert_eq!(at.obstacle(), None);
            assert_eq!(offered.refused(&at, 0), None, "what is offered is taken");
        }
    }

    #[test]
    fn one_sandbox_may_have_all_that_was_given() {
        assert_eq!(sizes(6, 16 << 10), (vec![2, 4, 6], 4));
        assert_eq!(sizes(16, 32 << 10), (vec![2, 4, 8, 16], 8));
        assert_eq!(sizes(40, 62 << 10), (vec![2, 4, 8, 16, 32, 40], 8));
        assert_eq!(sizes(3, 8 << 10), (vec![2, 3], 3));
        assert_eq!(sizes(2, 64 << 10), (vec![2], 2));
    }

    #[test]
    fn more_than_there_is_is_refused_and_what_they_have_counts() {
        let at = computer();
        let refused = |memory_gb, disk_gb, had| {
            let said = Amounts { memory_gb, disk_gb }.refused(&at, had);
            said.unwrap_or_default()
        };
        assert_eq!(refused(62, 309, 0), "");
        assert!(refused(63, 100, 0).contains("62 GB of memory"));
        assert!(refused(1, 100, 0).contains("at least 2 GB"));
        assert!(refused(8, 19, 0).contains("at least 20 GB"));
        assert!(refused(8, 310, 0).contains("310 GB of disk free"));
        assert_eq!(refused(8, 400, 150), "");
    }

    #[test]
    fn a_setup_nobody_is_at_work_on_has_failed() {
        let state = |stage| State {
            owner: 1000,
            account: "ada".to_owned(),
            by_administrator: false,
            amounts: computer().suggest(),
            stage,
        };
        let cut_off = state(Stage::SettingUp);
        assert_eq!(cut_off.clone().seen(true), cut_off);
        assert!(matches!(cut_off.seen(false).stage, Stage::Failed(_)));
        assert_eq!(state(Stage::On).seen(false).stage, Stage::On);
    }

    #[test]
    fn sudo_is_asked_only_where_the_account_may() {
        assert!(may_sudo(["ada", "docker", "wheel"].into_iter()));
        assert!(!may_sudo(["jlw", "docker", "sudoers"].into_iter()));
    }
}
