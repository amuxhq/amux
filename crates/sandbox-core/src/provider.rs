//! What a provider is asked for and says, as data. The trait that asks is
//! `sandbox-providers`'; the deciding is this crate's.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::device::Ms;

/// What every machine and copy amux makes is named with first.
pub const NAME_PREFIX: &str = "amux-";

/// A machine's name at its provider: `amux-<mark>-<sandbox id>-<random>`.
/// It is picked and kept before the machine is first asked for, so asking
/// again finds the machine a lost answer was about.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MachineName(pub String);

impl MachineName {
    /// The name of a new machine for the sandbox `sandbox`, in an account
    /// where this person's machines are marked `mark`. `random` tells it
    /// from an earlier machine of the same sandbox.
    pub fn new(mark: &str, sandbox: &[u8; 16], random: u32) -> Self {
        let id: String = sandbox.iter().map(|byte| format!("{byte:02x}")).collect();
        MachineName(format!("{NAME_PREFIX}{mark}-{id}-{random:08x}"))
    }

    /// Whether the name carries `mark`: it is one of this person's.
    pub fn is_marked(&self, mark: &str) -> bool {
        self.0
            .strip_prefix(NAME_PREFIX)
            .and_then(|rest| rest.strip_prefix(mark))
            .is_some_and(|rest| rest.starts_with('-'))
    }

    /// The sandbox the name says it is for.
    pub fn sandbox(&self) -> Option<[u8; 16]> {
        let mut parts = self.0.strip_prefix(NAME_PREFIX)?.rsplit('-');
        let hex = parts.nth(1).filter(|hex| hex.len() == 32)?;
        let mut id = [0; 16];
        for (at, byte) in id.iter_mut().enumerate() {
            *byte = u8::from_str_radix(hex.get(at * 2..at * 2 + 2)?, 16).ok()?;
        }
        Some(id)
    }
}

impl fmt::Display for MachineName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A saved disk's name, ours as a machine's is, and written as one of the
/// machine it was saved from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CopyName(pub String);

impl CopyName {
    /// The name of the copy of what `sandbox` set up. Saving it again finds
    /// the one a lost answer was about.
    pub fn new(mark: &str, sandbox: &[u8; 16]) -> Self {
        CopyName(MachineName::new(mark, sandbox, 0).0)
    }

    /// The sandbox it is of, where it is marked `mark`.
    pub fn sandbox(&self, mark: &str) -> Option<[u8; 16]> {
        let name = MachineName(self.0.clone());
        name.is_marked(mark).then(|| name.sandbox()).flatten()
    }
}

/// A machine by the provider's own id for it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MachineRef(pub String);

/// A saved disk by the provider's own id for it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CopyRef(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Size {
    pub cpus: u32,
    pub memory_gb: u32,
}

/// What a new machine's disk starts as.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum From {
    /// Ubuntu with Docker and the common languages.
    Base,
    Copy(CopyRef),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    pub id: MachineRef,
    pub name: MachineName,
    pub power: Power,
    /// The provider's own word for its state.
    pub said: String,
    /// When it was made and when it last fell asleep, in ms since 1970, by
    /// a provider that says so.
    pub made_at: Option<Ms>,
    pub asleep_since: Option<Ms>,
    /// What it takes of a computer that says so.
    pub takes: Option<Takes>,
    /// The repository it is for, as was written there when it was made. Empty
    /// where nothing was.
    pub repository: String,
    /// Its computer ended it for want of memory since it last slept.
    pub ran_out: bool,
}

/// What a machine really has of its computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Takes {
    pub memory_mib: u64,
    pub disk_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Power {
    Starting,
    Running,
    Stopping,
    Asleep,
    /// It was stopped in the middle of its work for want of memory, and goes
    /// on by itself. Only a person's own computer does that.
    Paused,
    /// It neither runs nor can be started, and the provider still lists it.
    Broken,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedCopy {
    pub id: CopyRef,
    pub name: CopyName,
    /// Since when, in ms since 1970, nothing has used it, at a provider that
    /// clears a disk left alone.
    pub idle_since: Option<Ms>,
    /// What it takes, at one that says so.
    pub disk_bytes: Option<u64>,
}

/// Every machine and copy in the account whose name is amux's. Whole, but
/// that some providers leave a machine out for seconds after it is made.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    pub machines: Vec<Machine>,
    pub copies: Vec<SavedCopy>,
}

impl Listing {
    pub fn machine(&self, name: &MachineName) -> Option<&Machine> {
        self.machines.iter().find(|machine| machine.name == *name)
    }
}

/// The account a key opened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// As the provider names it.
    pub label: String,
}

/// When each stretch money is added up over began. All go on until now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Since {
    pub today: Ms,
    pub week: Ms,
    pub month: Ms,
}

impl Since {
    pub fn each<T>(self, of: impl FnMut(Ms) -> T) -> [T; 3] {
        [self.today, self.week, self.month].map(of)
    }
}

/// What an account says it charged for amux's machines, deleted ones too, and
/// what is left of its plan. None is what the provider does not say.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    /// As people name it: "$20 plan".
    pub plan: Option<String>,
    /// For each stretch of [`Since`], in millionths of a dollar.
    pub spent: [Option<u64>; 3],
    /// amux multiplied what they measured by their price list, which knows of
    /// no credit.
    pub is_reckoned: bool,
    pub left: Option<Allowance>,
}

/// The hours a plan has for each period.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Allowance {
    pub hours_left: f64,
    pub hours: f64,
    pub renews_at: Ms,
}

/// What a script run inside a machine left.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunOutput {
    pub exit_code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl RunOutput {
    /// Whether it worked, or else why it is to be run again: the last line it
    /// left, or `otherwise`.
    pub fn worked(&self, otherwise: &str) -> Result<(), ProviderError> {
        if self.exit_code == 0 {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&self.stderr);
        Err(ProviderError::busy(
            said.trim().lines().last().unwrap_or(otherwise),
        ))
    }
}

/// Why a provider did not do what it was asked: one for each thing there is
/// to do about it. `said` is in the provider's own words, unless it says
/// otherwise.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProviderError {
    /// It no longer takes the key: the person connects it again.
    SignIn { said: String },
    /// The plan, the credit or a spending limit refuses it: the person
    /// changes something there.
    Plan { said: String },
    /// As many machines are awake as may be, or as fit: it can be done once
    /// another sleeps.
    TooManyAwake { said: String },
    /// Every start the plan has in an hour or a day is used up, and it said
    /// when the next one is to be had.
    StartsUsed { retry_after: Duration, said: String },
    /// Wait and ask again. Also anything not understood.
    Busy {
        retry_after: Option<Duration>,
        said: String,
        /// The words are the provider's, and not amux's for what it met.
        quoted: bool,
    },
    /// It will not have this, however often it is asked: a size it doesn't
    /// have, say. That says nothing of anything else it is asked for.
    Refused {
        said: String,
        /// The plan that has no machine of this size, or holds no more of
        /// them, where that is why.
        plan: Option<Plan>,
    },
    /// It answered properly, and there is no such machine.
    Gone,
}

/// What a person pays a provider for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Plan {
    /// Its price a month, where it has one and the provider says.
    pub dollars: Option<u32>,
    /// How many machines it holds, asleep or not, where it was refused for
    /// that.
    pub holds: Option<u32>,
}

impl ProviderError {
    /// It is to be asked again, for the reason `said` in amux's words.
    pub fn busy(said: impl Into<String>) -> Self {
        ProviderError::Busy {
            retry_after: None,
            said: said.into(),
            quoted: false,
        }
    }

    /// What the provider said itself, if it said anything.
    pub fn quote(&self) -> Option<&str> {
        let said = match self {
            ProviderError::Busy { quoted: false, .. } | ProviderError::Gone => return None,
            ProviderError::SignIn { said }
            | ProviderError::Plan { said }
            | ProviderError::TooManyAwake { said }
            | ProviderError::StartsUsed { said, .. }
            | ProviderError::Refused { said, .. }
            | ProviderError::Busy { said, .. } => said,
        };
        Some(said.as_str()).filter(|said| !said.is_empty())
    }
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProviderError::SignIn { said }
            | ProviderError::Plan { said }
            | ProviderError::TooManyAwake { said }
            | ProviderError::StartsUsed { said, .. }
            | ProviderError::Refused { said, .. }
            | ProviderError::Busy { said, .. } => f.write_str(said),
            ProviderError::Gone => f.write_str("the provider no longer has it"),
        }
    }
}

impl std::error::Error for ProviderError {}

/// What differs between providers, as data, so what decides has no special
/// cases.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    /// How far ahead the time is set at which the provider stops a machine
    /// whatever it is doing. None where nothing is paid for being awake.
    pub deadline: Option<Duration>,
    /// The command, run inside, that puts the machine to sleep. None where
    /// it cannot do that itself and a device must.
    pub sleeps_itself: Option<String>,
    /// The command, run inside again and again while the sandbox is busy,
    /// that keeps the machine awake or moves its deadline.
    pub stays_awake: Option<String>,
    /// The command, run inside, that is a line to the paired device the
    /// machine runs on. None on a provider that is no device of the person's.
    pub links_with: Option<String>,
    /// How long with nothing going on before a sandbox sleeps.
    pub idle: Duration,
    /// How long a sleeping machine's memory is kept. None: as long as it
    /// sleeps.
    pub memory: Option<Duration>,
    /// A disk left longer than this may be cleared.
    pub touch_every: Option<Duration>,
    /// A start it refuses for want of a place is one of those the plan has in
    /// an hour or a day.
    pub counts_refused: bool,
    /// The size a machine gets when nobody chose.
    pub default_size: Size,
    /// Every size a new machine can have, smallest first.
    pub sizes: Vec<Size>,
    /// A machine takes the size it is started at. Where it does not, a size
    /// is for good.
    pub resizes: bool,
    /// What a new machine begins as, by a name another has not. None where
    /// nothing says when that changes.
    pub base: Option<String>,
    /// How often a copy may be made of a machine made from the last one. None:
    /// no end to it is known.
    pub updates: Option<u32>,
}

impl Facts {
    /// The size here for somebody who asked for `size`, maybe with another
    /// provider in mind: the smallest with as much memory, or the largest.
    pub fn nearest(&self, size: Size) -> Size {
        let sizes = self.sizes.iter().copied();
        let by_size = |one: &Size| (one.memory_gb, one.cpus);
        let enough = sizes.clone().filter(|one| one.memory_gb >= size.memory_gb);
        enough
            .min_by_key(by_size)
            .or_else(|| sizes.max_by_key(by_size))
            .unwrap_or(self.default_size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mark that another person's begins with is not theirs.
    #[test]
    fn a_name_is_ours_by_its_whole_mark() {
        let name = MachineName::new("ab12", &[0xc4; 16], 7);
        assert_eq!(
            name.0,
            "amux-ab12-c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4-00000007"
        );
        assert!(name.is_marked("ab12"));
        assert!(!name.is_marked("ab1"));
        assert!(!MachineName("web-ab12-1".into()).is_marked("ab12"));
    }

    /// A repository's size was chosen where its sandboxes ran then.
    #[test]
    fn a_size_chosen_elsewhere_is_the_nearest_with_the_memory() {
        let size = |cpus, memory_gb| Size { cpus, memory_gb };
        let facts = Facts {
            deadline: None,
            sleeps_itself: None,
            stays_awake: None,
            links_with: None,
            idle: Duration::ZERO,
            memory: None,
            touch_every: None,
            counts_refused: false,
            default_size: size(2, 4),
            sizes: vec![size(2, 4), size(4, 8), size(8, 16)],
            resizes: true,
            base: None,
            updates: None,
        };
        for (asked, given) in [(4, 4), (6, 8), (8, 8), (64, 16)] {
            assert_eq!(facts.nearest(size(1, asked)).memory_gb, given);
        }
    }
}
