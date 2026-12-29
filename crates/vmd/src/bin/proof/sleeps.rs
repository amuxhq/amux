//! Sleeping and waking while the service is killed at random, and power
//! cuts at random moments.

use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail, ensure};
use wire::{DescribeMachinesRequest, MachinePower};

use super::{client, create, delete, power, run, start, stop};

/// Starts what must survive: a counter and 100 MB of noise in memory, a
/// database under load, and a ledger that notes each number only once
/// Postgres has said it is safe.
pub const BUSY: &str = r#"
set -e
cd /
pg_ctlcluster 16 main start 2>/dev/null || true
until pg_isready -q; do sleep .1; done
if ! runuser -u postgres -- psql -qAtc 'select 1 from ledger limit 1' >/dev/null 2>&1; then
  runuser -u postgres -- psql -qc 'create table ledger (n int primary key)'
  runuser -u postgres -- pgbench -qi -s 3 2>/dev/null
  runuser -u postgres -- psql -qc 'create extension amcheck'
fi
[ -e /run/noise ] || head -c 100M /dev/urandom > /run/noise
md5sum < /run/noise > /run/noise.sum
cat > /run/busy.sh <<'X'
( i=0; while :; do i=$((i+1)); echo $i > /run/count.new; mv /run/count.new /run/count; sleep .05; done ) &
( while :; do runuser -u postgres -- pgbench -n -c 2 -T 600; sleep .2; done ) &
i=$(runuser -u postgres -- psql -qAtc 'select coalesce(max(n),0) from ledger')
while :; do
  i=$((i+1))
  runuser -u postgres -- psql -qc "insert into ledger values ($i)" && echo $i > /run/ledger.new && mv /run/ledger.new /run/ledger
  sleep .02
done
X
nohup bash /run/busy.sh >/dev/null 2>&1 &
until [ -s /run/ledger ] && [ -s /run/count ]; do sleep .1; done
"#;

/// The count, the ledger's last number, and which boot this is.
pub const LOOK: &str = "cat /run/count /run/ledger /proc/sys/kernel/random/boot_id";

/// Everything in memory and in the database is whole.
pub const CHECK: &str = r#"
set -e
cd /
md5sum < /run/noise | cmp - /run/noise.sum
last=$(cat /run/ledger)
have=$(runuser -u postgres -- psql -qAtc "select count(*) from ledger where n <= $last")
[ "$have" = "$last" ] || { echo "the ledger has $have of $last" >&2; exit 1; }
runuser -u postgres -- /usr/lib/postgresql/16/bin/pg_amcheck --heapallindexed postgres
echo whole
"#;

/// Asks again only when the service went away, not when the answer is bad.
async fn check(name: &str) -> Result<()> {
    let script = format!("({CHECK}) 2>&1 || true");
    let said = again(|| run(name, &script)).await?;
    ensure!(said.trim_end().ends_with("whole"), "{said}");
    Ok(())
}

pub struct Look {
    pub count: u64,
    pub ledger: u64,
    pub boot: String,
}

impl Look {
    /// What `LOOK` said.
    pub fn read(said: &str) -> Result<Look> {
        let mut lines = said.lines();
        let mut line = || lines.next().context("a line");
        Ok(Look {
            count: line()?.parse()?,
            ledger: line()?.parse()?,
            boot: line()?.to_owned(),
        })
    }
}

async fn look(name: &str) -> Result<Look> {
    Look::read(&again(|| run(name, LOOK)).await?)
}

/// Asks until it is answered: the service is killed under these calls.
async fn again<T, F: Future<Output = Result<T>>>(call: impl Fn() -> F) -> Result<T> {
    let started = Instant::now();
    loop {
        match call().await {
            Ok(done) => return Ok(done),
            Err(error) if started.elapsed() > Duration::from_secs(60) => return Err(error),
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
}

/// Good enough to pick moments with.
fn random(below: u64) -> u64 {
    static STATE: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let mut next = STATE.load(Ordering::Relaxed) ^ now.map_or(1, |now| now.as_nanos() as u64) | 1;
    next ^= next << 13;
    next ^= next >> 7;
    next ^= next << 17;
    STATE.store(next, Ordering::Relaxed);
    next % below
}

/// `$VMD_KILL` does it where there is no systemd.
fn kill(unit: &str) {
    let _ = match std::env::var_os("VMD_KILL") {
        Some(script) => Command::new(script).arg(unit).status(),
        None => Command::new("systemctl")
            .args(["kill", "--signal=KILL", unit])
            .status(),
    };
}

fn median(mut times: Vec<Duration>) -> (f64, f64) {
    times.sort();
    let at = |index: usize| times[index].as_secs_f64();
    (at(times.len() / 2), at(times.len() - 1))
}

pub async fn asleep(name: &str) -> Result<()> {
    reach(name, MachinePower::Asleep, || stop(name)).await
}

pub async fn awake(name: &str) -> Result<()> {
    reach(name, MachinePower::Running, || start(name)).await
}

/// Asks, looks, and asks again where a kill made the service forget, as a
/// device does.
async fn reach<F: Future<Output = Result<()>>>(
    name: &str,
    wanted: MachinePower,
    ask: impl Fn() -> F,
) -> Result<()> {
    let started = Instant::now();
    loop {
        match power(name).await {
            Ok(now) if now == wanted => return Ok(()),
            Ok(MachinePower::Running | MachinePower::Asleep) => drop(ask().await),
            _ => {}
        }
        if started.elapsed() > Duration::from_secs(120) {
            bail!("it never got to {wanted:?}");
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// `machines` at once, `rounds` sleeps each, with the service killed every
/// few seconds: long enough apart that a slow disk can finish a save in
/// between, which starts over each time. No program may stop and nothing written may be lost.
pub async fn cycles(machines: usize, rounds: usize, memory_gb: u32) -> Result<()> {
    let names: Vec<_> = (0..machines).map(|n| format!("cycle-{n}")).collect();
    for name in &names {
        create(name, memory_gb, None).await?;
        run(name, BUSY).await?;
    }
    let done = Arc::new(AtomicBool::new(false));
    let kills = Arc::new(AtomicU64::new(0));
    let killer = {
        let (done, kills) = (done.clone(), kills.clone());
        tokio::spawn(async move {
            while !done.load(Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_millis(500 + random(10_000))).await;
                kill("amux-vmd.service");
                kills.fetch_add(1, Ordering::Relaxed);
            }
        })
    };
    let mut running = tokio::task::JoinSet::new();
    for name in names.clone() {
        running.spawn(async move {
            let went = cycle(&name, rounds).await;
            went.with_context(|| name.clone())
        });
    }
    let (mut slept, mut woke, mut failed) = (Vec::new(), Vec::new(), None);
    while let Some(went) = running.join_next().await {
        match went? {
            Ok((down, up)) => {
                slept.extend(down);
                woke.extend(up);
            }
            Err(error) => {
                println!("FAILED {error:#}");
                failed = Some(error);
            }
        }
    }
    done.store(true, Ordering::Relaxed);
    killer.await?;
    if let Some(error) = failed {
        return Err(error);
    }
    let ((sleep, longest_sleep), (wake, longest_wake)) = (median(slept.clone()), median(woke));
    println!(
        "{} sleeps and wakes, the service killed {} times: nothing lost\n\
         to asleep: median {sleep:.2}s, longest {longest_sleep:.2}s\n\
         to an answered command: median {wake:.2}s, longest {longest_wake:.2}s",
        slept.len(),
        kills.load(Ordering::Relaxed)
    );
    for name in &names {
        again(|| delete(name)).await?;
    }
    Ok(())
}

async fn cycle(name: &str, rounds: usize) -> Result<(Vec<Duration>, Vec<Duration>)> {
    let (mut slept, mut woke) = (Vec::new(), Vec::new());
    for round in 1..=rounds {
        let before = look(name).await?;
        let started = Instant::now();
        asleep(name).await?;
        slept.push(started.elapsed());
        tokio::time::sleep(Duration::from_millis(random(500))).await;
        let started = Instant::now();
        awake(name).await?;
        let after = look(name).await?;
        woke.push(started.elapsed());
        ensure!(after.boot == before.boot, "round {round}: it started again");
        ensure!(
            after.count >= before.count,
            "round {round}: the counter went back"
        );
        ensure!(
            after.ledger >= before.ledger,
            "round {round}: the ledger went back"
        );
        // The counter runs on, rather than only being remembered.
        tokio::time::sleep(Duration::from_millis(200)).await;
        ensure!(
            look(name).await?.count > after.count,
            "round {round}: it is stuck"
        );
        if round % 10 == 0 {
            again(|| run(name, CHECK))
                .await
                .with_context(|| format!("round {round}"))?;
            println!("{name}: {round}");
        }
    }
    Ok((slept, woke))
}

/// Memory a machine stops using goes back while it runs, a machine that read
/// many files sleeps in little room each time, and one that is wanted as it is
/// about to sleep stays up.
pub async fn gives_back(memory_gb: u32) -> Result<()> {
    let memory_mib = memory_gb * 1024;
    let name = "gives-back";
    let (most, noise) = (memory_mib * 3 / 4, memory_mib / 16);
    create(name, memory_gb, None).await?;
    run(
        name,
        &format!(
            "head -c {most}M /dev/urandom > /root/files; head -c {noise}M /dev/urandom > /run/noise
             md5sum < /run/noise > /run/noise.sum; sync"
        ),
    )
    .await?;
    let boot = run(name, BOOT).await?;
    let most_saved = u64::from(memory_mib) / 2;
    for round in 1..=3 {
        run(name, "cat /root/files > /dev/null").await?;
        let held = held_mib()?;
        let started = Instant::now();
        asleep(name).await?;
        let took = started.elapsed().as_secs_f64();
        let saved = saved_mib(name)?;
        println!("sleep {round}: held {held} MB, saved {saved} MB, asleep in {took:.2}s");
        ensure!(saved < most_saved, "it saved what its files took");
        awake(name).await?;
        run(name, "md5sum < /run/noise | cmp - /run/noise.sum").await?;
        ensure!(run(name, BOOT).await? == boot, "it started again");
    }

    let before = held_mib()?;
    run(
        name,
        &format!("head -c {}M /dev/zero | tail -c {0}M | wc -c", most / 2),
    )
    .await?;
    let used = held_mib()?;
    tokio::time::sleep(Duration::from_secs(20)).await;
    let after = held_mib()?;
    println!("awake: held {before} MB, then {used} MB, and 20 s later {after} MB");
    ensure!(
        after + u64::from(most) / 4 < used,
        "it kept what it stopped using"
    );

    run(name, "cat /root/files > /dev/null").await?;
    let last = saved_at(name)?;
    stop(name).await?;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let started = Instant::now();
    start(name).await?;
    awake(name).await?;
    let took = started.elapsed().as_secs_f64();
    println!("wanted a second into its sleep: up in {took:.2}s");
    ensure!(saved_at(name)? == last, "it slept first");
    makes_room(name, memory_gb).await?;
    delete(name).await
}

/// How long one waits for the room `name` has, which falls asleep full of
/// files.
async fn makes_room(name: &str, memory_gb: u32) -> Result<()> {
    let memory_mib = memory_gb * 1024;
    let told = client()
        .describe_machines(DescribeMachinesRequest {})
        .await?;
    let limits = told.into_inner().limits.unwrap_or_default();
    if limits.memory_mib >= 2 * u64::from(memory_mib) {
        println!("there is room for two: nothing to wait for");
        return Ok(());
    }
    let other = "needs-room";
    asleep(name).await?;
    create(other, memory_gb, None).await?;
    asleep(other).await?;
    awake(name).await?;
    run(name, "cat /root/files > /dev/null").await?;
    stop(name).await?;
    let started = Instant::now();
    awake(other).await?;
    let took = started.elapsed().as_secs_f64();
    println!("another took its room {took:.2}s after it was to sleep");
    delete(other).await
}

pub const BOOT: &str = "cat /proc/sys/kernel/random/boot_id";

fn memory_file(name: &str) -> Result<std::fs::Metadata> {
    let machine = Path::new(vm_core::ROOT).join("store/machines").join(name);
    Ok(std::fs::metadata(machine.join("memory/memory"))?)
}

fn saved_mib(name: &str) -> Result<u64> {
    Ok(memory_file(name)?.blocks() / 2048)
}

fn saved_at(name: &str) -> Result<SystemTime> {
    Ok(memory_file(name)?.modified()?)
}

/// What all machines hold of the computer's memory.
fn held_mib() -> Result<u64> {
    let told = std::fs::read_to_string("/sys/fs/cgroup/amuxvm.slice/memory.stat")?;
    let held = told.lines().find_map(|line| line.strip_prefix("anon "));
    Ok(held.context("what they hold")?.parse::<u64>()? >> 20)
}

/// Cuts the power at a random moment of a sleep or a wake: every process
/// is killed at once. What Postgres had said was safe must be there.
pub async fn cuts(rounds: usize, memory_gb: u32) -> Result<()> {
    let name = "cut";
    create(name, memory_gb, None).await?;
    run(name, BUSY).await?;
    let mut kept = 0;
    for round in 1..=rounds {
        let before = look(name).await?;
        again(|| stop(name)).await?;
        let waking = random(2) == 1;
        if waking {
            asleep(name).await?;
            again(|| start(name)).await?;
        }
        tokio::time::sleep(Duration::from_millis(random(if waking {
            700
        } else {
            3000
        })))
        .await;
        kill("amux-vmd.service");
        kill("amuxvm.slice");
        awake(name).await?;
        let boot = again(|| run(name, "cat /proc/sys/kernel/random/boot_id")).await?;
        if boot.trim() == before.boot {
            kept += 1;
        } else {
            again(|| run(name, BUSY)).await?;
        }
        let have: u64 = again(|| {
            run(
                name,
                "cd /; runuser -u postgres -- psql -qAtc 'select max(n) from ledger'",
            )
        })
        .await?
        .trim()
        .parse()?;
        ensure!(
            have >= before.ledger,
            "round {round}: the ledger went from {} to {have}",
            before.ledger
        );
        again(|| run(name, CHECK))
            .await
            .with_context(|| format!("round {round}"))?;
        println!(
            "{round}: {}",
            if waking { "waking" } else { "falling asleep" }
        );
    }
    println!("{rounds} power cuts, {kept} of them with programs kept: nothing written was lost");
    delete(name).await
}

/// One machine writes until the disk is full. Another, busy beside it, must
/// lose nothing: both are put to sleep, neither wakes while it is full, and
/// the other goes on once the first is deleted.
pub async fn fills(memory_gb: u32) -> Result<()> {
    let memory_mib = memory_gb * 1024;
    let (busy, writer) = ("fill-busy", "fill-writer");
    let store = std::path::Path::new("/var/lib/amuxvm/store");
    let ballast = store.join("ballast");
    create(busy, memory_gb, None).await?;
    run(busy, BUSY).await?;
    create(writer, memory_gb, None).await?;
    // Most of the room is taken at once, so that this ends in a minute.
    let free = os::fs::free_space(store)?;
    let take = free.saturating_sub((u64::from(memory_mib) * 2) << 20) / 4 * 3;
    let taken = Command::new("fallocate")
        .args(["-l", &take.to_string()])
        .arg(&ballast)
        .status()?;
    ensure!(taken.success(), "no ballast");
    let before = look(busy).await?;
    run(
        writer,
        "setsid sh -c 'cat /dev/zero > /root/fill' > /dev/null 2>&1 &",
    )
    .await?;
    let started = Instant::now();
    for name in [busy, writer] {
        while power(name).await? != MachinePower::Asleep {
            ensure!(
                started.elapsed() < Duration::from_secs(180),
                "{name} was not put to sleep"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    println!(
        "both asleep after {:.1}s, with {} MB free",
        started.elapsed().as_secs_f64(),
        os::fs::free_space(store)? >> 20
    );
    let refused = start(busy).await.err().context("it woke on a full disk")?;
    println!("asked to wake: {refused:#}");
    delete(writer).await?;
    std::fs::remove_file(&ballast)?;
    awake(busy).await?;
    let after = look(busy).await?;
    ensure!(after.boot == before.boot, "it started again");
    ensure!(after.ledger >= before.ledger, "the ledger went back");
    check(busy).await?;
    println!("the other goes on, with nothing lost");
    delete(busy).await
}

/// `count` machines asleep at once, then woken one after another and five
/// at a time.
pub async fn many(count: usize, memory_gb: u32) -> Result<()> {
    let names: Vec<_> = (0..count).map(|n| format!("many-{n}")).collect();
    let fill = "set -e; head -c 70M /dev/urandom > /run/noise; md5sum < /run/noise > /run/noise.sum; \
                cat /proc/sys/kernel/random/boot_id";
    let check = "cat /proc/sys/kernel/random/boot_id; md5sum < /run/noise | cmp - /run/noise.sum";
    let mut boots = Vec::new();
    for name in &names {
        create(name, memory_gb, None).await?;
        boots.push(run(name, fill).await?);
        asleep(name).await?;
    }
    println!("{count} asleep");
    let wake = |at: usize| {
        let (name, boot) = (names[at].clone(), boots[at].clone());
        async move {
            let started = Instant::now();
            start(&name).await?;
            let now = run(&name, "cat /proc/sys/kernel/random/boot_id").await?;
            let took = started.elapsed();
            ensure!(now == boot, "{name} started again");
            run(&name, check).await?;
            asleep(&name).await?;
            anyhow::Ok(took)
        }
    };
    let mut alone = Vec::new();
    for at in 0..count {
        alone.push(wake(at).await?);
    }
    let (middle, longest) = median(alone);
    println!("woken one at a time: median {middle:.2}s, longest {longest:.2}s");
    let mut together = Vec::new();
    for five in (0..count).collect::<Vec<_>>().chunks(5) {
        let waking: Vec<_> = five.iter().map(|&at| tokio::spawn(wake(at))).collect();
        for each in waking {
            together.push(each.await??);
        }
    }
    let (middle, longest) = median(together);
    println!("woken five at a time: median {middle:.2}s, longest {longest:.2}s");
    for name in &names {
        delete(name).await?;
        if power(name).await.is_ok() {
            bail!("{name} is still there");
        }
    }
    Ok(())
}
