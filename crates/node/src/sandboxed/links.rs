//! Keeps what a sandbox's programs hold only while they run, their locks and
//! the sockets they listen on, in memory, with a link to each at its usual
//! path.
//!
//! boat runs programs before the machine's files are there, and later puts the
//! real folder in the place of the one it served from afar. A program goes on
//! with the files it has open, but a lock taken before that keeps out nobody
//! who looks after it, and a socket bound before it answers nobody. Links are
//! brought along as any file is, and what they point to is never replaced.

use std::io;
use std::path::{Path, PathBuf};

use agent_dir::{AGENT_SOCK, CTL_SOCK, PRIVATE, TOOLS_SOCK, terminal};
use settings::FRONT_DOOR;

use crate::HostId;
use crate::edge::LINK_SOCKET;
use crate::install::{INSTALLATION_LOCK, private_dir};
use crate::profiles::PROFILE_SOCKET;
use crate::supervisor::{SUPERVISOR_LOCK, SUPERVISOR_SOCKET};

fn memory() -> PathBuf {
    super::disk().join("run/amux")
}

/// Those of the amux at `root`, which is not running yet, or has them.
pub(super) fn for_amux(root: &Path, id: HostId) -> io::Result<()> {
    let own = [
        FRONT_DOOR,
        INSTALLATION_LOCK,
        SUPERVISOR_LOCK,
        SUPERVISOR_SOCKET,
    ];
    link(root, &memory(), &own)?;
    let profile = crate::profiles::profile_dir(root, id);
    link(
        &profile,
        &memory().join("profile"),
        &[PROFILE_SOCKET, LINK_SOCKET],
    )
}

/// Those of the agent whose folder is `dir`, before it is started.
pub(crate) fn for_agent(dir: &Path) -> io::Result<()> {
    let to = memory().join(dir.file_name().unwrap_or_default());
    link(dir, &to, &[agent_dir::LOCK, CTL_SOCK, TOOLS_SOCK])?;
    let private = dir.join(PRIVATE);
    private_dir(&private)?;
    link(&private, &to, &[AGENT_SOCK])
}

/// Those of the terminal whose folder is `dir`, before it is started.
pub(crate) fn for_terminal(dir: &Path) -> io::Result<()> {
    let to = memory().join(dir.file_name().unwrap_or_default());
    link(dir, &to, &[agent_dir::LOCK, terminal::SOCK])
}

#[cfg(unix)] // out of scope on Windows: being a sandbox
fn link(from: &Path, to: &Path, names: &[&str]) -> io::Result<()> {
    for name in names {
        let (at, to) = (from.join(name), to.join(name));
        match std::fs::read_link(&at) {
            Ok(there) if there == to => continue,
            _ => {}
        }
        match std::fs::remove_file(&at) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => std::os::unix::fs::symlink(&to, &at)?,
        }
    }
    Ok(())
}

#[cfg(windows)]
fn link(_: &Path, _: &Path, _: &[&str]) -> io::Result<()> {
    Ok(())
}
