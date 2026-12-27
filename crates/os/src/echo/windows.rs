//! `os::echo` on Windows: the console's input mode.

use std::io;

use windows_sys::Win32::System::Console::{
    CONSOLE_MODE, ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
};

pub(super) type Mode = CONSOLE_MODE;

pub(super) fn stop() -> io::Result<Mode> {
    let mut was = 0;
    // SAFETY: the handle is this process's own, and `was` outlives the call,
    // which fails where the handle is no console.
    if unsafe { GetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), &mut was) } == 0 {
        return Err(io::Error::last_os_error());
    }
    set(was & !ENABLE_ECHO_INPUT)?;
    Ok(was)
}

pub(super) fn put_back(was: &Mode) {
    let _ = set(*was);
}

fn set(mode: Mode) -> io::Result<()> {
    // SAFETY: as above.
    match unsafe { SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), mode) } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}
