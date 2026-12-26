//! SSH stdio transport helpers.

use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, ReadBuf};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use super::{Result, TransportError};

/// What the far host runs: amux's own hidden commands, which every amux
/// build answers to, so hosts on different releases still pair and link.
const RELAY_ARGS: [&str; 2] = ["internal", "ssh-link"];
const ADD_ARGS: [&str; 2] = ["internal", "ssh-add"];

/// The public installer, and what the far end says on its error stream as
/// it starts running it.
const INSTALL_URL: &str = "https://amux.sh/install";
const INSTALLING: &str = "amux: installing";

/// Where an install method puts `amux` when that place may not be on the
/// PATH of a command run over SSH. sshd hands the command to the remote
/// user's shell with no login or interactive startup, so the PATH there is
/// the system's default; an installer that adds its directory in a shell's
/// startup files (as amux's own does, in `.bashrc` or `.zshrc`) is not on it.
/// A new install method that puts amux somewhere off that default PATH adds
/// its directory here, in the same change.
const INSTALL_DIRS: [&str; 1] = ["$HOME/.amux/bin"];

/// How many bytes of the session's error stream are kept, from its end.
const STDERR_KEPT: usize = 2048;

/// How long a failed session's error stream is waited for once the caller
/// asks what it said: long enough for ssh to finish writing why it gave up.
const STDERR_PATIENCE: Duration = Duration::from_secs(1);

/// A running command as a byte stream: what it is given and what it prints.
/// Dropping it ends the command.
pub struct CommandIo {
    child: Child,
    stdout: ChildStdout,
    stdin: ChildStdin,
    stderr: Option<CommandStderr>,
}

impl CommandIo {
    /// What the session writes to its error stream, for saying why it ended:
    /// ssh's own refusals ("Permission denied (publickey)") and the far
    /// end's ("amux not found …") both arrive there. Taken once, before the
    /// stream is handed on.
    pub fn take_stderr(&mut self) -> Option<CommandStderr> {
        self.stderr.take()
    }

    /// Waits for the session to end: its exit status, the far command's or
    /// 255 for ssh's own failures.
    pub async fn ended(&mut self) -> Option<i32> {
        self.child.wait().await.ok()?.code()
    }
}

/// The tail of an SSH session's error stream, drained as it is written so
/// the session never stalls on a full pipe.
pub struct CommandStderr {
    kept: Arc<Mutex<Vec<u8>>>,
    reader: JoinHandle<()>,
    installing: Arc<Notify>,
}

impl CommandStderr {
    fn drain(mut stderr: ChildStderr) -> Self {
        let kept = Arc::new(Mutex::new(Vec::new()));
        let installing = Arc::new(Notify::new());
        let (sink, told) = (kept.clone(), installing.clone());
        let reader = tokio::spawn(async move {
            let mut chunk = [0_u8; 512];
            let mut said = false;
            while let Ok(read) = stderr.read(&mut chunk).await {
                if read == 0 {
                    break;
                }
                let mut kept = sink.lock().unwrap();
                kept.extend_from_slice(&chunk[..read]);
                // Wherever the reads split it, and whatever came with it.
                let marker = INSTALLING.as_bytes();
                if !said && kept.windows(marker.len()).any(|bytes| bytes == marker) {
                    said = true;
                    told.notify_one();
                }
                let excess = kept.len().saturating_sub(STDERR_KEPT);
                kept.drain(..excess);
            }
        });
        Self {
            kept,
            reader,
            installing,
        }
    }

    /// Waits for the far end to start installing amux; never ends on one
    /// that has it.
    pub async fn installing(&self) {
        self.installing.notified().await;
    }

    /// The last line the session said on its error stream: why it gave up,
    /// after whatever an installer or a login banner said before it.
    pub async fn last_line(self) -> String {
        let _ = tokio::time::timeout(STDERR_PATIENCE, self.reader).await;
        let kept = self.kept.lock().unwrap();
        String::from_utf8_lossy(&kept)
            .lines()
            .map(str::trim)
            .rfind(|line| !line.is_empty() && *line != INSTALLING)
            .unwrap_or_default()
            .to_owned()
    }

    /// What the session said on its error stream, as one line; empty when
    /// it said nothing. Waits briefly for a session that is still ending.
    pub async fn said(self) -> String {
        let _ = tokio::time::timeout(STDERR_PATIENCE, self.reader).await;
        let kept = self.kept.lock().unwrap();
        String::from_utf8_lossy(&kept)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// `failed`, with what `program` said appended when it said anything.
pub async fn with_said(failed: String, program: &str, stderr: Option<CommandStderr>) -> String {
    let said = match stderr {
        Some(stderr) => stderr.said().await,
        None => String::new(),
    };
    if said.is_empty() {
        failed
    } else {
        format!("{failed}; {program}: {said}")
    }
}

/// The ssh client `path` (a `PATH` value) runs, as an absolute path: on
/// Windows the system's OpenSSH (`ssh.exe` in System32\OpenSSH, which
/// Windows puts on the `PATH`), never an `ssh` beside amux's own exe or in
/// the working folder, which is where Windows would look first. Plain `ssh`
/// when there is none, so starting it fails saying it was not found.
fn ssh_program(path: &std::ffi::OsStr) -> std::ffi::OsString {
    os::paths::find_program(std::ffi::OsStr::new("ssh"), path)
        .map_or_else(|| "ssh".into(), std::path::PathBuf::into_os_string)
}

pub fn spawn_ssh_relay(target: &str, profile: uuid::Uuid) -> Result<CommandIo> {
    let profile = profile.to_string();
    spawn_ssh_amux_command(
        &ssh_program(&os::paths::current_path()),
        target,
        &[RELAY_ARGS[0], RELAY_ARGS[1], "--profile", &profile],
        "SSH relay",
    )
}

/// Runs `command`, a sandbox's line to the computer it runs on, as its
/// provider worded it.
pub fn spawn_line(command: &str) -> Result<CommandIo> {
    let mut line = Command::new("sh");
    line.args(["-c", command]);
    spawn(line, "the line to this machine's computer")
}

/// How an SSH session that a person is waiting on may ask them something.
#[derive(Clone, Debug, Default)]
pub struct Asking {
    /// The program ssh runs to ask, with its question as the one argument
    /// and the answer read from its output (`SSH_ASKPASS`).
    pub program: PathBuf,
    /// The SSH agent to use instead of this process's.
    pub agent: Option<PathBuf>,
}

/// Runs `amux internal ssh-add` at `target`, installing amux first when the
/// machine has none.
pub fn spawn_ssh_add(target: &str, asking: &Asking) -> Result<CommandIo> {
    let mut ssh = Command::new(ssh_program(&os::paths::current_path()));
    // A machine that is off or gone is said to be, not waited for.
    ssh.args(["-o", "ConnectTimeout=20", "-o", "ServerAliveInterval=15"]);
    ssh.env("SSH_ASKPASS", &asking.program)
        .env("SSH_ASKPASS_REQUIRE", "force");
    // ssh before 8.4 runs the program only where there is a display.
    if std::env::var_os("DISPLAY").is_none() {
        ssh.env("DISPLAY", ":0");
    }
    if let Some(agent) = &asking.agent {
        ssh.env("SSH_AUTH_SOCK", agent);
    }
    // Whoever lets go of it is done with the machine: ssh may be waiting for
    // an answer that will not come.
    ssh.kill_on_drop(true);
    spawn_ssh(ssh, target, &add_command(), "adding over SSH")
}

/// What the far end runs to be added: the installer when amux is nowhere to
/// be found, then amux, told that it is new. The installer is read whole
/// before any of it runs, so a download cut short runs nothing, and what it
/// prints goes to the error stream: the messages have the output to
/// themselves. It runs on the shell's own PATH: given the one with the
/// install directories added, it would find its directory already there and
/// leave the shell's startup files alone, so `amux` would not be found by
/// the person logging in later.
fn add_command() -> String {
    let path = INSTALL_DIRS.join(":");
    format!(
        "sh -c 'own=\"$PATH\"; PATH=\"$PATH:{path}\"; \
         if ! command -v amux >/dev/null 2>&1; then \
         echo \"{INSTALLING}\" >&2; \
         if command -v curl >/dev/null 2>&1; then script=$(curl -fsSL {INSTALL_URL} </dev/null); \
         else script=$(wget -qO- {INSTALL_URL} </dev/null); fi || exit 1; \
         printf \"%s\\n\" \"$script\" | PATH=\"$own\" sh >&2 || exit 1; \
         set -- \"$@\" --installed; fi; \
         exec amux \"$@\"' amux {}",
        ADD_ARGS.join(" ")
    )
}

fn spawn_ssh_amux_command(
    program: &std::ffi::OsStr,
    target: &str,
    amux_args: &[&str],
    label: &str,
) -> Result<CommandIo> {
    let command = remote_amux_command(amux_args).ok_or_else(|| {
        TransportError::Config(format!("{label} has an argument a shell would read"))
    })?;
    let mut ssh = Command::new(program);
    ssh.args(BATCH);
    spawn_ssh(ssh, target, &command, label)
}

/// Starts `ssh`, which holds its options so far, running `command` at
/// `target`.
fn spawn_ssh(mut ssh: Command, target: &str, command: &str, label: &str) -> Result<CommandIo> {
    if target.trim().is_empty() {
        return Err(TransportError::Config(format!(
            "{label} target must not be empty"
        )));
    }
    if target.starts_with('-') {
        return Err(TransportError::Config(format!(
            "{label} target must not begin with '-'"
        )));
    }
    ssh.args(["-T", "--", target, command]);
    spawn(ssh, label)
}

/// Starts `command` with its input and output as the stream.
fn spawn(mut command: Command, label: &str) -> Result<CommandIo> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| TransportError::Config(format!("{label} child stdin was not piped")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| TransportError::Config(format!("{label} child stdout was not piped")))?;
    let stderr = child.stderr.take().map(CommandStderr::drain);

    Ok(CommandIo {
        child,
        stdout,
        stdin,
        stderr,
    })
}

/// Has ssh fail rather than ask: for a link nobody is watching.
const BATCH: [&str; 2] = ["-o", "BatchMode=yes"];

/// The command the far end runs: `amux ARGS`, with amux found on the PATH or
/// in one of [`INSTALL_DIRS`], or a line saying where it was looked for.
///
/// It is handed to `sh`, not run as it stands, because the far user's own
/// shell may be any shell and only a POSIX one can be relied on to search
/// the extra directories. The script sits in single quotes and holds none,
/// so the far shell passes it to `sh` untouched; the arguments are plain
/// words, refused otherwise, so no shell reads anything into them. A far
/// host without `sh` (Windows) is not reachable over SSH.
fn remote_amux_command(amux_args: &[&str]) -> Option<String> {
    let plain = |arg: &&str| {
        !arg.is_empty()
            && arg
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    if !amux_args.iter().all(plain) {
        return None;
    }
    let script = remote_amux_script();
    Some(format!("sh -c '{script}' amux {}", amux_args.join(" ")))
}

fn remote_amux_script() -> String {
    let path = INSTALL_DIRS.join(":");
    let shown = INSTALL_DIRS.map(|dir| dir.replace("$HOME", "~")).join(", ");
    format!(
        "command -v amux >/dev/null 2>&1 || PATH=\"$PATH:{path}\"; \
         command -v amux >/dev/null 2>&1 || {{ echo \"amux not found on PATH or in {shown}\" >&2; exit 127; }}; \
         exec amux \"$@\""
    )
}

impl Drop for CommandIo {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

impl AsyncRead for CommandIo {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stdout).poll_read(cx, buf)
    }
}

impl AsyncWrite for CommandIo {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.stdin).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stdin).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stdin).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ssh is the one on the PATH, by its whole path, as the system's
    /// OpenSSH client is found on Windows (`ssh.exe`).
    #[test]
    fn ssh_is_found_on_the_path_by_its_whole_path() {
        let dir = tempfile::tempdir().unwrap();
        let ssh = dir.path().join(os::paths::exe_name("ssh"));
        std::fs::write(&ssh, "").unwrap();
        os::fs::make_executable(&ssh).unwrap();
        let path = std::env::join_paths([dir.path()]).unwrap();
        assert_eq!(
            std::path::PathBuf::from(ssh_program(&path)),
            std::path::absolute(&ssh).unwrap()
        );
        let empty = tempfile::tempdir().unwrap();
        let none = std::env::join_paths([empty.path()]).unwrap();
        assert_eq!(ssh_program(&none), "ssh");
    }

    /// The dial on every OS, Windows among them: the `ssh` the PATH finds
    /// (here a stand-in, `ssh.exe` on Windows) starts by its whole path,
    /// carries the session both ways over its standard streams, and what
    /// it says on its error stream as it gives up is kept to explain the
    /// failure. The stand-in answers as a far end would: SSH with a Windows
    /// machine at the far end is out of scope, but the dial from one is not.
    #[tokio::test]
    async fn the_ssh_on_the_path_carries_the_session_and_says_why_it_ended() {
        use provider_fakes::dispatch;
        use tokio::io::AsyncWriteExt as _;

        let dir = tempfile::tempdir().unwrap();
        let stand_in = dispatch::program(dir.path(), "ssh");
        dispatch::install(
            &provider_fakes::binaries::path(dispatch::BINARY),
            &stand_in,
            &dispatch::Plan::Answer {
                lines: 1,
                stdout: "the far end answered\n".to_owned(),
                stderr: "Connection to far closed by remote host.\n".to_owned(),
                code: 255,
            },
        )
        .unwrap();
        let path = std::env::join_paths([dir.path()]).unwrap();
        let ssh = ssh_program(&path);
        assert_eq!(
            std::path::PathBuf::from(&ssh),
            std::path::absolute(&stand_in).unwrap()
        );

        let profile = uuid::Uuid::nil().to_string();
        let mut io = spawn_ssh_amux_command(
            &ssh,
            "far",
            &[RELAY_ARGS[0], RELAY_ARGS[1], "--profile", &profile],
            "SSH relay",
        )
        .unwrap();
        let stderr = io.take_stderr();
        io.write_all(b"the near end's first flight\n")
            .await
            .unwrap();
        io.flush().await.unwrap();
        let mut out = String::new();
        io.read_to_string(&mut out).await.unwrap();
        assert_eq!(out, "the far end answered\n");
        assert_eq!(
            with_said("the link ended".to_owned(), "ssh", stderr).await,
            "the link ended; ssh: Connection to far closed by remote host."
        );
    }

    #[test]
    fn the_script_survives_single_quotes_and_names_where_it_looks() {
        let script = remote_amux_script();
        assert!(!script.contains('\''), "{script}");
        // Spelled out because the far end's shell, not this code, reads it:
        // a change here wants checking over a real SSH login, with and
        // without amux in each directory.
        assert_eq!(
            script,
            "command -v amux >/dev/null 2>&1 || PATH=\"$PATH:$HOME/.amux/bin\"; \
             command -v amux >/dev/null 2>&1 || { echo \"amux not found on PATH or in \
             ~/.amux/bin\" >&2; exit 127; }; exec amux \"$@\""
        );
    }

    #[test]
    fn an_argument_a_shell_would_read_is_refused() {
        for arg in ["", "a b", "$(id)", "x;y", "'", "~"] {
            assert_eq!(remote_amux_command(&["internal", arg]), None, "{arg:?}");
        }
        let profile = uuid::Uuid::nil().to_string();
        assert!(remote_amux_command(&["internal", "ssh-link", "--profile", &profile]).is_some());
    }

    /// A stand-in for ssh that drops its options and target and runs the
    /// command as sshd does: as one string, through a shell, with nothing
    /// but HOME and the system's default PATH: a Unix far end, here.
    #[cfg(not(windows))] // out of scope on Windows: SSH with a Windows far end
    fn fake_ssh(dir: &std::path::Path, home: &std::path::Path) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let ssh = dir.join("ssh");
        std::fs::write(
            &ssh,
            format!(
                "#!/bin/sh\nwhile [ \"$1\" != -- ]; do shift; done; shift 2\n\
                 exec env -i HOME='{}' PATH=/usr/bin:/bin sh -c \"$*\"\n",
                home.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        ssh
    }

    #[cfg(not(windows))] // out of scope on Windows: SSH with a Windows far end
    #[tokio::test]
    async fn amux_in_the_installers_directory_runs_though_it_is_off_the_path() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let bin = home.join(".amux/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("amux"), "#!/bin/sh\necho \"installed amux $*\"\n").unwrap();
        std::fs::set_permissions(bin.join("amux"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let ssh = fake_ssh(dir.path(), &home);

        let mut io = spawn_ssh_amux_command(ssh.as_os_str(), "far", &RELAY_ARGS, "test").unwrap();
        let mut out = String::new();
        io.read_to_string(&mut out).await.unwrap();
        assert_eq!(out, "installed amux internal ssh-link\n");
    }

    #[cfg(not(windows))] // out of scope on Windows: SSH with a Windows far end
    #[tokio::test]
    async fn a_far_end_without_amux_says_where_it_looked() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let ssh = fake_ssh(dir.path(), &home);

        let mut io = spawn_ssh_amux_command(ssh.as_os_str(), "far", &RELAY_ARGS, "test").unwrap();
        let stderr = io.take_stderr();
        let mut out = Vec::new();
        io.read_to_end(&mut out).await.unwrap();
        assert!(out.is_empty());
        assert_eq!(
            with_said("the exchange ended".to_owned(), "ssh", stderr).await,
            "the exchange ended; ssh: amux not found on PATH or in ~/.amux/bin"
        );
    }

    /// The far end's `curl` and `sh`, with the installer it would fetch.
    #[cfg(not(windows))] // out of scope on Windows: SSH with a Windows far end
    #[tokio::test]
    async fn a_machine_without_amux_gets_it_first() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let tools = dir.path().join("tools");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&tools).unwrap();
        let write = |path: &std::path::Path, text: &str| {
            std::fs::write(path, text).unwrap();
            os::fs::make_executable(path).unwrap();
        };
        write(
            &tools.join("curl"),
            "#!/bin/sh\ncat <<'END'\necho Downloading\nmkdir -p ~/.amux/bin\n\
             printf '#!/bin/sh\\necho \"new amux $*\"\\n' > ~/.amux/bin/amux\nchmod +x ~/.amux/bin/amux\nEND\n",
        );
        let add = async || {
            let ran = Command::new("env")
                .args(["-i", &format!("HOME={}", home.display())])
                .arg(format!("PATH={}:/usr/bin:/bin", tools.display()))
                .args(["sh", "-c", &add_command()])
                .output()
                .await
                .unwrap();
            [ran.stdout, ran.stderr].map(|said| String::from_utf8(said).unwrap())
        };
        assert_eq!(
            add().await,
            [
                "new amux internal ssh-add --installed\n".to_owned(),
                format!("{INSTALLING}\nDownloading\n"),
            ]
        );
        assert_eq!(add().await, ["new amux internal ssh-add\n", ""]);

        // A download that fails runs nothing, and says why last.
        std::fs::remove_dir_all(home.join(".amux")).unwrap();
        write(
            &tools.join("curl"),
            "#!/bin/sh\necho 'curl: (6) Could not resolve host: amux.sh' >&2\nexit 6\n",
        );
        assert_eq!(
            add().await,
            [
                String::new(),
                format!("{INSTALLING}\ncurl: (6) Could not resolve host: amux.sh\n")
            ]
        );
    }
}
