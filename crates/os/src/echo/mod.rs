//! Keeping a terminal from showing what is typed in it.

use std::io;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as imp;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

#[cfg(all(test, unix))] // Unix only by nature: Windows gives a test no console to type in
mod tests;

/// The terminal on standard input not showing what is typed in it, until
/// this is dropped.
#[derive(Debug)]
pub struct Unshown {
    was: imp::Mode,
}

impl Unshown {
    /// Fails, with the terminal as it was, where it can't be told to: Git
    /// for Windows' own terminal is a pipe to the programs in it, which
    /// Windows can't.
    pub fn start() -> io::Result<Unshown> {
        imp::stop().map(|was| Unshown { was })
    }
}

impl Drop for Unshown {
    fn drop(&mut self) {
        imp::put_back(&self.was);
    }
}
