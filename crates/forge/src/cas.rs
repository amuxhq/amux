//! Local content-addressed blob store with coherent, pin-protected LRU eviction.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use sha2::{Digest as _, Sha256};

use crate::digest::{DigestKey, EMPTY_SHA256, hash_bytes, hex_lower, is_valid_sha256_hex};

/// RAII pin preventing eviction of a blob while an action stages or streams it.
pub struct BlobPin {
    cas: Arc<LocalCas>,
    hash: String,
}

impl Drop for BlobPin {
    fn drop(&mut self) {
        let mut idx = self.cas.index.lock().expect("cas index lock");
        if let Some(count) = idx.pinned.get_mut(&self.hash) {
            if *count <= 1 {
                idx.pinned.remove(&self.hash);
            } else {
                *count -= 1;
            }
        }
    }
}

#[derive(Clone, Debug)]
struct CasEntry {
    size: u64,
    exec_size: u64,
    tick: u64,
    last_mtime_touch: SystemTime,
}

#[derive(Default)]
struct CasIndex {
    entries: HashMap<String, CasEntry>,
    pinned: HashMap<String, usize>,
    total_bytes: u64,
    next_tick: u64,
}

impl CasIndex {
    fn forget(&mut self, hash: &str) {
        if let Some(entry) = self.entries.remove(hash) {
            self.total_bytes = self
                .total_bytes
                .saturating_sub(entry.size.saturating_add(entry.exec_size));
        }
    }
}

/// Content-addressed disk store under `<root>/cas/<ab>/<sha256>`.
pub struct LocalCas {
    root: PathBuf,
    tmp_dir: PathBuf,
    max_bytes: u64,
    /// What each file under `root` is. A blob's file appears and disappears
    /// only while this is locked, so no eviction deletes a blob that a client
    /// has just been told is here.
    index: Mutex<CasIndex>,
    /// Held by the one thread evicting.
    evicting: Mutex<()>,
}

/// How far a blob's file time, by which a restart orders blobs, may lag
/// behind its last use.
const MTIME_LAG: Duration = Duration::from_secs(600);

impl LocalCas {
    /// Opens or creates the CAS directory and scans existing blobs ordered by mtime.
    pub fn open(root: PathBuf, max_bytes: u64) -> io::Result<Arc<Self>> {
        let cas_dir = root.join("cas");
        let tmp_dir = root.join("cas-tmp");
        fs::create_dir_all(&cas_dir)?;
        fs::create_dir_all(&tmp_dir)?;

        // Clean any leftover temp files from a prior crash.
        if let Ok(entries) = fs::read_dir(&tmp_dir) {
            for entry in entries.flatten() {
                let _ = fs::remove_file(entry.path());
            }
        }

        let mut loaded: Vec<(SystemTime, String, u64)> = Vec::new();
        let mut exec_sizes: HashMap<String, u64> = HashMap::new();
        if let Ok(shards) = fs::read_dir(&cas_dir) {
            for shard in shards.flatten() {
                if !shard.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    continue;
                }
                if let Ok(files) = fs::read_dir(shard.path()) {
                    for file in files.flatten() {
                        let name = file.file_name();
                        let Some(name_str) = name.to_str() else {
                            continue;
                        };
                        if name_str.contains(".x.tmp.") {
                            let _ = fs::remove_file(file.path());
                            continue;
                        }
                        if let Some(base) = name_str.strip_suffix(".x")
                            && is_valid_sha256_hex(base)
                        {
                            if let Ok(meta) = file.metadata()
                                && meta.is_file()
                            {
                                exec_sizes.insert(base.to_owned(), meta.len());
                            }
                            continue;
                        }
                        if !is_valid_sha256_hex(name_str) {
                            continue;
                        }
                        if let Ok(meta) = file.metadata()
                            && meta.is_file()
                        {
                            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                            loaded.push((mtime, name_str.to_owned(), meta.len()));
                        }
                    }
                }
            }
        }
        loaded.sort_by_key(|(mtime, _, _)| *mtime);

        let mut index = CasIndex::default();
        for (mtime, hash, size) in loaded {
            let exec_size = exec_sizes.remove(&hash).unwrap_or(0);
            index.next_tick += 1;
            let tick = index.next_tick;
            index.total_bytes = index
                .total_bytes
                .saturating_add(size)
                .saturating_add(exec_size);
            index.entries.insert(
                hash,
                CasEntry {
                    size,
                    exec_size,
                    tick,
                    last_mtime_touch: mtime,
                },
            );
        }
        // Remove any orphan `.x` executable cache files whose primary blob is gone.
        for orphan_hash in exec_sizes.into_keys() {
            let _ = fs::remove_file(
                cas_dir
                    .join(&orphan_hash[..2])
                    .join(format!("{orphan_hash}.x")),
            );
        }

        let cas = Arc::new(Self {
            root: cas_dir,
            tmp_dir,
            max_bytes,
            index: Mutex::new(index),
            evicting: Mutex::new(()),
        });

        // Materialize the 0-byte empty blob so staging/open paths never special-case it.
        // `contains` says it is always here, so `put_bytes` would write nothing.
        let empty = cas.tmp_dir.join(EMPTY_SHA256);
        fs::File::create(&empty)?;
        cas.commit_temp(&empty, &DigestKey::empty())?;
        cas.evict_if_needed();
        Ok(cas)
    }

    /// Disk path for a blob's immutable contents.
    pub fn blob_path(&self, hash: &str) -> PathBuf {
        self.root.join(&hash[..2]).join(hash)
    }

    /// Sibling executable hardlink cache path used on Linux when staging
    /// executable blobs without mutating the read-only CAS file.
    pub fn exec_cache_path(&self, hash: &str) -> PathBuf {
        self.root.join(&hash[..2]).join(format!("{hash}.x"))
    }

    /// Temp directory for streaming uploads on the same filesystem.
    pub fn tmp_dir(&self) -> &Path {
        &self.tmp_dir
    }

    /// Current total bytes tracked in CAS.
    pub fn total_bytes(&self) -> u64 {
        self.index.lock().expect("cas index lock").total_bytes
    }

    /// Number of blobs tracked in CAS.
    pub fn len(&self) -> usize {
        self.index.lock().expect("cas index lock").entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns true if the blob is present in the local CAS (and verifies it on disk).
    /// Asking counts as use: a client told a blob is here relies on it staying.
    pub fn contains(&self, digest: &DigestKey) -> bool {
        if digest.is_empty() {
            return true;
        }
        if !self.touch(digest) {
            return false;
        }
        let path = self.blob_path(&digest.hash);
        if path.is_file() {
            true
        } else {
            // File vanished out-of-band; drop stale index entry.
            self.forget(&digest.hash);
            false
        }
    }

    /// Pins a blob in memory so eviction skips it until the returned guard drops.
    pub fn pin(self: &Arc<Self>, hash: &str) -> BlobPin {
        let mut idx = self.index.lock().expect("cas index lock");
        *idx.pinned.entry(hash.to_owned()).or_insert(0) += 1;
        BlobPin {
            cas: Arc::clone(self),
            hash: hash.to_owned(),
        }
    }

    /// Marks a blob as just used, on disk too if its file's time lags by
    /// [`MTIME_LAG`]. False if there is no such blob.
    pub fn touch(&self, digest: &DigestKey) -> bool {
        let now = SystemTime::now();
        let stale = {
            let mut idx = self.index.lock().expect("cas index lock");
            idx.next_tick += 1;
            let tick = idx.next_tick;
            let Some(entry) = idx
                .entries
                .get_mut(&digest.hash)
                .filter(|entry| entry.size == digest.size)
            else {
                return false;
            };
            entry.tick = tick;
            let stale = now
                .duration_since(entry.last_mtime_touch)
                .is_ok_and(|lag| lag >= MTIME_LAG);
            if stale {
                entry.last_mtime_touch = now;
            }
            stale
        };
        if stale {
            let _ = os::fs::set_modified(&self.blob_path(&digest.hash), now);
        }
        true
    }

    /// Reads an entire blob into memory.
    pub fn get_bytes(&self, digest: &DigestKey) -> io::Result<Option<Bytes>> {
        if digest.is_empty() {
            return Ok(Some(Bytes::new()));
        }
        if !self.contains(digest) {
            return Ok(None);
        }
        let path = self.blob_path(&digest.hash);
        match fs::read(&path) {
            Ok(bytes) => {
                if bytes.len() as u64 != digest.size {
                    self.forget(&digest.hash);
                    return Ok(None);
                }
                self.touch(digest);
                Ok(Some(Bytes::from(bytes)))
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                self.forget(&digest.hash);
                Ok(None)
            }
            Err(err) => Err(err),
        }
    }

    /// Stores `bytes` under its computed SHA-256 digest and returns that digest.
    pub fn put_bytes(&self, bytes: &[u8]) -> io::Result<DigestKey> {
        let digest = hash_bytes(bytes);
        self.put_bytes_verified(&digest, bytes)?;
        Ok(digest)
    }

    /// Verifies `bytes` matches `expected` and commits atomically to CAS.
    pub fn put_bytes_verified(&self, expected: &DigestKey, bytes: &[u8]) -> io::Result<()> {
        if bytes.len() as u64 != expected.size {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "blob size mismatch for {}: expected {}, got {}",
                    expected.hash,
                    expected.size,
                    bytes.len()
                ),
            ));
        }
        let actual = hex_lower(&Sha256::digest(bytes));
        if actual != expected.hash {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "blob hash mismatch: expected {}, got {actual}",
                    expected.hash
                ),
            ));
        }
        if self.contains(expected) {
            return Ok(());
        }
        let tmp = self.tmp_dir.join(format!(
            "{}.{}",
            expected.hash,
            uuid::Uuid::new_v4().simple()
        ));
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(bytes)?;
        }
        self.commit_temp(&tmp, expected)
    }

    /// Commits a pre-verified temporary file (on the same filesystem) into CAS.
    pub fn commit_temp(&self, tmp: &Path, digest: &DigestKey) -> io::Result<()> {
        let dst = self.blob_path(&digest.hash);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        let _ = os::fs::set_readonly_mode(tmp, false);
        let now = SystemTime::now();
        {
            let mut idx = self.index.lock().expect("cas index lock");
            if dst.is_file() {
                let _ = fs::remove_file(tmp);
            } else if let Err(err) = fs::rename(tmp, &dst) {
                let _ = fs::remove_file(tmp);
                return Err(err);
            }
            idx.next_tick += 1;
            let tick = idx.next_tick;
            if let Some(existing) = idx.entries.get_mut(&digest.hash) {
                existing.tick = tick;
                existing.last_mtime_touch = now;
            } else {
                idx.total_bytes = idx.total_bytes.saturating_add(digest.size);
                idx.entries.insert(
                    digest.hash.clone(),
                    CasEntry {
                        size: digest.size,
                        exec_size: 0,
                        tick,
                        last_mtime_touch: now,
                    },
                );
            }
        }
        self.evict_if_needed();
        Ok(())
    }

    /// Ingests an existing output file from a worker directory into CAS.
    pub fn ingest_file(&self, src: &Path) -> io::Result<DigestKey> {
        let digest = crate::digest::hash_file(src)?;
        if self.contains(&digest) {
            return Ok(digest);
        }
        let tmp = self
            .tmp_dir
            .join(format!("{}.{}", digest.hash, uuid::Uuid::new_v4().simple()));
        // Prefer hardlink or fast copy into cas-tmp, then mark read-only and rename.
        if fs::copy(src, &tmp).is_err() {
            let _ = fs::remove_file(&tmp);
            return Err(io::Error::other(format!(
                "failed to copy output {} into CAS",
                src.display()
            )));
        }
        self.commit_temp(&tmp, &digest)?;
        Ok(digest)
    }

    /// Stages a CAS blob into an action's work directory using `os::fs::stage_file`.
    pub fn stage_to(
        self: &Arc<Self>,
        digest: &DigestKey,
        dst: &Path,
        executable: bool,
    ) -> io::Result<()> {
        let _pin = self.pin(&digest.hash);
        let src = self.blob_path(&digest.hash);
        if !src.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("blob {digest} missing from local CAS"),
            ));
        }
        let exec_cache = self.exec_cache_path(&digest.hash);
        os::fs::stage_file(&src, Some(&exec_cache), dst, executable)?;
        let created_exec_size = if executable {
            fs::metadata(&exec_cache)
                .ok()
                .filter(|m| m.is_file())
                .map(|m| m.len())
                .unwrap_or(0)
        } else {
            0
        };
        if created_exec_size > 0 {
            let mut idx = self.index.lock().expect("cas index lock");
            if let Some(entry) = idx.entries.get_mut(&digest.hash)
                && entry.exec_size == 0
            {
                entry.exec_size = created_exec_size;
                idx.total_bytes = idx.total_bytes.saturating_add(created_exec_size);
            }
        }
        self.touch(digest);
        drop(_pin);
        if created_exec_size > 0 {
            self.evict_if_needed();
        }
        Ok(())
    }

    /// Removes a blob from the index and disk (used by tests and cleanup).
    pub fn remove(&self, hash: &str) {
        if hash == EMPTY_SHA256 {
            return;
        }
        self.delete(&mut self.index.lock().expect("cas index lock"), hash);
    }

    /// Deletes a blob's files and its entry in the locked index.
    fn delete(&self, idx: &mut CasIndex, hash: &str) {
        idx.forget(hash);
        let _ = fs::remove_file(self.blob_path(hash));
        let _ = fs::remove_file(self.exec_cache_path(hash));
    }

    fn forget(&self, hash: &str) {
        self.index.lock().expect("cas index lock").forget(hash);
    }

    /// Evicts least-recently-used unpinned blobs when `total_bytes > max_bytes`,
    /// targeting a 90% low-water mark so writes stay smooth and disk never fills.
    pub fn evict_if_needed(&self) {
        if self.max_bytes == 0 {
            return;
        }
        let Ok(_evicting) = self.evicting.try_lock() else {
            return;
        };
        let mut candidates: Vec<(u64, String)> = {
            let idx = self.index.lock().expect("cas index lock");
            if idx.total_bytes <= self.max_bytes {
                return;
            }
            idx.entries
                .iter()
                .map(|(hash, entry)| (entry.tick, hash.clone()))
                .collect()
        };
        candidates.sort_unstable();

        let target = self.max_bytes.saturating_mul(9) / 10;
        let (mut blobs, mut bytes, mut last_used) = (0u64, 0u64, SystemTime::UNIX_EPOCH);
        for (tick, hash) in candidates {
            // Locked for one blob at a time, so requests go on being served.
            let mut idx = self.index.lock().expect("cas index lock");
            if idx.total_bytes <= target {
                break;
            }
            let Some(entry) = idx.entries.get(&hash) else {
                continue;
            };
            // Used, or evicted and uploaded again, since the list was made.
            if entry.tick != tick || hash == EMPTY_SHA256 || idx.pinned.contains_key(&hash) {
                continue;
            }
            blobs += 1;
            bytes += entry.size.saturating_add(entry.exec_size);
            last_used = last_used.max(entry.last_mtime_touch);
            self.delete(&mut idx, &hash);
        }
        // Buck2 trusts for a while that a blob it asked about is still here
        // (docs/BUILD.md): when a build misses one, this says whether the
        // store is too small for that.
        tracing::info!(
            "evicted {blobs} blobs, {:.1} GiB, the last of them used about {} min ago",
            bytes as f64 / (1u64 << 30) as f64,
            last_used.elapsed().unwrap_or_default().as_secs() / 60,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_eviction_respects_budget_and_pins() {
        let dir = tempfile::tempdir().unwrap();
        let cas = LocalCas::open(dir.path().to_path_buf(), 250).unwrap();

        let d1 = cas.put_bytes(&[b'a'; 100]).unwrap();
        let d2 = cas.put_bytes(&[b'b'; 100]).unwrap();
        // Pin d1 and touch d2 is newer, so adding d3 (100 bytes -> 300 > 250)
        // must evict d2 instead of pinned d1.
        let _pin1 = cas.pin(&d1.hash);
        let d3 = cas.put_bytes(&[b'c'; 100]).unwrap();

        assert!(cas.contains(&d1), "pinned blob must not be evicted");
        assert!(cas.contains(&d3), "newest blob must stay");
        assert!(!cas.contains(&d2), "unpinned blob should be evicted");
        assert!(cas.total_bytes() <= 250);
    }

    #[test]
    fn a_new_store_stages_an_empty_file() {
        let dir = tempfile::tempdir().unwrap();
        let cas = LocalCas::open(dir.path().join("store"), 0).unwrap();
        let staged = dir.path().join("staged");
        cas.stage_to(&DigestKey::empty(), &staged, false).unwrap();
        assert_eq!(fs::metadata(staged).unwrap().len(), 0);
    }

    /// A client told its upload succeeded doesn't upload again, so a blob
    /// that comes back while its evicted copy is being deleted must stay.
    #[test]
    fn a_blob_uploaded_again_while_it_is_evicted_stays() {
        let dir = tempfile::tempdir().unwrap();
        let cas = LocalCas::open(dir.path().to_path_buf(), 16 * 1024).unwrap();
        let stop = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut n = 0u64;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let mut filler = [0; 256];
                    filler[..8].copy_from_slice(&n.to_le_bytes());
                    cas.put_bytes(&filler).unwrap();
                    n += 1;
                }
            });
            let indexed = |hash: &str| cas.index.lock().unwrap().entries.contains_key(hash);
            let mut lost = 0;
            for n in 0..40u8 {
                let digest = cas.put_bytes(&[n; 300]).unwrap();
                while indexed(&digest.hash) {
                    std::hint::spin_loop();
                }
                cas.put_bytes(&[n; 300]).unwrap();
                std::thread::sleep(Duration::from_millis(1));
                lost +=
                    usize::from(indexed(&digest.hash) && !cas.blob_path(&digest.hash).is_file());
            }
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            assert_eq!(lost, 0, "uploads deleted by an eviction under way");
        });
    }

    /// A blob clients only ask about is in use as much as one they read,
    /// after a restart too, which knows a blob's last use by its file's time.
    #[test]
    fn a_blob_asked_about_outlives_a_newer_one_across_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let open = || LocalCas::open(dir.path().to_path_buf(), 250).unwrap();
        let cas = open();
        let asked = cas.put_bytes(&[b'a'; 100]).unwrap();
        let idle = cas.put_bytes(&[b'b'; 100]).unwrap();
        let hours_ago = |hours: u64| SystemTime::now() - Duration::from_secs(hours * 3600);
        os::fs::set_modified(&cas.blob_path(&asked.hash), hours_ago(3)).unwrap();
        os::fs::set_modified(&cas.blob_path(&idle.hash), hours_ago(2)).unwrap();

        assert!(open().contains(&asked));

        let cas = open();
        cas.put_bytes(&[b'c'; 100]).unwrap();
        assert!(cas.contains(&asked), "asked about a moment before");
        assert!(!cas.contains(&idle));
    }

    #[test]
    fn stage_file_clones_or_links_and_preserves_cas() {
        let dir = tempfile::tempdir().unwrap();
        let cas = LocalCas::open(dir.path().to_path_buf(), 1024 * 1024).unwrap();
        let d = cas.put_bytes(b"#!/bin/sh\necho hi\n").unwrap();

        let work = dir.path().join("work");
        fs::create_dir_all(&work).unwrap();
        let staged = work.join("run.sh");
        cas.stage_to(&d, &staged, true).unwrap();
        assert_eq!(fs::read(&staged).unwrap(), b"#!/bin/sh\necho hi\n");
    }
}
