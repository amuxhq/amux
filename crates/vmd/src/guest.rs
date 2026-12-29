//! Running a command inside a machine, over the socket Firecracker puts
//! between the two. Nothing here needs the machine's network.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};

/// Where a machine listens for commands, where it asks its server to put it
/// to sleep, and its line to the amux of the profile that has it.
const COMMANDS: u32 = 1024;
pub const REQUESTS: u32 = 1025;
pub const LINKS: u32 = 1026;

/// How long a machine that answers may be without a listener.
const LISTENS_WITHIN: Duration = Duration::from_secs(5);
/// Writing out everything a build left may take a while.
const FREEZES_WITHIN: Duration = Duration::from_secs(60);

/// What a machine's system has for `run`. A disk keeps the one it was made
/// with for as long as it lives, so what is said between the two may not
/// change.
pub const RUNNER: &str = include_str!("guest/amux-run");
pub const RUNNER_SOCKET: &str = include_str!("guest/amux-run.socket");
pub const RUNNER_SERVICE: &str = include_str!("guest/amux-run@.service");

/// What a machine on a Mac has for its network, and whom it asks for names:
/// the address the Mac answers for them at.
pub const NET_SERVICE: &str = include_str!("guest/amux-net.service");
pub const NET_NAMES: &str = "[Resolve]\nDNS=10.213.0.1\n";

/// Writes everything out and holds the disk still. The machine undoes it
/// itself if it is still running five seconds later, so that a server that
/// fails here doesn't leave it stuck. A server that fails leaves this
/// running, too: one at a time, and the last one counts.
const FREEZE: &str = "set -e
exec 9>/run/amux-freeze; flock 9
if [ -e /run/amux-thaw ]; then kill $(cat /run/amux-thaw) || true; fsfreeze -u / || true; fi 2>/dev/null
( sleep 5; fsfreeze -u / ) >/dev/null 2>&1 9>&- & echo $! > /run/amux-thaw
sync
fsfreeze -f /";

/// Drops what the machine keeps of its files in memory but for the 500 MB it
/// used last, which would be most of what a sleep saves. Only what is on the
/// disk can go, so everything is written out first. The kernel says no when
/// it finds a little less than it was asked for. Says so if it dropped any.
const TRIM: &str = r#"sync
over=$(awk '/^(Active|Inactive)\(file\)/ { kb += $2 } END { if (kb > 512000) print kb - 512000 }' /proc/meminfo)
[ -n "$over" ] || exit 0
[ -e /sys/fs/cgroup/memory.reclaim ] || { echo "its kernel can't trim" >&2; exit 1; }
echo "${over}K" > /sys/fs/cgroup/memory.reclaim
echo trimmed"#;

/// Undoes a freeze the machine was saved with.
const THAW: &str = "exec 9>/run/amux-freeze; flock 9
if [ -e /run/amux-thaw ]; then kill $(cat /run/amux-thaw); fsfreeze -u /; rm /run/amux-thaw; fi 2>/dev/null";

/// Has the amux in it sleep now if nothing goes on, which it alone can tell.
/// It says so itself then, as after its usual while.
const REST: &str = "exec amux internal sandbox rest";

/// What this service runs in a machine for itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Own {
    /// Whether it answers.
    Wake,
    Freeze,
    Trim,
}

impl Own {
    /// Which of them `script` is; none for one that somebody asked for. For
    /// whatever stands in for a machine on a computer of its own, where these
    /// would hold that computer's disk still and set its clock.
    pub fn of(script: &str) -> Option<Own> {
        match script {
            FREEZE => Some(Own::Freeze),
            TRIM => Some(Own::Trim),
            _ => script.starts_with(THAW).then_some(Own::Wake),
        }
    }
}

/// Whether the machine answers, which also undoes a freeze and sets its
/// clock.
fn wake_script(now: Duration) -> String {
    format!(
        "{THAW}
date -s @{}.{:09} >/dev/null",
        now.as_secs(),
        now.subsec_nanos()
    )
}

pub struct Output {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Reaches what runs commands inside. Firecracker now and then drops a
/// connection before anything is asked on it.
fn connect(socket: &Path, within: Option<Duration>) -> Result<BufReader<UnixStream>> {
    let mut stream = UnixStream::connect(socket).context("the machine isn't running")?;
    stream.set_read_timeout(within)?;
    stream.set_write_timeout(within)?;
    writeln!(stream, "CONNECT {COMMANDS}")?;
    let mut stream = BufReader::new(stream);
    let mut line = String::new();
    stream.read_line(&mut line)?;
    if !line.starts_with("OK ") {
        bail!("the machine isn't listening");
    }
    Ok(stream)
}

/// Runs `script` as root with `input` on its standard input.
pub fn run(socket: &Path, script: &str, input: &[u8]) -> Result<Output> {
    let started = Instant::now();
    loop {
        match connect(socket, None) {
            Ok(stream) => return ask(stream, script, input),
            Err(error) if started.elapsed() > LISTENS_WITHIN => return Err(error),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn ask(mut stream: BufReader<UnixStream>, script: &str, input: &[u8]) -> Result<Output> {
    let mut line = String::new();
    let to = stream.get_mut();
    writeln!(to, "{} {}", script.len(), input.len())?;
    to.write_all(script.as_bytes())?;
    to.write_all(input)?;
    stream.read_line(&mut line)?;
    let mut numbers = line.split_whitespace().map(str::parse::<i64>);
    let mut number = || -> Result<i64> {
        Ok(numbers
            .next()
            .context("the machine stopped before the command ended")??)
    };
    let (code, stdout, stderr) = (number()?, number()?, number()?);
    let mut read = |length: i64| -> Result<Vec<u8>> {
        let mut bytes = vec![0; usize::try_from(length)?];
        stream.read_exact(&mut bytes)?;
        Ok(bytes)
    };
    Ok(Output {
        code: i32::try_from(code)?,
        stdout: read(stdout)?,
        stderr: read(stderr)?,
    })
}

pub fn answers(socket: &Path) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    connect(socket, Some(Duration::from_secs(2)))
        .and_then(|stream| ask(stream, &wake_script(now), b""))
        .is_ok_and(|output| output.code == 0)
}

/// Whether there was anything to drop.
pub fn trim(socket: &Path) -> Result<bool> {
    let output = ask(connect(socket, Some(FREEZES_WITHIN))?, TRIM, b"")?;
    if output.code != 0 {
        bail!("{}", String::from_utf8_lossy(&output.stderr));
    }
    Ok(!output.stdout.is_empty())
}

pub fn freeze(socket: &Path) -> Result<()> {
    own(socket, FREEZE)
}

pub fn rest(socket: &Path) -> Result<()> {
    own(socket, REST)
}

fn own(socket: &Path, script: &str) -> Result<()> {
    let output = ask(connect(socket, Some(FREEZES_WITHIN))?, script, b"")?;
    if output.code != 0 {
        bail!("{}", String::from_utf8_lossy(&output.stderr));
    }
    Ok(())
}
