//! The operating-system primitives several amux crates share.
//!
//! Each module is one API with an implementation per OS in submodules, so
//! callers never write `cfg`. A primitive an OS doesn't support returns
//! [`std::io::ErrorKind::Unsupported`], never a fixed success, unless its
//! doc comment says otherwise. docs/ARCHITECTURE.md's crate map says who
//! may depend on this crate.

pub mod echo;
pub mod fs;
pub mod lock;
pub mod paths;
pub mod process;
#[cfg(feature = "async")]
pub mod signal;
pub mod stack;
pub mod system;
#[cfg(feature = "async")]
pub mod task;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod wake;

/// A process id, as every OS amux runs on numbers them.
pub type Pid = u32;

/// std's `eprintln!`, losing the line where std's panics: when standard
/// error cannot be written. For a process that keeps running with its
/// standard error on a log file ([`process::redirect_stderr`]), where a full
/// disk would otherwise end it, as a release build aborts on a panic. A
/// crate takes it for all its prints with
/// `#[macro_use(eprintln)] extern crate os;`.
#[macro_export]
macro_rules! eprintln {
    ($($arg:tt)*) => {{
        use ::std::io::Write as _;
        let _ = ::std::writeln!(::std::io::stderr(), $($arg)*);
    }};
}
