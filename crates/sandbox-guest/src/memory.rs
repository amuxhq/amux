//! Keeps a sandbox answering when what runs in it wants more memory than its
//! machine has.
//!
//! Most have no swap. When their memory is full, Linux takes back the pages
//! programs run from and reads them in again, over and over: for minutes
//! nothing gets anywhere, amux included, and nothing is ended. So
//! the program Linux itself would end first is ended while there is room
//! left. The command it was part of then fails and says so, and its agent can
//! run it with less.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use os::process::ProcessRef;
use wire::agents::PROVIDERS;

const MB: u64 = 1 << 20;
/// How little may be left, in memory or else in swap. What must stay is what the running programs are
/// made of, which is much the same however large the machine is, and so is
/// how fast one is filled: a share of it would end what fits a large one.
const LEAST: u64 = 400 * MB;
/// More than any program fills in a second.
const FILLED_IN_A_SECOND: u64 = 6 << 30;
const LOOKS: [Duration; 2] = [Duration::from_millis(50), Duration::from_secs(1)];
/// What ending a program must free for it to go before a larger one.
const WORTH_IT: u64 = 50 * MB;
/// How long one that was ended has to be gone.
const GONE_WITHIN: Duration = Duration::from_secs(5);

static RAN_OUT: AtomicBool = AtomicBool::new(false);

/// Whether something was ended for memory since this daemon started.
pub fn ran_out() -> bool {
    RAN_OUT.load(Ordering::Relaxed)
}

/// Watches this machine's memory until the process ends. Only for a daemon
/// whose machine is all the sandbox's: it ends whatever is largest.
pub fn watch() {
    // A pretend machine's memory is that of the computer it is on.
    #[cfg(any(test, feature = "testing"))]
    if crate::disk::disk() != std::path::Path::new("/") {
        return;
    }
    // What watches would else be among what is taken back.
    if let Err(error) = os::process::stay_in_memory() {
        tracing::warn!(%error, "amux may be slow to answer once memory is full");
    }
    std::thread::spawn(|| {
        while let Some(left) = left() {
            if left < LEAST {
                end_largest(left);
            } else if killed_by_the_system() {
                RAN_OUT.store(true, Ordering::Relaxed);
            }
            std::thread::sleep(until_next(left));
        }
    });
}

fn until_next(left: u64) -> Duration {
    let room = left.saturating_sub(LEAST) as f64 / FILLED_IN_A_SECOND as f64;
    Duration::from_secs_f64(room).clamp(LOOKS[0], LOOKS[1])
}

fn left() -> Option<u64> {
    let told = std::fs::read_to_string("/proc/meminfo").ok()?;
    // With room in swap, memory that is not in use can go there.
    amount(&told, "MemAvailable:").max(amount(&told, "SwapFree:"))
}

/// What a file of `/proc` says of `name`, in bytes.
fn amount(told: &str, name: &str) -> Option<u64> {
    let mut lines = told.lines();
    let said = lines.find_map(|line| line.strip_prefix(name))?;
    let kb: u64 = said.trim().strip_suffix(" kB")?.parse().ok()?;
    Some(kb << 10)
}

/// Linux is left to end one that fills it faster than is looked.
fn killed_by_the_system() -> bool {
    let told = std::fs::read_to_string("/proc/vmstat").unwrap_or_default();
    let mut lines = told.lines();
    lines.any(|line| {
        line.strip_prefix("oom_kill ")
            .is_some_and(|times| times != "0")
    })
}

#[derive(Clone, Debug, PartialEq)]
struct Program {
    pid: os::Pid,
    /// The names it goes by.
    names: [String; 2],
    bytes: u64,
    /// How soon Linux would end it.
    score: u32,
    /// What the system runs, such as Docker, asks to be ended late or never.
    is_kept: bool,
}

/// Whether there would be no chat to say anything in without `program`.
fn is_spared(program: &str) -> bool {
    program == "amux" || PROVIDERS.iter().any(|one| one.command == program)
}

/// Which of `programs` is ended for memory.
fn first(programs: &[Program]) -> Option<&Program> {
    let may_go = |one: &&Program| {
        let is_spared = one.names.iter().any(|name| is_spared(name));
        !one.is_kept && one.pid != 1 && one.bytes > 0 && !is_spared
    };
    let programs = || programs.iter().filter(may_go);
    // An agent's programs come before a container's by their score, but a
    // small one of them would free nothing.
    let large = programs().filter(|one| one.bytes >= WORTH_IT);
    large
        .max_by_key(|one| (one.score, one.bytes))
        .or_else(|| programs().max_by_key(|one| one.bytes))
}

fn programs() -> Vec<Program> {
    let entries = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    entries
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse().ok()?;
            let read = |name: &str| std::fs::read(entry.path().join(name)).ok();
            let text = |name: &str| String::from_utf8(read(name)?).ok();
            let (status, called) = (text("status")?, read("cmdline")?);
            let called = called.split(|byte| *byte == 0).next()?;
            let called = String::from_utf8_lossy(called);
            let name = status.lines().next()?.strip_prefix("Name:")?.trim();
            Some(Program {
                pid,
                names: [name, called.rsplit('/').next()?].map(str::to_owned),
                // The system's own have none.
                bytes: amount(&status, "VmRSS:").unwrap_or(0),
                score: text("oom_score")?.trim().parse().ok()?,
                is_kept: text("oom_score_adj")?.starts_with('-'),
            })
        })
        .collect()
}

fn end_largest(left: u64) {
    let programs = programs();
    let Some(one) = first(&programs) else {
        tracing::error!(
            left_mb = left / MB,
            "memory is full of what may not be ended"
        );
        return;
    };
    let ended = ProcessRef::open(one.pid).and_then(|process| {
        process.kill()?;
        Ok(process)
    });
    let (name, mb) = (&one.names[0], one.bytes / MB);
    match ended {
        Ok(process) => {
            RAN_OUT.store(true, Ordering::Relaxed);
            tracing::warn!(name, mb, left_mb = left / MB, "ended for memory");
            // It holds what it had until then, and another would go for it.
            let until = Instant::now() + GONE_WITHIN;
            while process.alive() && Instant::now() < until {
                std::thread::sleep(LOOKS[0]);
            }
        }
        Err(error) => tracing::warn!(name, mb, %error, "could not be ended for memory"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(name: &str, mb: u64, score: u32) -> Program {
        Program {
            pid: 100,
            names: [name.into(), name.into()],
            bytes: mb * MB,
            score,
            is_kept: false,
        }
    }

    fn goes(programs: &[Program]) -> Option<&str> {
        first(programs).map(|one| &*one.names[0])
    }

    /// Scores as Linux gives them on 4 GB, with an agent's programs raised.
    #[test]
    fn what_an_agent_runs_goes_before_a_containers_and_never_the_agent() {
        let mut all = vec![
            program("claude", 900, 1150),
            program("amux", 80, 1004),
            program("opencode", 800, 1140),
            program("grok", 700, 1130),
            program("agy", 600, 1120),
            Program {
                is_kept: true,
                ..program("dockerd", 600, 900)
            },
            program("bash", 3, 1000),
            program("postgres", 60, 677),
        ];
        assert_eq!(goes(&all), Some("postgres"));
        all.push(program("cc1plus", 200, 700));
        assert_eq!(goes(&all), Some("cc1plus"), "in a container");
        all.push(program("node", 120, 1020));
        assert_eq!(goes(&all), Some("node"));
        all.push(program("node-larger", 160, 1020));
        assert_eq!(goes(&all), Some("node-larger"));
    }

    #[test]
    fn where_all_are_small_the_largest_goes_and_where_none_may_none_does() {
        let small = [program("bash", 3, 1000), program("cc1", 40, 680)];
        assert_eq!(goes(&small), Some("cc1"));
        let named = Program {
            // A program may call itself anything once it runs.
            names: ["main".into(), "claude".into()],
            ..program("", 300, 1040)
        };
        assert_eq!(goes(&[named, program("codex", 300, 1040)]), None);
    }

    #[test]
    fn it_looks_sooner_the_less_is_left() {
        assert_eq!(until_next(8 << 30), LOOKS[1]);
        assert_eq!(until_next(LEAST), LOOKS[0]);
        let near = until_next(LEAST + (1 << 30));
        assert!(LOOKS[0] < near && near < LOOKS[1] / 5, "{near:?}");
    }

    #[test]
    fn what_is_left_is_read_as_linux_writes_it() {
        let told = "MemTotal:        4025384 kB\nMemAvailable:    3632064 kB\n";
        assert_eq!(amount(told, "MemAvailable:"), Some(3_632_064 << 10));
        assert_eq!(amount("", "MemAvailable:"), None);
    }
}
