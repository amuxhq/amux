//! `os::echo` on Unix: the terminal's own settings.

use std::io;
use std::mem::MaybeUninit;
use std::os::fd::RawFd;

pub(super) type Mode = libc::termios;

pub(super) fn stop() -> io::Result<Mode> {
    stop_at(libc::STDIN_FILENO)
}

pub(super) fn put_back(was: &Mode) {
    let _ = set(libc::STDIN_FILENO, was);
}

pub(super) fn stop_at(terminal: RawFd) -> io::Result<Mode> {
    let mut was = MaybeUninit::<Mode>::uninit();
    // SAFETY: tcgetattr fills `was` where it answers 0, and only then is it
    // read.
    let was = unsafe {
        if libc::tcgetattr(terminal, was.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        was.assume_init()
    };
    let mut unshown = was;
    unshown.c_lflag &= !libc::ECHO;
    set(terminal, &unshown)?;
    Ok(was)
}

fn set(terminal: RawFd, mode: &Mode) -> io::Result<()> {
    // SAFETY: `mode` is one tcgetattr filled.
    match unsafe { libc::tcsetattr(terminal, libc::TCSANOW, mode) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}
