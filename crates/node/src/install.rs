//! The installation: one data directory, one daemon.
//!
//! ```text
//! <data_dir>/
//!   installation.lock     exclusive; one daemon per data dir, its pid
//!   generation            boot id, clean-shutdown flag, generation counter
//!   installation_id       this installation's random id, written once
//!   reports/              debug bundles
//!   profiles/<profile_id>/  one per profile; the id is its host id
//!     profile             what it is called and when it was made
//!     store.sqlite        the profile store
//!     core-ring/          the core's checkpoints and every input it
//!                         stepped since each
//!     agents/<agent_id>/  one directory per agent, the agent's contract
//!     replicas/<host_id>/agents/<agent_id>/blobs/
//!                         bytes fetched for a peer's agent
//! ```

use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

pub const INSTALLATION_LOCK: &str = "installation.lock";
/// The supervisor's lock; it holds the pid.
pub const SUPERVISOR_LOCK: &str = "supervisor.lock";
/// Where the supervisor is asked for things.
pub const SUPERVISOR_SOCKET: &str = "supervisor.sock";
pub const GENERATION: &str = "generation";
pub const REPORTS: &str = "reports";
pub const PROFILES: &str = "profiles";
pub const STORE: &str = "store.sqlite";
pub const CORE_RING: &str = "core-ring";
pub const AGENTS: &str = "agents";
pub const REPLICAS: &str = "replicas";
pub const INSTALLATION_ID: &str = "installation_id";

/// The installation's id, minted at its first start: what counts an install,
/// apart from the host ids of its profiles.
pub(crate) fn installation_id(data_dir: &Path) -> io::Result<uuid::Uuid> {
    let path = data_dir.join(INSTALLATION_ID);
    match fs::read_to_string(&path) {
        Ok(text) => match text.trim().parse() {
            Ok(id) => return Ok(id),
            // Unreadable is as good as missing: the id only counts installs.
            Err(_) => tracing::warn!(path = %path.display(), "minting a new installation id"),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let id = uuid::Uuid::new_v4();
    write_durably(&path, id.to_string().as_bytes())?;
    Ok(id)
}

/// The installation's exclusive lock, held for the daemon's lifetime. The
/// file is never removed: unlinking it would let a second opener lock a
/// different inode while this one is still held. It holds the daemon's
/// pid, readable while it is held ([`os::lock::FileLock`]), as the
/// supervisor's lock holds the supervisor's: the daemon is known by it
/// before it serves anything, and is believed only while the lock is held.
#[derive(Debug)]
pub struct InstallationLock {
    _lock: os::lock::FileLock,
}

impl InstallationLock {
    /// Takes `<data_dir>/installation.lock`, creating the directory as
    /// needed, and writes this process's pid in it; or reports that another
    /// daemon holds it.
    pub fn acquire(data_dir: &Path) -> Result<Self, LockError> {
        private_dir(data_dir).map_err(LockError::Io)?;
        let path = data_dir.join(INSTALLATION_LOCK);
        match os::lock::FileLock::try_acquire(&path).map_err(LockError::Io)? {
            Some(mut lock) => {
                lock.write_data(std::process::id().to_string().as_bytes())
                    .map_err(LockError::Io)?;
                Ok(Self { _lock: lock })
            }
            None => Err(LockError::Busy(path)),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LockError {
    #[error("another amux daemon holds {}", .0.display())]
    Busy(PathBuf),
    #[error("taking the installation lock: {0}")]
    Io(io::Error),
}

/// How many reports `reports/` keeps: dump bundles, and the text files the
/// relay and the supervisor write when their cores break.
pub const REPORTS_KEPT: usize = 20;

/// How much of the drive those reports may take together: a dump of a busy
/// installation holds the core's inputs and can be a gigabyte.
const REPORTS_BYTES: u64 = 512 * 1024 * 1024;

/// Removes all but the newest [`REPORTS_KEPT`] reports in `dir` that fit in
/// [`REPORTS_BYTES`], by when each was last written; the newest stays
/// whatever its size. A dotted name, a bundle still being assembled, is
/// left alone.
pub fn prune_reports(dir: &Path) -> io::Result<()> {
    prune_reports_to(dir, REPORTS_BYTES)
}

fn prune_reports_to(dir: &Path, bytes: u64) -> io::Result<()> {
    let mut reports = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        reports.push((entry.metadata()?.modified()?, entry.file_name()));
    }
    reports.sort();
    let mut held = 0;
    let mut kept = 0;
    for (_, name) in reports.into_iter().rev() {
        let report = dir.join(name);
        if kept < REPORTS_KEPT {
            held += size_of(&report);
            if kept == 0 || held <= bytes {
                kept += 1;
                continue;
            }
            // Those older than one that didn't fit go too.
            kept = REPORTS_KEPT;
        }
        // One a person has open is pruned at a later report.
        remove_or_leave(&report, Duration::ZERO, "an old report");
    }
    Ok(())
}

/// The bytes of the file at `path`, or of everything in the folder there.
/// What can't be read counts for nothing.
fn size_of(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| size_of(&entry.path()))
        .sum()
}

/// Removes what dumps a crash interrupted left: bundles being assembled
/// under `reports/`, and the store copies beside each profile's store,
/// which are unredacted. Run at start, under the installation lock, when no
/// dump can be under way.
pub(crate) fn sweep_dump_leftovers(data_dir: &Path, profile_dirs: &[PathBuf]) {
    let dirs = std::iter::once(data_dir.join(REPORTS)).chain(profile_dirs.iter().cloned());
    for dir in dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if !entry.file_name().to_string_lossy().starts_with(".dump-") {
                continue;
            }
            remove_or_leave(&entry.path(), Duration::ZERO, "a dump's leftover");
        }
    }
}

/// Creates a directory, and its parents, only this user can enter. One
/// that is there already is left as it is: it may be a folder a person
/// chose to hold a socket.
pub fn private_dir(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        return Ok(());
    }
    os::fs::create_private_dir(path)
}

/// Makes a rename or a creation in `dir` durable ([`os::fs::sync_dir`]).
pub use os::fs::sync_dir;
/// Replaces `path` with `bytes` so that a crash or power cut leaves either
/// the old file or the new one, and the new one is on disk before this
/// returns, readable by this user only ([`os::fs::write_durably`]).
pub use os::fs::write_durably;

/// Replaces `path` with `bytes` so that a reader sees the old file or the
/// new one, never half of one, without waiting for the drive: for a file
/// whose loss to a power cut costs only a recomputation or a stale hint.
pub fn write_cache(path: &Path, bytes: &[u8]) -> io::Result<()> {
    os::fs::replace_atomically(path, bytes)
}

/// How long a removal in a sweep or a discard waits for something else to
/// let go of what it removes before leaving it for the next pass.
pub(crate) const REMOVAL_PATIENCE: Duration = Duration::from_secs(3);

/// Removes the file or tree at `path`, waiting up to `patience` for
/// something else to let go of it. One still held (a shell working inside,
/// a log open without delete sharing) or refused is left, with a warning
/// naming `what`, for the next pass, never an error: true once it is gone.
pub(crate) fn remove_or_leave(path: &Path, patience: Duration, what: &str) -> bool {
    match os::fs::remove_patiently(path, patience) {
        Ok(os::fs::Removed::Gone) => true,
        Ok(os::fs::Removed::Later) => {
            tracing::warn!(path = %path.display(), "{what} is still in use; the next pass removes it");
            false
        }
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "{what} could not be removed; the next pass tries again");
            false
        }
    }
}

/// Readies the installation's root at the daemon's start. It says when the
/// root's volume is a poor home for one, and makes its reports folder
/// where there is none yet, private ([`private_dir`]). Nothing here stops
/// a start: what fails is said and left.
pub(crate) fn prepare_root(data_dir: &Path) {
    match os::fs::volume_supports_root(data_dir) {
        Ok(os::fs::VolumeCheck::Suitable) => {}
        Ok(check) => tracing::warn!(
            root = %data_dir.display(),
            "the root's volume is a poor home for amux's data ({check}): a file something \
             holds may not be replaced or removed, and the files may not be private"
        ),
        Err(error) => {
            tracing::warn!(root = %data_dir.display(), %error, "the root's volume could not be checked");
        }
    }
    let reports = data_dir.join(REPORTS);
    if let Err(error) = private_dir(&reports) {
        tracing::warn!(%error, "the reports folder could not be made");
    }
    if let Err(error) = os::fs::leave_out_of_backups(&reports) {
        tracing::warn!(%error, "the reports folder stays in this machine's backups");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_keep_the_newest_and_leave_a_bundle_being_assembled() {
        let dir = tempfile::tempdir().unwrap();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000);
        for n in 0..REPORTS_KEPT + 2 {
            let path = dir.path().join(format!("dump-{n:02}"));
            fs::create_dir(&path).unwrap();
            fs::write(path.join("manifest.json"), b"{}").unwrap();
            let at = old + std::time::Duration::from_secs(n as u64);
            os::fs::set_modified(&path, at).unwrap();
        }
        let text = dir.path().join("relay-1-ab.json");
        fs::write(&text, b"window").unwrap();
        fs::create_dir(dir.path().join(".dump-99")).unwrap();

        prune_reports(dir.path()).unwrap();
        let mut left: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left.len(), REPORTS_KEPT + 1, "{left:?}");
        assert!(left.contains(&".dump-99".to_owned()));
        assert!(left.contains(&"relay-1-ab.json".to_owned()));
        // The three oldest bundles went.
        for gone in ["dump-00", "dump-01", "dump-02"] {
            assert!(!left.contains(&gone.to_owned()), "{left:?}");
        }
    }

    /// Reports past the room they share go oldest first, but the newest
    /// stays however large.
    #[test]
    fn reports_share_a_room_the_newest_may_overfill() {
        let left_of = |sizes: &[usize]| {
            let dir = tempfile::tempdir().unwrap();
            for (n, size) in sizes.iter().enumerate() {
                let bundle = dir.path().join(format!("dump-{n}"));
                fs::create_dir_all(bundle.join("core")).unwrap();
                fs::write(bundle.join("core").join("0"), vec![0; *size]).unwrap();
                let at = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000 + n as u64);
                os::fs::set_modified(&bundle, at).unwrap();
            }
            prune_reports_to(dir.path(), 100).unwrap();
            (0..sizes.len())
                .filter(|n| dir.path().join(format!("dump-{n}")).exists())
                .collect::<Vec<_>>()
        };
        assert_eq!(left_of(&[10, 60, 60, 40]), [2, 3]);
        assert_eq!(left_of(&[10, 500]), [1]);
    }

    /// A write whose replace fails takes its temporary file with it: what
    /// a failed write leaves is the old file, and only the old file.
    #[test]
    fn a_durable_write_that_fails_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join(GENERATION);
        fs::create_dir(&target).unwrap();
        fs::write(target.join("inside"), b"x").unwrap();
        assert!(write_durably(&target, b"x").is_err());
        assert!(write_cache(&target, b"x").is_err());
        let left: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(left, [GENERATION], "nothing but the target is left");
    }

    #[test]
    fn a_crashed_dumps_leftovers_are_swept_and_nothing_else() {
        let data = tempfile::tempdir().unwrap();
        let reports = data.path().join(REPORTS);
        let profile = data.path().join(PROFILES).join("p");
        fs::create_dir_all(reports.join(".dump-1-ab")).unwrap();
        fs::create_dir_all(reports.join("dump-2-cd")).unwrap();
        fs::create_dir_all(&profile).unwrap();
        for name in [".dump-ef.sqlite", ".dump-ef.sqlite-wal", STORE] {
            fs::write(profile.join(name), b"x").unwrap();
        }
        sweep_dump_leftovers(data.path(), std::slice::from_ref(&profile));
        assert!(!reports.join(".dump-1-ab").exists());
        assert!(reports.join("dump-2-cd").exists());
        assert!(!profile.join(".dump-ef.sqlite").exists());
        assert!(!profile.join(".dump-ef.sqlite-wal").exists());
        assert!(profile.join(STORE).exists());
    }

    /// The lock names the daemon that holds it, readable while it is held:
    /// what finds a daemon before it serves anything.
    #[test]
    fn the_installation_lock_names_its_daemon() {
        let data = tempfile::tempdir().unwrap();
        let lock = InstallationLock::acquire(data.path()).unwrap();
        let path = data.path().join(INSTALLATION_LOCK);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            std::process::id().to_string()
        );
        assert!(matches!(
            InstallationLock::acquire(data.path()),
            Err(LockError::Busy(_))
        ));
        drop(lock);
        assert!(!os::lock::FileLock::held(&path).unwrap());
    }
}
