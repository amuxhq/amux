//! What the terminal client asks of the operating system: handing a link
//! or a file to the system's handler, putting the terminal back when a
//! signal ends the process, and reading the terminal's answers straight off
//! standard input. The client is built for Unix alone (Windows is not
//! offered it), and this module is where it calls the OS, so the rest of
//! the crate writes no `cfg` and no `libc`.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Once, OnceLock};
use std::time::Duration;

/// Hands `target`, a link or a path, to the system's own handler: the
/// browser for a link, the file's app for a file, the file manager for a
/// folder. Never through a shell, whose parser would read `&` or `|` in a
/// link as command separators.
pub(crate) fn system_open(target: &str) -> std::io::Result<()> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    detached(Command::new(opener).arg(target))
}

/// Shows the file at `path` in its folder: selected in the Finder on
/// macOS, the folder opened elsewhere.
pub(crate) fn reveal(path: &Path) -> std::io::Result<()> {
    if cfg!(target_os = "macos") {
        return detached(Command::new("open").arg("-R").arg(path));
    }
    let folder = path.parent().unwrap_or(path);
    system_open(&folder.to_string_lossy())
}

/// The device and inode of the file at `path`, which tell one file from
/// another put in its place; none when it cannot be read.
pub(crate) fn file_identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt as _;
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.dev(), metadata.ino()))
}

/// Starts `command` with nothing on its standard streams, not waited for.
fn detached(command: &mut Command) -> std::io::Result<()> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

/// Installs, once, what puts the terminal back as it was (cooked mode,
/// the main screen, the cursor shown: `bytes`) when the process is told to
/// stop, so a shell is never left in raw mode: an async-signal-safe handler
/// for SIGINT, SIGTERM and SIGHUP.
///
/// A tokio signal arm in the chrome loop would leave the process deaf to
/// signals while suspended for an attach (tokio's handler stays installed
/// process-wide, but nothing polls the stream mid-attach). Instead: a
/// low-level handler that restores the cooked termios saved at
/// installation (`tcsetattr` is async-signal-safe), writes `bytes` (raw
/// `write` is async-signal-safe), then re-raises the default disposition
/// so the process still dies exactly as expected. The restore is
/// deliberately unconditional: on a terminal that is already sane it is a
/// no-op, and that is what lets it cover both chrome mode and the
/// mid-attach passthrough phase.
pub(crate) fn restore_on_signal(bytes: &'static [u8]) {
    static INSTALL: Once = Once::new();
    static SAVED_TERMIOS: OnceLock<libc::termios> = OnceLock::new();
    INSTALL.call_once(|| {
        // Save the cooked termios once, before raw mode first engages.
        let mut term = unsafe { std::mem::zeroed::<libc::termios>() };
        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, &mut term) } == 0 {
            let _ = SAVED_TERMIOS.set(term);
        }
        for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            // Safety: the handler body calls only async-signal-safe
            // functions (tcsetattr, write) and signal_hook's re-raise.
            unsafe {
                let _ = signal_hook::low_level::register(sig, move || {
                    if let Some(term) = SAVED_TERMIOS.get() {
                        libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, term);
                    }
                    libc::write(libc::STDOUT_FILENO, bytes.as_ptr().cast(), bytes.len());
                    let _ = signal_hook::low_level::emulate_default_handler(sig);
                });
            }
        }
    });
}

/// Whether standard input has bytes to read within `timeout`.
pub(crate) fn stdin_readable(timeout: Duration) -> bool {
    let mut poll = libc::pollfd {
        fd: libc::STDIN_FILENO,
        events: libc::POLLIN,
        revents: 0,
    };
    let millis = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
    // SAFETY: `poll` reads and writes one valid pollfd for the duration of
    // the call.
    let ready = unsafe { libc::poll(&mut poll, 1, millis) };
    ready > 0 && poll.revents & libc::POLLIN != 0
}

/// Reads what standard input has into `buffer`, answering how many bytes;
/// 0 at its end or on an error.
pub(crate) fn read_stdin(buffer: &mut [u8]) -> usize {
    // SAFETY: the buffer is valid and writable for its whole length, and
    // `read` writes at most that many bytes.
    let read = unsafe {
        libc::read(
            libc::STDIN_FILENO,
            buffer.as_mut_ptr().cast::<libc::c_void>(),
            buffer.len(),
        )
    };
    usize::try_from(read).unwrap_or(0)
}
