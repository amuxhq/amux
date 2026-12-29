//! The disk of the machine a sandbox is, and where things are on it.

use std::path::{Path, PathBuf};

use crate::sign_ins::Places;

/// Where this machine's whole disk is.
pub fn disk() -> PathBuf {
    // A pretend machine is a folder of somebody's computer, whose own disk
    // is nothing to write to.
    #[cfg(any(test, feature = "testing"))]
    let disk = std::env::var_os("AMUX_TEST_DISK").expect("AMUX_TEST_DISK names the disk");
    #[cfg(not(any(test, feature = "testing")))]
    let disk = "/";
    PathBuf::from(disk)
}

/// Where this machine's programs find their sign-ins.
pub fn places(root: &Path) -> Places {
    let home = std::env::home_dir().unwrap_or_else(|| root.to_owned());
    Places {
        git_settings: disk().join("etc/gitconfig"),
        private: root.join("sign-ins"),
        home,
    }
}

/// Two machines with one id are taken for one by what runs on them. The next
/// that starts with this disk gets its own as it is made a sandbox.
pub fn blank_machine_id() -> std::io::Result<()> {
    std::fs::write(disk().join("etc/machine-id"), "")
}
