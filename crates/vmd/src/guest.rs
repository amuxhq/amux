//! Running a command inside a machine, over the socket Firecracker puts
//! between the two. Nothing here needs the machine's network.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};

/// Where a machine listens for commands, and where it asks its server to
/// put it to sleep.
const COMMANDS: u32 = 1024;
pub const REQUESTS: u32 = 1025;

/// Runs inside, as root, to put the machine to sleep.
pub const SLEEP: &str = "echo sleep | socat - VSOCK-CONNECT:2:1025";

/// What a machine's system has for `run`. A disk keeps the one it was made
/// with for as long as it lives, so what is said between the two may not
/// change.
pub const RUNNER: &str = include_str!("guest/amux-run");
pub const RUNNER_SOCKET: &str = include_str!("guest/amux-run.socket");
pub const RUNNER_SERVICE: &str = include_str!("guest/amux-run@.service");

/// Writes everything out and holds the disk still. The machine undoes it
/// itself if it is still running five seconds later, so that a server that
/// fails here doesn't leave it stuck.
const FREEZE: &str = "set -e
sync
( sleep 5; fsfreeze -u / ) >/dev/null 2>&1 & echo $! > /run/amux-thaw
fsfreeze -f /";

/// Whether the machine answers, which also undoes a freeze it was saved
/// with and sets its clock.
fn wake_script(now: Duration) -> String {
    format!(
        "if [ -e /run/amux-thaw ]; then kill $(cat /run/amux-thaw); fsfreeze -u /; \
         rm /run/amux-thaw; fi 2>/dev/null; date -s @{}.{:09} >/dev/null",
        now.as_secs(),
        now.subsec_nanos()
    )
}

pub struct Output {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Runs `script` as root with `input` on its standard input.
pub fn run(socket: &Path, script: &str, input: &[u8], within: Option<Duration>) -> Result<Output> {
    let mut stream = UnixStream::connect(socket).context("the machine isn't running")?;
    stream.set_read_timeout(within)?;
    stream.set_write_timeout(within)?;
    writeln!(stream, "CONNECT {COMMANDS}")?;
    let mut stream = BufReader::new(stream);
    let mut line = String::new();
    stream.read_line(&mut line)?;
    if !line.starts_with("OK ") {
        bail!("the machine isn't listening yet");
    }
    let to = stream.get_mut();
    writeln!(to, "{} {}", script.len(), input.len())?;
    to.write_all(script.as_bytes())?;
    to.write_all(input)?;
    line.clear();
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
    run(socket, &wake_script(now), b"", Some(Duration::from_secs(2)))
        .is_ok_and(|output| output.code == 0)
}

pub fn freeze(socket: &Path) -> Result<()> {
    let output = run(socket, FREEZE, b"", Some(Duration::from_secs(60)))?;
    if output.code != 0 {
        bail!("{}", String::from_utf8_lossy(&output.stderr));
    }
    Ok(())
}
