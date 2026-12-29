//! The amux that goes into a Mac's machines. They run Linux, so the Mac's own
//! is no use there: it is the release of the same version for them, named by
//! the same signed manifest and checked as an update is.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use installer::fetch;
use release::{Manifest, Release};
use semver::Version;

use crate::machine::clear;

/// What machines on a Mac are, as the manifest names it.
const TARGET: &str = "aarch64-unknown-linux-gnu";

/// Where it comes from.
#[derive(Clone, Debug)]
pub enum Inside {
    /// A file, for a build that is no release.
    File(PathBuf),
    /// The releases this Mac's amux is one of.
    Releases {
        channel: String,
        manifest_url: String,
        /// The manifest that this Mac's amux was installed by, where an
        /// update was.
        kept: PathBuf,
    },
}

impl Inside {
    /// The one for machines on an amux of version `own`, which is kept in
    /// `folder` until another takes its place.
    pub async fn ready(&self, folder: &Path, own: &Version) -> Result<PathBuf> {
        let (channel, url, kept) = match self {
            Inside::File(file) => return Ok(file.clone()),
            Inside::Releases {
                channel,
                manifest_url,
                kept,
            } => (channel, manifest_url, kept),
        };
        let ours = folder.join(own.to_string());
        if ours.exists() {
            return Ok(ours);
        }
        let client = fetch::client(url)?;
        let release = match named(kept, url, own) {
            Some(release) => release,
            // Before its first update a Mac has what its channel has, or is
            // about to.
            None => {
                let keys = release::feed_keys(url, channel)
                    .context("this build of amux is no release, so none is known for sandboxes")?;
                let mut manifest = fetch::manifest(&client, url, channel, &keys).await?;
                (manifest.targets.remove(TARGET))
                    .context("the release has no amux for sandboxes on a Mac")?
            }
        };
        let at = folder.join(&release.version);
        if !at.exists() {
            fs::create_dir_all(folder)?;
            let new = folder.join(".new");
            fetch::artifact(&client, &release, &new, |_| {}).await?;
            fs::rename(&new, &at)?;
        }
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if path != at {
                clear(&path)?;
            }
        }
        Ok(at)
    }
}

/// What the manifest in the file `kept` names for machines, if it is the one
/// of the version `own`.
fn named(kept: &Path, url: &str, own: &Version) -> Option<Release> {
    let manifest: Manifest = serde_json::from_slice(&fs::read(kept).ok()?).ok()?;
    // The channel may have been changed since.
    let keys = release::feed_keys(url, &manifest.channel)?;
    release::verify_manifest(&manifest, &manifest.channel, &keys).ok()?;
    let release = manifest.targets.get(TARGET)?;
    (release.version == own.to_string()).then(|| release.clone())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::served::{How, Served};

    /// A folder, and a feed whose channel is at `version`.
    async fn feed(name: &str, version: &str) -> (PathBuf, Served, Inside) {
        let dir = std::env::temp_dir().join(format!("vmd-inside-{name}-{}", std::process::id()));
        clear(&dir).unwrap();
        fs::create_dir_all(&dir).unwrap();
        let served = Served::new(How::default()).await;
        let inside = Inside::Releases {
            channel: "stable".to_owned(),
            manifest_url: format!("http://{}/stable.json", served.address),
            kept: dir.join("amux.manifest"),
        };
        let manifest = published(&served, version);
        served.change(|how| how.files.insert("/stable.json".into(), manifest));
        (dir, served, inside)
    }

    /// The manifest of a release of `version`, whose program is there.
    fn published(served: &Served, version: &str) -> Vec<u8> {
        let program = format!("amux {version} for machines").into_bytes();
        let build = Release {
            version: version.to_owned(),
            url: format!("http://{}/{version}", served.address),
            sha256: release::sha256_of(&program),
            size: program.len() as u64,
        };
        served.change(|how| how.files.insert(format!("/{version}"), program));
        let mut manifest = Manifest {
            channel: "stable".to_owned(),
            targets: BTreeMap::from([(TARGET.to_owned(), build)]),
            ..Manifest::default()
        };
        manifest.signature = release::sign(&release::TEST_SEED, &manifest);
        serde_json::to_vec(&manifest).unwrap()
    }

    #[tokio::test]
    async fn machines_get_the_macs_own_version_and_it_is_kept() {
        let (dir, served, inside) = feed("own", "0.12.0").await;
        let own = Version::new(0, 11, 0);
        // The channel has gone on, and this Mac hasn't yet.
        let kept = published(&served, "0.11.0");
        fs::write(dir.join("amux.manifest"), &kept).unwrap();
        let folder = dir.join("amux");
        let first = inside.ready(&folder, &own).await.unwrap();
        assert_eq!(fs::read(&first).unwrap(), b"amux 0.11.0 for machines");
        assert_eq!(served.asked(), [("/0.11.0".to_owned(), 0)]);
        assert_eq!(inside.ready(&folder, &own).await.unwrap(), first);
        assert!(served.asked().is_empty());

        // The Mac updates, and the manifest it kept is still the last one's.
        let own = Version::new(0, 12, 0);
        let second = inside.ready(&folder, &own).await.unwrap();
        assert_eq!(fs::read(&second).unwrap(), b"amux 0.12.0 for machines");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        clear(&dir).unwrap();
    }

    #[tokio::test]
    async fn only_what_the_signed_manifest_names_is_taken() {
        let (dir, served, inside) = feed("signed", "0.11.0").await;
        let (folder, own) = (dir.join("amux"), Version::new(0, 11, 0));
        served.change(|how| how.files.get_mut("/0.11.0").unwrap()[0] ^= 1);
        let said = inside.ready(&folder, &own).await.unwrap_err().to_string();
        assert!(said.contains("hash"), "{said}");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);

        let other = published(&served, "0.11.0");
        let other = String::from_utf8(other)
            .unwrap()
            .replace("0.11.0", "0.11.1");
        // Kept or served, one that was changed since is not believed.
        fs::write(dir.join("amux.manifest"), &other).unwrap();
        served.change(|how| how.files.insert("/stable.json".into(), other.into()));
        let own = Version::new(0, 11, 1);
        let said = inside.ready(&folder, &own).await.unwrap_err().to_string();
        assert!(said.contains("signature"), "{said}");
        clear(&dir).unwrap();
    }
}
