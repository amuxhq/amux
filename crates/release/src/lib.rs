//! A release channel's manifest and what is done with it: signing by the
//! release tool, verification by the daemon's supervisor, and the choice of
//! build a host installs.
//!
//! A channel is one manifest, keyed by target triple, naming a version, an
//! artifact URL, the artifact's SHA-256 and an ML-DSA-87 signature over
//! [`signed_message`]. The signature binds the version to the hash, so a
//! tampered manifest cannot relabel an old signed artifact as a newer
//! release. The stable manifest may carry a rollout percentage; a host is
//! inside it when hash(host id) mod 100 is under the number, so a host's
//! place in every rollout is fixed and nothing is stored.
//!
//! Shared by the daemon and the release tool, so the tool signs what the
//! daemon verifies without building the daemon. The version a built binary
//! reports, and re-stamping a copy of it, is [`version_stamp`].

pub mod version_stamp;

use std::collections::BTreeMap;

/// The private half of the key debug builds of the daemon trust when the
/// build names no release key, for tests and test harnesses that sign
/// their own releases.
#[cfg(feature = "test-key")]
pub const TEST_SEED: [u8; 32] = [
    0xfe, 0x91, 0xb0, 0xb9, 0x1e, 0xa7, 0x94, 0x55, 0xea, 0x7c, 0xb1, 0xa7, 0x83, 0xec, 0x33, 0x47,
    0x28, 0x61, 0x70, 0x17, 0x17, 0xc9, 0x9b, 0x2a, 0xaa, 0x45, 0xe9, 0x43, 0xbb, 0xd6, 0x48, 0x12,
];
use std::fmt::Write as _;

use aws_lc_rs::signature::{
    KeyPair as _, ML_DSA_87, ML_DSA_87_SIGNING, PqdsaKeyPair, UnparsedPublicKey,
};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// The target triple this binary was built for; manifests are keyed by it.
pub const TARGET: &str = env!("AMUX_TARGET");

/// The fingerprint of the key debug builds trust for a test feed when the
/// build names no release key. Its private half is in the test suites; no
/// release build trusts it.
pub const TEST_RELEASE_KEY: [u8; 32] = [
    0xfa, 0x39, 0x83, 0x0e, 0x86, 0x9f, 0x5b, 0xb9, 0x9d, 0x1d, 0x53, 0xce, 0x2b, 0xb1, 0xf1, 0xde,
    0xf7, 0xc6, 0x51, 0xd6, 0x21, 0x59, 0xde, 0xa9, 0xcd, 0x84, 0x83, 0x74, 0x05, 0x83, 0x9c, 0x2a,
];

/// The channel whose manifests the nightly key may sign too.
pub const NIGHTLY: &str = "nightly";

/// The keys a manifest for `channel` read from `manifest_url` may be signed
/// with, or None when this build installs nothing from there. Compiled in
/// at build time, comma-separated, 64 hex digits each:
/// `AMUX_RELEASE_KEY_FINGERPRINTS`, the key the release Mac signs with and
/// the backup kept offline, and `AMUX_NIGHTLY_KEY_FINGERPRINTS`, the key CI
/// signs nightlies with ([`channel_keys`]). A release build without the
/// release keys never installs anything. A debug build without them trusts
/// [`TEST_RELEASE_KEY`], and only from a feed on this machine's loopback,
/// where the test suites serve theirs: the test key's private half is
/// committed, so trusting it from amux.sh would let anyone able to write
/// there sign what every development build installs.
pub fn feed_keys(manifest_url: &str, channel: &str) -> Option<Vec<[u8; 32]>> {
    let built = |name: &str, list: Option<&'static str>| match list.filter(|list| !list.is_empty())
    {
        Some(list) => parse_keys(list).unwrap_or_else(|| {
            panic!("{name} is comma-separated, 64 hex digits each, at build time")
        }),
        None => Vec::new(),
    };
    let release = built(
        "AMUX_RELEASE_KEY_FINGERPRINTS",
        option_env!("AMUX_RELEASE_KEY_FINGERPRINTS"),
    );
    if release.is_empty() {
        return (cfg!(debug_assertions) && is_loopback(manifest_url))
            .then(|| vec![TEST_RELEASE_KEY]);
    }
    let nightly = built(
        "AMUX_NIGHTLY_KEY_FINGERPRINTS",
        option_env!("AMUX_NIGHTLY_KEY_FINGERPRINTS"),
    );
    Some(channel_keys(channel, &release, &nightly))
}

/// The keys `channel`'s manifests may be signed with: the release keys on
/// every channel, and the nightly key only on nightly. The nightly key's
/// seed is in CI, which signs unattended, so a build on stable never
/// trusts it: a stable manifest is signed on the release Mac, where every
/// signature asks the operator.
pub fn channel_keys(channel: &str, release: &[[u8; 32]], nightly: &[[u8; 32]]) -> Vec<[u8; 32]> {
    let mut keys = release.to_vec();
    if channel == NIGHTLY {
        keys.extend_from_slice(nightly);
    }
    keys
}

/// Whether `url` names a host on this machine's loopback.
fn is_loopback(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    // The authority ends where a URL parser ends an http URL's, at a backslash
    // too, so this never reads a host the fetch does not reach.
    let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or_default();
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = match host.strip_prefix('[') {
        Some(bracketed) => match bracketed.split_once(']') {
            Some((inside, _)) => inside,
            None => return false,
        },
        None => host.split(':').next().unwrap_or_default(),
    };
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

/// Whether this is a published build: optimised and built by the release
/// workflow, which names the release keys. Development builds, test binaries
/// and test networks are not, and send no product analytics.
pub fn is_published() -> bool {
    option_env!("AMUX_RELEASE_KEY_FINGERPRINTS").is_some_and(|list| !list.is_empty())
        && !cfg!(debug_assertions)
}

/// A channel's manifest, signed whole: the channel it is for, who takes it
/// and every build in it are under the one signature, so the server that
/// hands it out can neither move a build to another channel nor widen a
/// rollout.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// The channel this manifest is for; a supervisor on another refuses it.
    pub channel: String,
    /// The share of hosts, out of 100, that take this release; absent is
    /// every host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollout: Option<u8>,
    pub targets: BTreeMap<String, Release>,
    #[serde(default)]
    pub signature: Signature,
}

/// A manifest's signature, and the key that made it, which a build trusts
/// only if it names its fingerprint.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    /// The ML-DSA-87 public key, base64.
    pub key: String,
    /// ML-DSA-87 over [`signed_message`], base64.
    pub value: String,
}

/// One target's build in a manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    pub url: String,
    /// The artifact's SHA-256, hex.
    pub sha256: String,
    /// The artifact's length in bytes: what a download may be, known
    /// before it is read.
    pub size: u64,
}

/// The program a release ships beside a target's amux, which the manifest
/// names too: Windows' login item launcher, `amux-launch`. An update
/// installs it with amux, from the same release.
pub const LAUNCHER: &str = "amux-launch";

/// The key a manifest names `program`'s build for `target` by, beside the
/// target's own key for amux: `<target>/<program>`. A build looks up only
/// the keys it knows, so one that predates the key ignores it, while the
/// signature covers every key ([`signed_message`]): a manifest naming the
/// launcher verifies and installs on any build.
pub fn beside_key(target: &str, program: &str) -> String {
    format!("{target}/{program}")
}

/// The launcher's build in `manifest` for `target`, when it names one of
/// the version it names for amux: the two come from one release.
pub fn launcher<'a>(manifest: &'a Manifest, target: &str) -> Option<&'a Release> {
    let amux = manifest.targets.get(target)?;
    manifest
        .targets
        .get(&beside_key(target, LAUNCHER))
        .filter(|launcher| launcher.version == amux.version)
}

/// What a manifest's signature covers: the channel, the rollout (100 when
/// absent) and, per target in name order, the version, the url, the
/// artifact's hash and its size.
pub fn signed_message(manifest: &Manifest) -> Vec<u8> {
    let mut message = format!(
        "amux manifest\n{}\n{}\n",
        manifest.channel,
        manifest.rollout.unwrap_or(100)
    );
    for (target, release) in &manifest.targets {
        let _ = write!(
            message,
            "{target}\n{}\n{}\n{}\n{}\n",
            release.version,
            release.url,
            release.sha256.to_ascii_lowercase(),
            release.size
        );
    }
    message.into_bytes()
}

/// Signs a manifest with the private key's 32-byte seed; the publishing
/// side of [`verify_manifest`]. The manifest's own `signature` field is not
/// part of what is signed.
pub fn sign(seed: &[u8; 32], manifest: &Manifest) -> Signature {
    use base64::Engine as _;
    let base64 = base64::engine::general_purpose::STANDARD;
    let pair = key_pair(seed);
    let mut value = vec![0; ML_DSA_87_SIGNING.signature_len()];
    pair.sign(&signed_message(manifest), &mut value)
        .expect("the buffer is a signature long");
    Signature {
        key: base64.encode(pair.public_key()),
        value: base64.encode(value),
    }
}

fn key_pair(seed: &[u8; 32]) -> PqdsaKeyPair {
    PqdsaKeyPair::from_seed(&ML_DSA_87_SIGNING, seed).expect("an ML-DSA seed is any 32 bytes")
}

/// A fresh seed from the system's randomness, for a new release key.
pub fn new_seed() -> [u8; 32] {
    use aws_lc_rs::rand::SecureRandom as _;
    let mut seed = [0u8; 32];
    aws_lc_rs::rand::SystemRandom::new()
        .fill(&mut seed)
        .expect("the system's randomness is available");
    seed
}

/// The SHA-256 of the public half of the key whose seed this is; what a
/// build compiles in among `AMUX_RELEASE_KEY_FINGERPRINTS` to trust releases
/// signed with the seed. An ML-DSA-87 public key is 2,592 bytes, so a build
/// names it by its hash and the manifest carries it.
pub fn fingerprint(seed: &[u8; 32]) -> [u8; 32] {
    Sha256::digest(key_pair(seed).public_key()).into()
}

/// Reads 64 hex digits as a fingerprint or seed.
pub fn parse_key(text: &str) -> Option<[u8; 32]> {
    parse_hex::<32>(text)
}

/// Reads a comma-separated list of fingerprints, each 64 hex digits; none when any
/// is not one, or there are none.
pub fn parse_keys(text: &str) -> Option<Vec<[u8; 32]>> {
    let keys = text.split(',').map(parse_key).collect::<Option<Vec<_>>>()?;
    (!keys.is_empty()).then_some(keys)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

pub fn sha256_hex(digest: &[u8]) -> String {
    hex(digest)
}

pub fn sha256_of(bytes: &[u8]) -> String {
    sha256_hex(&Sha256::digest(bytes))
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum VerifyError {
    #[error("the manifest is for the {actual} channel, not {expected}")]
    Channel { expected: String, actual: String },
    #[error("the manifest's signature does not verify against any key this build trusts")]
    Signature,
    #[error("the artifact's hash {actual} is not the manifest's {expected}")]
    Hash { expected: String, actual: String },
    #[error("the artifact is {actual} bytes, not the manifest's {expected}")]
    Size { expected: u64, actual: u64 },
}

/// Checks that a manifest is for `channel` and that its signature verifies
/// against a key whose fingerprint is one of `trusted`; done before anything in it is believed. A build
/// trusts more than one key so that a backup kept offline can sign the
/// release that retires a key that leaked.
pub fn verify_manifest(
    manifest: &Manifest,
    channel: &str,
    trusted: &[[u8; 32]],
) -> Result<(), VerifyError> {
    use base64::Engine as _;
    let base64 = base64::engine::general_purpose::STANDARD;
    if manifest.channel != channel {
        return Err(VerifyError::Channel {
            expected: channel.to_owned(),
            actual: manifest.channel.clone(),
        });
    }
    let decode = |text: &str| {
        base64
            .decode(text.trim())
            .map_err(|_| VerifyError::Signature)
    };
    let key = decode(&manifest.signature.key)?;
    if !trusted.contains(&Sha256::digest(&key).into()) {
        return Err(VerifyError::Signature);
    }
    UnparsedPublicKey::new(&ML_DSA_87, key)
        .verify(
            &signed_message(manifest),
            &decode(&manifest.signature.value)?,
        )
        .map_err(|_| VerifyError::Signature)
}

/// Checks a downloaded artifact's hash and size against its entry in a
/// verified manifest.
pub fn verify_artifact(
    release: &Release,
    actual_sha256_hex: &str,
    actual_size: u64,
) -> Result<(), VerifyError> {
    if release.size != actual_size {
        return Err(VerifyError::Size {
            expected: release.size,
            actual: actual_size,
        });
    }
    if !release.sha256.eq_ignore_ascii_case(actual_sha256_hex) {
        return Err(VerifyError::Hash {
            expected: release.sha256.clone(),
            actual: actual_sha256_hex.to_owned(),
        });
    }
    Ok(())
}

/// Whether a host takes a release published to `percent` of hosts.
pub fn inside_rollout(host: Option<&Uuid>, percent: Option<u8>) -> bool {
    let Some(percent) = percent.filter(|percent| *percent < 100) else {
        return true;
    };
    // A host with no id yet has no fixed place, so it waits for a full
    // rollout rather than take a place at random.
    let Some(host) = host else {
        return false;
    };
    rollout_slot(host) < u64::from(percent)
}

/// hash(host id) mod 100: the host's fixed place in every rollout.
pub fn rollout_slot(host: &Uuid) -> u64 {
    let digest = Sha256::digest(host.hyphenated().to_string().as_bytes());
    let mut head = [0u8; 8];
    head.copy_from_slice(&digest[..8]);
    u64::from_be_bytes(head) % 100
}

/// What a manifest means for this host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Install {
        release: Release,
        version: Version,
    },
    /// Nothing to do, and why.
    Skip(Skip),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skip {
    NoBuildForTarget,
    UnreadableVersion(String),
    NotNewer(Version),
    Rejected(Version),
    OutsideRollout,
}

/// Picks the build to install: only one newer than the running version, not
/// the build that was rolled back, and only inside the rollout.
pub fn choose(
    manifest: &Manifest,
    target: &str,
    running: &Version,
    rejected: Option<&Version>,
    host: Option<&Uuid>,
) -> Choice {
    let Some(release) = manifest.targets.get(target) else {
        return Choice::Skip(Skip::NoBuildForTarget);
    };
    let Ok(version) = Version::parse(&release.version) else {
        return Choice::Skip(Skip::UnreadableVersion(release.version.clone()));
    };
    if version <= *running {
        return Choice::Skip(Skip::NotNewer(version));
    }
    if rejected == Some(&version) {
        return Choice::Skip(Skip::Rejected(version));
    }
    if !inside_rollout(host, manifest.rollout) {
        return Choice::Skip(Skip::OutsideRollout);
    }
    Choice::Install {
        release: release.clone(),
        version,
    }
}

const fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn parse_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let bytes = text.trim().as_bytes();
    if bytes.len() != N * 2 {
        return None;
    }
    let mut out = [0u8; N];
    for (i, pair) in bytes.chunks(2).enumerate() {
        out[i] = hex_digit(pair[0])? << 4 | hex_digit(pair[1])?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_loopback_feed_is_a_test_feed() {
        for url in [
            "http://127.0.0.1:4000/releases/stable.json",
            "http://localhost/stable.json",
            "http://[::1]:9/stable.json",
        ] {
            assert!(is_loopback(url), "{url}");
        }
        for url in [
            "https://amux.sh/releases/stable.json",
            "http://10.0.0.1/stable.json",
            "http://localhost.amux.sh/stable.json",
            "http://127.0.0.1@amux.sh/stable.json",
            "http://amux.sh\\@127.0.0.1/stable.json",
            "not a url",
        ] {
            assert!(!is_loopback(url), "{url}");
        }
    }

    /// The launcher rides in the manifest as a key of its own beside the
    /// target's, under the one signature: a build reads amux's entry as it
    /// always has, and the launcher's only when it comes from the same
    /// release.
    #[test]
    fn the_launcher_is_named_beside_its_target_under_the_signature() {
        let seed = [3u8; 32];
        let entry = |version: &str, name: &str| Release {
            version: version.to_owned(),
            url: format!("http://127.0.0.1/{name}"),
            sha256: sha256_of(name.as_bytes()),
            size: 1,
        };
        let target = "x86_64-pc-windows-msvc";
        let mut manifest = Manifest {
            channel: "stable".into(),
            rollout: None,
            targets: [
                (target.to_owned(), entry("2.0.0", "amux")),
                (beside_key(target, LAUNCHER), entry("2.0.0", "launcher")),
            ]
            .into(),
            signature: Default::default(),
        };
        manifest.signature = sign(&seed, &manifest);
        assert_eq!(
            beside_key(target, LAUNCHER),
            format!("{target}/amux-launch")
        );
        assert_eq!(
            verify_manifest(&manifest, "stable", &[fingerprint(&seed)]),
            Ok(())
        );
        assert_eq!(
            launcher(&manifest, target),
            Some(&entry("2.0.0", "launcher"))
        );
        assert!(matches!(
            choose(&manifest, target, &Version::new(1, 0, 0), None, None),
            Choice::Install { release, .. } if release == entry("2.0.0", "amux")
        ));
        // The signature covers the launcher's entry too.
        let mut tampered = manifest.clone();
        tampered
            .targets
            .insert(beside_key(target, LAUNCHER), entry("2.0.0", "other"));
        assert_eq!(
            verify_manifest(&tampered, "stable", &[fingerprint(&seed)]),
            Err(VerifyError::Signature)
        );
        // A signature is only as good as the key it carries: another key's
        // own signature, and a trusted key beside another's, are refused.
        let mut other = manifest.clone();
        other.signature = sign(&[4u8; 32], &other);
        assert_eq!(
            verify_manifest(&other, "stable", &[fingerprint(&seed)]),
            Err(VerifyError::Signature)
        );
        other.signature.key = manifest.signature.key.clone();
        assert_eq!(
            verify_manifest(&other, "stable", &[fingerprint(&seed)]),
            Err(VerifyError::Signature)
        );
        // A launcher of another release is not this one's.
        manifest
            .targets
            .insert(beside_key(target, LAUNCHER), entry("1.9.0", "launcher"));
        assert_eq!(launcher(&manifest, target), None);
        assert_eq!(launcher(&manifest, "another-triple"), None);
    }

    /// A development build follows no feed but a test's own: the test key
    /// that build trusts is public.
    #[test]
    fn a_development_build_trusts_nothing_from_amux_sh() {
        if option_env!("AMUX_RELEASE_KEY_FINGERPRINTS").is_some() {
            return;
        }
        assert_eq!(
            feed_keys("https://amux.sh/releases/stable.json", "stable"),
            None
        );
        if cfg!(debug_assertions) {
            for channel in ["stable", NIGHTLY] {
                assert_eq!(
                    feed_keys("http://127.0.0.1:9/stable.json", channel),
                    Some(vec![TEST_RELEASE_KEY])
                );
            }
        }
    }

    /// The nightly key signs nightly's manifests and never stable's; the
    /// release keys sign both.
    #[test]
    fn the_nightly_key_is_trusted_on_nightly_alone() {
        let (release, backup, nightly) = ([1u8; 32], [2u8; 32], [3u8; 32]);
        let entry = Release {
            version: "2.0.0".into(),
            url: "http://127.0.0.1/amux".into(),
            sha256: sha256_of(b"amux"),
            size: 4,
        };
        let signed = |seed: &[u8; 32], channel: &str| {
            let mut manifest = Manifest {
                channel: channel.into(),
                rollout: None,
                targets: [("x86_64-unknown-linux-gnu".to_owned(), entry.clone())].into(),
                signature: Default::default(),
            };
            manifest.signature = sign(seed, &manifest);
            manifest
        };
        let releases = [fingerprint(&release), fingerprint(&backup)];
        let nightlies = [fingerprint(&nightly)];
        let trusted = |channel: &str| channel_keys(channel, &releases, &nightlies);
        assert_eq!(
            verify_manifest(&signed(&nightly, NIGHTLY), NIGHTLY, &trusted(NIGHTLY)),
            Ok(())
        );
        assert_eq!(
            verify_manifest(&signed(&nightly, "stable"), "stable", &trusted("stable")),
            Err(VerifyError::Signature)
        );
        for seed in [release, backup] {
            for channel in ["stable", NIGHTLY] {
                assert_eq!(
                    verify_manifest(&signed(&seed, channel), channel, &trusted(channel)),
                    Ok(())
                );
            }
        }
    }
}
