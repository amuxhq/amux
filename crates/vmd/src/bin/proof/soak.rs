//! Machines on this Mac that do all a person's do, each in a random order
//! of its own, for as long as asked.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use tokio::sync::Notify;
use tokio::task::JoinSet;
use wire::{
    DeleteMachineCopyRequest, DescribeMachinesRequest, MachinePower, SaveMachineCopyRequest,
    TurnOffMachinesRequest,
};

use super::sleeps::{BOOT, BUSY, CHECK, LOOK, Look, asleep, awake};
use super::{client, create, delete, power, root, run};

const MACHINES: u64 = 4;
const MEMORY_GB: u32 = 2;
/// Room for each to be awake, and for what they write and the copies.
const GIVEN: vm_core::Amounts = vm_core::Amounts {
    memory_gb: 10,
    disk_gb: 80,
};
/// No step takes this long however busy the Mac is: it hangs.
const STEP_WITHIN: Duration = Duration::from_secs(600);
const GONE_WITHIN: Duration = Duration::from_secs(180);

/// The same numbers for the same seed.
struct Random(u64);

impl Random {
    fn below(&mut self, below: u64) -> u64 {
        // SplitMix64: seeds next to each other have nothing in common.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut next = self.0;
        next = (next ^ (next >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        next = (next ^ (next >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (next ^ (next >> 31)) % below
    }
}

#[derive(Clone, Copy, Debug)]
enum Step {
    /// Writes a file, and keeps every processor busy over it.
    Write { file: u64, mib: u64 },
    /// Takes memory and lets go of it, while the next steps are made.
    Fill { mib: u64 },
    /// Sleeps, wakes after `ms`, and is looked over.
    Sleep { ms: u64 },
    /// Keeps a copy in place of the last.
    Copy,
    /// Another takes its place, from the copy if there is one.
    Delete { from_copy: bool },
}

impl Step {
    fn random(random: &mut Random) -> Step {
        match random.below(10) {
            0..=1 => Step::Write {
                file: random.below(4),
                mib: 1 + random.below(300),
            },
            2..=3 => Step::Fill {
                mib: 128 + random.below(896),
            },
            4..=7 => Step::Sleep {
                ms: random.below(3000),
            },
            8 => Step::Copy,
            _ => Step::Delete {
                from_copy: random.below(2) == 1,
            },
        }
    }
}

/// Every file is what it was written as, by what is in memory and then by
/// the disk.
const FILES: &str = "
set -e
mkdir -p /root/soak
cd /root/soak
for from in memory disk; do
  for sum in *.sum; do
    [ ! -e \"$sum\" ] || md5sum -c --quiet \"$sum\"
  done
  sync
  echo 3 > /proc/sys/vm/drop_caches
done
";

struct Soaked {
    name: String,
    random: Random,
    has_copy: bool,
    wakes: u64,
    /// The boot it is to stay in, once it is made.
    boot: Option<String>,
}

impl Soaked {
    async fn soak(mut self, until: Instant) -> Result<u64> {
        let named = |name: &str| format!("{name}, as it was made");
        self.make(None).await.with_context(|| named(&self.name))?;
        let mut count = 0;
        while Instant::now() < until {
            count += 1;
            let step = Step::random(&mut self.random);
            println!("{} {count}: {step:?}", self.name);
            let took = async {
                self.take(step).await?;
                self.is_same_boot().await
            };
            tokio::time::timeout(STEP_WITHIN, took)
                .await
                .unwrap_or_else(|_| Err(anyhow!("it hangs")))
                .with_context(|| format!("{}, step {count}, {step:?}", self.name))?;
        }
        Ok(self.wakes)
    }

    async fn take(&mut self, step: Step) -> Result<()> {
        match step {
            Step::Write { file, mib } => {
                self.run(&format!(
                    "set -e; mkdir -p /root/soak; cd /root/soak
                     head -c {mib}M /dev/urandom > {file}; md5sum {file} > {file}.sum
                     zstd -q -T0 -c {file} | zstd -dqc | cmp - {file}"
                ))
                .await?;
            }
            Step::Fill { mib } => {
                self.run(&format!(
                    "setsid flock -n /run/filling sh -c \
                     'head -c {mib}M /dev/zero | tail -c {mib}M | md5sum' > /dev/null 2>&1 &"
                ))
                .await?;
            }
            Step::Sleep { ms } => {
                let before = self.look().await?;
                asleep(&self.name).await?;
                tokio::time::sleep(Duration::from_millis(ms)).await;
                self.is_same_boot().await?;
                self.wakes += 1;
                let after = self.look().await?;
                ensure!(after.count >= before.count, "the counter went back");
                ensure!(after.ledger >= before.ledger, "the ledger went back");
                self.run(CHECK).await?;
                self.run(FILES).await?;
                ensure!(self.look().await?.count > after.count, "it is stuck");
            }
            Step::Copy => {
                let copy = self.name.clone();
                (client().delete_machine_copy(DeleteMachineCopyRequest { copy })).await?;
                let (name, copy) = (self.name.clone(), self.name.clone());
                (client().save_machine_copy(SaveMachineCopyRequest { name, copy })).await?;
                self.has_copy = true;
            }
            Step::Delete { from_copy } => {
                delete(&self.name).await?;
                ensure!(power(&self.name).await.is_err(), "it is still there");
                let copy = (from_copy && self.has_copy).then(|| self.name.clone());
                self.make(copy.as_deref()).await?;
            }
        }
        Ok(())
    }

    async fn make(&mut self, copy: Option<&str>) -> Result<()> {
        create(&self.name, MEMORY_GB, copy).await?;
        self.boot = Some(run(&self.name, BOOT).await?);
        self.run(FILES).await?;
        self.run(BUSY).await?;
        Ok(())
    }

    /// It is up, and never went down. One whose process ended starts from its
    /// disk when next asked for, and would pass for one that slept.
    async fn is_same_boot(&self) -> Result<()> {
        awake(&self.name).await?;
        let now = run(&self.name, BOOT).await?;
        ensure!(Some(now) == self.boot, "it started again");
        Ok(())
    }

    async fn look(&self) -> Result<Look> {
        Look::read(&self.run(LOOK).await?)
    }

    /// Runs `script`, once more if the machine was put to sleep under it to
    /// make room, as it may be.
    async fn run(&self, script: &str) -> Result<String> {
        match run(&self.name, script).await {
            Err(error) if power(&self.name).await? != MachinePower::Running => {
                println!("{} was put to sleep: {error:#}", self.name);
                self.is_same_boot().await?;
                run(&self.name, script).await
            }
            ran => ran,
        }
    }
}

/// Holds sandboxes in `folder` for this alone, and leaves nothing there.
pub async fn soak(
    folder: PathBuf,
    parts: vmd::mac::Parts,
    minutes: u64,
    seed: Option<u64>,
) -> Result<()> {
    let seed = match seed {
        Some(seed) => seed,
        None => SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
    };
    println!("seed {seed}");
    let image = parts.image.clone();
    let changed = Arc::new(Notify::new());
    if folder.join("config.json").exists() {
        println!("deleting what one that was killed left");
        let _ = std::fs::remove_file(folder.join(vm_core::STATE));
    }
    tokio::spawn(vmd::mac::hold(folder.clone(), parts, changed.clone()));
    if folder.join("config.json").exists() {
        gone(&folder).await?;
    }
    vmd::mac::turn_on(&folder, GIVEN, &image)?;
    changed.notify_one();

    let went = tokio::select! {
        went = machines(minutes, seed) => went,
        _ = tokio::signal::ctrl_c() => Err(anyhow!("stopped by hand")),
    };
    let went = match went {
        Ok(wakes) => {
            println!("{wakes} sleeps and wakes in {minutes} minutes: nothing lost (seed {seed})");
            Ok(())
        }
        Err(error) => {
            println!("FAILED (seed {seed}): {error:#}");
            println!("{}", said(&folder));
            Err(error)
        }
    };
    root().turn_off_machines(TurnOffMachinesRequest {}).await?;
    gone(&folder).await?;
    went
}

async fn machines(minutes: u64, seed: u64) -> Result<u64> {
    ready().await?;
    let until = Instant::now() + Duration::from_secs(minutes * 60);
    let mut running = JoinSet::new();
    for number in 0..MACHINES {
        let soaked = Soaked {
            name: format!("soak-{number}"),
            random: Random(seed.wrapping_mul(MACHINES).wrapping_add(number)),
            has_copy: false,
            wakes: 0,
            boot: None,
        };
        running.spawn(soaked.soak(until));
    }
    let mut wakes = 0;
    while let Some(went) = running.join_next().await {
        wakes += went??;
    }
    Ok(wakes)
}

/// Until the image is here and a machine can start.
async fn ready() -> Result<()> {
    let mut last = None;
    loop {
        // The service may not be listening yet.
        let told = client().describe_machines(DescribeMachinesRequest {}).await;
        if let Ok(told) = told {
            let Some(preparing) = told.into_inner().preparing else {
                return Ok(());
            };
            ensure!(preparing.problem.is_empty(), "{}", preparing.problem);
            if preparing.downloaded_percent != last {
                last = preparing.downloaded_percent;
                println!("the image: {}% downloaded", last.unwrap_or_default());
            }
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn gone(folder: &Path) -> Result<()> {
    let started = Instant::now();
    while folder.exists() {
        if started.elapsed() > GONE_WITHIN {
            bail!("the machines in {} are not deleted", folder.display());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

/// The end of what each machine's system and its engine last said.
fn said(folder: &Path) -> String {
    let mut all = String::new();
    for number in 0..MACHINES {
        for file in ["console", "log"] {
            let path = format!("store/machines/soak-{number}/{file}");
            let text = std::fs::read(folder.join(&path)).unwrap_or_default();
            let text = String::from_utf8_lossy(&text);
            let lines: Vec<_> = text.lines().collect();
            let end = lines[lines.len().saturating_sub(30)..].join("\n");
            let _ = write!(all, "--- {path}\n{end}\n");
        }
    }
    all
}
