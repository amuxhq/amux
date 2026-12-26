//! What a sandbox may have of a program's sign-in: reading it, when it is
//! renewed, and where it goes in the sandbox. Pure: what runs the programs
//! and writes the files is elsewhere.

#![forbid(unsafe_code)]

pub mod inside;
pub mod keys;
pub mod pass;
pub mod screen;

/// The programs whose sign-ins amux knows how to carry, as the shared list
/// names them. Any other name is an ACP agent's id.
pub const CLAUDE: &str = "claude";
pub const CODEX: &str = "codex";
pub const GITHUB: &str = "github";
