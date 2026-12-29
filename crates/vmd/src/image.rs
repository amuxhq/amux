//! Turning the sandbox image, an ordinary container image in a public
//! registry, into a disk that boots and a kernel for Firecracker.
//!
//! ```text
//! images/<digest>/disk, kernel
//! ```

use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, bail};
use os::fs::{create_symlink, sync_dir};
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use tokio::io::AsyncWriteExt as _;

use crate::guest;
use crate::host::command;
use crate::machine::clear;
use crate::setup::set_mode;

/// The size a machine sees its disk as. It takes only what is written.
const DISK: &str = "100G";
const KINDS: &str = "application/vnd.oci.image.index.v1+json, \
    application/vnd.oci.image.manifest.v1+json, \
    application/vnd.docker.distribution.manifest.list.v2+json, \
    application/vnd.docker.distribution.manifest.v2+json";

/// What a disk is mounted as inside: its own, and the one amux and the
/// agents are on.
const FSTAB: &str = "/dev/vda / ext4 defaults,discard 0 1
LABEL=amux-tools /opt/amux ext4 ro,nofail 0 0
";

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
        format!("https://{}/v2/{}/{kind}/{version}", self.host, self.path)
    }
}

struct Registry<'a> {
    name: Name<'a>,
    client: reqwest::Client,
    token: Option<String>,
}

impl Registry<'_> {
    async fn get(&self, url: &str) -> Result<reqwest::Response> {
        let mut request = self.client.get(url).header("Accept", KINDS);
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        Ok(request.send().await?)
    }

    /// Public registries hand anyone a token to read with.
    async fn sign_in(&mut self) -> Result<()> {
        let answer = self
            .get(&self.name.url("manifests", self.name.version))
            .await?;
        if answer.status() != reqwest::StatusCode::UNAUTHORIZED {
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
        let answer = self.get(&self.name.url("manifests", version)).await?;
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
    let mut registry = Registry {
        name: Name::parse(name)?,
        client: tls::https().build()?,
        token: None,
    };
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
    let whole: u64 = layers
        .iter()
        .filter_map(|layer| layer["size"].as_u64())
        .sum();
    let mut before = 0;
    for layer in layers {
        let digest = layer["digest"].as_str().context("no digest")?;
        let file = new.join("layer");
        let url = registry.name.url("blobs", digest);
        let answer = registry.get(&url).await?.error_for_status()?;
        let hash = digest.strip_prefix("sha256:").context("no hash")?;
        download::<Sha256>(
            answer,
            &file,
            |bytes| hex(bytes) == hash,
            |received| {
                let done = (before + received) * 100 / whole.max(1);
                downloaded(Some(done as u32));
            },
        )
        .await?;
        before += layer["size"].as_u64().unwrap_or_default();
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

/// Writes a download to `file`, and refuses it unless `right` knows its hash.
pub async fn download<H: sha2::Digest>(
    mut answer: reqwest::Response,
    file: &Path,
    right: impl Fn(&[u8]) -> bool,
    said: impl Fn(u64),
) -> Result<()> {
    let mut out = tokio::io::BufWriter::new(tokio::fs::File::create(file).await?);
    let mut hash = H::new();
    let mut received = 0;
    while let Some(chunk) = answer.chunk().await? {
        hash.update(&chunk);
        out.write_all(&chunk).await?;
        received += chunk.len() as u64;
        said(received);
    }
    out.flush().await?;
    if !right(&hash.finalize()) {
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
    fit_out(&root, Network::Link)?;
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

/// How a machine reaches the internet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    /// Through a link its kernel is told of.
    Link,
    /// Through the Mac it is on, which opens every connection for it.
    Mac,
}

/// Adds what the image in `root` needs as a machine of its own and wouldn't
/// use anywhere else.
pub fn fit_out(root: &Path, network: Network) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    let units = root.join("etc/systemd/system");
    let put = |path: PathBuf, content: &str| -> Result<()> {
        fs::create_dir_all(path.parent().context("no folder")?)?;
        clear(&path)?;
        fs::write(path, content)?;
        Ok(())
    };
    put(root.join("etc/fstab"), FSTAB)?;
    fs::create_dir_all(root.join("opt/amux"))?;
    let runner = root.join("usr/local/lib/amux-run");
    put(runner.clone(), guest::RUNNER)?;
    fs::set_permissions(&runner, fs::Permissions::from_mode(0o755))?;
    put(units.join("amux-run.socket"), guest::RUNNER_SOCKET)?;
    put(units.join("amux-run@.service"), guest::RUNNER_SERVICE)?;
    put(
        root.join("etc/modules-load.d/amux.conf"),
        "vmw_vsock_virtio_transport\n",
    )?;
    let link = |target: &str, at: PathBuf| -> Result<()> {
        fs::create_dir_all(at.parent().context("no folder")?)?;
        clear(&at)?;
        Ok(create_symlink(Path::new(target), &at)?)
    };
    link(
        "../run/systemd/resolve/stub-resolv.conf",
        root.join("etc/resolv.conf"),
    )?;
    link(
        "/etc/systemd/system/amux-run.socket",
        units.join("sockets.target.wants/amux-run.socket"),
    )?;
    let mut starts = vec![("systemd-resolved.service", "sysinit.target")];
    match network {
        // It comes from the kernel's command line.
        Network::Link => starts.extend([
            ("systemd-network-generator.service", "sysinit.target"),
            ("systemd-networkd.service", "multi-user.target"),
        ]),
        Network::Mac => {
            put(units.join("amux-net.service"), guest::NET_SERVICE)?;
            put(
                root.join("etc/systemd/resolved.conf.d/amux.conf"),
                guest::NET_NAMES,
            )?;
            link(
                "/etc/systemd/system/amux-net.service",
                units.join("multi-user.target.wants/amux-net.service"),
            )?;
        }
    }
    for (unit, wanted_by) in starts {
        link(
            &format!("/usr/lib/systemd/system/{unit}"),
            units.join(format!("{wanted_by}.wants/{unit}")),
        )?;
    }
    for tool in ["amux", "claude", "codex"] {
        link(
            &format!("/opt/amux/bin/{tool}"),
            root.join("usr/local/bin").join(tool),
        )?;
    }
    Ok(())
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
    use super::*;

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
