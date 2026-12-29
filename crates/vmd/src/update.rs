//! Taking up a newer amux that the computer's own hands over, without anybody
//! being asked for root again. Whoever hands it over may be an agent on that
//! account, so nothing they say is believed: the release has to be one amux
//! signed, for this kind of computer, and newer than what runs.

use std::fs;
use std::path::Path;

use anyhow::Context as _;
use futures_util::stream::BoxStream;
use futures_util::{Stream, StreamExt as _};
use release::{Choice, Manifest, Release, Skip};
use semver::Version;
use sha2::{Digest as _, Sha256};
use tokio::io::AsyncWriteExt as _;
use wire::UpdateMachineServiceRequest;
use wire::update_machine_service_request::Part;

use crate::machine::clear;
use crate::service::{Config, Done, Failed};
use crate::setup;

/// The most amux may be, whatever a manifest says: it is tens of megabytes.
const LARGEST: u64 = 512 << 20;

/// A newer amux as it is handed over: its manifest, and then the program.
pub type Parts = BoxStream<'static, Result<UpdateMachineServiceRequest, tonic::Status>>;

/// Has the computer's service, which is amux `running`, go on as the amux in
/// `parts` if that is one to take.
pub async fn take_up(running: &Version, config: &Config, mut parts: Parts) -> Done<()> {
    let first = parts.next().await.transpose();
    let first = first.context("nothing arrived")?;
    let Some(Part::Manifest(manifest)) = first.and_then(|first| first.part) else {
        return Err(Failed::Refused("The manifest comes first.".into()));
    };
    setup::check_programs(&config.account)?;
    let channel = config.channel.clone();
    let takes = Takes {
        running: running.clone(),
        rejected: rejected(&setup::rejected()),
        keys: release::feed_keys("", &channel).unwrap_or_default(),
        channel,
    };
    let release = takes.release(&manifest)?;
    let program = parts.map(|part| {
        part.map(|part| match part.part {
            Some(Part::Program(bytes)) => bytes,
            _ => Vec::new(),
        })
    });
    copy(&release, program, &setup::newer()).await?;
    tracing::info!(version = release.version, "going on as a newer amux");
    Ok(setup::begin_updating()?)
}

/// What a release has to be for this service to run it.
pub struct Takes {
    pub running: Version,
    /// The build that was tried and didn't come up.
    pub rejected: Option<Version>,
    pub channel: String,
    /// The keys its manifest may be signed with; none in a build that isn't
    /// a release, which so takes none.
    pub keys: Vec<[u8; 32]>,
}

impl Takes {
    /// The release that `manifest` names for this computer, once it is known to
    /// be amux's own and newer.
    pub fn release(&self, manifest: &[u8]) -> Done<Release> {
        let refused = |why: String| Failed::Refused(why);
        let manifest: Manifest = serde_json::from_slice(manifest)
            .map_err(|error| refused(format!("That is no release's manifest: {error}")))?;
        release::verify_manifest(&manifest, &self.channel, &self.keys)
            .map_err(|error| refused(format!("That release isn’t taken: {error}")))?;
        // Whose turn it is, the computer's own amux knew when it took it.
        let manifest = Manifest {
            rollout: None,
            ..manifest
        };
        let rejected = self.rejected.as_ref();
        match release::choose(&manifest, release::TARGET, &self.running, rejected, None) {
            Choice::Install { release, .. } if release.size <= LARGEST => Ok(release),
            Choice::Install { release, .. } => Err(refused(format!(
                "That release is {} bytes, which is too large.",
                release.size
            ))),
            Choice::Skip(why) => Err(refused(match why {
                Skip::NoBuildForTarget => "That release isn’t for this kind of computer.".into(),
                Skip::NotNewer(version) => {
                    format!("amux {version} isn’t newer than the {} here.", self.running)
                }
                Skip::Rejected(version) => format!("amux {version} didn’t start here before."),
                Skip::UnreadableVersion(version) => format!("{version:?} is no version."),
                Skip::OutsideRollout => "It isn’t this computer’s turn.".into(),
            })),
        }
    }
}

/// Copies the program of `release` to `to`, where nobody but root can write,
/// if the copy is what the manifest says. Until then it has another name: what
/// is at `to` may be about to be run, so it is never anything unchecked.
pub async fn copy(
    release: &Release,
    mut parts: impl Stream<Item = Result<Vec<u8>, tonic::Status>> + Unpin,
    to: &Path,
) -> Done<()> {
    let arriving = to.with_extension("part");
    let copied = async {
        let mut file = tokio::fs::File::create(&arriving).await?;
        let (mut hash, mut size) = (Sha256::new(), 0);
        while let Some(part) = parts.next().await {
            let part = part.context("the release stopped arriving")?;
            size += part.len() as u64;
            // No more is written than was signed for.
            if size > release.size {
                break;
            }
            hash.update(&part);
            file.write_all(&part).await?;
        }
        release::verify_artifact(release, &release::sha256_hex(&hash.finalize()), size)
            .map_err(|error| Failed::Refused(format!("That release isn’t taken: {error}")))?;
        file.sync_all().await?;
        setup::set_mode(&arriving, 0o755)?;
        Ok(fs::rename(&arriving, to)?)
    }
    .await;
    if copied.is_err() {
        clear(&arriving)?;
    }
    copied
}

/// What the program at `path` says its version is.
pub fn version_of(path: &Path) -> Option<Version> {
    let said = crate::host::command(path.to_str()?, &["--version"]).ok()?;
    Version::parse(said.split_whitespace().last()?).ok()
}

/// The build that was tried and didn't come up.
pub fn rejected(file: &Path) -> Option<Version> {
    Version::parse(fs::read_to_string(file).ok()?.trim()).ok()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    const OTHER_SEED: [u8; 32] = [7; 32];
    const PROGRAM: &[u8] = b"a newer amux";

    fn takes() -> Takes {
        Takes {
            running: Version::new(0, 11, 0),
            rejected: Some(Version::new(0, 11, 9)),
            channel: "stable".to_owned(),
            keys: vec![release::TEST_RELEASE_KEY],
        }
    }

    fn manifest(version: &str, target: &str) -> Manifest {
        let build = Release {
            version: version.to_owned(),
            url: "https://amux.sh/releases/amux".to_owned(),
            sha256: release::sha256_of(PROGRAM),
            size: PROGRAM.len() as u64,
        };
        Manifest {
            channel: "stable".to_owned(),
            rollout: Some(10),
            targets: BTreeMap::from([(target.to_owned(), build)]),
            ..Manifest::default()
        }
    }

    fn signed(mut manifest: Manifest, seed: &[u8; 32]) -> Vec<u8> {
        manifest.signature = release::sign(seed, &manifest);
        serde_json::to_vec(&manifest).unwrap()
    }

    fn refused<T: std::fmt::Debug>(done: Done<T>) -> String {
        match done {
            Err(Failed::Refused(why)) => why,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn only_a_newer_release_that_amux_signed_for_this_computer_is_taken() {
        let ours = |version| manifest(version, release::TARGET);
        let good = signed(ours("0.12.0"), &release::TEST_SEED);
        assert_eq!(takes().release(&good).unwrap().version, "0.12.0");

        let mut nightly = ours("0.12.0");
        nightly.channel = "nightly".to_owned();
        let mut relabelled = ours("0.10.0");
        relabelled.signature = release::sign(&release::TEST_SEED, &relabelled);
        let build = relabelled.targets.get_mut(release::TARGET).unwrap();
        build.version = "0.12.0".to_owned();
        let relabelled = serde_json::to_vec(&relabelled).unwrap();
        let test = |manifest| signed(manifest, &release::TEST_SEED);
        for (manifest, why) in [
            (test(ours("0.10.0")), "isn’t newer"),
            (test(ours("0.11.0")), "isn’t newer"),
            (test(ours("0.11.9")), "didn’t start here"),
            (test(manifest("0.12.0", "riscv64")), "this kind of computer"),
            (signed(ours("0.12.0"), &OTHER_SEED), "signature"),
            (relabelled, "signature"),
            (test(nightly), "nightly channel"),
            (b"{}".to_vec(), "no release's manifest"),
        ] {
            let said = refused(takes().release(&manifest));
            assert!(said.contains(why), "{said}");
        }
        let not_a_release = Takes {
            keys: Vec::new(),
            ..takes()
        };
        assert!(refused(not_a_release.release(&good)).contains("signature"));
    }

    #[tokio::test]
    async fn a_program_changed_after_it_was_signed_is_not_kept() {
        let dir = std::env::temp_dir().join(format!("vmd-update-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let to = dir.join("amux");
        let good = signed(manifest("0.12.0", release::TARGET), &release::TEST_SEED);
        let release = takes().release(&good).unwrap();
        let arrives = async |parts: &[&[u8]]| {
            let parts: Vec<_> = parts.iter().map(|part| Ok(part.to_vec())).collect();
            copy(&release, futures_util::stream::iter(parts), &to).await
        };
        arrives(&[b"a newer ", b"amux"]).await.unwrap();
        for (parts, why) in [
            (&[&b"a newer "[..], b"amuX"][..], "hash"),
            (&[b"a newer "], "bytes"),
            (&[PROGRAM, b"and more"], "bytes"),
        ] {
            let said = refused(arrives(parts).await);
            assert!(said.contains(why), "{said}");
            assert_eq!(fs::read(&to).unwrap(), PROGRAM, "what was checked stays");
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
