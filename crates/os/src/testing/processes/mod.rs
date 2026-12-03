//! Processes a test finds or ends by what their command line says, one call
//! on every OS, so a test that checks nothing it started outlives its stop
//! needs no `cfg`.
//!
//! On Unix it asks `pgrep` and `pkill`. On Windows it reads the process
//! table and each process's command line itself: the CIM table through
//! PowerShell took two and a half seconds a question on an idle machine and
//! far longer on a loaded runner, so a test polling it ran out of time
//! with nothing wrong.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as imp;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

/// Whether a process other than this one runs whose command line contains
/// `text`.
///
/// # Panics
///
/// When the processes can't be listed.
pub fn running_mentioning(text: &str) -> bool {
    imp::running_mentioning(text)
}

/// Ends, at once, every process other than this one whose command line
/// contains `text` and which this user may end: what a failed test leaves,
/// which no pid the test holds leads to any more. A test that holds a
/// process ends it and what it started through the process's own tree
/// ([`crate::process::ProcessRef::kill_tree`]) instead.
pub fn kill_mentioning(text: &str) {
    imp::kill_mentioning(text);
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    /// A process is found by a word of its command line while it runs, and
    /// not once it has been ended.
    #[test]
    fn a_process_is_found_by_its_command_line_until_it_is_killed() {
        let marker = format!("{}", 400_000 + std::process::id());
        let mut child = if cfg!(windows) {
            Command::new("ping")
                .args(["-n", "600", "-w", &marker, "127.0.0.1"])
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        } else {
            Command::new("sleep")
                .arg(format!("600.{marker}"))
                .spawn()
                .unwrap()
        };
        assert!(running_mentioning(&marker), "the child is found");
        assert!(
            !running_mentioning(&format!("{marker}x")),
            "only by its text"
        );
        kill_mentioning(&marker);
        let _ = child.wait();
        assert!(!running_mentioning(&marker), "the killed child is gone");
    }
}
