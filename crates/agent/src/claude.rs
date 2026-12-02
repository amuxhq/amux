//! Hosting Claude Code: its launch settings and the environment it scrubs,
//! and its session files. Every message type comes from `claude_protocol`;
//! nothing here is shared with the Codex host.

pub mod history;
pub mod launch;
