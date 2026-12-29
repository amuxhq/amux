//! What a sandbox was told, kept in a private file beside the profiles, whole:
//! a daemon that starts after its machine lost its memory reads there what it
//! was.

use std::path::Path;

use prost::Message as _;
use sandbox_core::device::CONFIG_FORM;
use wire::SandboxConfig;

/// The file, in the installation's root.
pub(crate) const SANDBOX: &str = "sandbox";

/// Keeps `config` in `root`, for the daemon that starts there next.
pub fn keep(root: &Path, config: &SandboxConfig) -> std::io::Result<()> {
    // Its key has a file of its own.
    let kept = SandboxConfig {
        identity: Vec::new(),
        ..config.clone()
    };
    os::fs::write_durably(&root.join(SANDBOX), &kept.encode_to_vec())
}

/// A config as a device sends it.
pub fn read(bytes: &[u8]) -> std::io::Result<SandboxConfig> {
    SandboxConfig::decode(bytes).map_err(std::io::Error::other)
}

/// Whether doing as `given` says takes a newer amux than this.
pub fn needs_newer(given: &SandboxConfig) -> bool {
    given.needs > CONFIG_FORM
}

/// What the sandbox at `root` was told last; none where there is none.
pub fn kept(root: &Path) -> std::io::Result<Option<SandboxConfig>> {
    match std::fs::read(root.join(SANDBOX)) {
        Ok(bytes) => read(&bytes).map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}
