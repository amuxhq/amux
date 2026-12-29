//! What amux knows of the programs people sign in to: reading what they print
//! as somebody does, what a sandbox may have of a sign-in and where it goes
//! there, when it is renewed, and whether a newer version is out. Pure: what
//! runs the programs and writes the files is elsewhere.

#![forbid(unsafe_code)]

pub mod inside;
pub mod keys;
pub mod pass;
pub mod screen;
pub mod version;

/// The programs whose sign-ins amux knows how to carry, as the shared list
/// names them. Any other name is an ACP agent's id.
pub const CLAUDE: &str = "claude";
pub const CODEX: &str = "codex";
pub const GITHUB: &str = "github";
pub const ANTIGRAVITY: &str = "antigravity";
pub const GROK: &str = "grok";
