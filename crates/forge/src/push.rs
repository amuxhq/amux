//! One-way push from a trusted `forge server` data directory (`nova`) into
//! S3-compatible object storage (Hetzner Object Storage).
//!
//! Strictly read-only on `data_dir` (so `runner` can invoke `push-s3` against
//! systemd `ReadOnlyPaths=/var/lib/forge/store` without scanning the full CAS
//! or mutating `cas-tmp`), and strictly complete: every CAS blob referenced by
//! an AC entry (including `Tree` protos, subdirectory digests, and all files
//! inside output directories) is verified/uploaded to S3 BEFORE the AC entry
//! itself is written.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::{fs, io};

use anyhow::{Context as _, Result, bail};
use bytes::Bytes;
use prost::Message as _;

use crate::ac::{collect_all_result_digests_with, read_ac_entry_readonly, scan_ac_dir_since};
use crate::digest::{DigestKey, hash_bytes};
use crate::proto::re;
use crate::s3::S3Store;

/// Selection of AC entries to push from `nova` to S3.
#[derive(Clone, Debug)]
pub enum PushFilter {
    /// Push all AC entries touched/written at or after this Unix timestamp (seconds).
    SinceEpoch(u64),
    /// Push specific AC action hashes (64-char hex).
    Digests(Vec<String>),
    /// Push every complete AC entry in the store.
    All,
}

/// Summary statistics of a `push-s3` run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PushStats {
    pub ac_considered: usize,
    pub ac_uploaded: usize,
    pub ac_already_in_s3: usize,
    pub ac_skipped_incomplete: usize,
    pub cas_total_referenced: usize,
    pub cas_uploaded: usize,
    pub cas_already_in_s3: usize,
    pub compressed_bytes_uploaded: u64,
}

fn cas_blob_path(data_dir: &Path, hash: &str) -> PathBuf {
    data_dir.join("cas").join(&hash[..2]).join(hash)
}

fn cas_blob_present_readonly(data_dir: &Path, digest: &DigestKey) -> io::Result<bool> {
    if digest.is_empty() {
        return Ok(true);
    }
    let path = cas_blob_path(data_dir, &digest.hash);
    match fs::metadata(&path) {
        Ok(meta) => Ok(meta.is_file() && meta.len() == digest.size),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

fn read_cas_blob_readonly(data_dir: &Path, digest: &DigestKey) -> io::Result<Option<Bytes>> {
    if digest.is_empty() {
        return Ok(Some(Bytes::new()));
    }
    let path = cas_blob_path(data_dir, &digest.hash);
    match fs::read(&path) {
        Ok(bytes) => {
            if bytes.len() as u64 != digest.size {
                return Ok(None);
            }
            Ok(Some(Bytes::from(bytes)))
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Pushes selected AC entries and their full CAS closures one-way from
/// `data_dir` to `s3`. Strictly read-only on `data_dir` and never reads from
/// `s3` back into `data_dir`.
pub async fn push_to_s3(
    data_dir: PathBuf,
    filter: PushFilter,
    s3: Arc<S3Store>,
) -> Result<PushStats> {
    let data_dir = Arc::new(data_dir);
    let scan_dir = Arc::clone(&data_dir);
    let entries: Vec<(String, re::ActionResult)> =
        tokio::task::spawn_blocking(move || match filter {
            PushFilter::SinceEpoch(ts) => {
                scan_ac_dir_since(&scan_dir, Some(ts)).context("scan local AC")
            }
            PushFilter::All => scan_ac_dir_since(&scan_dir, None).context("scan local AC"),
            PushFilter::Digests(hashes) => {
                let mut out = Vec::new();
                for h in hashes {
                    let hash = h.split('/').next().unwrap_or(&h).to_owned();
                    if let Some(res) = read_ac_entry_readonly(&scan_dir, &hash)
                        .with_context(|| format!("read AC entry {hash}"))?
                    {
                        out.push((hash, res));
                    }
                }
                Ok(out)
            }
        })
        .await
        .context("joining AC scan task")??;

    let mut stats = PushStats {
        ac_considered: entries.len(),
        ..Default::default()
    };

    // Resolve each AC entry's complete CAS closure strictly read-only.
    let resolve_dir = Arc::clone(&data_dir);
    let (ready_ac, unique_cas, skipped_incomplete) = tokio::task::spawn_blocking(move || {
        let mut ready_ac: Vec<(String, re::ActionResult)> = Vec::new();
        let mut unique_cas: HashMap<String, DigestKey> = HashMap::new();
        let mut skipped = 0usize;
        for (hash, result) in entries {
            let Some(digests) = collect_all_result_digests_with(&result, |d| {
                read_cas_blob_readonly(&resolve_dir, d)
            }) else {
                skipped += 1;
                continue;
            };
            let mut complete = true;
            for d in &digests {
                if !cas_blob_present_readonly(&resolve_dir, d)
                    .with_context(|| format!("stat local CAS blob {}", d.hash))?
                {
                    complete = false;
                    break;
                }
            }
            if !complete {
                skipped += 1;
                continue;
            }
            for d in &digests {
                unique_cas
                    .entry(d.hash.clone())
                    .or_insert_with(|| d.clone());
            }
            ready_ac.push((hash, result));
        }
        Ok::<_, anyhow::Error>((ready_ac, unique_cas, skipped))
    })
    .await
    .context("joining closure resolution task")??;

    stats.ac_skipped_incomplete = skipped_incomplete;
    stats.cas_total_referenced = unique_cas.len();

    // Phase 1: Upload all missing CAS blobs concurrently.
    let cas_uploaded = Arc::new(AtomicUsize::new(0));
    let cas_existing = Arc::new(AtomicUsize::new(0));
    let bytes_uploaded = Arc::new(AtomicU64::new(0));
    let failed_cas = Arc::new(std::sync::Mutex::new(HashSet::<String>::new()));

    let cas_futs = unique_cas.into_values().map(|digest| {
        let s3 = Arc::clone(&s3);
        let data_dir = Arc::clone(&data_dir);
        let cas_uploaded = Arc::clone(&cas_uploaded);
        let cas_existing = Arc::clone(&cas_existing);
        let bytes_uploaded = Arc::clone(&bytes_uploaded);
        let failed_cas = Arc::clone(&failed_cas);
        async move {
            let key = s3.cas_key(&digest.hash);
            match s3.exists(&key).await {
                Ok(true) => {
                    cas_existing.fetch_add(1, Ordering::Relaxed);
                }
                Ok(false) => {
                    let read_res = {
                        let d = digest.clone();
                        tokio::task::spawn_blocking(move || -> Result<Bytes> {
                            let bytes = read_cas_blob_readonly(&data_dir, &d)
                                .with_context(|| format!("read local CAS blob {}", d.hash))?
                                .ok_or_else(|| {
                                    anyhow::anyhow!("blob {} missing from local CAS", d.hash)
                                })?;
                            let actual = hash_bytes(&bytes);
                            if actual != d {
                                bail!("local CAS blob digest mismatch: expected {d}, got {actual}");
                            }
                            Ok(bytes)
                        })
                        .await
                        .context("joining CAS read task")
                    };
                    match read_res {
                        Ok(Ok(bytes)) => match s3.put_bytes(&key, bytes).await {
                            Ok(n) => {
                                cas_uploaded.fetch_add(1, Ordering::Relaxed);
                                bytes_uploaded.fetch_add(n as u64, Ordering::Relaxed);
                            }
                            Err(err) => {
                                tracing::error!(
                                    "push-s3: failed uploading CAS blob {}: {err}",
                                    digest.hash
                                );
                                failed_cas.lock().expect("failed_cas").insert(digest.hash);
                            }
                        },
                        Ok(Err(err)) | Err(err) => {
                            tracing::error!(
                                "push-s3: failed reading CAS blob {}: {err}",
                                digest.hash
                            );
                            failed_cas.lock().expect("failed_cas").insert(digest.hash);
                        }
                    }
                }
                Err(err) => {
                    tracing::error!("push-s3: failed checking CAS blob {}: {err}", digest.hash);
                    failed_cas.lock().expect("failed_cas").insert(digest.hash);
                }
            }
        }
    });
    futures_util::future::join_all(cas_futs).await;

    let failed = failed_cas.lock().expect("failed_cas").clone();
    if !failed.is_empty() {
        bail!(
            "push-s3: {} CAS blob upload(s) failed; aborting AC writes for affected entries",
            failed.len()
        );
    }

    // Phase 2: Upload AC entries only after every referenced CAS blob is in S3.
    let ac_uploaded = Arc::new(AtomicUsize::new(0));
    let ac_existing = Arc::new(AtomicUsize::new(0));
    let ac_futs = ready_ac.into_iter().map(|(hash, result)| {
        let s3 = Arc::clone(&s3);
        let ac_uploaded = Arc::clone(&ac_uploaded);
        let ac_existing = Arc::clone(&ac_existing);
        let bytes_uploaded = Arc::clone(&bytes_uploaded);
        async move {
            let key = s3.ac_key(&hash);
            if s3.exists(&key).await? {
                ac_existing.fetch_add(1, Ordering::Relaxed);
                return Ok::<(), anyhow::Error>(());
            }
            let encoded = Bytes::from(result.encode_to_vec());
            let n = s3.put_bytes(&key, encoded).await?;
            ac_uploaded.fetch_add(1, Ordering::Relaxed);
            bytes_uploaded.fetch_add(n as u64, Ordering::Relaxed);
            Ok(())
        }
    });
    futures_util::future::try_join_all(ac_futs).await?;

    stats.cas_uploaded = cas_uploaded.load(Ordering::Relaxed);
    stats.cas_already_in_s3 = cas_existing.load(Ordering::Relaxed);
    stats.ac_uploaded = ac_uploaded.load(Ordering::Relaxed);
    stats.ac_already_in_s3 = ac_existing.load(Ordering::Relaxed);
    stats.compressed_bytes_uploaded = bytes_uploaded.load(Ordering::Relaxed);
    Ok(stats)
}
