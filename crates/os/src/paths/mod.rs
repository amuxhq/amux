//! Where things are: the home folder, a program's file name, the `PATH` a
//! newly logged-on process would see (and the user's own, which an
//! uninstall takes amux's folder off), and the program a name runs.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as imp;
#[cfg(windows)]
pub(crate) mod windows;
#[cfg(windows)]
use windows as imp;

#[cfg(test)]
mod tests;

/// The user's home folder: `HOME` on Unix; on Windows `USERPROFILE`, then
/// the profile folder the system keeps ([`std::env::home_dir`]). One rule
/// for every caller.
pub fn home_dir() -> Option<PathBuf> {
    std::env::home_dir()
}

/// The file name of the program `stem`: `amux.exe` on Windows, `amux`
/// elsewhere.
pub fn exe_name(stem: &str) -> String {
    format!("{stem}{}", std::env::consts::EXE_SUFFIX)
}

/// `PATH` as a newly logged-on process would see it.
///
/// Windows: this process's `PATH`, then the entries of the system's and
/// the user's `Path` (`HKLM\SYSTEM\CurrentControlSet\Control\Session
/// Manager\Environment`, `HKCU\Environment`, in the order Windows builds a
/// logon environment, `%VARIABLES%` expanded) it lacks: a daemon started at
/// logon keeps the `PATH` from logon and would otherwise miss a tool
/// installed since. An entry is listed once, whatever its case or trailing
/// separator. Unix: this process's `PATH`.
pub fn current_path() -> OsString {
    imp::current_path()
}

/// The person's login shell, whose `PATH` a terminal would have given
/// them. Unix: `SHELL`, when it is set and not empty. Windows: `None`, as
/// it has no login shell: a logged-on process's `PATH` is
/// [`current_path`]'s, and a `SHELL` a Unix-like toolkit set (Git Bash's
/// `/usr/bin/bash`) names no program Windows can start.
pub fn login_shell() -> Option<PathBuf> {
    imp::login_shell()
}

/// The shell a terminal opens. Unix: [`login_shell`], else the one the
/// account database names, else `/bin/sh`. Windows: PowerShell 7 when it
/// is installed, else the PowerShell Windows has, else `cmd.exe`.
pub fn interactive_shell() -> PathBuf {
    imp::interactive_shell()
}

/// The `PATH` a terminal has in which `shell` was started. `None` where the
/// shell says none within ten seconds.
#[cfg(feature = "async")]
pub async fn path_in(shell: &Path) -> Option<String> {
    const MARK: &str = "__amux_path__";
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        tokio::process::Command::new(shell)
            .args(["-ilc", &format!("printf '\\n{MARK}%s' \"$PATH\"")])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let path = text.rsplit_once(MARK)?.1.trim();
    (!path.is_empty()).then(|| path.to_owned())
}

/// The `LANG` a terminal starts a shell with when nothing set a locale, as
/// for a process the system starts at login: without one a shell counts and
/// draws text outside ASCII byte by byte. Windows: `None`, as its programs
/// read the system's own setting.
pub fn utf8_locale() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        Some("en_US.UTF-8")
    } else if cfg!(unix) {
        Some("C.UTF-8")
    } else {
        None
    }
}

/// macOS's active developer directory, as Apple's `/usr/bin` shims
/// (`git`, `cc`, `make`, …) resolve it: the target of
/// `/var/db/xcode_select_link`, or else `/Applications/Xcode.app/Contents/Developer`
/// or `/Library/Developer/CommandLineTools` where one exists. `None`
/// outside macOS, or when no developer tools are installed.
///
/// Passed as `DEVELOPER_DIR` to a provider whose macOS sandbox denies
/// reading `/var/db/xcode_select_link`, so Apple's shims work inside the
/// sandbox without consulting that symlink.
pub fn developer_dir() -> Option<PathBuf> {
    imp::developer_dir()
}

/// The path a program printed as `bytes` (git, naming a file). Unix: the
/// bytes as they are, which any path may be. Windows: read as UTF-8,
/// lossily, the encoding a program printing a path there uses (git does).
pub fn from_bytes(bytes: &[u8]) -> PathBuf {
    imp::from_bytes(bytes)
}

/// Names the key under `HKCU` that holds the user's environment, in place
/// of `Environment`, for a test on Windows: it must be under
/// `Software\amux-test-`, so no test reaches the person's own `Path`.
/// `scripts/install/install.ps1` reads it too. Ignored elsewhere.
#[cfg(any(test, feature = "testing"))]
pub const TEST_ENVIRONMENT_KEY: &str = "AMUX_TEST_ENVIRONMENT_KEY";

/// Takes `dir` off the user's own `PATH`, the one each new logon and
/// terminal starts from; says whether it was on it.
///
/// Windows: every entry of the `Path` value under `HKCU\Environment` that
/// names `dir` (`TEST_ENVIRONMENT_KEY`'s key in a test), compared as
/// Windows compares folders, with an entry's `%VARIABLES%` expanded. The
/// other entries stay exactly as written, `%VARIABLES%` and all, and the
/// value keeps its kind (`REG_EXPAND_SZ`); a value left empty is deleted.
/// Then `WM_SETTINGCHANGE` tells Explorer, so what it starts next has the
/// new `PATH`. Unix: [`io::ErrorKind::Unsupported`]; the shell profiles an
/// install script writes are the script's own.
pub fn remove_from_user_path(dir: &Path) -> io::Result<bool> {
    imp::remove_from_user_path(dir)
}

/// The program `name` runs when looked up on `path` (a `PATH` value), as
/// an absolute path; `None` when there is none.
///
/// A name holding a separator is that path, not looked up. Otherwise each
/// `path` folder in turn. On Windows, a file whose extension `PATHEXT`
/// lists, in `PATHEXT`'s order (`.COM;.EXE;.BAT;.CMD` when unset): a name
/// with a listed extension is tried as it is first, then with each
/// extension added; a name without one never bare, as the extensionless
/// file npm puts beside its `.cmd` shim is a shell script Windows cannot
/// start. On Unix, a file with an execute bit.
pub fn find_program(name: &OsStr, path: &OsStr) -> Option<PathBuf> {
    imp::find_program(name, path, None)
}

/// Whether the environment variable `key` is the one called `name`:
/// Windows names a variable whatever its case (`Path` is `PATH`), Unix by
/// its exact spelling.
pub fn same_variable(key: &str, name: &str) -> bool {
    imp::same_variable(key, name)
}

/// Sets each of `vars` in `env`, as a program started with `env` would
/// see it: one set replaces the variable whatever the spelling `env` has
/// it under ([`same_variable`]; on Windows a program's `PATH` replaces the
/// host's `Path`), so `env` holds each variable once, and a lookup over it
/// ([`Lookup`]) reads the value the program starts with.
pub fn set_vars(
    env: &mut HashMap<String, String>,
    vars: impl IntoIterator<Item = (String, String)>,
) {
    for (key, value) in vars {
        env.retain(|have, _| !imp::same_variable(have, &key));
        env.insert(key, value);
    }
}

/// How a program started with the variables `env` on top of this
/// process's environment is found, and the `PATH` it starts with: one rule
/// for both, so the program found is the one that starts, and what it runs
/// in turn (npm's `claude.cmd` runs `node`) is found on the same `PATH`.
///
/// `PATH`: `env`'s when it sets one, else [`current_path`]. `PATHEXT`
/// (Windows): `env`'s when it sets one, else this process's. Windows names
/// a variable whatever its case (`Path` is `PATH`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lookup {
    path: OsString,
    pathext: Option<OsString>,
    /// Set when `env` sets no `PATH` and [`current_path`] is not this
    /// process's own (Windows, after something was installed since it
    /// started): the program is started with it.
    refreshed: Option<OsString>,
}

impl Lookup {
    pub fn new<'a>(env: impl IntoIterator<Item = (&'a String, &'a String)> + Copy) -> Lookup {
        let var = |name: &str| {
            env.into_iter()
                .find(|(key, _)| imp::same_variable(key, name))
                .map(|(_, value)| OsString::from(value))
        };
        let pathext = var("PATHEXT");
        if let Some(path) = var("PATH") {
            return Lookup {
                path,
                pathext,
                refreshed: None,
            };
        }
        let path = current_path();
        let refreshed =
            (std::env::var_os("PATH").unwrap_or_default() != path).then(|| path.clone());
        Lookup {
            path,
            pathext,
            refreshed,
        }
    }

    /// The program `name` runs, as [`find_program`] finds it on this
    /// lookup's `PATH`, under its `PATHEXT` on Windows.
    pub fn find(&self, name: &OsStr) -> Option<PathBuf> {
        imp::find_program(name, &self.path, self.pathext.as_deref())
    }

    /// The `PATH` programs are looked for on.
    pub fn path(&self) -> &OsStr {
        &self.path
    }

    /// The `PATH` to set on the program beyond `env`, when there is one:
    /// [`current_path`], where `env` sets none and it differs from this
    /// process's. Started without it, a program found on a folder added
    /// since this process started would inherit a `PATH` lacking that
    /// folder.
    pub fn refreshed_path(&self) -> Option<&OsStr> {
        self.refreshed.as_deref()
    }
}

/// The first of `candidates` that `runnable` accepts, made absolute: a
/// relative command or `PATH` entry was checked against this process's
/// working directory, while the program may start in another.
fn first_runnable(
    candidates: impl IntoIterator<Item = PathBuf>,
    runnable: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    candidates
        .into_iter()
        .find(|candidate| runnable(candidate))
        .and_then(|found| std::path::absolute(found).ok())
}

/// The folders of `path`, without empty entries, which name no folder.
fn folders(path: &OsStr) -> impl Iterator<Item = PathBuf> + '_ {
    std::env::split_paths(path).filter(|folder| !folder.as_os_str().is_empty())
}
