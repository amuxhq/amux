//! amux in a terminal the test holds, answering the queries a real
//! terminal answers.

use std::io::{Read as _, Write};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use portable_pty::{CommandBuilder, ExitStatus, MasterPty, PtySize, native_pty_system};
use tokio::sync::{mpsc, oneshot};

use super::PATIENCE;
use super::desk::Desk;

/// amux running in a terminal the test holds: everything
/// it wrote, and the screen a terminal would show.
pub struct Term {
    /// The process's id, which leads its own process group: the terminal
    /// starts it in a session of its own.
    pid: i32,
    keys: Mutex<Box<dyn Write + Send>>,
    output: mpsc::Receiver<Vec<u8>>,
    exited: oneshot::Receiver<ExitStatus>,
    /// Held for the terminal's life: closing it ends the terminal.
    _master: Box<dyn MasterPty + Send>,
    written: Vec<u8>,
    screen: vt100::Parser,
}

impl Term {
    /// `binary args…` against the desk's install, in a terminal of its own.
    pub fn run(desk: &Desk, binary: &Path, args: &[&str], rows: u16, cols: u16) -> Term {
        Term::run_with(desk, binary, args, &[], rows, cols)
    }

    /// As [`Term::run`], with `env` set besides.
    pub fn run_with(
        desk: &Desk,
        binary: &Path,
        args: &[&str],
        env: &[(&str, &str)],
        rows: u16,
        cols: u16,
    ) -> Term {
        prepare_fork();
        let pair = native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("a terminal opens");
        let mut command = CommandBuilder::new(binary);
        command.args(args);
        command.cwd(&desk.work);
        command.env_remove("AMUX_LOG");
        command.env("AMUX_CONFIG", &desk.config);
        command.env("PATH", desk.path());
        command.env("TERM", "xterm-256color");
        command.env(super::NO_DISCOVERY.0, super::NO_DISCOVERY.1);
        for (name, value) in env {
            command.env(name, value);
        }
        let mut child = pair
            .slave
            .spawn_command(command)
            .expect("amux starts in a terminal");
        drop(pair.slave);
        let pid = child
            .process_id()
            .and_then(|pid| i32::try_from(pid).ok())
            .expect("amux has a process id");
        let mut reader = pair.master.try_clone_reader().expect("the terminal reads");
        let keys = pair.master.take_writer().expect("the terminal takes keys");

        // Plain threads, so the test's runtime never waits on a read that
        // blocks while anything holds the terminal.
        let (output_tx, output) = mpsc::channel(256);
        std::thread::spawn(move || {
            let mut buffer = [0; 4096];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => return,
                    Ok(read) => {
                        if output_tx.blocking_send(buffer[..read].to_vec()).is_err() {
                            return;
                        }
                    }
                }
            }
        });
        let (exit_tx, exited) = oneshot::channel();
        std::thread::spawn(move || {
            if let Ok(status) = child.wait() {
                let _ = exit_tx.send(status);
            }
        });
        Term {
            pid,
            keys: Mutex::new(keys),
            output,
            exited,
            _master: pair.master,
            written: Vec::new(),
            screen: vt100::Parser::new(rows, cols, 0),
        }
    }

    /// Answers the queries a terminal answers: the cursor position, which
    /// the fleet's terminal library asks when it starts, and the device
    /// attributes the client asks after its colour queries, to know the
    /// terminal has answered them all. Answers are typed into amux, as a
    /// terminal types them.
    async fn answer(&self, bytes: &[u8]) {
        if bytes.windows(4).any(|window| window == b"\x1b[6n") {
            let (row, col) = self.screen.screen().cursor_position();
            self.type_keys(format!("\x1b[{};{}R", row + 1, col + 1).as_bytes())
                .await;
        }
        if bytes.windows(3).any(|window| window == b"\x1b[c") {
            self.type_keys(b"\x1b[?1;2c").await;
        }
    }

    pub fn said(&self) -> String {
        String::from_utf8_lossy(&self.written).into_owned()
    }

    pub fn contents(&self) -> String {
        self.screen.screen().contents()
    }

    /// Reads until `done` holds of what the terminal shows.
    pub async fn until(&mut self, what: &str, done: impl Fn(&Term) -> bool) {
        self.until_within(what, PATIENCE, done).await;
    }

    /// Reads until `done` holds, failing once `patience` has passed.
    pub async fn until_within(
        &mut self,
        what: &str,
        patience: Duration,
        done: impl Fn(&Term) -> bool,
    ) {
        let waited = tokio::time::timeout(patience, async {
            while !done(self) {
                match self.output.recv().await {
                    Some(bytes) => {
                        self.written.extend_from_slice(&bytes);
                        self.screen.process(&bytes);
                        self.answer(&bytes).await;
                    }
                    None => return false,
                }
            }
            true
        })
        .await;
        assert!(
            waited == Ok(true),
            "waiting for {what}; the terminal shows:\n{}\nand was written:\n{}",
            self.contents(),
            self.said()
        );
    }

    /// Reads until the screen shows `text` now.
    pub async fn shows(&mut self, text: &str) {
        self.until(text, |term| term.contents().contains(text))
            .await;
    }

    /// Types `keys` into amux. A few keys at a time fit the terminal's
    /// buffer, so the write does not wait on amux reading them.
    pub async fn type_keys(&self, keys: &[u8]) {
        let mut writer = self.keys.lock().unwrap();
        writer
            .write_all(keys)
            .and_then(|()| writer.flush())
            .expect("typing reaches amux");
    }

    /// Waits for amux to exit, reading what it says on the way out.
    pub async fn exits(mut self) -> String {
        let status = tokio::time::timeout(PATIENCE, async {
            loop {
                tokio::select! {
                    Some(bytes) = self.output.recv() => self.written.extend_from_slice(&bytes),
                    status = &mut self.exited => break status.expect("amux's exit is watched"),
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("amux did not exit; it said:\n{}", self.said()));
        while let Ok(Some(bytes)) =
            tokio::time::timeout(Duration::from_millis(200), self.output.recv()).await
        {
            self.written.extend_from_slice(&bytes);
        }
        assert!(status.success(), "amux failed:\n{}", self.said());
        self.said()
    }
}

/// Ends what runs in the terminal with the test, by return or by panic.
/// The process group is killed and the terminal read to its end on a
/// thread of its own: a program cannot finish exiting while its terminal
/// holds output nobody reads.
impl Drop for Term {
    fn drop(&mut self) {
        // Not `ProcessRef::kill_group`, which reaches a group only while its
        // leader can be pinned: a thread here reaps the leader as it exits,
        // and the group's id is then the one way left to what it started.
        // SAFETY: kill takes no pointers. A negative pid names the group
        // the terminal's session leader leads; one already gone is no error
        // worth reporting here.
        unsafe {
            libc::kill(-self.pid, libc::SIGKILL);
        }
        let (_, closed) = mpsc::channel(1);
        let mut output = std::mem::replace(&mut self.output, closed);
        std::thread::spawn(move || while output.blocking_recv().is_some() {});
    }
}

/// Completes libnotify's one-time setup before this process first forks.
///
/// On macOS the child side of `fork` runs libSystem's atfork handlers, and
/// libnotify's reads its once-initialised globals: if another thread was
/// partway through that initialisation at the fork, the child finds the
/// once gate held by a thread it does not have and aborts before `exec`.
/// The first use of libnotify can come from anything on another thread (a
/// passwd or DNS lookup, portable-pty resolving a home directory), so it is
/// finished here, once, before the first terminal starts.
fn prepare_fork() {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn notify_register_check(name: *const libc::c_char, token: *mut libc::c_int) -> u32;
            fn notify_cancel(token: libc::c_int) -> u32;
        }
        static PREPARED: std::sync::Once = std::sync::Once::new();
        PREPARED.call_once(|| {
            let mut token = 0;
            // SAFETY: the name is a NUL-terminated string and the token a
            // valid out-pointer; a registered token is cancelled at once.
            unsafe {
                if notify_register_check(c"sh.amux.tests.prepare".as_ptr(), &mut token) == 0 {
                    notify_cancel(token);
                }
            }
        });
    }
}
