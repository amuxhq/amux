//! Building, tagging and deploying the `amux` binary release.
//!
//! A release is two acts, matching the Mac and iPhone apps (`mac.rs`,
//! `scripts/release.py`):
//!
//! - `just amux release <version> [--rehearse]` builds all three platforms
//!   through Buck2 + NativeLink (macOS on this Mac, Linux and Windows on the
//!   build host), restamps `<version>` into the built binaries (no version
//!   bump commit is needed, so Buck2's cache is never invalidated by version
//!   numbers), checks SQLite linkage and reported versions, signs the macOS
//!   binary with Developer ID, writes `checksums.txt`, cuts the annotated tag
//!   `v<version>` recording every binary's SHA-256 digest, pushes it and
//!   creates the GitHub Release.
//! - `just amux deploy <version> [--channel stable|preview] [--rollout N]
//!   [--key-file PATH]` downloads the release binaries, refuses any whose
//!   SHA-256 disagrees with the local tag's recorded digests or
//!   `checksums.txt`, signs `<channel>.json` with the operator's ML-DSA-87
//!   release key, uploads it to the release and publishes it to amux.sh
//!   (with the tagged install scripts on `stable`).
//!
//! The private ML-DSA-87 signing seed lives only behind the operator's
//! credential command (`amux/release-key`), and its fingerprint plus the
//! offline backup's live in `build/release.bzl`, automatically
//! compiled into every shipping release build.
//!
//! ```text
//! xtask release key generate --file PATH
//! xtask release cut VERSION [--rehearse]
//! xtask release deploy VERSION [--channel stable|preview] [--rollout N] [--key-file PATH]
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use release::{Manifest, Release};

use crate::{credentials, signing};

/// The credential that holds the ML-DSA-87 seed (`crate::credentials`).
const RELEASE_KEY: &str = "amux/release-key";
/// The committed file listing the release keys' fingerprints, embedded in every
/// shipping release build.
pub(crate) const KEYS_FILE: &str = "build/release.bzl";
/// The file a release publishes for each target triple.
const ASSETS: &[(&str, &str)] = &[
    ("x86_64-unknown-linux-gnu", "amux-linux-x86_64"),
    ("aarch64-apple-darwin", "amux-macos-arm64"),
    ("x86_64-pc-windows-msvc", "amux-windows-x86_64.exe"),
];
/// What a release publishes beside a target's binary: Windows' login item
/// launcher, `amux-launch.exe`, which an install puts beside `amux.exe`.
const BESIDE: &[(&str, &str, &str)] = &[(
    "x86_64-pc-windows-msvc",
    release::LAUNCHER,
    "amux-launch-windows-x86_64.exe",
)];
const CHANNELS: &[&str] = &["stable", "preview"];

pub fn main(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["key", "generate", "--file", path] => generate(Path::new(path)),
        ["cut", version, rest @ ..] => cut(version, rest),
        ["deploy", version, rest @ ..] => deploy(version, rest),
        _ => Err("usage: xtask release <key generate --file PATH|cut VERSION [--rehearse]|deploy VERSION [--channel stable|preview] [--rollout N] [--key-file PATH]>".into()),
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

/// Parses the release keys' fingerprints, 64 hex digits each, listed in `build/release.bzl`.
pub fn parse_keys_file(source: &str) -> Option<Vec<[u8; 32]>> {
    let start = source.find("RELEASE_KEY_FINGERPRINTS")?;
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
    (!keys.is_empty()).then_some(keys)
}

/// The release keys' fingerprints from `build/release.bzl`, refused unless there are
/// at least two (primary + offline backup).
pub(crate) fn trusted_keys(source: &str) -> Result<Vec<[u8; 32]>, Box<dyn std::error::Error>> {
    let keys = parse_keys_file(source)
        .ok_or_else(|| format!("{KEYS_FILE} defines no valid RELEASE_KEY_FINGERPRINTS"))?;
    if keys.len() < 2 {
        return Err(format!(
            "{KEYS_FILE} names only one key in RELEASE_KEY_FINGERPRINTS; add the backup's fingerprint \
             (`just amux release-key generate --file PATH` prints it) so the binaries trust it too"
        )
        .into());
    }
    Ok(keys)
}

/// Highest semver version recorded by `v*` git tags, if any.
pub fn highest_tag_version(tags: &str) -> Option<semver::Version> {
    tags.lines()
        .filter_map(|line| line.trim().strip_prefix('v'))
        .filter_map(|raw| semver::Version::parse(raw).ok())
        .max()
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

/// Builds all three platforms via Buck2 + NativeLink (macOS on this Mac, Linux
/// and Windows on the build host), restamps `<version>`, signs macOS with
/// Developer ID, checks SQLite linkage and version stamps, writes
/// `checksums.txt`, and unless `--rehearse`, tags `v<version>` directly on
/// HEAD (recording the digests), pushes the tag and creates the GitHub Release.
fn cut(version: &str, rest: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let mut rehearse = false;
    for word in rest {
        match *word {
            "--rehearse" => rehearse = true,
            other => return Err(format!("unknown argument {other}").into()),
        }
    }
    let version = version.strip_prefix('v').unwrap_or(version);
    let wanted = semver::Version::parse(version)?;
    let tag = format!("v{wanted}");
    let root = repository_root();

    trusted_keys(&std::fs::read_to_string(root.join(KEYS_FILE))?)?;
    let identity = signing::identity()?;
    if run(&root, "scripts/py", &["scripts/buck-config.py", "linux"]).is_err() {
        return Err(
            "the Linux build host is out of reach; building Linux and Windows release binaries \
             requires NativeLink connected to the build host (docs/BUILD.md)"
                .into(),
        );
    }

    if !rehearse {
        let status = git(&root, &["status", "--porcelain"])?;
        if !status.trim().is_empty() {
            return Err(format!(
                "the tree has uncommitted changes; a release tags HEAD as built:\n{status}"
            )
            .into());
        }
        ci_covered(&root, &["macos-tests", "macos-journeys", "windows-tests"])?;
        if !credentials::configured() {
            return Err(
                "this machine has no credential command to hold the release key, so the release \
                 could not be deployed (docs/RELEASE.md)"
                    .into(),
            );
        }
        if git(
            &root,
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
        let existing = git(&root, &["tag", "--list", "v*"])?;
        if let Some(current) = highest_tag_version(&existing)
            && wanted <= current
        {
            return Err(format!("{wanted} is not above the latest release tag v{current}").into());
        }
    }

    let out = root.join("target/amux/release").join(&tag);
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out)?;

    println!("building Linux release (x86_64-unknown-linux-gnu) via build host...");
    build_linux(&root, &out, &wanted.to_string())?;

    println!("building Windows release (x86_64-pc-windows-msvc) via build host...");
    build_windows(&root, &out, &wanted.to_string())?;

    println!("building macOS release (aarch64-apple-darwin) locally...");
    build_macos(&root, &out, &wanted.to_string(), &identity)?;

    let checksum_assets = [
        "amux-linux-x86_64",
        "amux-macos-arm64",
        "amux-windows-x86_64.exe",
        "amux-launch-windows-x86_64.exe",
    ];
    let mut digest_lines = Vec::new();
    for asset in checksum_assets {
        let bytes = std::fs::read(out.join(asset))?;
        let digest = release::sha256_of(&bytes);
        println!("  {asset:34} {:6.1} MB  {digest}", bytes.len() as f64 / 1e6);
        digest_lines.push(format!("{digest}  {asset}"));
    }
    let checksums_path = out.join("checksums.txt");
    std::fs::write(&checksums_path, digest_lines.join("\n") + "\n")?;

    if rehearse {
        println!(
            "rehearsal: built and verified all 3 platforms in {}; nothing was tagged or uploaded",
            out.display()
        );
        return Ok(());
    }

    let tag_message = format!("amux {wanted}\n\n{}\n", digest_lines.join("\n"));
    git(&root, &["tag", "-a", &tag, "-m", &tag_message])?;
    git(&root, &["push", "origin", &tag])?;

    let release_files = [
        "amux-linux-x86_64",
        "amux-macos-arm64",
        "amux-windows-x86_64.exe",
        "amux-launch-windows-x86_64.exe",
        "amux-linux-x86_64.debug",
        "amux-macos-arm64.dSYM.zip",
        "amux-windows-x86_64.pdb",
        "amux-launch-windows-x86_64.pdb",
        "checksums.txt",
    ];
    let mut gh_args = vec![
        "release".to_owned(),
        "create".to_owned(),
        tag.clone(),
        "--generate-notes".to_owned(),
    ];
    for file in release_files {
        gh_args.push(out.join(file).to_string_lossy().into_owned());
    }
    let gh_refs: Vec<&str> = gh_args.iter().map(String::as_str).collect();
    gh(&gh_refs)?;
    println!("released {tag}; `just amux deploy {wanted}` puts it in front of a channel");
    Ok(())
}

fn buck2_json(
    root: &Path,
    platform: &str,
    targets: &[&str],
    extra: &[&str],
) -> Result<BTreeMap<String, PathBuf>, Box<dyn std::error::Error>> {
    let mut cmd = Command::new("scripts/buck2");
    cmd.arg("build")
        .args(targets)
        .args(["--target-platforms", platform])
        .args(extra)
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

fn find_output<'a>(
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

fn restamp_pe_only(path: &Path, version: &str) -> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = std::fs::read(path)?;
    exe_resource::restamp(&mut bytes, version)
        .map_err(|error| format!("restamping PE version in {}: {error}", path.display()))?;
    std::fs::write(path, &bytes)?;
    Ok(())
}

fn verify_sqlite_linkage(root: &Path, binary: &Path) -> Result<(), Box<dyn std::error::Error>> {
    run(
        root,
        "scripts/py",
        &["-B", "scripts/sqlite_linkage.py", &binary.to_string_lossy()],
    )
}

fn build_linux(root: &Path, out: &Path, version: &str) -> Result<(), Box<dyn std::error::Error>> {
    let outputs = buck2_json(
        root,
        "root//build/platforms:linux-shipping-release",
        &[
            "//crates/amux:linux-release[binary]",
            "//crates/amux:linux-release[debug]",
        ],
        &[],
    )?;
    let bin_src = find_output(&outputs, ":linux-release[binary]")?;
    let dbg_src = find_output(&outputs, ":linux-release[debug]")?;

    let bin_dst = out.join("amux-linux-x86_64");
    let dbg_dst = out.join("amux-linux-x86_64.debug");
    copy_writable(bin_src, &bin_dst)?;
    copy_writable(dbg_src, &dbg_dst)?;

    restamp_file(&bin_dst, version, false)?;
    os::fs::make_executable(&bin_dst)?;

    // Check both the stripped binary (DT_NEEDED has no libsqlite3) and the
    // split debug file (.symtab defines sqlite3_open_v2).
    verify_sqlite_linkage(root, &bin_dst)?;
    verify_sqlite_linkage(root, &dbg_dst)?;
    Ok(())
}

fn build_windows(root: &Path, out: &Path, version: &str) -> Result<(), Box<dyn std::error::Error>> {
    let outputs = buck2_json(
        root,
        "root//build/platforms:windows-shipping-release",
        &[
            "//crates/amux:amux",
            "//crates/amux:amux[pdb]",
            "//crates/launch:amux-launch",
            "//crates/launch:amux-launch[pdb]",
        ],
        &[],
    )?;
    let amux_dst = out.join("amux-windows-x86_64.exe");
    let amux_pdb = out.join("amux-windows-x86_64.pdb");
    let launch_dst = out.join("amux-launch-windows-x86_64.exe");
    let launch_pdb = out.join("amux-launch-windows-x86_64.pdb");

    copy_writable(find_output(&outputs, ":amux")?, &amux_dst)?;
    copy_writable(find_output(&outputs, ":amux[pdb]")?, &amux_pdb)?;
    copy_writable(find_output(&outputs, ":amux-launch")?, &launch_dst)?;
    copy_writable(find_output(&outputs, ":amux-launch[pdb]")?, &launch_pdb)?;

    restamp_file(&amux_dst, version, true)?;
    restamp_pe_only(&launch_dst, version)?;

    for path in [&amux_dst, &launch_dst] {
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
    }
    verify_sqlite_linkage(root, &amux_dst)?;
    Ok(())
}

fn build_macos(
    root: &Path,
    out: &Path,
    version: &str,
    identity: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    // Link locally in buck-out so rustc's packed `.dSYM` bundle stays beside
    // the binary, while `--prefer-local` still reads cached deps from
    // NativeLink (shared with `just mac release`) without uploading the link.
    let outputs = buck2_json(
        root,
        "root//build/platforms:macos-shipping-release",
        &["//crates/amux:amux-macos-release"],
        &["--prefer-local"],
    )?;
    let built = find_output(&outputs, ":amux-macos-release")?;
    let dsym_src = PathBuf::from(format!("{}.dSYM", built.display()));
    if !dsym_src.is_dir() {
        return Err(format!("expected packed dSYM at {}", dsym_src.display()).into());
    }
    if mach_o_uuid(built)? != mach_o_uuid(&dsym_src)? {
        return Err(format!(
            "{} UUID does not match {}",
            dsym_src.display(),
            built.display()
        )
        .into());
    }

    let bin_dst = out.join("amux-macos-arm64");
    copy_writable(built, &bin_dst)?;
    verify_sqlite_linkage(root, &bin_dst)?;
    run(root, "strip", &[&bin_dst.to_string_lossy()])?;
    restamp_file(&bin_dst, version, false)?;
    os::fs::make_executable(&bin_dst)?;
    signing::sign(&bin_dst, identity, Some(signing::IDENTIFIER))?;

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

    let dsym_named = out.join("amux-macos-arm64.dSYM");
    run(
        root,
        "cp",
        &[
            "-R",
            &format!("{}/", dsym_src.display()),
            &dsym_named.to_string_lossy(),
        ],
    )?;
    run(
        out,
        "ditto",
        &[
            "-c",
            "-k",
            "--norsrc",
            "--noextattr",
            "--keepParent",
            "amux-macos-arm64.dSYM",
            "amux-macos-arm64.dSYM.zip",
        ],
    )?;
    let _ = std::fs::remove_dir_all(&dsym_named);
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

fn copy_writable(from: &Path, to: &Path) -> Result<(), Box<dyn std::error::Error>> {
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
                        "no channel {channel}; the channels are stable and preview"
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

/// Puts a cut release in front of a channel: verifies every release binary
/// against the digests recorded in the local annotated tag `v<version>` and
/// `checksums.txt`, signs `<channel>.json` with the release key, uploads it
/// to the release and publishes it to amux.sh (with the tag's install scripts
/// on `stable`).
fn deploy(version: &str, rest: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let options = options(rest)?;
    let version = version.strip_prefix('v').unwrap_or(version);
    semver::Version::parse(version)?;
    let tag = format!("v{version}");
    let root = repository_root();
    let commit = tagged_commit(&root, &tag)?;
    let keys_source = String::from_utf8(tagged_file(&root, &commit, KEYS_FILE)?)?;
    let trusted = trusted_keys(&keys_source)?;
    let tag_message = git(&root, &["tag", "-l", "--format=%(contents)", &tag])?;
    let expected = recorded_digests(&tag_message);

    let seed = match &options.key_file {
        Some(path) => file_seed(path)?,
        None => kept_seed()?,
    };
    let key = release::fingerprint(&seed);
    if !trusted.contains(&key) {
        return Err(format!(
            "{KEYS_FILE} at {tag} does not list the signing seed's fingerprint {} in \
             RELEASE_KEY_FINGERPRINTS; the binaries would refuse this manifest",
            release::hex(&key)
        )
        .into());
    }

    let repository = gh(&[
        "repo",
        "view",
        "--json",
        "nameWithOwner",
        "--jq",
        ".nameWithOwner",
    ])?;
    let repository = repository.trim();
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
    let mut targets = BTreeMap::new();

    for (target, program, asset) in BESIDE {
        let (sha256, size) = fetch_verified(&tag, asset, &staging, &expected, &checksums)?;
        targets.insert(
            release::beside_key(target, program),
            Release {
                version: version.into(),
                url: format!("https://github.com/{repository}/releases/download/{tag}/{asset}"),
                sha256,
                size,
            },
        );
    }
    for (target, asset) in ASSETS {
        let (sha256, size) = fetch_verified(&tag, asset, &staging, &expected, &checksums)?;
        targets.insert(
            (*target).to_owned(),
            Release {
                version: version.into(),
                url: format!("https://github.com/{repository}/releases/download/{tag}/{asset}"),
                sha256,
                size,
            },
        );
    }

    let mut manifest = Manifest {
        channel: options.channel.clone(),
        rollout: options.rollout,
        targets,
        signature: Default::default(),
    };
    manifest.signature = release::sign(&seed, &manifest);
    release::verify_manifest(&manifest, &options.channel, &trusted)?;
    let json = serde_json::to_string_pretty(&manifest)?;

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
    println!(
        "deployed {tag} to {}{} on the release; publishing to amux.sh",
        options.channel,
        options
            .rollout
            .map(|percent| format!(" at {percent}%"))
            .unwrap_or_default(),
    );
    let installers = if options.channel == "stable" {
        tagged_installers(&root, &commit, &staging)?
    } else {
        Vec::new()
    };
    publish(&options.channel, version, &file, &installers)?;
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

/// Refuse unless CI's last pass of each gated job on main covers HEAD.
pub(crate) fn ci_covered(root: &Path, jobs: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let mut refused = Vec::new();
    for job in jobs {
        let output = Command::new(root.join("scripts/py"))
            .arg(root.join("scripts/ci_jobs.py"))
            .args(["--covered", job, "HEAD"])
            .current_dir(root)
            .output()?;
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        if output.status.success() {
            print!("{said}");
        } else {
            refused.push(said.trim().to_owned());
        }
    }
    if refused.is_empty() {
        Ok(())
    } else {
        Err(refused.join("\n").into())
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

    #[test]
    fn reads_the_release_keys_file() {
        let src = format!(
            "RELEASE_KEY_FINGERPRINTS = [\n    \"{ONE}\",\n    # backup\n    \"{TWO}\",\n]\n"
        );
        let keys = parse_keys_file(&src).unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!((keys[0][0], keys[0][15], keys[1][0]), (0x00, 0xff, 0xff));
        assert_eq!(parse_keys_file("NOTHING = []\n"), None);
        assert_eq!(
            parse_keys_file(&format!(
                "RELEASE_KEY_FINGERPRINTS = [\n    \"{ONE}\",\n    \"nothex\",\n]\n"
            )),
            None,
            "one bad key spoils the list"
        );
    }

    #[test]
    fn a_release_needs_a_backup_key() {
        let one = format!("RELEASE_KEY_FINGERPRINTS = [\n    \"{ONE}\",\n]\n");
        assert!(trusted_keys(&one).is_err());
        let two = format!("RELEASE_KEY_FINGERPRINTS = [\n    \"{ONE}\",\n    \"{TWO}\",\n]\n");
        assert_eq!(trusted_keys(&two).unwrap().len(), 2);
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
    fn picks_the_highest_release_tag_version() {
        let listed = "v0.8.9\nv0.10.4\nv0.10.2\nmac-v0.0.3\nios-v1.0.32-b36\n";
        assert_eq!(
            highest_tag_version(listed),
            Some(semver::Version::new(0, 10, 4))
        );
        assert_eq!(highest_tag_version("mac-v0.0.1\n"), None);
    }

    /// A deploy hands amux.sh the install scripts the tag holds, whatever the
    /// working tree has since.
    #[test]
    fn a_deploy_publishes_the_tags_install_scripts() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let git = |args: &[&str]| {
            let status = Command::new("git")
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
            assert!(status.status.success(), "git {args:?}: {status:?}");
        };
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

    /// The committed keys file names the release key and its backup, so the
    /// binaries built from it trust both.
    #[test]
    fn the_keys_file_names_a_key_and_its_backup() {
        let source = std::fs::read_to_string(repository_root().join(KEYS_FILE)).unwrap();
        trusted_keys(&source).unwrap();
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
    }
}
