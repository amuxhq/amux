//! Building, tagging and deploying an amux release: the `amux` binaries for
//! every platform and the Mac app, one version, one tag, one manifest.
//!
//! A stable release is two acts on the release Mac:
//!
//! - `just amux release <version> [--rehearse] [--no-notarize]` builds every
//!   platform through Buck2 + NativeLink (macOS and the Mac app on this Mac,
//!   Linux and Windows on the build host), stamps `<version>` into the
//!   built binaries and the app (no version bump commit is needed, so
//!   Buck2's cache is never invalidated by version numbers), checks SQLite
//!   linkage and reported versions, signs the macOS binary and the app with
//!   Developer ID, packs the app as `Amux-<version>.zip` and a notarized
//!   `Amux-<version>.dmg`, writes `checksums.txt`, cuts the annotated tag
//!   `v<version>` recording every file's SHA-256 digest, pushes it and
//!   creates the GitHub Release.
//! - `just amux deploy <version> [--channel stable|nightly] [--rollout N]
//!   [--key-file PATH]` downloads the release's files, refuses any whose
//!   SHA-256 disagrees with the local tag's recorded digests or
//!   `checksums.txt`, signs `<channel>.json` with the operator's ML-DSA-87
//!   release key, uploads it to the release and publishes it to amux.sh
//!   (with the tagged install scripts on `stable`). `stable` also makes it
//!   GitHub's latest release and gives it `Amux.dmg` and `Amux.exe`, the
//!   names amux.sh's download links go on to.
//!
//! A nightly is the same release cut by CI's full run in three jobs:
//! `build-nova` (Linux and Windows on the build host), `build-macos` (the
//! Mac's binary and the app's zip, signed with a Developer ID certificate
//! the job imports, not notarized, no disk image) and `publish-nightly`,
//! which tags `nightly-v<version>` as a prerelease and signs `nightly.json`
//! with the nightly key, unless every binary is the one the newest release
//! already shipped.
//!
//! The release key's seed lives only behind the operator's credential
//! command (`amux/release-key`); the nightly key's only in CI's `nightly`
//! environment. Their fingerprints live in `build/release.bzl`, compiled
//! into every shipping release build.
//!
//! ```text
//! xtask release key generate --file PATH
//! xtask release cut VERSION [--rehearse] [--no-notarize]
//! xtask release deploy VERSION [--channel stable|nightly] [--rollout N] [--key-file PATH]
//! xtask release build-nova VERSION --out DIR
//! xtask release build-macos VERSION --out DIR
//! xtask release build-windows-app VERSION --out DIR
//! xtask release publish-nightly VERSION --commit SHA --from DIR [--from DIR...]
//! xtask release pull-nightly --to FILE
//! ```
//!
//! `build-windows-app` packs the Windows app alone, to try one that is in no
//! release (`windows_app.rs`).
//!
//! `pull-nightly` is the build host's half: amux.sh serves what it writes
//! (docs/RELEASE.md, "Nightly builds").

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use release::{Manifest, Release};

use crate::{credentials, mac, signing, windows_app};

/// The credential that holds the ML-DSA-87 seed (`crate::credentials`).
const RELEASE_KEY: &str = "amux/release-key";
/// Where CI hands `publish-nightly` the nightly key's seed, 64 hex digits.
const NIGHTLY_SEED_ENV: &str = "AMUX_NIGHTLY_SEED";
/// The committed file listing the keys' fingerprints, embedded in every
/// shipping release build.
pub(crate) const KEYS_FILE: &str = "build/release.bzl";
const RELEASE_KEYS: &str = "RELEASE_KEY_FINGERPRINTS";
const NIGHTLY_KEYS: &str = "NIGHTLY_KEY_FINGERPRINTS";
/// The file a release publishes for each target triple.
const ASSETS: &[(&str, &str)] = &[
    ("x86_64-unknown-linux-gnu", "amux-linux-x86_64"),
    ("aarch64-apple-darwin", "amux-macos-arm64"),
    ("x86_64-pc-windows-msvc", "amux-windows-x86_64.exe"),
];
/// What a release publishes beside a target's binary: Windows' login item
/// launcher, `amux-launch.exe`, which an install puts beside `amux.exe`.
/// The Mac app is beside the Mac's binary too, under a name that carries
/// the version ([`mac::zip_name`]).
const BESIDE: &[(&str, &str, &str)] = &[(
    "x86_64-pc-windows-msvc",
    release::LAUNCHER,
    "amux-launch-windows-x86_64.exe",
)];
const MAC_TARGET: &str = "aarch64-apple-darwin";
/// Every program a release ships, by the name its file is published under.
const BINARIES: &[&str] = &[
    "amux-linux-x86_64",
    "amux-macos-arm64",
    "amux-windows-x86_64.exe",
    "amux-launch-windows-x86_64.exe",
];
/// Their symbols, published beside them, as the Mac app's are under a name
/// that carries the version ([`mac::symbols_name`]).
const SYMBOLS: &[&str] = &[
    "amux-linux-x86_64.debug",
    "amux-macos-arm64.dSYM.zip",
    "amux-windows-x86_64.pdb",
    "amux-launch-windows-x86_64.pdb",
];
/// The digest of every program before its version was stamped into it, by
/// name (the app as [`mac::PROGRAM`]), one `<sha256>  <name>` line each: a
/// release whose programs are all the newest release's ships nothing new.
const UNSTAMPED: &str = "unstamped.txt";
const CHANNELS: &[&str] = &["stable", release::NIGHTLY];
/// Stable releases are tagged `v<version>`, nightlies `nightly-v<version>`;
/// both count in one sequence of versions.
const TAG_PATTERNS: &[&str] = &["v[0-9]*", "nightly-v[0-9]*"];

pub fn main(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["key", "generate", "--file", path] => generate(Path::new(path)),
        ["cut", version, rest @ ..] => cut(version, rest),
        ["deploy", version, rest @ ..] => deploy(version, rest),
        ["build-nova", version, "--out", out] => build_nova(version, Path::new(out)),
        ["build-macos", version, "--out", out] => build_for_mac(version, Path::new(out)),
        ["build-windows-app", version, "--out", out] => {
            build_windows_app(version, Path::new(out))
        }
        ["publish-nightly", version, rest @ ..] => publish_nightly(version, rest),
        ["pull-nightly", "--to", to] => pull_nightly(Path::new(to)),
        _ => Err("usage: xtask release <key generate --file PATH|cut VERSION [--from REV] [--rehearse] [--no-notarize]|deploy VERSION [--channel stable|nightly] [--rollout N] [--key-file PATH]|build-nova VERSION --out DIR|build-macos VERSION --out DIR|build-windows-app VERSION --out DIR|publish-nightly VERSION --commit SHA --from DIR...|pull-nightly --to FILE>".into()),
    }
}

/// Makes a seed from the system's randomness in a new file at `path`,
/// readable only by its owner, and prints its fingerprint.
fn generate(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Write as _;
    let seed = release::new_seed();
    let mut file = os::fs::create_private(path, os::fs::Create::New)
        .map_err(|error| format!("cannot make {}: {error}", path.display()))?;
    writeln!(file, "{}", release::hex(&seed))?;
    file.sync_all()?;
    println!("{}", release::hex(&release::fingerprint(&seed)));
    Ok(())
}

/// The seed from the credential command, which asks for the operator first.
pub(crate) fn kept_seed() -> Result<[u8; 32], Box<dyn std::error::Error>> {
    let seed = credentials::read(RELEASE_KEY)?;
    release::parse_key(&seed)
        .ok_or_else(|| format!("{RELEASE_KEY} is not a seed of 64 hex digits").into())
}

/// The backup seed in the file at `path`.
pub(crate) fn file_seed(path: &Path) -> Result<[u8; 32], Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    release::parse_key(&text)
        .ok_or_else(|| format!("{} is not a seed of 64 hex digits", path.display()).into())
}

/// Parses the fingerprints listed as `name = [...]` in `build/release.bzl`,
/// 64 hex digits each; None when the list is missing or one is not a key.
pub fn parse_keys_file(source: &str, name: &str) -> Option<Vec<[u8; 32]>> {
    let start = source.find(&format!("{name} = ["))?;
    let body = &source[start..];
    let open = body.find('[')?;
    let close = body[open..].find(']')?;
    let list = &body[open + 1..open + close];
    let mut keys = Vec::new();
    for raw in list.lines() {
        let line = raw.split('#').next().unwrap_or_default().trim();
        let line = line.trim_end_matches(',').trim();
        if line.is_empty() {
            continue;
        }
        let hex = line.strip_prefix('"')?.strip_suffix('"')?;
        keys.push(release::parse_key(hex)?);
    }
    Some(keys)
}

/// The release keys' fingerprints from `build/release.bzl`, refused unless there are
/// at least two (primary + offline backup).
pub(crate) fn trusted_keys(source: &str) -> Result<Vec<[u8; 32]>, Box<dyn std::error::Error>> {
    let keys = parse_keys_file(source, RELEASE_KEYS)
        .filter(|keys| !keys.is_empty())
        .ok_or_else(|| format!("{KEYS_FILE} defines no valid {RELEASE_KEYS}"))?;
    if keys.len() < 2 {
        return Err(format!(
            "{KEYS_FILE} names only one key in {RELEASE_KEYS}; add the backup's fingerprint \
             (`just amux release-key generate --file PATH` prints it) so the binaries trust it too"
        )
        .into());
    }
    Ok(keys)
}

/// The keys a build of `source` trusts for `channel`'s manifests
/// ([`release::channel_keys`]).
pub(crate) fn channel_trusted(
    source: &str,
    channel: &str,
) -> Result<Vec<[u8; 32]>, Box<dyn std::error::Error>> {
    let nightly = parse_keys_file(source, NIGHTLY_KEYS).unwrap_or_default();
    Ok(release::channel_keys(
        channel,
        &trusted_keys(source)?,
        &nightly,
    ))
}

/// The version a release tag names, stable (`v1.2.3`) or nightly
/// (`nightly-v1.2.3`).
pub fn tag_version(tag: &str) -> Option<semver::Version> {
    let tag = tag.trim();
    let raw = tag
        .strip_prefix("nightly-v")
        .or_else(|| tag.strip_prefix('v'))?;
    semver::Version::parse(raw).ok()
}

/// The newest release among `tags`, stable or nightly, and its version.
pub fn highest_release(tags: &str) -> Option<(String, semver::Version)> {
    tags.lines()
        .filter_map(|tag| Some((tag.trim().to_owned(), tag_version(tag)?)))
        .max_by(|a, b| a.1.cmp(&b.1))
}

/// Refuses a release `tag` of `wanted` at `commit` unless the tag is new,
/// the version is above every release, stable or nightly, and `commit`
/// descends from the baseline release (`stable_only = true` when promoting a
/// baked nightly `--from <nightly-tag>`, so a newer nightly cut in the
/// meantime does not block promoting an earlier baked nightly; `false` checks
/// against the newest release of either kind).
pub(crate) fn may_release_for(
    root: &Path,
    tag: &str,
    wanted: &semver::Version,
    commit: &str,
    stable_only: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/tags/{tag}"),
        ],
    )
    .is_ok()
    {
        return Err(format!("{tag} exists already").into());
    }
    let mut list = vec!["tag", "--list"];
    list.extend(TAG_PATTERNS);
    let Some((latest, current)) = highest_release(&git(root, &list)?) else {
        return Ok(());
    };
    if *wanted <= current {
        return Err(format!("{wanted} is not above the newest release, {latest}").into());
    }
    let baseline = if stable_only {
        highest_release(&git(root, &["tag", "--list", "v[0-9]*"])?).map(|(t, _)| t)
    } else {
        Some(latest)
    };
    if let Some(base_tag) = baseline
        && !holds(root, commit, &format!("{base_tag}^{{commit}}"))?
    {
        return Err(format!(
            "{commit} does not descend from {base_tag}: a release is cut from main at or after it"
        )
        .into());
    }
    Ok(())
}

pub(crate) fn may_release(
    root: &Path,
    tag: &str,
    wanted: &semver::Version,
    commit: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    may_release_for(root, tag, wanted, commit, false)
}

/// Whether `commit`'s history has `older` in it, itself included.
fn holds(root: &Path, commit: &str, older: &str) -> Result<bool, Box<dyn std::error::Error>> {
    Ok(Command::new("git")
        .args(["merge-base", "--is-ancestor", older, commit])
        .current_dir(root)
        .status()?
        .success())
}

/// Parses `<sha256>  <name>` lines from a tag message or `checksums.txt`.
pub fn recorded_digests(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let digest = words.next()?;
            let name = words.next()?.trim_start_matches('*');
            (digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()))
                .then(|| (name.to_owned(), digest.to_ascii_lowercase()))
        })
        .collect()
}

fn digest_lines<'a>(digests: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    digests
        .into_iter()
        .map(|(name, digest)| format!("{digest}  {name}\n"))
        .collect()
}

/// Whether a release whose programs' unstamped digests are `ours` ships the
/// same programs as one whose are `theirs`. A release that recorded none
/// is never the same.
pub fn unchanged(ours: &BTreeMap<String, String>, theirs: &BTreeMap<String, String>) -> bool {
    !theirs.is_empty() && ours == theirs
}

/// Every program a whole release names in `unstamped.txt`.
fn unstamped_names() -> Vec<&'static str> {
    let mut names: Vec<&str> = BINARIES.to_vec();
    names.push(mac::PROGRAM);
    names.extend(windows_app::BUILDS.iter().map(|it| it.unstamped));
    names
}

/// Writes the digests of `files` in `out` to `checksums.txt`, one line each
/// in the order given, and answers the lines, which the tag records too.
fn write_checksums(out: &Path, files: &[String]) -> Result<String, Box<dyn std::error::Error>> {
    let mut lines = String::new();
    for name in files {
        let bytes = std::fs::read(out.join(name))?;
        let digest = release::sha256_of(&bytes);
        println!("  {name:34} {:6.1} MB  {digest}", bytes.len() as f64 / 1e6);
        lines.push_str(&digest_lines([(name.as_str(), digest.as_str())]));
    }
    std::fs::write(out.join("checksums.txt"), &lines)?;
    Ok(lines)
}

/// The files a release's checksums cover: every program, the Mac app's zip and
/// its disk image when it has one, and the Windows app.
fn shipped(version: &str, dmg: bool) -> Vec<String> {
    let mut files: Vec<String> = BINARIES.iter().map(|name| (*name).to_owned()).collect();
    files.push(mac::zip_name(version));
    files.extend(windows_app::BUILDS.iter().map(|it| it.program(version)));
    if dmg {
        files.push(mac::dmg_name(version));
    }
    files
}

/// Builds every platform and the Mac app, stamps `<version>`, signs what
/// runs on a Mac with Developer ID, checks SQLite linkage and version
/// stamps, writes `checksums.txt` and `unstamped.txt`, and unless
/// `--rehearse`, tags `v<version>` on `--from REV` (or `HEAD`), pushes the
/// tag and creates the GitHub Release.
fn cut(version: &str, rest: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let mut rehearse = false;
    let mut notarize = true;
    let mut from_rev: Option<&str> = None;
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        match *word {
            "--rehearse" => rehearse = true,
            "--no-notarize" => notarize = false,
            "--from" => {
                from_rev = Some(
                    *words
                        .next()
                        .ok_or("--from needs a git ref or nightly tag (e.g. nightly-v0.10.25)")?,
                );
            }
            other => return Err(format!("unknown argument {other}").into()),
        }
    }
    let version = version.strip_prefix('v').unwrap_or(version);
    let wanted = semver::Version::parse(version)?;
    let version = wanted.to_string();
    let tag = format!("v{wanted}");
    let root = repository_root();
    let head_sha = git(&root, &["rev-parse", "--verify", "HEAD^{commit}"])?
        .trim()
        .to_owned();
    let target_sha = match from_rev {
        Some(rev) => git(
            &root,
            &["rev-parse", "--verify", &format!("{rev}^{{commit}}")],
        )?
        .trim()
        .to_owned(),
        None => head_sha.clone(),
    };
    let use_worktree = from_rev.is_some() && target_sha != head_sha;

    let keys_source = String::from_utf8(tagged_file(&root, &target_sha, KEYS_FILE)?)?;
    trusted_keys(&keys_source)?;
    let identity = signing::identity()?;
    if run(&root, "scripts/py", &["scripts/buck-config.py", "linux"]).is_err() {
        return Err(
            "the Linux build host is out of reach; building Linux and Windows release binaries \
             requires a connected build host (docs/BUILD.md)"
                .into(),
        );
    }

    if !rehearse {
        if !use_worktree {
            let status = git(&root, &["status", "--porcelain"])?;
            if !status.trim().is_empty() {
                return Err(format!(
                    "the tree has uncommitted changes; a release tags HEAD as built:\n{status}"
                )
                .into());
            }
        }
        ci_covered(&root, &target_sha, &["linux", "mac", "windows"])?;
        if !credentials::configured() {
            return Err(
                "this machine has no credential command to hold the release key, so the release \
                 could not be deployed (docs/RELEASE.md)"
                    .into(),
            );
        }
        may_release_for(&root, &tag, &wanted, &target_sha, from_rev.is_some())?;
    }

    struct TempWorktree {
        repo: PathBuf,
        dir: PathBuf,
    }
    impl Drop for TempWorktree {
        fn drop(&mut self) {
            // Stop any Buck2 daemon rooted in the temporary worktree before removing it.
            let buck2 = self.dir.join("scripts/buck2");
            if buck2.exists() {
                let _ = Command::new(&buck2)
                    .arg("kill")
                    .current_dir(&self.dir)
                    .status();
            }
            let _ = Command::new("git")
                .args(["worktree", "remove", "--force"])
                .arg(&self.dir)
                .current_dir(&self.repo)
                .status();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    let _worktree_guard;
    let build_root = if use_worktree {
        let dir = root
            .join("target/amux/release-worktree")
            .join(format!("{tag}-{}", std::process::id()));
        if let Some(parent) = dir.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _ = std::fs::remove_dir_all(&dir);
        println!(
            "checking out {} ({}) into clean release worktree {}...",
            from_rev.unwrap_or(&target_sha),
            &target_sha[..12.min(target_sha.len())],
            dir.display()
        );
        git(
            &root,
            &[
                "worktree",
                "add",
                "--detach",
                &dir.to_string_lossy(),
                &target_sha,
            ],
        )?;
        _worktree_guard = Some(TempWorktree {
            repo: root.clone(),
            dir: dir.clone(),
        });
        dir
    } else {
        _worktree_guard = None;
        root.clone()
    };

    let out = root.join("target/amux/release").join(&tag);
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out)?;

    let mut unstamped = Vec::new();
    println!("building Linux release (x86_64-unknown-linux-gnu) via build host...");
    unstamped.extend(build_linux(&build_root, &out, &version)?);
    println!("building Windows release (x86_64-pc-windows-msvc) via build host...");
    unstamped.extend(build_windows(&build_root, &out, &version)?);
    println!("building the Windows app via build host...");
    unstamped.extend(windows_app::pack(&build_root, &out, &version)?);
    println!("building macOS release (aarch64-apple-darwin) locally...");
    unstamped.extend(build_macos(&build_root, &out, &version, &identity)?);
    println!("building the Mac app locally...");
    let packed = mac::pack(&build_root, &out, &version, &identity, true, notarize)?;
    write_unstamped(&out, &unstamped, &packed)?;
    let digests = write_checksums(&out, &shipped(&version, true))?;

    if rehearse {
        println!(
            "rehearsal: built and verified every platform and the Mac app for {} in {}; nothing \
             was tagged or uploaded",
            &target_sha[..12.min(target_sha.len())],
            out.display()
        );
        return Ok(());
    }

    // CI may have tagged a nightly while this built: take its tags and ask
    // again, so no two builds share a version.
    git(&root, &["fetch", "--quiet", "--tags", "origin"])?;
    may_release_for(&root, &tag, &wanted, &target_sha, from_rev.is_some())?;
    let tag_message = format!("amux {wanted}\n\n{digests}");
    git(&root, &["tag", "-a", &tag, &target_sha, "-m", &tag_message])?;
    git(&root, &["push", "origin", &tag])?;
    let mut gh_args = vec![
        "release".to_owned(),
        "create".to_owned(),
        tag.clone(),
        "--generate-notes".to_owned(),
        // Downloads come from the latest release, which a deploy to stable
        // makes this one.
        "--latest=false".to_owned(),
    ];
    gh_args.extend(release_files(&out, &version, true));
    let gh_refs: Vec<&str> = gh_args.iter().map(String::as_str).collect();
    gh(&gh_refs)?;
    println!("released {tag}; `just amux deploy {wanted}` puts it in front of a channel");
    Ok(())
}

/// What a release uploads to its GitHub Release, as paths in `out`.
fn release_files(out: &Path, version: &str, dmg: bool) -> Vec<String> {
    let mut names = shipped(version, dmg);
    names.extend(SYMBOLS.iter().map(|name| (*name).to_owned()));
    names.push(mac::symbols_name(version));
    names.extend(windows_app::BUILDS.iter().map(|it| it.symbols(version)));
    names.push("checksums.txt".to_owned());
    names.push(UNSTAMPED.to_owned());
    names
        .iter()
        .map(|name| out.join(name).to_string_lossy().into_owned())
        .collect()
}

fn write_unstamped(
    out: &Path,
    programs: &[Unstamped],
    app: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut lines: Vec<(&str, &str)> = programs
        .iter()
        .map(|(name, digest)| (*name, digest.as_str()))
        .collect();
    if !app.is_empty() {
        lines.push((mac::PROGRAM, app));
    }
    std::fs::write(out.join(UNSTAMPED), digest_lines(lines))?;
    Ok(())
}

/// CI's Linux and Windows half of a nightly, on the build host: the files
/// `cut` builds there, stamped and checked, and their `unstamped.txt`.
fn build_nova(version: &str, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let version = semver::Version::parse(version.strip_prefix('v').unwrap_or(version))?.to_string();
    let root = repository_root();
    std::fs::create_dir_all(out)?;
    let mut unstamped = build_linux(&root, out, &version)?;
    unstamped.extend(build_windows(&root, out, &version)?);
    unstamped.extend(windows_app::pack(&root, out, &version)?);
    write_unstamped(out, &unstamped, "")
}

/// Packs the Windows app alone, to try it: nothing of it is released.
fn build_windows_app(version: &str, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let version = semver::Version::parse(version.strip_prefix('v').unwrap_or(version))?.to_string();
    std::fs::create_dir_all(out)?;
    let unstamped = windows_app::pack(&repository_root(), out, &version)?;
    write_unstamped(out, &unstamped, "")
}

/// CI's Mac half of a nightly: the Mac's binary and the app's zip, signed
/// with the Developer ID certificate the job imported, the app not
/// notarized and packed without a disk image, and their `unstamped.txt`.
fn build_for_mac(version: &str, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let version = semver::Version::parse(version.strip_prefix('v').unwrap_or(version))?.to_string();
    let root = repository_root();
    std::fs::create_dir_all(out)?;
    let identity = signing::identity()?;
    let unstamped = build_macos(&root, out, &version, &identity)?;
    let packed = mac::pack(&root, out, &version, &identity, false, false)?;
    write_unstamped(out, &unstamped, &packed)
}

/// Publishes CI's build of `commit` as the nightly `version`: gathers the
/// files the build jobs made (`--from`, each with its `unstamped.txt`),
/// and unless the newest release holds that commit already (a stable one cut
/// while the nightly built) or has the same programs, tags
/// `nightly-v<version>` on the commit, creates its GitHub Release as a
/// prerelease, and signs `nightly.json` over it with the nightly key from
/// `AMUX_NIGHTLY_SEED`, uploading it to the release. amux.sh fetches it
/// from there (docs/RELEASE.md, "Nightly builds").
fn publish_nightly(version: &str, rest: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let mut commit = None;
    let mut from = Vec::new();
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        match *word {
            "--commit" => commit = Some(*words.next().ok_or("--commit needs a commit")?),
            "--from" => from.push(PathBuf::from(words.next().ok_or("--from needs a folder")?)),
            other => return Err(format!("unknown argument {other}").into()),
        }
    }
    let commit = commit.ok_or("--commit names the commit the build is of")?;
    let wanted = semver::Version::parse(version.strip_prefix('v').unwrap_or(version))?;
    let version = wanted.to_string();
    let tag = format!("nightly-v{wanted}");
    let root = repository_root();
    let commit = git(
        &root,
        &["rev-parse", "--verify", &format!("{commit}^{{commit}}")],
    )?
    .trim()
    .to_owned();

    let seed = std::env::var(NIGHTLY_SEED_ENV)
        .ok()
        .and_then(|text| release::parse_key(&text))
        .ok_or_else(|| format!("{NIGHTLY_SEED_ENV} holds no seed of 64 hex digits"))?;
    let keys_source = String::from_utf8(tagged_file(&root, &commit, KEYS_FILE)?)?;
    let nightly_keys = parse_keys_file(&keys_source, NIGHTLY_KEYS).unwrap_or_default();
    let key = release::fingerprint(&seed);
    if !nightly_keys.contains(&key) {
        return Err(format!(
            "{KEYS_FILE} at {commit} does not list the nightly seed's fingerprint {} in \
             {NIGHTLY_KEYS}; the binaries would refuse this manifest",
            release::hex(&key)
        )
        .into());
    }
    let trusted = channel_trusted(&keys_source, release::NIGHTLY)?;

    // The build jobs' files, in one folder.
    let out = root.join("target/amux/nightly").join(&tag);
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out)?;
    let mut unstamped = BTreeMap::new();
    for dir in &from {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == UNSTAMPED {
                unstamped.extend(recorded_digests(&std::fs::read_to_string(entry.path())?));
            } else if entry.file_type()?.is_file() {
                std::fs::copy(entry.path(), out.join(&name))?;
            }
        }
    }
    let missing: Vec<&str> = unstamped_names()
        .into_iter()
        .filter(|name| !unstamped.contains_key(*name))
        .collect();
    if !missing.is_empty() {
        return Err(format!("the build jobs recorded nothing for {}", missing.join(", ")).into());
    }
    write_unstamped_map(&out, &unstamped)?;

    // A release may have been cut since this run chose its version, over an
    // hour ago. One that holds this commit leaves nothing to publish. One
    // cut behind it took the version, which `may_release` refuses: the next
    // full run publishes this commit at a version above it.
    git(&root, &["fetch", "--quiet", "--tags", "origin"])?;
    let mut list = vec!["tag", "--list"];
    list.extend(TAG_PATTERNS);
    if let Some((latest, _)) = highest_release(&git(&root, &list)?) {
        if holds(&root, &format!("{latest}^{{commit}}"), &commit)? {
            println!("{latest} holds {commit} already, so no nightly is published");
            return Ok(());
        }
        let theirs = gh(&[
            "release",
            "download",
            &latest,
            "--pattern",
            UNSTAMPED,
            "--output",
            "-",
        ])
        .map(|text| recorded_digests(&text))
        .unwrap_or_default();
        if unchanged(&unstamped, &theirs) {
            println!(
                "every program is the one {latest} shipped, so no nightly is published and no \
                 machine restarts for it"
            );
            return Ok(());
        }
    }
    may_release(&root, &tag, &wanted, &commit)?;

    let digests = write_checksums(&out, &shipped(&version, false))?;
    // The manifest is signed before anything is published, and created with
    // the release: a release without one would hold the newest unstamped.txt
    // and no manifest, and every later nightly would match it and stop.
    let repository = repository_name()?;
    let targets = manifest_targets(&repository, &tag, &version, |asset| {
        let bytes = std::fs::read(out.join(asset))?;
        Ok((release::sha256_of(&bytes), bytes.len() as u64))
    })?;
    let mut manifest = Manifest {
        channel: release::NIGHTLY.to_owned(),
        rollout: None,
        targets,
        signature: Default::default(),
    };
    manifest.signature = release::sign(&seed, &manifest);
    release::verify_manifest(&manifest, release::NIGHTLY, &trusted)?;
    let file = out.join(format!("{}.json", release::NIGHTLY));
    std::fs::write(
        &file,
        format!("{}\n", serde_json::to_string_pretty(&manifest)?),
    )?;

    let tag_message = format!("amux {wanted} (nightly)\n\n{digests}");
    git(
        &root,
        &[
            "-c",
            "user.name=github-actions[bot]",
            "-c",
            "user.email=41898282+github-actions[bot]@users.noreply.github.com",
            "tag",
            "-a",
            &tag,
            &commit,
            "-m",
            &tag_message,
        ],
    )?;
    git(&root, &["push", "origin", &tag])?;
    let title = format!("amux {wanted} (nightly)");
    let mut gh_args = vec![
        "release".to_owned(),
        "create".to_owned(),
        tag.clone(),
        "--prerelease".to_owned(),
        "--latest=false".to_owned(),
        "--verify-tag".to_owned(),
        "--title".to_owned(),
        title,
        "--generate-notes".to_owned(),
    ];
    gh_args.extend(release_files(&out, &version, false));
    gh_args.push(file.to_string_lossy().into_owned());
    let gh_refs: Vec<&str> = gh_args.iter().map(String::as_str).collect();
    gh(&gh_refs)?;
    println!("published {tag}; amux.sh serves its nightly.json once the build host fetches it");
    Ok(())
}

/// Writes the newest nightly's manifest to `to` once it checks out: its
/// signature is a key this checkout trusts for nightlies, it names only that
/// release's files, and every file it names hashes to what it says. A
/// manifest already at `to` byte for byte is left alone, and nothing is
/// written when a check fails, so amux.sh keeps serving the last good one.
/// Reads GitHub without signing in; `GITHUB_REPOSITORY` names the
/// repository.
fn pull_nightly(to: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let root = repository_root();
    let trusted = channel_trusted(
        &std::fs::read_to_string(root.join(KEYS_FILE))?,
        release::NIGHTLY,
    )?;
    let repository = repository_name()?;
    let releases = curl(&format!(
        "https://api.github.com/repos/{repository}/releases?per_page=50"
    ))?;
    let Some((tag, url)) = newest_nightly(&serde_json::from_slice(&releases)?) else {
        println!("no release carries a nightly manifest yet");
        return Ok(());
    };
    let bytes = curl(&url)?;
    if std::fs::read(to).ok().as_deref() == Some(bytes.as_slice()) {
        println!("{tag} is served already");
        return Ok(());
    }
    let manifest: Manifest = serde_json::from_slice(&bytes)?;
    check_pulled(&manifest, &repository, &tag, &trusted)?;
    let scratch = tempfile_dir(to)?;
    let served = serve_checked(&root, &manifest, &tag, &bytes, &scratch, to);
    let _ = std::fs::remove_dir_all(&scratch);
    served?;
    println!("serving {tag}");
    Ok(())
}

/// Downloads every file `manifest` names into `scratch`, and moves `bytes`
/// into place at `to` once each hashes to its entry.
fn serve_checked(
    root: &Path,
    manifest: &Manifest,
    tag: &str,
    bytes: &[u8],
    scratch: &Path,
    to: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    for (target, build) in &manifest.targets {
        let file = scratch.join("download");
        run(
            root,
            "curl",
            &[
                "-fsSL",
                "--retry",
                "3",
                "-o",
                &file.to_string_lossy(),
                &build.url,
            ],
        )?;
        let downloaded = std::fs::read(&file)?;
        let sha256 = release::sha256_of(&downloaded);
        if sha256 != build.sha256 || downloaded.len() as u64 != build.size {
            return Err(format!(
                "{tag}'s {target} is {sha256} ({} bytes), not the {} ({} bytes) its manifest names",
                downloaded.len(),
                build.sha256,
                build.size
            )
            .into());
        }
    }
    let staged = scratch.join("nightly.json");
    std::fs::write(&staged, bytes)?;
    std::fs::rename(&staged, to)?;
    Ok(())
}

/// A scratch folder beside `to`, so the manifest moves into place whole.
fn tempfile_dir(to: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let parent = to.parent().filter(|parent| !parent.as_os_str().is_empty());
    let dir = parent
        .unwrap_or(Path::new("."))
        .join(format!(".nightly-pull-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn curl(url: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--retry",
            "3",
            "-H",
            "Accept: application/vnd.github+json",
            url,
        ])
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "fetching {url} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(output.stdout)
}

/// The newest release in GitHub's list that carries a nightly manifest, and
/// where that manifest downloads from: CI's nightlies, and a stable release
/// the operator deployed to nightly (`deploy --channel nightly`), which is
/// how machines on nightly move up to it, or take a build that trusts a
/// new nightly key.
pub(crate) fn newest_nightly(releases: &serde_json::Value) -> Option<(String, String)> {
    let name = format!("{}.json", release::NIGHTLY);
    releases
        .as_array()?
        .iter()
        .filter(|entry| entry["draft"] != true)
        .filter_map(|entry| {
            let tag = entry["tag_name"].as_str()?;
            let version = tag_version(tag)?;
            let url = entry["assets"]
                .as_array()?
                .iter()
                .find(|asset| asset["name"] == name.as_str())?["browser_download_url"]
                .as_str()?;
            Some((version, tag.to_owned(), url.to_owned()))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, tag, url)| (tag, url))
}

/// Refuses a pulled manifest unless a key this checkout trusts for nightlies
/// signed it for the nightly channel, and every file it names is `tag`'s, at
/// `tag`'s version: a manifest moved from one release to another, or naming
/// files elsewhere, is never served.
pub(crate) fn check_pulled(
    manifest: &Manifest,
    repository: &str,
    tag: &str,
    trusted: &[[u8; 32]],
) -> Result<(), Box<dyn std::error::Error>> {
    release::verify_manifest(manifest, release::NIGHTLY, trusted)?;
    let version = tag_version(tag)
        .ok_or_else(|| format!("{tag} names no version"))?
        .to_string();
    let prefix = format!("https://github.com/{repository}/releases/download/{tag}/");
    for (target, build) in &manifest.targets {
        if build.version != version || !build.url.starts_with(&prefix) {
            return Err(format!(
                "{tag}'s manifest names {} at {} for {target}, not a file of {tag}",
                build.version, build.url
            )
            .into());
        }
    }
    Ok(())
}

fn write_unstamped_map(
    out: &Path,
    digests: &BTreeMap<String, String>,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::write(
        out.join(UNSTAMPED),
        digest_lines(
            digests
                .iter()
                .map(|(name, digest)| (name.as_str(), digest.as_str())),
        ),
    )?;
    Ok(())
}

/// The manifest's entries for the release `tag` of `version`: each
/// target's amux, the launcher beside Windows', the Mac app's zip beside
/// the Mac's (`aarch64-apple-darwin/amux-mac`) and the Windows app, each
/// naming its
/// file on the release by the digest and size `file` answers for it.
pub(crate) fn manifest_targets(
    repository: &str,
    tag: &str,
    version: &str,
    mut file: impl FnMut(&str) -> Result<(String, u64), Box<dyn std::error::Error>>,
) -> Result<BTreeMap<String, Release>, Box<dyn std::error::Error>> {
    let zip = mac::zip_name(version);
    let entries = ASSETS
        .iter()
        .map(|(target, asset)| ((*target).to_owned(), (*asset).to_owned()))
        .chain(BESIDE.iter().map(|(target, program, asset)| {
            (release::beside_key(target, program), (*asset).to_owned())
        }))
        .chain([(release::beside_key(MAC_TARGET, mac::PROGRAM), zip)])
        .chain(
            windows_app::BUILDS
                .iter()
                .map(|it| (it.key(), it.program(version))),
        );
    let mut targets = BTreeMap::new();
    for (key, asset) in entries {
        let (sha256, size) = file(&asset)?;
        targets.insert(
            key,
            Release {
                version: version.to_owned(),
                url: format!("https://github.com/{repository}/releases/download/{tag}/{asset}"),
                sha256,
                size,
            },
        );
    }
    Ok(targets)
}

fn repository_name() -> Result<String, Box<dyn std::error::Error>> {
    if let Ok(named) = std::env::var("GITHUB_REPOSITORY") {
        return Ok(named);
    }
    Ok(gh(&[
        "repo",
        "view",
        "--json",
        "nameWithOwner",
        "--jq",
        ".nameWithOwner",
    ])?
    .trim()
    .to_owned())
}

pub(crate) fn buck2_json(
    root: &Path,
    platform: &str,
    targets: &[&str],
) -> Result<BTreeMap<String, PathBuf>, Box<dyn std::error::Error>> {
    let mut cmd = Command::new("scripts/buck2");
    cmd.arg("build")
        .args(targets)
        .args(["--target-platforms", platform])
        .arg("--show-full-json-output")
        .current_dir(root)
        .stderr(std::process::Stdio::inherit());
    let output = cmd.output()?;
    if !output.status.success() {
        return Err(format!("buck2 build ({platform}) failed: {}", output.status).into());
    }
    let parsed: BTreeMap<String, String> = serde_json::from_slice(&output.stdout)?;
    Ok(parsed
        .into_iter()
        .map(|(k, v)| (k, PathBuf::from(v)))
        .collect())
}

pub(crate) fn find_output<'a>(
    outputs: &'a BTreeMap<String, PathBuf>,
    suffix: &str,
) -> Result<&'a Path, Box<dyn std::error::Error>> {
    outputs
        .iter()
        .find(|(k, _)| k.ends_with(suffix))
        .map(|(_, v)| v.as_path())
        .ok_or_else(|| format!("Buck2 returned no output matching {suffix}: {outputs:?}").into())
}

fn restamp_file(path: &Path, version: &str, pe: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = std::fs::read(path)?;
    release::version_stamp::restamp(&mut bytes, version)
        .map_err(|error| format!("restamping version stamp in {}: {error}", path.display()))?;
    if pe {
        exe_resource::restamp(&mut bytes, version)
            .map_err(|error| format!("restamping PE version in {}: {error}", path.display()))?;
    }
    std::fs::write(path, &bytes)?;
    Ok(())
}

/// Writes `version` into a Windows program that says it nowhere but in its
/// properties.
pub(crate) fn stamp_pe(path: &Path, version: &str) -> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = std::fs::read(path)?;
    exe_resource::restamp(&mut bytes, version)
        .map_err(|error| format!("restamping PE version in {}: {error}", path.display()))?;
    std::fs::write(path, &bytes)?;
    says_version(path, version)
}

/// Refuses a Windows program whose properties don't say `version`.
fn says_version(path: &Path, version: &str) -> Result<(), Box<dyn std::error::Error>> {
    let bytes = std::fs::read(path)?;
    let embedded = exe_resource::embedded(&bytes)
        .ok_or_else(|| format!("{} has no embedded PE version info", path.display()))?;
    if embedded.string("ProductVersion") != Some(version)
        || embedded.string("FileVersion") != Some(version)
        || embedded.file_version != exe_resource::version_numbers(version)
    {
        return Err(format!(
            "{} embedded version {:?} / {:?} does not match {version}",
            path.display(),
            embedded.string("ProductVersion"),
            embedded.file_version
        )
        .into());
    }
    Ok(())
}

/// `symbols` is the file with `binary`'s symbols, where it has none itself.
fn verify_sqlite_linkage(
    root: &Path,
    binary: &Path,
    symbols: Option<&Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    let files = [Some(binary), symbols].into_iter().flatten();
    let files: Vec<_> = files.map(|file| file.to_string_lossy()).collect();
    let mut args = vec!["-B", "scripts/sqlite_linkage.py"];
    args.extend(files.iter().map(|file| &**file));
    run(root, "scripts/py", &args)
}

/// The digest of a built file before its version was stamped into it.
pub(crate) type Unstamped = (&'static str, String);

pub(crate) fn digest_of(path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    Ok(release::sha256_of(&std::fs::read(path)?))
}

fn build_linux(
    root: &Path,
    out: &Path,
    version: &str,
) -> Result<Vec<Unstamped>, Box<dyn std::error::Error>> {
    let outputs = buck2_json(
        root,
        "root//build/platforms:linux-shipping-release",
        &[
            "//crates/amux:linux-release[binary]",
            "//crates/amux:linux-release[debug]",
        ],
    )?;
    let bin_src = find_output(&outputs, ":linux-release[binary]")?;
    let dbg_src = find_output(&outputs, ":linux-release[debug]")?;

    let bin_dst = out.join("amux-linux-x86_64");
    let dbg_dst = out.join("amux-linux-x86_64.debug");
    copy_writable(bin_src, &bin_dst)?;
    copy_writable(dbg_src, &dbg_dst)?;
    let unstamped = vec![("amux-linux-x86_64", digest_of(&bin_dst)?)];

    restamp_file(&bin_dst, version, false)?;
    os::fs::make_executable(&bin_dst)?;

    // Check both the stripped binary (DT_NEEDED has no libsqlite3) and the
    // split debug file (.symtab defines sqlite3_open_v2).
    verify_sqlite_linkage(root, &bin_dst, None)?;
    verify_sqlite_linkage(root, &dbg_dst, None)?;
    Ok(unstamped)
}

fn build_windows(
    root: &Path,
    out: &Path,
    version: &str,
) -> Result<Vec<Unstamped>, Box<dyn std::error::Error>> {
    let outputs = buck2_json(
        root,
        "root//build/platforms:windows-shipping-release",
        &[
            "//crates/amux:amux",
            "//crates/amux:amux[pdb]",
            "//crates/launch:amux-launch",
            "//crates/launch:amux-launch[pdb]",
        ],
    )?;
    let amux_dst = out.join("amux-windows-x86_64.exe");
    let amux_pdb = out.join("amux-windows-x86_64.pdb");
    let launch_dst = out.join("amux-launch-windows-x86_64.exe");
    let launch_pdb = out.join("amux-launch-windows-x86_64.pdb");

    copy_writable(find_output(&outputs, ":amux")?, &amux_dst)?;
    copy_writable(find_output(&outputs, ":amux[pdb]")?, &amux_pdb)?;
    copy_writable(find_output(&outputs, ":amux-launch")?, &launch_dst)?;
    copy_writable(find_output(&outputs, ":amux-launch[pdb]")?, &launch_pdb)?;
    let unstamped = vec![
        ("amux-windows-x86_64.exe", digest_of(&amux_dst)?),
        ("amux-launch-windows-x86_64.exe", digest_of(&launch_dst)?),
    ];

    restamp_file(&amux_dst, version, true)?;
    says_version(&amux_dst, version)?;
    stamp_pe(&launch_dst, version)?;
    verify_sqlite_linkage(root, &amux_dst, None)?;
    Ok(unstamped)
}

fn build_macos(
    root: &Path,
    out: &Path,
    version: &str,
    identity: &str,
) -> Result<Vec<Unstamped>, Box<dyn std::error::Error>> {
    let (program, dsym) = (
        "//crates/amux:amux-macos-release",
        "//crates/amux:amux-macos-release[dsym]",
    );
    let outputs = buck2_json(
        root,
        "root//build/platforms:macos-shipping-release",
        &[program, dsym],
    )?;
    let built = find_output(&outputs, program)?;
    let dsym_src = find_output(&outputs, dsym)?;

    let bin_dst = out.join("amux-macos-arm64");
    copy_writable(built, &bin_dst)?;
    let symbols = dsym_src.join("Contents/Resources/DWARF/amux-macos-release");
    verify_sqlite_linkage(root, &bin_dst, Some(&symbols))?;
    let unstamped = vec![("amux-macos-arm64", digest_of(&bin_dst)?)];
    restamp_file(&bin_dst, version, false)?;
    os::fs::make_executable(&bin_dst)?;
    signing::sign(
        &bin_dst,
        identity,
        Some(signing::IDENTIFIER),
        Some(&root.join(signing::ENTITLEMENTS)),
    )?;

    let reported = Command::new(&bin_dst).arg("--version").output()?;
    if !reported.status.success() {
        return Err(format!(
            "{} --version failed: {}",
            bin_dst.display(),
            String::from_utf8_lossy(&reported.stderr)
        )
        .into());
    }
    let shown = String::from_utf8_lossy(&reported.stdout);
    if shown.trim() != format!("amux {version}") {
        return Err(format!(
            "macOS release binary reports {:?}, expected amux {version}",
            shown.trim()
        )
        .into());
    }

    pack_symbols(
        root,
        built,
        dsym_src,
        &out.join("amux-macos-arm64.dSYM.zip"),
    )?;
    Ok(unstamped)
}

/// Zips the `.dSYM` at `symbols` as `zip`, named as the zip is, once its
/// UUID is found to be `binary`'s: a crash is read back by that UUID, so
/// symbols of any other build are worth nothing.
pub(crate) fn pack_symbols(
    root: &Path,
    binary: &Path,
    symbols: &Path,
    zip: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    if mach_o_uuid(binary)? != mach_o_uuid(symbols)? {
        return Err(format!(
            "{} UUID does not match {}",
            symbols.display(),
            binary.display()
        )
        .into());
    }
    let named = zip.with_extension("");
    run(
        root,
        "cp",
        &[
            "-R",
            &format!("{}/", symbols.display()),
            &named.to_string_lossy(),
        ],
    )?;
    run(
        root,
        "ditto",
        &[
            "-c",
            "-k",
            "--norsrc",
            "--noextattr",
            "--keepParent",
            &named.to_string_lossy(),
            &zip.to_string_lossy(),
        ],
    )?;
    // Buck2's outputs are read-only, and so is the copy.
    run(root, "chmod", &["-R", "u+w", &named.to_string_lossy()])?;
    std::fs::remove_dir_all(&named)?;
    Ok(())
}

fn mach_o_uuid(path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    let output = Command::new("dwarfdump")
        .args(["--uuid", &path.to_string_lossy()])
        .output()?;
    if !output.status.success() {
        return Err(format!("dwarfdump --uuid {} failed", path.display()).into());
    }
    let uuids: Vec<&str> = std::str::from_utf8(&output.stdout)?
        .lines()
        .filter_map(|line| line.strip_prefix("UUID: "))
        .filter_map(|rest| rest.split_whitespace().next())
        .collect();
    if uuids.is_empty() {
        return Err(format!("no Mach-O UUID found in {}", path.display()).into());
    }
    Ok(uuids.join(" "))
}

pub(crate) fn copy_writable(from: &Path, to: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let _ = std::fs::remove_file(to);
    let mut src = std::fs::File::open(from)?;
    let mut dst = std::fs::File::create(to)?;
    std::io::copy(&mut src, &mut dst)?;
    Ok(())
}

pub(crate) fn run(
    root: &Path,
    program: &str,
    args: &[&str],
) -> Result<(), Box<dyn std::error::Error>> {
    let status = Command::new(program)
        .args(args)
        .current_dir(root)
        .status()?;
    if !status.success() {
        return Err(format!("{program} {} failed: {status}", args.join(" ")).into());
    }
    Ok(())
}

pub(crate) fn git(root: &Path, args: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
    let output = Command::new("git").args(args).current_dir(root).output()?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

struct Options {
    channel: String,
    rollout: Option<u8>,
    /// Sign with the backup seed in this file rather than the keychain's.
    key_file: Option<PathBuf>,
}

fn options(rest: &[&str]) -> Result<Options, Box<dyn std::error::Error>> {
    let mut options = Options {
        channel: "stable".into(),
        rollout: None,
        key_file: None,
    };
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        match *word {
            "--channel" => {
                let channel = words.next().ok_or("--channel needs a value")?;
                if !CHANNELS.contains(channel) {
                    return Err(format!(
                        "no channel {channel}; the channels are stable and nightly"
                    )
                    .into());
                }
                options.channel = (*channel).into();
            }
            "--rollout" => {
                let percent: u8 = words.next().ok_or("--rollout needs a value")?.parse()?;
                if percent > 100 {
                    return Err("--rollout is a percentage".into());
                }
                options.rollout = Some(percent);
            }
            "--key-file" => {
                options.key_file = Some(words.next().ok_or("--key-file needs a path")?.into());
            }
            other => return Err(format!("unknown argument {other}").into()),
        }
    }
    Ok(options)
}

/// Puts a cut release in front of a channel: verifies every file the
/// manifest names against the digests recorded in the local annotated tag
/// `v<version>` and `checksums.txt`, signs `<channel>.json` with the
/// release key, uploads it to the release and publishes it to amux.sh
/// (with the tag's install scripts on `stable`). On `stable` the release is
/// also what a browser downloads: it becomes GitHub's latest and has the
/// notarized `Amux.dmg` and `Amux.exe`, names that stay the same from one
/// version to the next.
fn deploy(version: &str, rest: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let options = options(rest)?;
    let version = version.strip_prefix('v').unwrap_or(version);
    semver::Version::parse(version)?;
    let tag = format!("v{version}");
    let root = repository_root();
    let commit = tagged_commit(&root, &tag)?;
    let keys_source = String::from_utf8(tagged_file(&root, &commit, KEYS_FILE)?)?;
    let releasing = trusted_keys(&keys_source)?;
    let trusted = channel_trusted(&keys_source, &options.channel)?;
    let tag_message = git(&root, &["tag", "-l", "--format=%(contents)", &tag])?;
    let expected = recorded_digests(&tag_message);

    let seed = match &options.key_file {
        Some(path) => file_seed(path)?,
        None => kept_seed()?,
    };
    let key = release::fingerprint(&seed);
    if !releasing.contains(&key) {
        return Err(format!(
            "{KEYS_FILE} at {tag} does not list the signing seed's fingerprint {} in \
             {RELEASE_KEYS}; the binaries would refuse this manifest",
            release::hex(&key)
        )
        .into());
    }

    let repository = repository_name()?;
    let checksums = gh(&[
        "release",
        "download",
        &tag,
        "--pattern",
        "checksums.txt",
        "--output",
        "-",
    ])?;
    let staging = root.join("target/release-deploy").join(&tag);
    std::fs::create_dir_all(&staging)?;
    let targets = manifest_targets(&repository, &tag, version, |asset| {
        fetch_verified(&tag, asset, &staging, &expected, &checksums)
    })?;

    let mut manifest = Manifest {
        channel: options.channel.clone(),
        rollout: options.rollout,
        targets,
        signature: Default::default(),
    };
    manifest.signature = release::sign(&seed, &manifest);
    release::verify_manifest(&manifest, &options.channel, &trusted)?;
    let json = serde_json::to_string_pretty(&manifest)?;

    let mut beside = Vec::new();
    let mut downloads = Vec::new();
    if options.channel == "stable" {
        beside.extend(tagged_installers(&root, &commit, &staging)?);
        // A browser downloads it, so stable only ever serves one with
        // Apple's ticket stapled to it.
        let dmg = mac::dmg_name(version);
        fetch_verified(&tag, &dmg, &staging, &expected, &checksums)?;
        if !mac::notarized(&staging.join(&dmg)) {
            return Err(format!(
                "{dmg} is not notarized, so stable would serve a download Gatekeeper stops; \
                 release a notarized version"
            )
            .into());
        }
        // The first Windows build is what a person downloads.
        let exe = windows_app::BUILDS[0].program(version);
        for (file, name) in [(dmg, "Amux.dmg"), (exe, "Amux.exe")] {
            let named = staging.join(name);
            std::fs::copy(staging.join(file), &named)?;
            downloads.push(named.to_string_lossy().into_owned());
        }
    }

    let dir = root.join("target/release-manifests");
    std::fs::create_dir_all(&dir)?;
    let file = dir.join(format!("{}.json", options.channel));
    std::fs::write(&file, format!("{json}\n"))?;
    println!("{json}");
    gh(&[
        "release",
        "upload",
        &tag,
        &file.to_string_lossy(),
        "--clobber",
    ])?;
    if let [dmg, exe] = &downloads[..] {
        gh(&["release", "upload", &tag, dmg, exe, "--clobber"])?;
        gh(&["release", "edit", &tag, "--latest"])?;
    }
    println!(
        "deployed {tag} to {}{} on the release; publishing to amux.sh",
        options.channel,
        options
            .rollout
            .map(|percent| format!(" at {percent}%"))
            .unwrap_or_default(),
    );
    publish(&options.channel, version, &file, &beside)?;
    Ok(())
}

fn fetch_verified(
    tag: &str,
    asset: &str,
    staging: &Path,
    expected: &BTreeMap<String, String>,
    checksums: &str,
) -> Result<(String, u64), Box<dyn std::error::Error>> {
    gh(&[
        "release",
        "download",
        tag,
        "--pattern",
        asset,
        "--dir",
        &staging.to_string_lossy(),
        "--clobber",
    ])?;
    let bytes = std::fs::read(staging.join(asset))?;
    let sha256 = release::sha256_of(&bytes);
    if expected.get(asset) != Some(&sha256) {
        return Err(format!(
            "{asset} on {tag} does not match the digest recorded in the local tag: \
             downloaded {sha256}, tag records {}",
            expected.get(asset).map_or("none", String::as_str)
        )
        .into());
    }
    agrees_with_checksums(checksums, asset, &sha256).map_err(|error| format!("{tag}: {error}"))?;
    Ok((sha256, bytes.len() as u64))
}

/// The commit the local tag names.
pub(crate) fn tagged_commit(root: &Path, tag: &str) -> Result<String, Box<dyn std::error::Error>> {
    let name = format!("refs/tags/{tag}^{{commit}}");
    git(root, &["rev-parse", "--verify", "--quiet", &name])
        .map(|commit| commit.trim().to_owned())
        .map_err(|_| {
            format!(
                "this checkout has no tag {tag}; deploy from the checkout that cut it, or fetch \
                 the tag after checking it names the commit you cut"
            )
            .into()
        })
}

/// The bytes `path` holds at `commit`.
pub fn tagged_file(
    root: &Path,
    commit: &str,
    path: &str,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let output = Command::new("git")
        .args(["show", &format!("{commit}:{path}")])
        .current_dir(root)
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "{path} is not in {commit}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(output.stdout)
}

/// The install scripts as `commit` holds them, written into `dir` under
/// their own names, which are the names amux.sh serves them by.
pub fn tagged_installers(
    root: &Path,
    commit: &str,
    dir: &Path,
) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    INSTALL_SCRIPTS
        .iter()
        .map(|script| {
            let name = Path::new(script).file_name().expect("a script has a name");
            let path = dir.join(name);
            std::fs::write(&path, tagged_file(root, commit, script)?)?;
            Ok(path)
        })
        .collect()
}

/// Refuses a downloaded asset whose digest is not the one the release's
/// `checksums.txt` records.
pub fn agrees_with_checksums(checksums: &str, asset: &str, sha256: &str) -> Result<(), String> {
    match checksum(checksums, asset) {
        None => Err(format!("checksums.txt has no line for {asset}")),
        Some(recorded) if recorded != sha256 => Err(format!(
            "checksums.txt records {recorded} for {asset}, but the download hashes to {sha256}"
        )),
        Some(_) => Ok(()),
    }
}

/// What `https://amux.sh/install` hands a new machine, by its shell.
const INSTALL_SCRIPTS: &[&str] = &["scripts/install/install.sh", "scripts/install/install.ps1"];

/// Where the operator's publish script lives: `~/scripts/<PUBLISH_SCRIPT>`.
const PUBLISH_SCRIPT: &str = "amux-publish-release";

pub(crate) fn publish(
    channel: &str,
    version: &str,
    manifest: &Path,
    beside: &[PathBuf],
) -> Result<(), Box<dyn std::error::Error>> {
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let script = Path::new(&home).join("scripts").join(PUBLISH_SCRIPT);
    if !script.is_file() {
        return Err(format!(
            "{} is uploaded to the release but not published: {} is missing, and machines \
             read https://amux.sh/releases/{channel}.json, not the release",
            manifest.display(),
            script.display()
        )
        .into());
    }
    let status = Command::new(&script)
        .arg(channel)
        .arg(version)
        .arg(manifest)
        .args(beside)
        .status()?;
    if !status.success() {
        return Err(format!("{} failed with {status}", script.display()).into());
    }
    Ok(())
}

/// The hex digest `checksums.txt` records for `asset`.
pub fn checksum(checksums: &str, asset: &str) -> Option<String> {
    recorded_digests(checksums).remove(asset)
}

pub(crate) fn gh(args: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
    let output = Command::new("gh").args(args).output()?;
    if !output.status.success() {
        return Err(format!(
            "gh {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

/// Refuses unless CI at `rev` passed every job in `jobs` (scripts/ci_green.py).
pub(crate) fn ci_covered(
    root: &Path,
    rev: &str,
    jobs: &[&str],
) -> Result<(), Box<dyn std::error::Error>> {
    let output = Command::new(root.join("scripts/py"))
        .arg(root.join("scripts/ci_green.py"))
        .args(["covered", rev])
        .args(jobs)
        .current_dir(root)
        .output()?;
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if output.status.success() {
        print!("{said}");
        Ok(())
    } else {
        Err(said.trim().to_owned().into())
    }
}

pub(crate) fn repository_root() -> PathBuf {
    source_tree::crate_dir!()
        .parent()
        .and_then(Path::parent)
        .expect("xtask lives under crates/")
        .to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    const TWO: &str = "ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100";
    const NIGHT: &str = "1111111111111111111111111111111111111111111111111111111111111111";

    fn keys_file(nightly: &[&str]) -> String {
        let listed: String = nightly
            .iter()
            .map(|key| format!("    \"{key}\",\n"))
            .collect();
        format!(
            "RELEASE_KEY_FINGERPRINTS = [\n    \"{ONE}\",\n    # backup\n    \"{TWO}\",\n]\n\n\
             NIGHTLY_KEY_FINGERPRINTS = [\n{listed}]\n"
        )
    }

    fn git_in(root: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(["-c", "tag.gpgsign=false", "-c", "core.hooksPath=/dev/null"])
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn reads_the_release_keys_file() {
        let source = keys_file(&[NIGHT]);
        let keys = parse_keys_file(&source, RELEASE_KEYS).unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!((keys[0][0], keys[0][15], keys[1][0]), (0x00, 0xff, 0xff));
        assert_eq!(parse_keys_file(&source, NIGHTLY_KEYS).unwrap().len(), 1);
        assert_eq!(parse_keys_file(&keys_file(&[]), NIGHTLY_KEYS), Some(vec![]));
        assert_eq!(parse_keys_file("NOTHING = []\n", RELEASE_KEYS), None);
        assert_eq!(
            parse_keys_file(
                &format!("RELEASE_KEY_FINGERPRINTS = [\n    \"{ONE}\",\n    \"nothex\",\n]\n"),
                RELEASE_KEYS
            ),
            None,
            "one bad key spoils the list"
        );
    }

    #[test]
    fn a_release_needs_a_backup_key() {
        let one = format!("RELEASE_KEY_FINGERPRINTS = [\n    \"{ONE}\",\n]\n");
        assert!(trusted_keys(&one).is_err());
        assert_eq!(trusted_keys(&keys_file(&[])).unwrap().len(), 2);
    }

    /// The nightly key signs nightly manifests and never stable ones; the
    /// release keys sign both.
    #[test]
    fn the_nightly_key_is_trusted_for_nightly_alone() {
        let source = keys_file(&[NIGHT]);
        let night = release::parse_key(NIGHT).unwrap();
        let stable = channel_trusted(&source, "stable").unwrap();
        let nightly = channel_trusted(&source, release::NIGHTLY).unwrap();
        assert_eq!(stable.len(), 2);
        assert!(!stable.contains(&night));
        assert_eq!(nightly.len(), 3);
        assert!(nightly.contains(&night));
    }

    #[test]
    fn a_generated_seed_reads_back_from_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("backup.key");
        generate(&path).unwrap();
        assert!(
            os::testing::is_private(&path).unwrap(),
            "only its owner may read it"
        );
        assert!(file_seed(&path).is_ok());
        assert!(
            generate(&path).is_err(),
            "an existing file is never overwritten"
        );
    }

    #[test]
    fn reads_a_checksum_line() {
        let text = "ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789  amux-macos-arm64\n\
                    0000000000000000000000000000000000000000000000000000000000000000 *amux-windows-x86_64.exe\n";
        assert_eq!(
            checksum(text, "amux-macos-arm64").as_deref(),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
        );
        assert!(checksum(text, "amux-windows-x86_64.exe").is_some());
        assert_eq!(checksum(text, "amux-linux-x86_64"), None);
    }

    #[test]
    fn a_download_must_hash_to_its_checksum_line() {
        let digest = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
        let text = format!("{digest}  amux-macos-arm64\n");
        assert!(agrees_with_checksums(&text, "amux-macos-arm64", digest).is_ok());
        let other = "0".repeat(64);
        assert!(agrees_with_checksums(&text, "amux-macos-arm64", &other).is_err());
        assert!(agrees_with_checksums(&text, "amux-linux-x86_64", digest).is_err());
    }

    #[test]
    fn the_newest_release_is_stable_or_nightly() {
        let listed = "v0.8.9\nnightly-v0.10.5\nv0.10.4\nv0.10.2\nmac-v0.0.9\nios-v1.0.32-b36\n";
        assert_eq!(
            highest_release(listed),
            Some(("nightly-v0.10.5".to_owned(), semver::Version::new(0, 10, 5)))
        );
        assert_eq!(
            highest_release("v0.10.6\nnightly-v0.10.5\n").map(|(tag, _)| tag),
            Some("v0.10.6".to_owned())
        );
        assert_eq!(highest_release("mac-v0.0.1\n"), None);
    }

    /// A release, stable or nightly, takes a version above every release and
    /// a commit that holds the newest one, so a machine switching channels
    /// never meets a higher version with less in it.
    #[test]
    fn a_release_descends_from_the_newest_one() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let git = |args: &[&str]| git_in(root, args);
        git(&["init", "-q", "-b", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", "a"]);
        git(&["tag", "-a", "v1.0.0", "-m", "amux 1.0.0"]);
        git(&["checkout", "-q", "-b", "side"]);
        git(&["commit", "-q", "--allow-empty", "-m", "side"]);
        let side = git(&["rev-parse", "HEAD"]);
        git(&["checkout", "-q", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", "b"]);
        git(&["tag", "-a", "nightly-v1.0.1", "-m", "amux 1.0.1 (nightly)"]);
        git(&["commit", "-q", "--allow-empty", "-m", "c"]);
        let head = git(&["rev-parse", "HEAD"]);

        let version = |text: &str| semver::Version::parse(text).unwrap();
        may_release(root, "v1.0.2", &version("1.0.2"), &head).unwrap();
        may_release(root, "nightly-v1.0.2", &version("1.0.2"), &head).unwrap();
        assert!(
            may_release(root, "v1.0.2", &version("1.0.2"), &side).is_err(),
            "a commit without the newest nightly"
        );
        assert!(
            may_release(root, "v1.0.1", &version("1.0.1"), &head).is_err(),
            "a version the nightly already took"
        );
        assert!(may_release(root, "nightly-v1.0.1", &version("1.0.9"), &head).is_err());

        // A stable release cut while a nightly of the same commit builds
        // leaves that nightly nothing to publish; one cut behind it doesn't.
        assert!(!holds(root, "nightly-v1.0.1^{commit}", &head).unwrap());
        git(&["tag", "-a", "v1.0.2", "-m", "amux 1.0.2"]);
        assert!(holds(root, "v1.0.2^{commit}", &head).unwrap());

        // Promoting an earlier baked nightly (`--from nightly-v1.0.3`) is allowed
        // even after a newer nightly (`nightly-v1.0.4`) was tagged ahead of it,
        // as long as the promoted commit descends from the latest stable `v*` tag
        // and the new version is strictly above ALL tags.
        git(&["commit", "-q", "--allow-empty", "-m", "d"]);
        let baked = git(&["rev-parse", "HEAD"]);
        git(&["tag", "-a", "nightly-v1.0.3", "-m", "amux 1.0.3 (nightly)"]);
        git(&["commit", "-q", "--allow-empty", "-m", "e"]);
        git(&["tag", "-a", "nightly-v1.0.4", "-m", "amux 1.0.4 (nightly)"]);
        may_release_for(root, "v1.0.5", &version("1.0.5"), &baked, true).unwrap();
        assert!(
            may_release_for(root, "v1.0.4", &version("1.0.4"), &baked, true).is_err(),
            "promoted version must still exceed every nightly tag"
        );
        assert!(
            may_release_for(root, "v1.0.5", &version("1.0.5"), &side, true).is_err(),
            "promoted commit must still descend from the latest stable v* tag"
        );
    }

    /// A nightly whose programs are all the newest release's ships nothing;
    /// a release that recorded nothing never matches.
    #[test]
    fn an_unchanged_nightly_is_not_published() {
        let lines = format!("{ONE}  amux-linux-x86_64\n{TWO}  amux-mac\n");
        let ours = recorded_digests(&lines);
        assert!(unchanged(&ours, &recorded_digests(&lines)));
        assert!(!unchanged(
            &ours,
            &recorded_digests(&format!("{ONE}  amux-linux-x86_64\n{ONE}  amux-mac\n"))
        ));
        assert!(!unchanged(&BTreeMap::new(), &BTreeMap::new()));
        let apps = 1 + windows_app::BUILDS.len();
        assert_eq!(unstamped_names().len(), BINARIES.len() + apps);
    }

    /// One manifest names every platform's amux, Windows' launcher and the
    /// Mac app's zip beside the Mac's binary.
    #[test]
    fn the_manifest_names_every_program_and_the_app() {
        let mut asked = Vec::new();
        let targets = manifest_targets("o/r", "nightly-v1.2.3", "1.2.3", |asset| {
            asked.push(asset.to_owned());
            Ok((ONE.to_owned(), 1))
        })
        .unwrap();
        assert_eq!(
            targets.keys().map(String::as_str).collect::<Vec<_>>(),
            [
                "aarch64-apple-darwin",
                "aarch64-apple-darwin/amux-mac",
                "aarch64-pc-windows-msvc/amux-desk",
                "x86_64-pc-windows-msvc",
                "x86_64-pc-windows-msvc/amux-desk",
                "x86_64-pc-windows-msvc/amux-launch",
                "x86_64-unknown-linux-gnu",
            ]
        );
        let app = &targets["aarch64-apple-darwin/amux-mac"];
        assert_eq!(
            app.url,
            "https://github.com/o/r/releases/download/nightly-v1.2.3/Amux-1.2.3.zip"
        );
        assert_eq!(app.version, "1.2.3");
        for file in [
            "Amux-1.2.3.zip",
            "Amux-1.2.3-x64.exe",
            "Amux-1.2.3-arm64.exe",
        ] {
            assert!(asked.contains(&file.to_owned()), "{file}");
        }
    }

    /// The build host serves the newest release that carries a nightly
    /// manifest, a stable one deployed to nightly among them.
    #[test]
    fn the_newest_nightly_with_a_manifest_is_pulled() {
        let asset = |tag: &str| {
            serde_json::json!({
                "name": "nightly.json",
                "browser_download_url": format!("https://example.test/{tag}/nightly.json"),
            })
        };
        let releases = serde_json::json!([
            {"tag_name": "nightly-v0.12.3", "draft": false, "assets": []},
            {"tag_name": "nightly-v0.12.2", "draft": false, "assets": [asset("nightly-v0.12.2")]},
            {"tag_name": "v0.12.0", "draft": false, "assets": [asset("v0.12.0")]},
            {"tag_name": "nightly-v0.12.9", "draft": true, "assets": [asset("nightly-v0.12.9")]},
            {"tag_name": "nightly-v0.12.1", "draft": false, "assets": [asset("nightly-v0.12.1")]},
        ]);
        assert_eq!(
            newest_nightly(&releases),
            Some((
                "nightly-v0.12.2".to_owned(),
                "https://example.test/nightly-v0.12.2/nightly.json".to_owned()
            ))
        );
        let mut deployed = releases.as_array().unwrap().clone();
        deployed.push(serde_json::json!(
            {"tag_name": "v0.12.4", "draft": false, "assets": [asset("v0.12.4")]}
        ));
        assert_eq!(
            newest_nightly(&serde_json::Value::Array(deployed)).map(|(tag, _)| tag),
            Some("v0.12.4".to_owned())
        );
        assert_eq!(newest_nightly(&serde_json::json!([])), None);
    }

    /// Only a manifest signed for nightlies, naming the tag's own files, is
    /// served.
    #[test]
    fn a_pulled_manifest_names_its_own_release() {
        let tag = "nightly-v1.2.3";
        let seed = release::new_seed();
        let targets = manifest_targets("o/r", tag, "1.2.3", |_| Ok((ONE.to_owned(), 1))).unwrap();
        let signed = |channel: &str, targets: BTreeMap<String, Release>| {
            let mut manifest = Manifest {
                channel: channel.to_owned(),
                rollout: None,
                targets,
                signature: Default::default(),
            };
            manifest.signature = release::sign(&seed, &manifest);
            manifest
        };
        let trusted = [release::fingerprint(&seed)];
        let good = signed(release::NIGHTLY, targets.clone());
        check_pulled(&good, "o/r", tag, &trusted).unwrap();
        assert!(
            check_pulled(&good, "o/r", tag, &[]).is_err(),
            "an untrusted key"
        );
        assert!(check_pulled(&good, "o/r", "nightly-v1.2.4", &trusted).is_err());
        assert!(check_pulled(&good, "other/r", tag, &trusted).is_err());
        assert!(check_pulled(&signed("stable", targets), "o/r", tag, &trusted).is_err());
    }

    /// A deploy hands amux.sh the install scripts the tag holds, whatever the
    /// working tree has since.
    #[test]
    fn a_deploy_publishes_the_tags_install_scripts() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let git = |args: &[&str]| git_in(root, args);
        git(&["init", "-q"]);
        std::fs::create_dir_all(root.join("scripts/install")).unwrap();
        for script in INSTALL_SCRIPTS {
            std::fs::write(root.join(script), format!("tagged {script}\n")).unwrap();
        }
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "v1.0.0"]);
        git(&["tag", "v1.0.0"]);
        for script in INSTALL_SCRIPTS {
            std::fs::write(root.join(script), "edited since\n").unwrap();
        }

        let commit = tagged_commit(root, "v1.0.0").unwrap();
        assert!(tagged_commit(root, "v9.9.9").is_err(), "no tag, no deploy");
        let out = tempfile::tempdir().unwrap();
        let installers = tagged_installers(root, &commit, out.path()).unwrap();
        let names: Vec<_> = installers
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["install.sh", "install.ps1"]);
        for (path, script) in installers.iter().zip(INSTALL_SCRIPTS) {
            assert_eq!(
                std::fs::read_to_string(path).unwrap(),
                format!("tagged {script}\n")
            );
        }
    }

    /// The committed keys file names the release key and its backup, and a
    /// nightly key list, so the binaries built from it trust them.
    #[test]
    fn the_keys_file_names_a_key_and_its_backup() {
        let source = std::fs::read_to_string(repository_root().join(KEYS_FILE)).unwrap();
        trusted_keys(&source).unwrap();
        channel_trusted(&source, release::NIGHTLY).unwrap();
    }

    /// What a release ships beside a target's binary is named in the
    /// manifest beside that target's entry.
    #[test]
    fn what_ships_beside_a_binary_is_named_beside_its_target() {
        for (target, program, _) in BESIDE {
            assert!(
                ASSETS.iter().any(|(named, _)| named == target),
                "{target} has a binary of its own"
            );
            assert_eq!(
                release::beside_key(target, program),
                format!("{target}/amux-launch")
            );
        }
        assert!(ASSETS.iter().any(|(named, _)| *named == MAC_TARGET));
    }
}
