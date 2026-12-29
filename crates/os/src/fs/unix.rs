//! `os::fs` on Unix: modes, fsync and POSIX renames.

use std::fs::{self, DirBuilder, File, Metadata, OpenOptions, Permissions};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use super::{Create, Flush, Publish, VolumeCheck};

/// Unix paths have no verbatim form.
pub(super) const VERBATIM_PATHS: bool = false;

/// Unix has no plain-path limit for a library to be kept under.
pub(super) fn long_form(path: &Path) -> PathBuf {
    path.to_owned()
}

/// Unix names have no short form.
pub(super) fn short_path(path: &Path) -> io::Result<PathBuf> {
    Ok(path.to_owned())
}

pub(super) fn create_private_dir(dir: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    // An existing folder keeps its mode through `create`.
    fs::set_permissions(dir, Permissions::from_mode(0o700))
}

pub(super) fn make_private(path: &Path) -> io::Result<()> {
    let meta = fs::metadata(path)?;
    // A folder, and a program, which keeps its owner's execute bit.
    let mode = if meta.is_dir() || meta.permissions().mode() & 0o111 != 0 {
        0o700
    } else {
        0o600
    };
    fs::set_permissions(path, Permissions::from_mode(mode))
}

pub(super) fn private_open_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).mode(0o600);
    options
}

pub(super) fn current_user_sid() -> io::Result<String> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "a user SID is a Windows notion",
    ))
}

pub(super) fn create_private(path: &Path, how: Create) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).mode(0o600);
    match how {
        Create::New => options.write(true).create_new(true),
        // Emptied only once it is ours alone, below: a file someone else
        // owns, which we may write but not chmod, keeps what it holds.
        Create::Truncate => options.write(true).create(true).truncate(false),
        Create::Append => options.append(true).create(true),
    };
    let file = options.open(path)?;
    // A file that was there keeps its mode through `open`; fchmod, on the
    // file this handle has, whatever is at the path now.
    file.set_permissions(Permissions::from_mode(0o600))?;
    if how == Create::Truncate {
        file.set_len(0)?;
    }
    Ok(file)
}

pub(super) fn create_temp(temp: &Path) -> io::Result<File> {
    let mut options = private_open_options();
    options.create_new(true);
    options.open(temp)
}

/// Writes and syncs the temporary file, closes it, and puts it in place.
pub(super) fn finish_durably(
    mut file: File,
    temp: &Path,
    path: &Path,
    bytes: &[u8],
    publish: Publish,
    flush: Flush,
) -> io::Result<()> {
    file.write_all(bytes)?;
    if flush == Flush::Yes {
        file.sync_all()?;
    }
    drop(file);
    match publish {
        Publish::Replace => fs::rename(temp, path),
        Publish::New => publish_new(temp, path),
    }
}

/// Puts `temp` at `path` unless something is there: a hard link, then the
/// temporary name's removal.
#[cfg(not(target_os = "android"))]
fn publish_new(temp: &Path, path: &Path) -> io::Result<()> {
    fs::hard_link(temp, path)?;
    let _ = fs::remove_file(temp);
    Ok(())
}

/// Android's SELinux policy denies `link(2)` on app data to untrusted apps,
/// so the temporary file is renamed with `RENAME_NOREPLACE`, which is as
/// atomic. Bionic has exported `renameat2` since API 30, below the app's
/// minimum SDK.
#[cfg(target_os = "android")]
fn publish_new(temp: &Path, path: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt as _;

    let nul = |_| io::Error::new(io::ErrorKind::InvalidInput, "a path holds a NUL");
    let from = CString::new(temp.as_os_str().as_bytes()).map_err(nul)?;
    let to = CString::new(path.as_os_str().as_bytes()).map_err(nul)?;
    // SAFETY: both strings are NUL-terminated and outlive the call;
    // AT_FDCWD resolves them against the working directory.
    let rc = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE as _,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub(super) fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

pub(super) fn remove_file(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}

pub(super) fn remove_dir_all(path: &Path) -> io::Result<()> {
    fs::remove_dir_all(path)
}

/// Unix has no sharing violations; a busy mount point and a folder another
/// process is filling are what waiting can fix.
pub(super) fn is_held(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ResourceBusy | io::ErrorKind::DirectoryNotEmpty
    )
}

pub(super) fn file_id(path: &Path) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt as _;
    let metadata = fs::metadata(path)?;
    Ok((metadata.dev(), metadata.ino()))
}

pub(super) fn open_for_times(path: &Path) -> io::Result<File> {
    File::open(path)
}

pub(super) fn make_executable(path: &Path) -> io::Result<()> {
    let mode = fs::metadata(path)?.permissions().mode();
    let executable = mode | ((mode & 0o444) >> 2);
    fs::set_permissions(path, Permissions::from_mode(executable))
}

#[cfg(target_os = "macos")]
pub(super) fn sign_ad_hoc(path: &Path) -> io::Result<()> {
    let status = std::process::Command::new("codesign")
        // What it may do stays: running virtual machines is asked of it.
        .args(["--force", "--preserve-metadata=entitlements", "--sign", "-"])
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "codesign {} failed",
            path.display()
        )));
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub(super) fn sign_ad_hoc(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(target_os = "macos")]
pub(super) fn clear_quarantine(path: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt as _;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: both arguments are NUL-terminated strings that outlive the
    // call.
    let removed = unsafe {
        libc::removexattr(
            path.as_ptr(),
            c"com.apple.quarantine".as_ptr(),
            libc::XATTR_NOFOLLOW,
        )
    };
    if removed == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ENOATTR) => Ok(()),
        _ => Err(error),
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn clear_quarantine(_path: &Path) -> io::Result<()> {
    Ok(())
}

pub(super) const ASKS_FOR_FOLDERS: bool = cfg!(target_os = "macos");

pub(super) fn is_kept_by_the_system(error: &io::Error) -> bool {
    ASKS_FOR_FOLDERS && error.raw_os_error() == Some(libc::EPERM)
}

pub(super) fn is_executable(_path: &Path, meta: &Metadata) -> bool {
    meta.is_file() && meta.permissions().mode() & 0o111 != 0
}

pub(super) fn has_execute_bit(meta: &Metadata) -> bool {
    meta.permissions().mode() & 0o111 != 0
}

fn c_path(path: &Path) -> io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt as _;

    std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a path holds a NUL"))
}

pub(super) fn disk_space(path: &Path) -> io::Result<super::DiskSpace> {
    let path = c_path(path)?;
    let mut told = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: the path ends in a zero, and `told` is read only once filled.
    let told = unsafe {
        if libc::statvfs(path.as_ptr(), told.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        told.assume_init()
    };
    // Each is as wide as the system has it.
    #[allow(clippy::unnecessary_cast)]
    let of = |blocks| (blocks as u64).saturating_mul(told.f_frsize as u64);
    #[allow(clippy::unnecessary_cast)]
    Ok(super::DiskSpace {
        free: of(told.f_bavail),
        total: of(told.f_blocks),
    })
}

#[cfg(target_os = "linux")]
pub(super) fn clone_file(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::fd::AsRawFd as _;

    let source = File::open(from)?;
    let target = OpenOptions::new().write(true).create_new(true).open(to)?;
    // SAFETY: both descriptors are open for the length of the call, and
    // FICLONE reads nothing but the source's.
    let rc = unsafe { libc::ioctl(target.as_raw_fd(), libc::FICLONE as _, source.as_raw_fd()) };
    if rc == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    let _ = fs::remove_file(to);
    Err(error)
}

#[cfg(target_os = "macos")]
pub(super) fn clone_file(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (c_path(from)?, c_path(to)?);
    // SAFETY: both strings are NUL-terminated and outlive the call.
    let rc = unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), 0) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(target_os = "macos")]
pub(super) fn own_size(path: &Path) -> io::Result<u64> {
    #[repr(C, packed(4))]
    struct Told {
        length: u32,
        private: u64,
    }
    let path = c_path(path)?;
    let mut asked = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: 0,
        volattr: 0,
        dirattr: 0,
        fileattr: 0,
        forkattr: libc::ATTR_CMNEXT_PRIVATESIZE,
    };
    let mut told = Told {
        length: 0,
        private: 0,
    };
    // SAFETY: the path ends in a zero, and the other two are valid for the
    // call, which is told how large the one it writes to is.
    let rc = unsafe {
        libc::getattrlist(
            path.as_ptr(),
            (&raw mut asked).cast(),
            (&raw mut told).cast(),
            size_of::<Told>(),
            libc::FSOPT_ATTR_CMN_EXTENDED | libc::FSOPT_NOFOLLOW,
        )
    };
    match rc {
        0 => Ok(told.private),
        _ => Err(io::Error::last_os_error()),
    }
}

#[cfg(target_os = "linux")]
pub(super) fn own_size(path: &Path) -> io::Result<u64> {
    use std::os::fd::AsRawFd as _;
    use std::os::unix::fs::MetadataExt as _;

    // `linux/fiemap.h` and `linux/fs.h`, which libc has none of.
    const FS_IOC_FIEMAP: u32 = 0xc020_660b;
    const LAST: u32 = 1;
    const SHARED: u32 = 0x2000;
    const EXTENTS: usize = 512;
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Extent {
        logical: u64,
        physical: u64,
        length: u64,
        reserved: [u64; 2],
        flags: u32,
        more_reserved: [u32; 3],
    }
    #[repr(C)]
    struct Map {
        start: u64,
        length: u64,
        flags: u32,
        mapped: u32,
        count: u32,
        reserved: u32,
        extents: [Extent; EXTENTS],
    }
    let file = File::open(path)?;
    let mut map = Map {
        start: 0,
        length: u64::MAX,
        flags: 0,
        mapped: 0,
        count: EXTENTS as u32,
        reserved: 0,
        extents: [Extent::default(); EXTENTS],
    };
    let mut own = 0;
    loop {
        // SAFETY: the descriptor is open, and `map` has as many extents as it
        // says.
        let rc = unsafe { libc::ioctl(file.as_raw_fd(), FS_IOC_FIEMAP as _, &raw mut map) };
        if rc != 0 {
            let error = io::Error::last_os_error();
            return match error.raw_os_error() {
                // Its filesystem shares nothing between files.
                Some(libc::EOPNOTSUPP | libc::ENOTTY) => Ok(file.metadata()?.blocks() * 512),
                _ => Err(error),
            };
        }
        let found = &map.extents[..map.mapped as usize];
        let is_own = |extent: &&Extent| extent.flags & SHARED == 0;
        own += found.iter().filter(is_own).map(|at| at.length).sum::<u64>();
        match found.last() {
            Some(last) if last.flags & LAST == 0 => map.start = last.logical + last.length,
            _ => return Ok(own),
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn punch_hole(file: &File, bytes: std::ops::Range<u64>) -> io::Result<()> {
    use std::os::fd::AsRawFd as _;

    let within = |at: u64| libc::off_t::try_from(at).map_err(io::Error::other);
    let (start, length) = (within(bytes.start)?, within(bytes.end - bytes.start)?);
    #[cfg(target_os = "linux")]
    let how = libc::FALLOC_FL_PUNCH_HOLE | libc::FALLOC_FL_KEEP_SIZE;
    // SAFETY: the descriptor is open for the length of the call.
    #[cfg(target_os = "linux")]
    let rc = unsafe { libc::fallocate(file.as_raw_fd(), how, start, length) };
    #[cfg(target_os = "macos")]
    let hole = libc::fpunchhole_t {
        fp_flags: 0,
        reserved: 0,
        fp_offset: start,
        fp_length: length,
    };
    // SAFETY: the descriptor is open and `hole` lives for the length of the
    // call.
    #[cfg(target_os = "macos")]
    let rc = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_PUNCHHOLE, &raw const hole) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn exchange(one: &Path, other: &Path) -> io::Result<()> {
    let (one, other) = (c_path(one)?, c_path(other)?);
    // SAFETY: both strings are NUL-terminated and outlive the call;
    // AT_FDCWD resolves them against the working directory.
    #[cfg(target_os = "linux")]
    let rc = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            one.as_ptr(),
            libc::AT_FDCWD,
            other.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    // SAFETY: as above.
    #[cfg(target_os = "macos")]
    let rc = unsafe { libc::renamex_np(one.as_ptr(), other.as_ptr(), libc::RENAME_SWAP) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(target_os = "macos")]
pub(super) fn stage_file(
    src: &Path,
    _exec_cache: Option<&Path>,
    dst: &Path,
    executable: bool,
) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt as _;

    let cloned = match (
        CString::new(src.as_os_str().as_bytes()),
        CString::new(dst.as_os_str().as_bytes()),
    ) {
        (Ok(s), Ok(d)) => {
            // SAFETY: both paths are NUL-terminated C strings that outlive the call.
            unsafe { libc::clonefile(s.as_ptr(), d.as_ptr(), 0) == 0 }
        }
        _ => false,
    };
    if !cloned {
        if executable {
            let _guard = crate::process::exec_write_guard();
            fs::copy(src, dst)?;
        } else {
            fs::copy(src, dst)?;
        }
    }
    let mode = if executable { 0o755 } else { 0o644 };
    fs::set_permissions(dst, Permissions::from_mode(mode))
}

#[cfg(not(target_os = "macos"))]
pub(super) fn stage_file(
    src: &Path,
    exec_cache: Option<&Path>,
    dst: &Path,
    executable: bool,
) -> io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

    let meta = fs::metadata(src)?;
    if has_execute_bit(&meta) == executable && fs::hard_link(src, dst).is_ok() {
        return Ok(());
    }
    if executable && let Some(cached) = exec_cache {
        if !cached.exists() {
            let seq = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
            let tmp = cached.with_extension(format!("x.tmp.{}.{seq}", std::process::id()));
            let copied = {
                let _guard = crate::process::exec_write_guard();
                fs::copy(src, &tmp)
            };
            if copied.is_ok() {
                let _ = fs::set_permissions(&tmp, Permissions::from_mode(0o555));
                // Publish atomically without ever clobbering a concurrent winner.
                let _ = fs::hard_link(&tmp, cached);
                let _ = fs::remove_file(&tmp);
            } else {
                let _ = fs::remove_file(&tmp);
            }
        }
        if fs::hard_link(cached, dst).is_ok() {
            return Ok(());
        }
    }
    if executable {
        let _guard = crate::process::exec_write_guard();
        fs::copy(src, dst)?;
    } else {
        fs::copy(src, dst)?;
    }
    let mode = if executable { 0o555 } else { 0o444 };
    fs::set_permissions(dst, Permissions::from_mode(mode))
}

pub(super) fn set_readonly_mode(path: &Path, executable: bool) -> io::Result<()> {
    let mode = if executable { 0o555 } else { 0o444 };
    fs::set_permissions(path, Permissions::from_mode(mode))
}

pub(super) fn create_symlink(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

pub(super) fn remove_work_dir(dir: &Path) -> io::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    make_tree_writable(dir);
    fs::remove_dir_all(dir)
}

fn make_tree_writable(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    if meta.is_dir() {
        let mode = meta.permissions().mode();
        if mode & 0o700 != 0o700 {
            let _ = fs::set_permissions(path, Permissions::from_mode(mode | 0o700));
        }
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                make_tree_writable(&entry.path());
            }
        }
    }
}

pub(super) fn volume_supports_root(_path: &Path) -> io::Result<VolumeCheck> {
    Ok(VolumeCheck::Suitable)
}

/// No permission bit for the group or others.
#[cfg(any(test, feature = "testing"))]
pub(super) fn is_private(path: &Path) -> io::Result<bool> {
    Ok(fs::metadata(path)?.permissions().mode() & 0o077 == 0)
}

#[cfg(target_os = "macos")]
pub(super) fn leave_out_of_backups(path: &Path) -> io::Result<()> {
    use std::ffi::c_void;
    use std::os::unix::ffi::OsStrExt as _;
    use std::ptr;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFURLIsExcludedFromBackupKey: *const c_void;
        static kCFBooleanTrue: *const c_void;
        fn CFURLCreateFromFileSystemRepresentation(
            allocator: *const c_void,
            path: *const u8,
            length: isize,
            is_directory: u8,
        ) -> *const c_void;
        fn CFURLSetResourcePropertyForKey(
            url: *const c_void,
            key: *const c_void,
            value: *const c_void,
            error: *mut *const c_void,
        ) -> u8;
        fn CFRelease(object: *const c_void);
    }

    let folder = u8::from(path.is_dir());
    let bytes = path.as_os_str().as_bytes();
    // SAFETY: the bytes and their length, the system's own constants, and
    // the one reference Create returned, released once.
    let left_out = unsafe {
        let url = CFURLCreateFromFileSystemRepresentation(
            ptr::null(),
            bytes.as_ptr(),
            bytes.len() as isize,
            folder,
        );
        if url.is_null() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let set = CFURLSetResourcePropertyForKey(
            url,
            kCFURLIsExcludedFromBackupKey,
            kCFBooleanTrue,
            ptr::null_mut(),
        );
        CFRelease(url);
        set != 0
    };
    match left_out {
        true => Ok(()),
        false => Err(io::Error::other("macOS would not leave it out")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn private_folders_and_files_are_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, Permissions::from_mode(0o755)).unwrap();
        super::super::create_private_dir(&root).unwrap();
        assert_eq!(mode(&root), 0o700, "an existing folder is made private");

        let durable = root.join("device.key");
        super::super::write_durably(&durable, b"key").unwrap();
        assert_eq!(mode(&durable), 0o600);

        let program = root.join("tool");
        fs::write(&program, b"").unwrap();
        fs::set_permissions(&program, Permissions::from_mode(0o755)).unwrap();
        super::super::make_private(&program).unwrap();
        assert_eq!(mode(&program), 0o700, "a program stays runnable");

        let file = super::super::private_open_options()
            .create_new(true)
            .open(root.join("journal"))
            .unwrap();
        drop(file);
        assert_eq!(mode(&root.join("journal")), 0o600);
    }

    #[test]
    fn a_user_sid_is_unsupported() {
        assert_eq!(
            super::super::current_user_sid().unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
    }

    #[test]
    fn making_a_file_executable_follows_its_read_bits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tool");
        fs::write(&path, b"").unwrap();
        fs::set_permissions(&path, Permissions::from_mode(0o640)).unwrap();
        super::super::make_executable(&path).unwrap();
        assert_eq!(mode(&path), 0o750);
    }

    /// Unix's half of the private-file promise; Windows reads back the DACL
    /// in `windows_tests.rs`.
    #[test]
    fn a_private_file_is_0600_and_an_existing_one_becomes_so() {
        let dir = tempfile::tempdir().unwrap();
        for how in [Create::Truncate, Create::Append] {
            let path = dir.path().join(format!("{how:?}"));
            fs::write(&path, b"x").unwrap();
            fs::set_permissions(&path, Permissions::from_mode(0o644)).unwrap();
            drop(create_private(&path, how).unwrap());
            assert_eq!(mode(&path), 0o600, "{how:?}");
        }
        let new = dir.path().join("new");
        drop(create_private(&new, Create::New).unwrap());
        assert_eq!(mode(&new), 0o600);
    }

    /// A quarantined download loses its quarantine, and only that.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_quarantined_file_is_cleared() {
        use std::os::unix::ffi::OsStrExt as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("download");
        fs::write(&path, b"x").unwrap();
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        let attribute = c"com.apple.quarantine";
        let value = b"0081;00000000;test;";
        let get = || {
            // SAFETY: both names are NUL-terminated; a null buffer asks for
            // the value's size alone.
            unsafe {
                libc::getxattr(
                    name.as_ptr(),
                    attribute.as_ptr(),
                    std::ptr::null_mut(),
                    0,
                    0,
                    libc::XATTR_NOFOLLOW,
                )
            }
        };
        // SAFETY: both names are NUL-terminated; `value` is `value.len()`
        // bytes.
        let set = unsafe {
            libc::setxattr(
                name.as_ptr(),
                attribute.as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
                libc::XATTR_NOFOLLOW,
            )
        };
        assert_eq!(set, 0, "{}", std::io::Error::last_os_error());
        assert!(get() > 0);
        super::super::clear_quarantine(&path).unwrap();
        assert_eq!(get(), -1);
        assert_eq!(fs::read(&path).unwrap(), b"x");
    }

    /// Staging fresh executables concurrently with `Tree::spawn` must never
    /// fail with `ETXTBSY` from a forked child inheriting a writable FD.
    #[cfg(feature = "async")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn staging_executables_concurrent_with_spawn_never_hits_etxtbsy() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("script.src");
        // Pad the script so `fs::copy` stays open long enough to overlap forks.
        let mut content = b"#!/bin/sh\nexit 0\n".to_vec();
        content.extend(std::iter::repeat_n(b'#', 256 * 1024));
        content.push(b'\n');
        fs::write(&src, &content).unwrap();
        fs::set_permissions(&src, Permissions::from_mode(0o444)).unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let mut spawners = Vec::new();
        for _ in 0..4 {
            let stop = Arc::clone(&stop);
            spawners.push(tokio::spawn(async move {
                while !stop.load(Ordering::Relaxed) {
                    let mut cmd = tokio::process::Command::new("/bin/sh");
                    cmd.args(["-c", "exit 0"]);
                    let (mut child, _tree) = crate::process::Tree::spawn(&mut cmd).unwrap();
                    let status = child.wait().await.unwrap();
                    assert!(status.success());
                }
            }));
        }

        for i in 0..40 {
            let exec_cache = dir.path().join(format!("blob-{i}.x"));
            let dst = dir.path().join(format!("run-{i}.sh"));
            let src_c = src.clone();
            let cache_c = exec_cache.clone();
            let dst_c = dst.clone();
            tokio::task::spawn_blocking(move || {
                super::super::stage_file(&src_c, Some(&cache_c), &dst_c, true)
            })
            .await
            .unwrap()
            .unwrap();

            let mut cmd = tokio::process::Command::new(&dst);
            let (mut child, _tree) = crate::process::Tree::spawn(&mut cmd)
                .unwrap_or_else(|e| panic!("iter {i} spawn failed: {e}"));
            let status = child.wait().await.unwrap();
            assert!(status.success(), "iter {i} exited with {status}");
        }

        stop.store(true, Ordering::Relaxed);
        for task in spawners {
            task.await.unwrap();
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_folder_left_out_of_backups_is_marked_for_time_machine() {
        let folder = tempfile::tempdir().unwrap();
        super::leave_out_of_backups(folder.path()).unwrap();
        let marks = std::process::Command::new("/usr/bin/xattr")
            .arg(folder.path())
            .output()
            .unwrap();
        let marks = String::from_utf8_lossy(&marks.stdout);
        assert!(
            marks.contains("com.apple.metadata:com_apple_backup_excludeItem"),
            "{marks}"
        );
    }
}
