//! Getting the disk and the kernel that machines start from. For a Linux computer
//! they are made here, from the sandbox image, an ordinary container image in a
//! public registry. For a Mac, which can't, that is done once for all Macs
//! (`sandbox/disk.sh`), and the registry has what came of it.
//!
//! ```text
//! images/<digest>/disk, kernel
//! ```

use std::fs::{self, File};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use os::fs::sync_dir;
use reqwest::StatusCode;
use reqwest::header::RANGE;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt as _;

use crate::host::command;
use crate::machine::clear;
use crate::setup::set_mode;

/// The size a machine sees its disk as. It takes only what is written.
const DISK: &str = "100G";
const KINDS: &str = "application/vnd.oci.image.index.v1+json, \
    application/vnd.oci.image.manifest.v1+json, \
    application/vnd.docker.distribution.manifest.list.v2+json, \
    application/vnd.docker.distribution.manifest.v2+json";

/// `host/path:tag` or `host/path@sha256:…`.
struct Name<'a> {
    host: &'a str,
    path: &'a str,
    version: &'a str,
}

impl<'a> Name<'a> {
    fn parse(name: &'a str) -> Result<Self> {
        let (host, rest) = name
            .split_once('/')
            .context("an image without a registry")?;
        let (path, version) = rest
            .split_once('@')
            .or_else(|| rest.rsplit_once(':'))
            .context("an image without a version")?;
        Ok(Name {
            host,
            path,
            version,
        })
    }

    fn url(&self, kind: &str, version: &str) -> String {
        // As every program that knows registries has it: one on this computer
        // has no certificate.
        let is_here = ["localhost", "127.0.0.1"].contains(&self.host.split(':').next().unwrap());
        let scheme = if is_here { "http" } else { "https" };
        format!("{scheme}://{}/v2/{}/{kind}/{version}", self.host, self.path)
    }
}

struct Registry<'a> {
    name: Name<'a>,
    client: reqwest::Client,
    token: Option<String>,
}

impl<'a> Registry<'a> {
    fn of(name: &'a str) -> Result<Self> {
        Ok(Registry {
            name: Name::parse(name)?,
            client: client()?,
            token: None,
        })
    }

    fn get(&self, url: &str) -> reqwest::RequestBuilder {
        let request = self.client.get(url).header("Accept", KINDS);
        match &self.token {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    }

    /// Downloads one part of an image to `file`.
    async fn part(&self, layer: &Value, file: &Path, received: impl Fn(u64)) -> Result<()> {
        let digest = layer["digest"].as_str().context("no digest")?;
        let hash = digest.strip_prefix("sha256:").context("no hash")?;
        let from = self.get(&self.name.url("blobs", digest));
        download::<Sha256>(from, file, |bytes| hex(bytes) == hash, received).await
    }

    /// Public registries hand anyone a token to read with.
    async fn sign_in(&mut self) -> Result<()> {
        let answer = self
            .get(&self.name.url("manifests", self.name.version))
            .send()
            .await?;
        if answer.status() != StatusCode::UNAUTHORIZED {
            return Ok(());
        }
        let asks = answer
            .headers()
            .get("www-authenticate")
            .and_then(|value| value.to_str().ok())
            .context("the registry wants a sign-in it doesn't describe")?;
        let part = |name: &str| {
            asks.split_once(&format!("{name}=\""))
                .and_then(|(_, rest)| rest.split_once('"'))
                .map(|(value, _)| value.to_owned())
        };
        let mut url = reqwest::Url::parse(&part("realm").context("no realm")?)?;
        for name in ["service", "scope"] {
            if let Some(value) = part(name) {
                url.query_pairs_mut().append_pair(name, &value);
            }
        }
        let answer: Value = self
            .client
            .get(url)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        self.token = answer["token"].as_str().map(str::to_owned);
        Ok(())
    }

    async fn manifest(&self, version: &str) -> Result<(String, Value)> {
        let url = self.name.url("manifests", version);
        let answer = self.get(&url).send().await?;
        let bytes = answer.error_for_status()?.bytes().await?;
        let digest = format!("sha256:{}", hex(&Sha256::digest(&bytes)));
        if version.starts_with("sha256:") && version != digest {
            bail!("the registry answered another image than {version}");
        }
        Ok((digest, serde_json::from_slice(&bytes)?))
    }
}

/// Makes the image called `name` ready, unless it is, and answers its
/// folder. `downloaded` hears how much of it is here, in percent, and nothing
/// while it isn't downloading.
pub async fn ready(images: &Path, name: &str, downloaded: impl Fn(Option<u32>)) -> Result<PathBuf> {
    let mut registry = Registry::of(name)?;
    if let Some(digest) = registry.name.version.strip_prefix("sha256:") {
        let dir = images.join(digest);
        if dir.exists() {
            return Ok(dir);
        }
    }
    registry.sign_in().await?;
    let (named, mut manifest) = registry.manifest(registry.name.version).await?;
    let dir = images.join(named.trim_start_matches("sha256:"));
    if dir.exists() {
        return Ok(dir);
    }
    if let Some(all) = manifest["manifests"].as_array() {
        let ours = all
            .iter()
            .find(|one| {
                one["platform"]["os"] == "linux" && one["platform"]["architecture"] == "amd64"
            })
            .and_then(|one| one["digest"].as_str())
            .context("the image isn't made for x86-64 Linux")?;
        manifest = registry.manifest(ours).await?.1;
    }
    fs::create_dir_all(images)?;
    let new = images.join(".new");
    clear(&new)?;
    let root = new.join("root");
    fs::create_dir_all(&root)?;
    let layers = manifest["layers"].as_array().context("no layers")?;
    let whole = size(layers);
    for (at, layer) in layers.iter().enumerate() {
        let file = new.join("layer");
        let before = size(&layers[..at]);
        let said = |received| downloaded(percent(before + received, whole));
        registry.part(layer, &file, said).await?;
        let into = root.clone();
        tokio::task::spawn_blocking(move || unpack(&file, &into)).await??;
    }
    downloaded(None);
    let made = new.clone();
    tokio::task::spawn_blocking(move || make_disk(&made)).await??;
    fs::rename(&new, &dir)?;
    sync_dir(images)?;
    Ok(dir)
}

fn size(layers: &[Value]) -> u64 {
    layers
        .iter()
        .filter_map(|layer| layer["size"].as_u64())
        .sum()
}

fn percent(received: u64, whole: u64) -> Option<u32> {
    Some((received * 100 / whole.max(1)) as u32)
}

/// What of a Mac's image there is, each compressed: a file of the same name
/// comes of it.
const READY_MADE: [&str; 2] = ["kernel", "disk"];

/// Fetches the disk and kernel called `name`, unless they are here, and
/// answers their folder. A download that was cut goes on where it was.
/// `downloaded` hears how far it is, as for [`ready`].
pub async fn ready_made(
    images: &Path,
    name: &str,
    downloaded: impl Fn(Option<u32>),
) -> Result<PathBuf> {
    let mut registry = Registry::of(name)?;
    let version = registry.name.version;
    let digest = version.strip_prefix("sha256:").context("no digest")?;
    let dir = images.join(digest);
    if dir.exists() {
        return Ok(dir);
    }
    registry.sign_in().await?;
    let (_, manifest) = registry.manifest(version).await?;
    let layers = manifest["layers"].as_array().context("no layers")?;
    let whole = size(layers);
    let new = images.join(format!(".{digest}"));
    fs::create_dir_all(&new)?;
    let mut before = 0;
    for name in READY_MADE {
        let file = format!("{name}.zst");
        let layer = layers
            .iter()
            .find(|layer| layer["annotations"]["org.opencontainers.image.title"] == file)
            .with_context(|| format!("the image has no {name}"))?;
        let said = |received| downloaded(percent(before + received, whole));
        registry.part(layer, &new.join(file), said).await?;
        before += layer["size"].as_u64().unwrap_or_default();
    }
    downloaded(None);
    let (images, made) = (images.to_owned(), dir.clone());
    tokio::task::spawn_blocking(move || {
        for name in READY_MADE {
            let packed = new.join(format!("{name}.zst"));
            expand(&packed, &new.join(name)).with_context(|| format!("unpacking the {name}"))?;
        }
        for name in READY_MADE {
            fs::remove_file(new.join(format!("{name}.zst")))?;
        }
        sync_dir(&new)?;
        fs::rename(&new, &made)?;
        anyhow::Ok(sync_dir(&images)?)
    })
    .await??;
    Ok(dir)
}

/// How much of a file is looked at together for whether it is all zeros.
const BLOCK: usize = 64 << 10;

/// Writes what the file `packed` holds, compressed, to `to`, leaving out what
/// is empty. A machine's disk is nearly all of that.
fn expand(packed: &Path, to: &Path) -> Result<()> {
    static EMPTY: [u8; BLOCK] = [0; BLOCK];
    let mut from = zstd::stream::Decoder::new(File::open(packed)?)?;
    let mut out = File::create(to)?;
    let mut block = [0; BLOCK];
    // Up to where it is written, and up to where it was read.
    let (mut written, mut size) = (0, 0);
    loop {
        let mut filled = 0;
        while filled < BLOCK {
            match from.read(&mut block[filled..])? {
                0 => break,
                read => filled += read,
            }
        }
        let is_over = filled < BLOCK;
        if block[..filled] == EMPTY[..filled] && !is_over {
            size += filled as u64;
            continue;
        }
        if written < size {
            // APFS writes zeros where a file is only made longer.
            out.set_len(size)?;
            os::fs::punch_hole(&out, written..size)?;
            out.seek(SeekFrom::Start(size))?;
        }
        out.write_all(&block[..filled])?;
        size += filled as u64;
        written = size;
        if is_over {
            return Ok(out.sync_all()?);
        }
    }
}

/// An image an earlier run made.
pub fn found(images: &Path) -> Result<Option<PathBuf>> {
    if !images.exists() {
        return Ok(None);
    }
    for entry in fs::read_dir(images)? {
        let entry = entry?;
        // One half made has a name that starts so.
        if !entry.file_name().as_encoded_bytes().starts_with(b".") {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// Deletes every image but `current`. Machines have disks of their own.
pub fn keep_only(images: &Path, current: &Path) -> Result<()> {
    for entry in fs::read_dir(images)? {
        let path = entry?.path();
        if path != current {
            clear(&path)?;
        }
    }
    Ok(())
}

/// For downloads. One that nothing comes of any more has ended, as when a
/// laptop moves to another network.
pub fn client() -> Result<reqwest::Client> {
    Ok(tls::https()
        .connect_timeout(SILENT_FOR)
        .read_timeout(SILENT_FOR)
        .build()?)
}

const SILENT_FOR: Duration = Duration::from_secs(30);

/// Writes what `from` answers to `file`, after what an earlier try that was
/// cut left there, and refuses it unless `right` knows its hash.
pub async fn download<H: Digest + Send + 'static>(
    from: reqwest::RequestBuilder,
    file: &Path,
    right: impl Fn(&[u8]) -> bool,
    said: impl Fn(u64),
) -> Result<()> {
    let path = file.to_owned();
    let (out, mut hash, mut received) = tokio::task::spawn_blocking(move || {
        let mut open = File::options();
        let mut out = open.read(true).append(true).create(true).open(path)?;
        let (mut hash, mut had) = (H::new(), 0);
        let mut part = vec![0; 1 << 20];
        loop {
            match out.read(&mut part)? {
                0 => return io::Result::Ok((out, hash, had)),
                read => {
                    hash.update(&part[..read]);
                    had += read as u64;
                }
            }
        }
    })
    .await??;
    let from = match received {
        0 => from,
        had => from.header(RANGE, format!("bytes={had}-")),
    };
    let mut answer = from.send().await?;
    match answer.status() {
        // All of it was here, and it ended before it was checked.
        StatusCode::RANGE_NOT_SATISFIABLE if received > 0 => {
            return keep_if(right(&hash.finalize()), file);
        }
        StatusCode::PARTIAL_CONTENT => {}
        // Whoever has it gives it only from the start.
        _ => {
            answer = answer.error_for_status()?;
            out.set_len(0)?;
            (hash, received) = (H::new(), 0);
        }
    }
    let mut out = tokio::io::BufWriter::new(tokio::fs::File::from_std(out));
    while let Some(chunk) = answer.chunk().await? {
        hash.update(&chunk);
        out.write_all(&chunk).await?;
        received += chunk.len() as u64;
        said(received);
    }
    out.flush().await?;
    keep_if(right(&hash.finalize()), file)
}

fn keep_if(is_right: bool, file: &Path) -> Result<()> {
    if !is_right {
        fs::remove_file(file)?;
        bail!("a download isn't what it should be");
    }
    Ok(())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Unpacks one layer with the owners, modes and attributes it has.
fn unpack(layer: &Path, into: &Path) -> Result<()> {
    let mut start = [0; 4];
    File::open(layer)?.read_exact(&mut start)?;
    let mut tar = Command::new("tar");
    tar.args(["-x", "-p", "--same-owner", "--numeric-owner"])
        .args(["--xattrs", "--xattrs-include=*", "-C"])
        .arg(into);
    let status = if start == ZSTD {
        let mut child = tar.stdin(Stdio::piped()).spawn()?;
        let mut pipe = child.stdin.take().context("no pipe")?;
        zstd::stream::copy_decode(File::open(layer)?, &mut pipe)?;
        drop(pipe);
        child.wait()?
    } else {
        tar.args(["-z", "-f"]).arg(layer).status()?
    };
    if !status.success() {
        bail!("the image could not be unpacked");
    }
    fs::remove_file(layer)?;
    Ok(())
}

const ZSTD: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];

/// Makes `disk` and `kernel` from the unpacked image in `root`.
pub fn make_disk(new: &Path) -> Result<()> {
    let root = new.join("root");
    let kernel = fs::read_dir(root.join("boot"))?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name.as_encoded_bytes().starts_with(b"vmlinuz-"))
        })
        .context("the image has no kernel")?;
    fs::write(new.join("kernel"), uncompress_kernel(&fs::read(kernel)?)?)?;
    fit_out(new)?;
    let disk = new.join("disk");
    make_filesystem(&root, &disk, DISK, "amux-root")?;
    fs::remove_dir_all(&root)?;
    set_mode(&new.join("kernel"), 0o644)?;
    for file in ["disk", "kernel"] {
        File::open(new.join(file))?.sync_all()?;
    }
    Ok(sync_dir(new)?)
}

/// An ext4 disk image at `disk` holding what `from` holds.
pub fn make_filesystem(from: &Path, disk: &Path, size: &str, label: &str) -> Result<()> {
    let (from, disk) = (from.to_str(), disk.to_str());
    let (from, disk) = (from.context("a path")?, disk.context("a path")?);
    command(
        "mkfs.ext4",
        &["-q", "-F", "-m", "1", "-L", label, "-d", from, disk, size],
    )?;
    Ok(())
}

/// `sandbox/machine/fit-out.sh`, and the files it puts into the image.
const FIT_OUT: [(&str, &str); 4] = [
    (
        "fit-out.sh",
        include_str!("../../../sandbox/machine/fit-out.sh"),
    ),
    (
        "amux-run",
        include_str!("../../../sandbox/machine/amux-run"),
    ),
    (
        "amux-run.socket",
        include_str!("../../../sandbox/machine/amux-run.socket"),
    ),
    (
        "amux-run@.service",
        include_str!("../../../sandbox/machine/amux-run@.service"),
    ),
];

/// Adds what the image unpacked in `new` needs as a machine of its own on
/// this computer.
fn fit_out(new: &Path) -> Result<()> {
    let from = new.join("fit-out");
    clear(&from)?;
    fs::create_dir(&from)?;
    for (name, content) in FIT_OUT {
        fs::write(from.join(name), content)?;
    }
    let (script, root) = (from.join("fit-out.sh"), new.join("root"));
    let paths = script.to_str().zip(root.to_str()).context("a path")?;
    command("sh", &[paths.0, paths.1, "link"])?;
    Ok(clear(&from)?)
}

/// Firecracker takes a kernel as the ELF file it was linked as, which a
/// distribution's kernel holds compressed. Ubuntu's is zstd.
fn uncompress_kernel(kernel: &[u8]) -> Result<Vec<u8>> {
    let starts = kernel
        .windows(4)
        .enumerate()
        .filter(|(_, four)| *four == ZSTD);
    for (at, _) in starts {
        let mut out = Vec::new();
        let mut decoder = zstd::stream::Decoder::with_buffer(&kernel[at..])?.single_frame();
        if std::io::copy(&mut decoder, &mut out).is_ok() && out.starts_with(b"\x7fELF") {
            return Ok(out);
        }
    }
    bail!("the image's kernel isn't one Firecracker can start")
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::MetadataExt as _;

    use super::*;
    use crate::served::{How, Served};

    #[test]
    fn an_image_is_named_by_tag_or_digest() {
        let name = Name::parse("ghcr.io/amuxhq/sandbox@sha256:ab").unwrap();
        assert_eq!(
            name.url("manifests", name.version),
            "https://ghcr.io/v2/amuxhq/sandbox/manifests/sha256:ab"
        );
        let name = Name::parse("ghcr.io/amuxhq/sandbox:1").unwrap();
        assert_eq!(
            name.url("manifests", name.version),
            "https://ghcr.io/v2/amuxhq/sandbox/manifests/1"
        );
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vmd-image-{name}-{}", std::process::id()));
        clear(&dir).unwrap();
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A disk of 8 MB with something in it at either end of a gap, and more
    /// room at its end.
    fn disk() -> Vec<u8> {
        let mut disk = vec![0; 8 << 20];
        let mut number = 1_u32;
        for at in (0..1 << 20).chain((5 << 20)..(5 << 20) + 100) {
            number = number.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            disk[at] = (number >> 24) as u8;
        }
        disk
    }

    /// A registry that has `disk` for Macs, and what the image is called there.
    async fn registry(disk: &[u8]) -> (Served, String) {
        let mut how = How {
            wants_token: true,
            takes_ranges: true,
            ..How::default()
        };
        let token = serde_json::json!({ "token": "let-me-in" });
        how.files.insert("/token".into(), token.to_string().into());
        let mut layers = Vec::new();
        for (name, content) in [("disk.zst", disk), ("kernel.zst", b"a kernel")] {
            let packed = zstd::stream::encode_all(content, 3).unwrap();
            let digest = format!("sha256:{}", hex(&Sha256::digest(&packed)));
            layers.push(serde_json::json!({
                "digest": digest,
                "size": packed.len(),
                "annotations": { "org.opencontainers.image.title": name },
            }));
            how.files.insert(format!("/v2/a/b/blobs/{digest}"), packed);
        }
        let manifest = serde_json::json!({ "layers": layers }).to_string();
        let digest = format!("sha256:{}", hex(&Sha256::digest(&manifest)));
        how.files
            .insert(format!("/v2/a/b/manifests/{digest}"), manifest.into());
        let served = Served::new(how).await;
        let name = format!("{}/a/b@{digest}", served.address);
        (served, name)
    }

    #[tokio::test]
    async fn a_macs_image_is_fetched_once_and_goes_on_after_a_cut() {
        let images = folder("fetched");
        let (served, name) = registry(&disk()).await;
        fs::create_dir(images.join("older")).unwrap();
        let heard = std::sync::Mutex::new(Vec::new());
        let get = || {
            ready_made(&images, &name, |percent| {
                heard.lock().unwrap().push(percent)
            })
        };

        served.change(|how| how.cuts_at = Some(500_000));
        assert!(get().await.is_err());
        served.asked();
        let image = get().await.unwrap();
        let starts: Vec<_> = served.asked().iter().map(|(_, from)| *from).collect();
        assert!(starts.iter().any(|from| *from > 100_000), "{starts:?}");

        assert!(fs::read(image.join("disk")).unwrap() == disk());
        assert_eq!(fs::read(image.join("kernel")).unwrap(), b"a kernel");
        let has = fs::metadata(image.join("disk")).unwrap().blocks() * 512;
        assert!(has < 2 << 20, "{has} bytes for 1 MB");
        assert_eq!(fs::read_dir(&image).unwrap().count(), 2);
        let heard = heard.lock().unwrap().clone();
        assert!(heard.contains(&Some(100)) && heard.last() == Some(&None));

        keep_only(&images, &image).unwrap();
        assert_eq!(fs::read_dir(&images).unwrap().count(), 1);
        assert_eq!(
            ready_made(&images, &name, |_| {}).await.unwrap(),
            image,
            "it is here"
        );
        assert!(served.asked().is_empty());
        clear(&images).unwrap();
    }

    #[tokio::test]
    async fn a_download_that_cant_go_on_starts_over() {
        let images = folder("over");
        let (served, name) = registry(&disk()).await;
        served.change(|how| (how.cuts_at, how.takes_ranges) = (Some(500_000), false));
        assert!(ready_made(&images, &name, |_| {}).await.is_err());
        let image = ready_made(&images, &name, |_| {}).await.unwrap();
        assert!(fs::read(image.join("disk")).unwrap() == disk());
        clear(&images).unwrap();
    }

    #[tokio::test]
    async fn what_isnt_the_image_that_was_named_is_refused() {
        let images = folder("refused");
        let (served, name) = registry(&disk()).await;
        let (good, changed) = served.change(|how| {
            let good = how.files.clone();
            for (path, file) in &mut how.files {
                if path.contains("/blobs/") {
                    *file.last_mut().unwrap() ^= 1;
                }
            }
            (good, how.files.clone())
        });
        let said = ready_made(&images, &name, |_| {}).await.unwrap_err();
        assert!(said.to_string().contains("isn't what it should be"));
        assert_eq!(found(&images).unwrap(), None);

        served.change(|how| {
            how.files = changed;
            for (path, file) in &mut how.files {
                if path.contains("/manifests/") {
                    file.push(b' ');
                }
            }
        });
        let said = ready_made(&images, &name, |_| {}).await.unwrap_err();
        assert!(said.to_string().contains("another image"), "{said}");

        // Nothing of what was refused is in the way of the right one.
        served.change(|how| how.files = good);
        let image = ready_made(&images, &name, |_| {}).await.unwrap();
        assert!(fs::read(image.join("disk")).unwrap() == disk());
        clear(&images).unwrap();
    }

    /// What a computer's machine has of its own, beside what is in the image.
    #[test]
    fn a_computers_image_is_fitted_out() {
        let new = folder("fitted");
        fs::create_dir_all(new.join("root/etc")).unwrap();
        // As in an image, where following it would lead out of the folder.
        os::fs::create_symlink(Path::new("/nowhere/at/all"), &new.join("root/etc/fstab")).unwrap();
        fit_out(&new).unwrap();
        let root = new.join("root");
        let read = |path: &str| fs::read_to_string(root.join(path)).unwrap();
        assert!(read("etc/fstab").contains("LABEL=amux-tools /opt/amux"));
        assert_eq!(read("usr/local/lib/amux-run"), FIT_OUT[1].1);
        let link = |path: &str| fs::read_link(root.join(path)).unwrap();
        assert_eq!(link("usr/local/bin/amux"), Path::new("/opt/amux/bin/amux"));
        let units = "etc/systemd/system";
        assert_eq!(
            link(&format!("{units}/sockets.target.wants/amux-run.socket")),
            Path::new("/etc/systemd/system/amux-run.socket")
        );
        link(&format!(
            "{units}/multi-user.target.wants/systemd-networkd.service"
        ));
        assert_eq!(fs::read_dir(&new).unwrap().count(), 1);
        clear(&new).unwrap();
    }

    /// A kernel's first zstd frame need not be the kernel.
    #[test]
    fn the_kernel_is_found_past_other_compressed_parts() {
        let part = |bytes: &[u8]| zstd::stream::encode_all(bytes, 3).unwrap();
        let elf = [b"\x7fELF", vec![7; 5000].as_slice()].concat();
        let kernel = [
            b"MZ start".to_vec(),
            part(b"other"),
            part(&elf),
            vec![0; 40],
        ]
        .concat();
        assert_eq!(uncompress_kernel(&kernel).unwrap(), elf);
        assert!(uncompress_kernel(b"MZ").is_err());
    }
}
