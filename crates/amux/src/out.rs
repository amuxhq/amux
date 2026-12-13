//! What this binary prints.
//!
//! std's `println!` panics when the write fails, and a release build aborts
//! on a panic, so `amux status | head -1` would end in a crash report. These
//! take the names of std's macros, so every print in this crate goes through
//! [`write`] and none can be written the other way.

use std::io::{ErrorKind, Write};

macro_rules! println {
    () => { $crate::out::write(std::io::stdout(), format_args!("\n")) };
    ($($arg:tt)*) => {
        $crate::out::write(std::io::stdout(), format_args!("{}\n", format_args!($($arg)*)))
    };
}

macro_rules! print {
    ($($arg:tt)*) => { $crate::out::write(std::io::stdout(), format_args!($($arg)*)) };
}

macro_rules! eprintln {
    () => { $crate::out::write(std::io::stderr(), format_args!("\n")) };
    ($($arg:tt)*) => {
        $crate::out::write(std::io::stderr(), format_args!("{}\n", format_args!($($arg)*)))
    };
}

/// Prints to `out`. A reader that stopped listening ends nothing: the
/// command still does all it was asked and its exit code still says how that
/// went, so `amux uninstall | head -1` is not left halfway. Any other failure, a
/// full disk behind a redirect, means the output is lost, and ends the
/// command as a failure.
pub(crate) fn write(mut out: impl Write, text: std::fmt::Arguments<'_>) {
    match out.write_fmt(text) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::BrokenPipe => {}
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "amux: writing the output: {error}");
            std::process::exit(1);
        }
    }
}
