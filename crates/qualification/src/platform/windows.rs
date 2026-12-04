//! Windows: no load average, no open-file limit, and no signal on exit.

use std::io;

pub(in crate::platform) fn load_average() -> io::Result<[f64; 3]> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Windows keeps no load average",
    ))
}

/// Windows limits open handles per process only by memory.
pub(in crate::platform) fn raise_open_files(_wanted: u64) -> io::Result<Option<u64>> {
    Ok(None)
}

pub(in crate::platform) fn exit_signal(_status: &std::process::ExitStatus) -> Option<i32> {
    None
}
