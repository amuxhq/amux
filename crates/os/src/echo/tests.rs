use std::io;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
use std::ptr::null_mut;

use super::imp;

fn shows(terminal: &OwnedFd) -> bool {
    // SAFETY: a zeroed termios is a valid one to be filled.
    let mut mode = unsafe { std::mem::zeroed() };
    // SAFETY: the descriptor is open, and `mode` outlives the call.
    assert_eq!(
        unsafe { libc::tcgetattr(terminal.as_raw_fd(), &mut mode) },
        0
    );
    mode.c_lflag & libc::ECHO != 0
}

#[test]
fn a_terminal_stops_showing_what_is_typed_and_nothing_else_can_be_told_to() {
    let (mut ours, mut theirs) = (0, 0);
    // SAFETY: both numbers outlive the call, and the rest may be null.
    let opened =
        unsafe { libc::openpty(&mut ours, &mut theirs, null_mut(), null_mut(), null_mut()) };
    assert_eq!(opened, 0, "{}", io::Error::last_os_error());
    // SAFETY: openpty just opened both, and nothing else owns them.
    let (_ours, theirs) = unsafe { (OwnedFd::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs)) };
    assert!(shows(&theirs));
    imp::stop_at(theirs.as_raw_fd()).unwrap();
    assert!(!shows(&theirs));

    let (pipe, _end) = io::pipe().unwrap();
    imp::stop_at(pipe.as_raw_fd()).unwrap_err();
}
