//! The small second disk every machine reads amux and the agents from. They
//! change most days and the image doesn't, so a machine gets the newest at
//! each start from its disk.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use os::fs::create_symlink;
use serde_json::Value;
use sha2::{Digest as _, Sha256, Sha512};

use crate::host::command;
use crate::image::{download, hex, make_filesystem};
use crate::machine::clear;
use crate::setup::set_mode;

const NPM: &str = "https://registry.npmjs.org";
/// Where each agent's program is in its package.
const CLAUDE: (&str, &str) = ("@anthropic-ai/claude-code-linux-x64", "claude");
const CODEX: (&str, &str) = (
    "@openai/codex",
    "vendor/x86_64-unknown-linux-musl/bin/codex",
);

/// The disk an earlier run made, to start machines with while a newer one is
/// looked for.
pub fn found(tools: &Path) -> Result<Option<PathBuf>> {
    let mut disks = disks(tools)?;
    disks.sort_by_key(|disk| fs::metadata(disk).and_then(|meta| meta.modified()).ok());
    Ok(disks.pop())
}

/// Deletes every disk but `newest`. Machines that started with one keep it
/// by a link of their own.
pub fn keep_only(tools: &Path, newest: &Path) -> Result<()> {
    for disk in disks(tools)? {
        if disk != newest {
            fs::remove_file(disk)?;
        }
    }
    Ok(())
}

fn disks(tools: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(tools)? {
        let path = entry?.path();
        if path.extension().is_some_and(|end| end == "disk") {
            found.push(path);
        }
    }
    Ok(found)
}

/// Makes the newest tools' disk, unless it is there, and answers it. `amux`
/// is the program to put on it.
pub async fn ready(tools: &Path, amux: &Path, said: impl Fn(String)) -> Result<PathBuf> {
    let client = tls::https().build()?;
    let ask = |url: String| {
        let client = client.clone();
        async move {
            let answer = client.get(url).send().await?.error_for_status()?;
            anyhow::Ok(answer.json::<Value>().await?)
        }
    };
    said("Finding the agents' versions".into());
    let claude = ask(format!("{NPM}/{}/latest", CLAUDE.0)).await?;
    let codex = ask(format!("{NPM}/{}/latest", CODEX.0)).await?;
    let version = codex["version"].as_str().context("Codex has no version")?;
    let codex = ask(format!("{NPM}/{}/{version}-linux-x64", CODEX.0)).await?;

    let mut hash = Sha256::new();
    hash.update(tokio::fs::read(amux).await?);
    for package in [&claude, &codex] {
        hash.update(package["version"].to_string());
    }
    let disk = tools.join(format!("{}.disk", &hex(&hash.finalize())[..16]));
    if disk.exists() {
        return Ok(disk);
    }

    fs::create_dir_all(tools)?;
    let new = tools.join(".new");
    clear(&new)?;
    let bin = new.join("root/bin");
    fs::create_dir_all(&bin)?;
    fs::copy(amux, bin.join("amux"))?;
    for (name, package, program) in [("claude", &claude, CLAUDE.1), ("codex", &codex, CODEX.1)] {
        said(format!("Downloading {name}"));
        let dist = &package["dist"];
        let url = dist["tarball"].as_str().context("no download")?;
        let right = dist["integrity"]
            .as_str()
            .and_then(|hash| hash.strip_prefix("sha512-"))
            .and_then(|hash| STANDARD.decode(hash).ok())
            .context("no hash")?;
        let file = new.join("package");
        let answer = client.get(url).send().await?.error_for_status()?;
        download::<Sha512>(answer, &file, |bytes| bytes == right, |_| {}).await?;
        let into = new.join("root").join(name);
        fs::create_dir(&into)?;
        command(
            "tar",
            &[
                "-xzf",
                file.to_str().context("a path")?,
                "--no-same-owner",
                "--strip-components=1",
                "-C",
                into.to_str().context("a path")?,
            ],
        )?;
        create_symlink(Path::new(&format!("../{name}/{program}")), &bin.join(name))?;
    }
    let root = new.join("root");
    let made = new.join("disk");
    let size = command("du", &["-sm", root.to_str().context("a path")?])?;
    let mib: u64 = size.split_whitespace().next().context("no size")?.parse()?;
    make_filesystem(
        &root,
        &made,
        &format!("{}M", mib + mib / 8 + 32),
        "amux-tools",
    )?;
    set_mode(&made, 0o644)?;
    fs::rename(&made, &disk)?;
    clear(&new)?;
    Ok(disk)
}
