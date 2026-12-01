//! The agent directory: its lock, its spec files and its blobs. The directory is the whole contract with the daemon.

use std::path::Path;
use std::{fs, io};

pub use agent_dir::{BLOBS, CTL_SOCK, JOURNAL, LOCK, PRIVATE, lock};
use prost::Message as _;
use wire::AgentSpec;
pub const HOOKS_SOCK: &str = "hooks.sock";
/// Terminal Claude's messaging socket, under private/, which Claude binds.
pub const MESSAGING_SOCK: &str = "messaging.sock";
/// How far the agent has read Claude's transcript, and which one.
pub const TRANSCRIPT_CURSOR: &str = "transcript-cursor";
/// The facts ring and its checkpoints, under private/.
pub const FACTS: &str = "facts";
/// The provider's own session id, kept so a resume continues it.
pub const PROVIDER_SESSION: &str = "provider-session";
/// What the provider wrote to stderr.
pub const PROVIDER_LOG: &str = "provider.log";
/// Headless Claude's launch values, under private/, for a Claude behind a
/// `.cmd` shim, whose shell can't carry them on its command line: the
/// settings, the tool server's configuration and the system prompt it
/// appends.
pub const CLAUDE_SETTINGS: &str = "claude-settings.json";
pub const CLAUDE_MCP_CONFIG: &str = "claude-mcp-config.json";
pub const CLAUDE_SYSTEM_PROMPT: &str = "claude-system-prompt.md";

/// The newest `spec.<n>` and its number.
pub fn newest_spec(dir: &Path) -> io::Result<Option<(u32, AgentSpec)>> {
    let mut newest = None;
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();
        let Some(n) = name
            .to_str()
            .and_then(|name| name.strip_prefix("spec."))
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        if newest.is_none_or(|newest| n > newest) {
            newest = Some(n);
        }
    }
    let Some(n) = newest else { return Ok(None) };
    let bytes = fs::read(dir.join(format!("spec.{n}")))?;
    let spec = AgentSpec::decode(bytes.as_slice())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(Some((n, spec)))
}

/// Writes `blobs/<hex>` by temp-and-rename; the name is the content's hash,
/// so a second writer of the same bytes is harmless.
pub fn write_blob(dir: &Path, hash: &[u8], bytes: &[u8]) -> io::Result<()> {
    let folder = dir.join(BLOBS);
    fs::create_dir_all(&folder)?;
    let name = interpret::to_hex(hash);
    let path = folder.join(&name);
    if path.exists() {
        return Ok(());
    }
    let temp = folder.join(format!(".{name}.{}", std::process::id()));
    fs::write(&temp, bytes)?;
    fs::rename(&temp, &path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_locker_is_refused_while_the_first_holds_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let held = lock(dir.path()).unwrap().expect("the first lock");
        assert!(lock(dir.path()).unwrap().is_none());
        drop(held);
        assert!(lock(dir.path()).unwrap().is_some());
    }
}
