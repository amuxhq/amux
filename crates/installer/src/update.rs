//! The desktop app's own updates, apart from amux's.
//!
//! amux updates itself through its supervisor; the app is a client of it,
//! released with it under the same version. Its feed is amux's,
//! `<releases_url>/<channel>.json`, which names the app beside that system's
//! amux under [`TARGET`]: zipped for the Mac, whose app is a folder, and as the
//! program it is for Windows.
//!
//! [`check`] reads the manifest for the installation's channel, downloads a
//! newer app to `<dir>/<version>.zip` once the manifest verifies, keeps it
//! only when its size and hash are the manifest's, puts it at
//! `<dir>/<version>/` under the name [`BUNDLE`] and answers that path. The app swaps it in
//! when it quits; nothing here touches the running app. Every other staged
//! version is removed once this one is whole, and everything once the running
//! app is current. [`follow`] goes on checking while one waits, so that the
//! app starts again as the newest.
//!
//! It builds on Linux too, which has no app and where nothing calls it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::{Error, config, fetch, io, manifest};

/// The Windows app for Arm: what one for x64 that finds itself on such a PC
/// goes on to.
const WINDOWS_ARM: &str = "aarch64-pc-windows-msvc/amux-desk";
/// The app's entry in the manifest, beside its system's amux
/// ([`release::beside_key`]).
pub const TARGET: &str = if cfg!(all(windows, target_arch = "aarch64")) {
    WINDOWS_ARM
} else if cfg!(windows) {
    "x86_64-pc-windows-msvc/amux-desk"
} else {
    "aarch64-apple-darwin/amux-mac"
};
/// The app as it is installed and staged: on the Mac the bundle its zip holds.
pub const BUNDLE: &str = if cfg!(windows) {
    "Amux.exe"
} else {
    "Amux.app"
};
/// Written beside a staged version once it is whole, holding the digest of
/// the zip it came from: a check stopped partway is redone rather than
/// offered, and a version staged from another feed (a test's) is replaced
/// rather than taken for the one this feed names.
const READY: &str = "ready";

/// What [`check`] needs to know.
#[derive(Clone, Debug)]
pub struct Options {
    /// The installation config whose `releases_url` and `channel` name the
    /// feed; `None` is the default one.
    pub config: Option<PathBuf>,
    /// The running app's version.
    pub current: String,
    /// Where updates are staged.
    pub dir: PathBuf,
}

/// A newer app, unpacked and ready to swap in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Staged {
    pub version: String,
    pub app: PathBuf,
}

/// Checks now and `every` so often after, for good. `say` hears the newer app
/// that waits when that changes: another in its place, or none any more once
/// the feed names nothing newer. It hears each check that failed too, which
/// leaves the one that waits as it is.
pub async fn follow(
    options: &Options,
    every: Duration,
    mut say: impl FnMut(Result<Option<Staged>, Error>),
) {
    let mut waits = None;
    loop {
        match check(options).await {
            Ok(staged) if staged == waits => {}
            Ok(staged) => {
                waits.clone_from(&staged);
                say(Ok(staged));
            }
            Err(error) => say(Err(error)),
        }
        tokio::time::sleep(every).await;
    }
}

/// The newer app the feed names, staged, or `None` when the running one is
/// current or the manifest names no app.
pub async fn check(options: &Options) -> Result<Option<Staged>, Error> {
    let config = config(options.config.as_deref())?;
    let url = config.manifest_url();
    let client = fetch::client(&url)?;
    let manifest = manifest(&client, &url, config.channel_name()).await?;
    // Nothing newer: whatever is staged has been swapped in, or is older
    // than the running app.
    let native = os::system::runs_x64_on_arm().then_some(WINDOWS_ARM);
    let Some(build) = next(&manifest.targets, native, &options.current) else {
        remove_others(&options.dir, None);
        return Ok(None);
    };
    let staged = options.dir.join(&build.version);
    let app = staged.join(BUNDLE);
    let ready = std::fs::read_to_string(staged.join(READY)).unwrap_or_default();
    if ready.trim() == build.sha256 && app.exists() {
        return Ok(Some(Staged {
            version: build.version.clone(),
            app,
        }));
    }
    tokio::fs::create_dir_all(&options.dir)
        .await
        .map_err(io("creating", &options.dir))?;
    let zip = options.dir.join(format!("{}.zip", build.version));
    fetch::artifact(&client, build, &zip, |_| {}).await?;
    let unpacked = unpack(&zip, &staged).await;
    let _ = std::fs::remove_file(&zip);
    unpacked?;
    if !app.exists() {
        let _ = std::fs::remove_dir_all(&staged);
        return Err(Error::NoBuild {
            channel: config.channel_name().to_owned(),
            target: format!("{TARGET} ({} has no {BUNDLE})", build.url),
        });
    }
    std::fs::write(staged.join(READY), &build.sha256).map_err(io("writing", &staged))?;
    remove_others(&options.dir, Some(&build.version));
    Ok(Some(Staged {
        version: build.version.clone(),
        app,
    }))
}

/// The build to go on to from `current`: a newer one, or this very version
/// where there is a `native` one for a computer that only emulates this. What
/// a person downloads is one program for every PC, which runs on them all.
fn next<'a>(
    targets: &'a BTreeMap<String, release::Release>,
    native: Option<&str>,
    current: &str,
) -> Option<&'a release::Release> {
    let native = native
        .and_then(|native| targets.get(native))
        .filter(|build| build.version == current || newer(&build.version, current));
    native.or_else(|| {
        targets
            .get(TARGET)
            .filter(|build| newer(&build.version, current))
    })
}

/// Whether `offered` is a later version than `current`. A version that does
/// not parse is never newer: the feed cannot move the app to something it
/// cannot order.
pub fn newer(offered: &str, current: &str) -> bool {
    match (
        semver::Version::parse(offered),
        semver::Version::parse(current),
    ) {
        (Ok(offered), Ok(current)) => offered > current,
        _ => false,
    }
}

/// Puts the app into `into`: on Windows the program that was downloaded, and
/// on a Mac what its zip holds, by `ditto`, which keeps an app's signature,
/// extended attributes and symbolic links whole.
async fn unpack(zip: &Path, into: &Path) -> Result<(), Error> {
    let _ = std::fs::remove_dir_all(into);
    if BUNDLE.ends_with(".exe") {
        std::fs::create_dir_all(into).map_err(io("creating", into))?;
        // The virus scanner may be reading a program that was just written.
        return os::fs::rename_patiently(zip, &into.join(BUNDLE)).map_err(io("placing", into));
    }
    let output = tokio::process::Command::new("/usr/bin/ditto")
        .arg("-x")
        .arg("-k")
        .arg(zip)
        .arg(into)
        .output()
        .await
        .map_err(io("unpacking", zip))?;
    if !output.status.success() {
        let _ = std::fs::remove_dir_all(into);
        return Err(Error::Command {
            command: format!("ditto -x -k {}", zip.display()),
            status: output.status.to_string(),
            output: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    Ok(())
}

/// Removes every staged version but `keep`.
fn remove_others(dir: &Path, keep: Option<&str>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if keep.is_some_and(|keep| name.to_str() == Some(keep)) {
            continue;
        }
        let path = entry.path();
        let _ = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_later_version_is_newer() {
        assert!(newer("0.0.2", "0.0.1"));
        assert!(newer("0.1.0", "0.0.9"));
        assert!(!newer("0.0.1", "0.0.1"));
        assert!(!newer("0.0.1", "0.0.2"));
        assert!(!newer("latest", "0.0.1"));
        assert!(!newer("0.0.2", "1"));
    }

    /// The one download is for x64, and must reach the native app on Arm once
    /// and then stay there.
    #[test]
    fn an_emulated_app_goes_on_to_the_native_one_of_its_own_version() {
        let build = |version: &str, url: &str| release::Release {
            version: version.into(),
            url: url.into(),
            sha256: String::new(),
            size: 1,
        };
        let mut all = BTreeMap::from([(TARGET.to_owned(), build("0.2.0", "own"))]);
        let to = |all: &_, native, current| next(all, native, current).map(|it| it.url.clone());
        let native = Some("native");
        assert_eq!(to(&all, native, "0.2.0"), None);
        assert_eq!(to(&all, native, "0.1.0").as_deref(), Some("own"));
        all.insert("native".into(), build("0.2.0", "native"));
        assert_eq!(to(&all, native, "0.2.0").as_deref(), Some("native"));
        assert_eq!(to(&all, native, "0.3.0"), None);
        assert_eq!(to(&all, None, "0.2.0"), None);
    }
}
