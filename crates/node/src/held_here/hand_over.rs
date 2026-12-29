//! Handing root's part the amux this daemon is, once that is newer, so that
//! sandboxes go on as it without anybody being asked for root again. Root
//! believes nothing said here: what it takes is a release amux signed.

use std::path::Path;
use std::time::Duration;

use futures_util::StreamExt as _;
use futures_util::stream::{iter, try_unfold};
use tokio::io::AsyncReadExt as _;
use wire::UpdateMachineServiceRequest;
use wire::update_machine_service_request::Part;

use super::{Paths, service};
use crate::release::{Manifest, TARGET};

/// How long after one try the next is, for a computer that couldn't.
pub(super) const TRY_AGAIN: Duration = Duration::from_secs(60 * 60);
/// How much of the program goes in one message.
const PART: usize = 1 << 20;

type Error = Box<dyn std::error::Error + Send + Sync>;

/// Hands `amux` to root's part, which says it is `there`, where it is newer.
/// Answers whether it did.
pub(super) async fn hand_over(paths: &Paths, amux: &Path, there: &str) -> Result<bool, Error> {
    let ours = semver::Version::parse(crate::release::version())?;
    if semver::Version::parse(there).is_ok_and(|there| there >= ours) {
        return Ok(false);
    }
    // Kept as the supervisor installed it. A build that came another way, or
    // that is back after a newer one failed, has none that names it.
    let manifest = tokio::fs::read(crate::release::manifest(amux)).await?;
    let named: Manifest = serde_json::from_slice(&manifest)?;
    let release = named
        .targets
        .get(TARGET)
        .ok_or("its manifest names no build here")?;
    if release.version != ours.to_string() {
        return Err(format!("its manifest is {}’s", release.version).into());
    }
    let program = tokio::fs::File::open(amux).await?;
    let first = iter([Ok(Part::Manifest(manifest))]);
    let rest = try_unfold(program, |mut program| async move {
        let mut bytes = Vec::with_capacity(PART);
        (&mut program)
            .take(PART as u64)
            .read_to_end(&mut bytes)
            .await?;
        std::io::Result::Ok((!bytes.is_empty()).then_some((Part::Program(bytes), program)))
    });
    // One that can't be read to its end is not the release, which root sees.
    let parts = first
        .chain(rest)
        .take_while(|part| std::future::ready(part.is_ok()))
        .filter_map(|part| std::future::ready(part.ok()));
    let parts = parts.map(|part| UpdateMachineServiceRequest { part: Some(part) });
    let mut root = wire::machine_admin_service_client(service(&paths.socket).await?);
    root.update_machine_service(parts).await?;
    Ok(true)
}
