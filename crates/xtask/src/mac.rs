//! The Mac app's part of an amux release: built here, on a Mac, and packed
//! two ways (`release.rs` cuts, tags and deploys it with amux's binaries):
//!
//! - `Amux-<version>.zip`: what an installed app downloads to update
//!   itself, named in the channel's manifest under
//!   `aarch64-apple-darwin/amux-mac`.
//! - `Amux-<version>.dmg`: what a person downloads to install it, dragging
//!   the app onto Applications. A browser marks it as downloaded, so a
//!   stable release notarizes it, and notarizing it covers the app inside,
//!   the zip's too. A nightly makes none: nightlies reach a Mac only through
//!   an app already installed.
//!
//! Its symbols are packed beside them as `Amux-<version>.dSYM.zip`: a crash
//! names only addresses, which `just crash` reads back through them.
//!
//! Neither carries amux: the app downloads its channel's amux on its first
//! launch when the Mac has none, as any client does.
//!
//! Buck2 builds the app at version 0.0.0, whatever the release, and its
//! version is written into the copy's Info.plist before it is signed, as
//! amux's version is stamped into its built binaries: the build's cache is
//! never invalidated by a version number, and two releases of the same code
//! start from the same bytes, which is how a nightly tells an app that
//! changed from one that didn't ([`tree_digest`]).

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::credentials;
use crate::release::{buck2_json, find_output, pack_symbols, repository_root, run};

/// The app as Buck2 builds it to ship: Release, with the keys it is to trust,
/// signed only ad hoc, since a Developer ID signature names this Mac's
/// certificate, which no build can declare as an input.
const APP_TARGET: &str = "//crates/desk-app:mac-app";
/// A program written in Rust has to be linked here (`--prefer-local`), with
/// everything it links still from the cache: rustc leaves its symbols beside
/// it, and not as an output of the build. Swift's are one.
const HOW: &[&str] = &["--prefer-local"];
const PLATFORM: &str = "//build/platforms:macos-shipping-release";
/// The program the manifest names the app's zip by, beside the Mac's amux.
pub const PROGRAM: &str = "amux-mac";
const BUNDLE: &str = "Amux.app";
/// The App Store Connect key's credentials, named as the iPhone release
/// names them.
const CONNECT_KEY_ID: &str = "appstoreconnect/key-id";
const CONNECT_ISSUER: &str = "appstoreconnect/issuer-id";
const CONNECT_PRIVATE_KEY: &str = "appstoreconnect/private-key";

pub fn zip_name(version: &str) -> String {
    format!("Amux-{version}.zip")
}

pub fn symbols_name(version: &str) -> String {
    format!("Amux-{version}.dSYM.zip")
}

pub fn dmg_name(version: &str) -> String {
    format!("Amux-{version}.dmg")
}

/// Builds the app, writes `version` into a copy of it, signs that with
/// `identity`, and packs it as a zip in `out`, and as a disk image too when
/// `dmg` is set, notarized when `notarize` is set. Answers the digest of
/// the app as Buck2 built it, before its version was written into it and
/// it was signed.
pub fn pack(
    root: &Path,
    out: &Path,
    version: &str,
    identity: &str,
    dmg: bool,
    notarize: bool,
) -> Result<String, Box<dyn std::error::Error>> {
    let connect = if notarize { Some(connect_key()?) } else { None };
    let Built {
        app: built,
        symbols,
    } = build(root)?;
    let unstamped = tree_digest(&built)?;
    pack_symbols(
        root,
        &built.join("Contents/MacOS/Amux"),
        &symbols,
        &out.join(symbols_name(version)),
    )?;

    let image = out.join("image");
    let _ = std::fs::remove_dir_all(&image);
    let app = image.join(BUNDLE);
    copy_bundle(root, &built, &app)?;
    stamp_version(&app, version)?;
    crate::signing::sign(&app, identity, None)?;
    let zip = out.join(zip_name(version));
    run(
        root,
        "ditto",
        &[
            "-c",
            "-k",
            "--keepParent",
            &app.to_string_lossy(),
            &zip.to_string_lossy(),
        ],
    )?;
    if !dmg {
        std::fs::remove_dir_all(&image)?;
        return Ok(unstamped);
    }

    // The disk image: the same app beside a link to /Applications to drag
    // it onto.
    run(
        root,
        "ln",
        &[
            "-s",
            "/Applications",
            &image.join("Applications").to_string_lossy(),
        ],
    )?;
    let image_file = out.join(dmg_name(version));
    run(
        root,
        "hdiutil",
        &[
            "create",
            "-quiet",
            "-volname",
            "Amux",
            "-srcfolder",
            &image.to_string_lossy(),
            "-ov",
            "-format",
            "UDZO",
            &image_file.to_string_lossy(),
        ],
    )?;
    std::fs::remove_dir_all(&image)?;
    crate::signing::sign(&image_file, identity, None)?;
    match &connect {
        Some(key) => {
            notarize_file(&image_file, key)?;
            run(
                root,
                "xcrun",
                &["stapler", "staple", &image_file.to_string_lossy()],
            )?;
        }
        None => println!("{} is not notarized (--no-notarize)", image_file.display()),
    }
    Ok(unstamped)
}

/// Whether the disk image carries Apple's notarization ticket, as one a
/// browser downloads must.
pub fn notarized(dmg: &Path) -> bool {
    run(
        &repository_root(),
        "xcrun",
        &["stapler", "validate", &dmg.to_string_lossy()],
    )
    .is_ok()
}

struct Built {
    app: PathBuf,
    /// Its program's `.dSYM`.
    symbols: PathBuf,
}

/// The Release build of the app, with the committed release keys in it
/// (build/release.bzl), signed only ad hoc.
fn build(root: &Path) -> Result<Built, Box<dyn std::error::Error>> {
    let (program, dsyms) = (
        format!("{APP_TARGET}[program]"),
        format!("{APP_TARGET}[dsyms]"),
    );
    let targets = [APP_TARGET, &program, &dsyms];
    let outputs = buck2_json(root, PLATFORM, &targets, HOW)?;
    let app = find_output(&outputs, APP_TARGET)?;
    if !app.join("Contents/Info.plist").is_file() {
        return Err(format!("Buck2 named {}, which is not an app", app.display()).into());
    }
    let mut symbols = find_output(&outputs, &dsyms)?.join("Amux.dSYM");
    if !symbols.is_dir() {
        let program = find_output(&outputs, &program)?;
        symbols = PathBuf::from(format!("{}.dSYM", program.display()));
    }
    if !symbols.is_dir() {
        return Err(format!(
            "there is no {}: the program was not linked here",
            symbols.display()
        )
        .into());
    }
    Ok(Built {
        app: app.to_owned(),
        symbols,
    })
}

fn copy_bundle(root: &Path, from: &Path, to: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(to.parent().unwrap())?;
    run(
        root,
        "ditto",
        &[&from.to_string_lossy(), &to.to_string_lossy()],
    )?;
    // Buck2's outputs are read-only, and the copy is changed and signed in
    // place.
    run(
        &repository_root(),
        "chmod",
        &["-R", "u+w", &to.to_string_lossy()],
    )
}

/// Writes `version` into the app's Info.plist as both its version and its
/// build number: no store keeps a ledger of the Mac app's builds.
fn stamp_version(app: &Path, version: &str) -> Result<(), Box<dyn std::error::Error>> {
    let plist = app.join("Contents/Info.plist");
    for key in ["CFBundleShortVersionString", "CFBundleVersion"] {
        run(
            &repository_root(),
            "plutil",
            &[
                "-replace",
                key,
                "-string",
                version,
                &plist.to_string_lossy(),
            ],
        )?;
    }
    Ok(())
}

/// A digest of a directory tree: every entry's path under it, in order,
/// with a file's executable bit and content digest and a link's target.
/// Two builds of the same app agree on it; any change to a file differs.
pub fn tree_digest(dir: &Path) -> Result<String, Box<dyn std::error::Error>> {
    fn walk(
        dir: &Path,
        under: &Path,
        listing: &mut Vec<String>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let name = path.strip_prefix(under)?.to_string_lossy().into_owned();
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                let target = std::fs::read_link(&path)?;
                listing.push(format!("link {name} {}", target.display()));
            } else if kind.is_dir() {
                listing.push(format!("dir {name}"));
                walk(&path, under, listing)?;
            } else {
                let executable = os::fs::is_executable(&path, &entry.metadata()?);
                let digest = release::sha256_of(&std::fs::read(&path)?);
                listing.push(format!("file {name} {executable} {digest}"));
            }
        }
        Ok(())
    }
    let mut listing = Vec::new();
    walk(dir, dir, &mut listing)?;
    Ok(release::sha256_of((listing.join("\n") + "\n").as_bytes()))
}

/// The App Store Connect key notarization signs in with: its identifiers,
/// with the private key fetched only while notarytool runs.
struct ConnectKey {
    id: String,
    issuer: String,
}

fn connect_key() -> Result<ConnectKey, Box<dyn std::error::Error>> {
    let id = credentials::read(CONNECT_KEY_ID)?.trim().to_owned();
    let issuer = credentials::read(CONNECT_ISSUER)?.trim().to_owned();
    // Read now, and dropped, so a missing key stops the cut before the build
    // rather than after it.
    credentials::read(CONNECT_PRIVATE_KEY)?;
    Ok(ConnectKey { id, issuer })
}

/// Has Apple notarize `file`, waiting up to two hours: a team's first
/// submissions can take that long.
fn notarize_file(file: &Path, key: &ConnectKey) -> Result<(), Box<dyn std::error::Error>> {
    println!("notarizing {} (this can take a while)", file.display());
    let private = credentials::file(CONNECT_PRIVATE_KEY, &format!("AuthKey_{}.p8", key.id))?;
    let submitted = Command::new("xcrun")
        .args(["notarytool", "submit"])
        .arg(file)
        .args(["--key"])
        .arg(private.path())
        .args([
            "--key-id",
            &key.id,
            "--issuer",
            &key.issuer,
            "--wait",
            "--timeout",
            "2h",
        ])
        .args(["--output-format", "json"])
        .output()?;
    let answer: serde_json::Value = serde_json::from_slice(&submitted.stdout).map_err(|_| {
        format!(
            "notarytool answered nothing readable: {}",
            String::from_utf8_lossy(&submitted.stderr).trim()
        )
    })?;
    let status = answer["status"].as_str().unwrap_or_default();
    if status != "Accepted" {
        return Err(format!("notarization ended {status}: {answer}").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The digest follows every file's bytes, its executable bit, the
    /// names, and links, and nothing else.
    #[test]
    fn a_tree_digest_follows_what_the_tree_holds() {
        let make = |name: &str| {
            let dir = tempfile::tempdir().unwrap();
            let app = dir.path().join(name);
            std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
            std::fs::write(app.join("Contents/Info.plist"), "plist").unwrap();
            std::fs::write(app.join("Contents/MacOS/Amux"), "binary").unwrap();
            (dir, app)
        };
        let (_one, first) = make("Amux.app");
        let (_two, second) = make("Elsewhere.app");
        let digest = tree_digest(&first).unwrap();
        assert_eq!(
            digest,
            tree_digest(&second).unwrap(),
            "where it is is not what it is"
        );
        std::fs::write(first.join("Contents/MacOS/Amux"), "changed").unwrap();
        assert_ne!(digest, tree_digest(&first).unwrap());
        std::fs::write(first.join("Contents/MacOS/Amux"), "binary").unwrap();
        assert_eq!(digest, tree_digest(&first).unwrap());
        // Windows keeps no executable bit, so making a file executable there
        // changes nothing for the digest to follow.
        let binary = first.join("Contents/MacOS/Amux");
        let executable = || os::fs::is_executable(&binary, &binary.metadata().unwrap());
        let before = executable();
        os::fs::make_executable(&binary).unwrap();
        assert_eq!(
            before != executable(),
            digest != tree_digest(&first).unwrap()
        );
    }

    #[test]
    fn the_app_is_packed_under_its_version() {
        assert_eq!(zip_name("0.11.3"), "Amux-0.11.3.zip");
        assert_eq!(dmg_name("0.11.3"), "Amux-0.11.3.dmg");
        assert_eq!(symbols_name("0.11.3"), "Amux-0.11.3.dSYM.zip");
    }
}
