//! Folders that are machines as far as amux in them can tell: each with a
//! home and a config of its own, running the amux under test and whatever that
//! starts. Whoever keeps them says when one runs, stands still or ends.
//!
//! A machine's processes are those that have its folder in their environment
//! or their command, and their children.

use std::collections::BTreeSet;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use sandbox_core::provider::RunOutput;

/// How long between looks at what is to end.
const LOOK: Duration = Duration::from_millis(50);

/// How long a command run on a machine has.
const RUN_WITHIN: Duration = Duration::from_secs(100);

/// Where a machine finds the system's own programs.
const SYSTEM: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

/// What every machine is made with.
#[derive(Clone, Debug)]
pub struct Inside {
    /// The amux under test.
    pub amux: PathBuf,
    /// Put first on the machine's PATH: its agents' programs.
    pub programs: PathBuf,
    /// Set for everything the machine runs.
    pub environment: Vec<(String, String)>,
}

/// A story that failed while it held one still ends all of it, on its way out:
/// a second panic there would hide the first.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What runs the machines whose folders are in one.
pub(crate) struct Programs {
    root: PathBuf,
    inside: Inside,
}

impl Programs {
    /// `root` is short: a socket's path has little room on a Mac.
    pub fn new(root: &Path, inside: Inside) -> io::Result<Self> {
        std::fs::create_dir_all(root)?;
        let programs = Self {
            root: root.canonicalize()?,
            inside,
        };
        programs.write_tools()?;
        ends_with(std::process::id(), &programs.root)?;
        Ok(programs)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Ends every machine and takes the folders away. `machines` of them say
    /// what they last did where the story failed.
    pub fn end(&self, machines: impl Iterator<Item = PathBuf>) {
        self.signal(&self.root, "KILL");
        if std::thread::panicking() {
            machines.for_each(|folder| say_log(&folder));
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }

    /// A program that was killed may still finish what it was writing, or have
    /// started another meanwhile.
    pub fn erase(&self, folder: &Path) -> io::Result<()> {
        const TRIES: usize = 50;
        for _ in 1..TRIES {
            self.signal(folder, "KILL");
            match std::fs::remove_dir_all(folder) {
                Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => {
                    std::thread::sleep(LOOK);
                }
                done => return done,
            }
        }
        std::fs::remove_dir_all(folder)
    }

    /// An empty disk.
    pub fn make(&self, folder: &Path) -> io::Result<()> {
        std::fs::create_dir_all(folder.join("home"))?;
        // An image's own, which is nobody's work.
        std::fs::write(folder.join("home/welcome.txt"), "Welcome.\n")?;
        std::fs::create_dir_all(folder.join("etc"))
    }

    fn tools(&self) -> PathBuf {
        self.root.join("bin")
    }

    /// What a machine finds before the system's own programs. amux installs
    /// the agents' programs under `timeout`: a machine has the test's, and
    /// what an installer writes would be on this computer.
    fn write_tools(&self) -> io::Result<()> {
        let timeout = self.tools().join("timeout");
        std::fs::create_dir_all(self.tools())?;
        std::fs::write(&timeout, "#!/bin/sh\nexit 0\n")?;
        #[cfg(unix)] // out of scope on Windows: holding sandboxes
        std::fs::set_permissions(
            &timeout,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )?;
        Ok(())
    }

    /// The machine's own config: written again before anything is run, for
    /// a disk copied from another machine's.
    fn write_config(&self, folder: &Path) -> io::Result<()> {
        let root = folder.join("root");
        let config = format!(
            "root = {:?}\nhost_name = \"sandbox\"\nsupervisor = false\nupdates = \"manual\"\n\
             keep_awake = false\ntelemetry = false\n[agent]\ngrace_secs = 20\ndrain_secs = 5\n",
            root.display().to_string(),
        );
        std::fs::write(folder.join("config.toml"), config)
    }

    /// Sends every process of the machines in `folder` a signal.
    pub fn signal(&self, folder: &Path, signal: &str) {
        let pids = processes(folder);
        if pids.is_empty() {
            return;
        }
        let _ = Command::new("kill")
            .arg(format!("-{signal}"))
            .args(pids.iter().map(u32::to_string))
            .stderr(Stdio::null())
            .status();
    }

    /// Runs `script` on the machine in `folder`, whose boot is called `boot`.
    /// Once `is_cut_off` nobody hears of it any more, and it is left to go on.
    pub fn run(
        &self,
        folder: &Path,
        boot: &str,
        script: &str,
        input: &[u8],
        is_cut_off: impl Fn() -> bool,
    ) -> io::Result<RunOutput> {
        self.write_config(folder)?;
        // Nothing of the developer's own: an agent found there would be started
        // as the machine's.
        let path = std::env::join_paths(
            [self.inside.programs.clone()]
                .into_iter()
                .chain(self.inside.amux.parent().map(Path::to_owned))
                .chain([self.tools()])
                .chain(SYSTEM.map(PathBuf::from)),
        )
        .map_err(io::Error::other)?;
        let mut child = Command::new("sh")
            // Named, so the shell is one of the machine's processes.
            .args(["-c", script])
            .arg(folder)
            .current_dir(folder.join("home"))
            .env("HOME", folder.join("home"))
            .env("PATH", path)
            .env("AMUX_CONFIG", folder.join("config.toml"))
            // Its own disk's, where a wrapper of the test's would have the
            // agents in it keep their chats in a folder of the test's.
            .env("CLAUDE_CONFIG_DIR", folder.join("home/.claude"))
            .env("AMUX_TEST_BOOT_ID", boot)
            .env("PRETEND_MACHINE", folder)
            // Its own disk's: what amux keeps outside the home, and what
            // cleaning searches the whole of.
            .env("AMUX_TEST_DISK", folder)
            .env("GIT_CONFIG_SYSTEM", folder.join("etc/gitconfig"))
            .env_remove("AMUX_LOG")
            .env_remove("RUST_LOG")
            .envs(self.inside.environment.iter().cloned())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().expect("a pipe");
        // A script that reads nothing is no error of the caller's.
        let _ = stdin.write_all(input);
        drop(stdin);
        let until = Instant::now() + RUN_WITHIN;
        while child.try_wait()?.is_none() {
            if is_cut_off() {
                std::thread::spawn(move || child.wait());
                return Err(io::Error::from(io::ErrorKind::ConnectionReset));
            }
            if Instant::now() > until {
                let _ = child.kill();
                return Err(io::Error::from(io::ErrorKind::TimedOut));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let ran = child.wait_with_output()?;
        Ok(RunOutput {
            exit_code: ran.status.code().unwrap_or(-1),
            stdout: ran.stdout,
            stderr: ran.stderr,
        })
    }
}

/// Prints the end of what the daemon of the machine in `folder` logged.
fn say_log(folder: &Path) {
    const MOST: usize = 12_000;
    let log = std::fs::read_to_string(folder.join("root/daemon.log")).unwrap_or_default();
    let from = log.ceil_char_boundary(log.len().saturating_sub(MOST));
    eprintln!("---- {} ----\n{}", folder.display(), &log[from..]);
}

/// Prints the machines' processes under the folder whose name is `$1$2`:
/// those that have it in their environment or their command, and all their
/// children. macOS shows no environment of its own programs, a `sleep` for
/// one, so those are found by the other two. The name comes in two parts, or
/// this search would find itself.
const FIND: &str = r#"
find_programs() {
    case $(uname) in Darwin) every=-axwwE ;; *) every=axwwe ;; esac
    ps "$every" -o pid=,ppid=,command= | LC_ALL=C awk -v head="$1" -v tail="$2" '
        BEGIN { folder = head tail }
        {
            parent[$1] = $2
            rest = $0
            while (at = index(rest, folder)) {
                rest = substr(rest, at + length(folder))
                # Whole, or a machine called m1 would take those of m10.
                if (rest !~ /^[[:alnum:]-]/) { found[$1]; break }
            }
        }
        END {
            # Each round finds the children of those found before, and no tree
            # is deeper than there are processes.
            for (round = 0; round < NR; round++) {
                more = 0
                for (pid in parent)
                    if (!(pid in found) && (parent[pid] in found)) { found[pid]; more = 1 }
                if (!more) break
            }
            for (pid in found) print pid
        }'
}
"#;

/// `folder` as the search takes it.
fn halves(folder: &Path) -> [String; 2] {
    let mut head = folder.display().to_string();
    let tail = head.pop().map(String::from).unwrap_or_default();
    [head, tail]
}

/// Has every machine under `root` killed once the process `story` is gone: a
/// story stopped from outside ends nothing itself.
pub fn ends_with(story: u32, root: &Path) -> io::Result<()> {
    // All at once, as a program that is frozen stays so when only its parent
    // is killed. What was running may have started more meanwhile.
    const WATCH: &str = r#"
while kill -0 "$3" 2>/dev/null; do sleep 1; done
for _ in 1 2 3 4 5 6 7 8 9 10; do
    pids=$(find_programs "$1" "$2")
    [ -n "$pids" ] || break
    kill -KILL $pids 2>/dev/null
    sleep 0.1
done"#;
    let mut watcher = Command::new("sh");
    // Out of reach of what ends the story with all its processes.
    #[cfg(unix)] // out of scope on Windows: holding sandboxes
    std::os::unix::process::CommandExt::process_group(&mut watcher, 0);
    watcher
        .args(["-c", &format!("{FIND}{WATCH}"), "ends-with"])
        .args(halves(root))
        .arg(story.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}

/// The processes of the machines in `folder`.
fn processes(folder: &Path) -> BTreeSet<u32> {
    let script = format!("{FIND}find_programs \"$1\" \"$2\"");
    let found = Command::new("sh")
        .args(["-c", &script, "find"])
        .args(halves(folder))
        .output()
        .map(|found| String::from_utf8_lossy(&found.stdout).into_owned())
        .unwrap_or_default();
    found
        .lines()
        .filter_map(|pid| pid.parse().ok())
        .filter(|pid| *pid != std::process::id())
        .collect()
}

/// Copies a machine's folder whole. The sockets in it are left behind, as
/// what answers on them is.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (kind, into) = (entry.file_type()?, to.join(entry.file_name()));
        if kind.is_dir() {
            copy(&entry.path(), &into)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &into)?;
        } else if kind.is_symlink() {
            #[cfg(unix)] // out of scope on Windows: holding sandboxes
            std::os::unix::fs::symlink(std::fs::read_link(entry.path())?, &into)?;
        }
    }
    Ok(())
}
