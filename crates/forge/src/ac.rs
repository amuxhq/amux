//! Local Action Cache store with LRU eviction, mtime tracking, and
//! completeness verification.

use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

use bytes::Bytes;
use prost::Message as _;

use crate::cas::LocalCas;
use crate::digest::{DigestKey, is_valid_sha256_hex};
use crate::proto::re;

#[derive(Clone, Debug)]
struct AcEntry {
    size: u64,
    tick: u64,
}

#[derive(Default)]
struct AcIndex {
    entries: HashMap<String, AcEntry>,
    total_bytes: u64,
    next_tick: u64,
}

/// Content-addressed disk Action Cache under `<root>/ac/<ab>/<action_hash>`.
pub struct LocalAc {
    root: PathBuf,
    max_bytes: u64,
    index: Mutex<AcIndex>,
}

impl LocalAc {
    /// Opens or creates the AC directory and scans existing entries ordered by mtime.
    pub fn open(root: PathBuf, max_bytes: u64) -> io::Result<Self> {
        let ac_dir = root.join("ac");
        fs::create_dir_all(&ac_dir)?;

        let mut loaded: Vec<(SystemTime, String, u64)> = Vec::new();
        if let Ok(shards) = fs::read_dir(&ac_dir) {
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
                        if name_str.contains(".tmp.") {
                            let _ = fs::remove_file(file.path());
                            continue;
                        }
                        if !is_valid_sha256_hex(name_str) {
                            continue;
                        }
                        if let Ok(meta) = file.metadata()
                            && meta.is_file()
                        {
                            let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
                            loaded.push((mtime, name_str.to_owned(), meta.len()));
                        }
                    }
                }
            }
        }
        loaded.sort_by_key(|(mtime, _, _)| *mtime);

        let mut index = AcIndex::default();
        for (_, hash, size) in loaded {
            index.next_tick += 1;
            let tick = index.next_tick;
            index.total_bytes = index.total_bytes.saturating_add(size);
            index.entries.insert(hash, AcEntry { size, tick });
        }

        let ac = Self {
            root: ac_dir,
            max_bytes,
            index: Mutex::new(index),
        };
        ac.evict_if_needed();
        Ok(ac)
    }

    pub fn entry_path(&self, action_hash: &str) -> PathBuf {
        self.root.join(&action_hash[..2]).join(action_hash)
    }

    /// Reads an `ActionResult` from the local AC and bumps its mtime + LRU tick.
    pub fn get(&self, action_hash: &str) -> io::Result<Option<re::ActionResult>> {
        let path = self.entry_path(action_hash);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err),
        };
        let result = match re::ActionResult::decode(bytes.as_slice()) {
            Ok(r) => r,
            Err(_) => {
                self.remove(action_hash);
                return Ok(None);
            }
        };
        // Always bump mtime so `push-s3 --since <T0>` captures cache hits too.
        let _ = os::fs::set_modified(&path, SystemTime::now());
        {
            let mut idx = self.index.lock().expect("ac index lock");
            idx.next_tick += 1;
            let tick = idx.next_tick;
            if let Some(entry) = idx.entries.get_mut(action_hash) {
                entry.tick = tick;
            }
        }
        Ok(Some(result))
    }

    /// Atomically stores an `ActionResult` in the local AC.
    ///
    /// Uses `fs::File::create` + `fs::rename` (instead of a hardcoded `0600`
    /// helper) so the process umask applies — under `forge.service`'s
    /// `UMask=0027`, AC entries are `0640` and group-readable by `runner` for
    /// one-way `push-s3`.
    pub fn put(&self, action_hash: &str, result: &re::ActionResult) -> io::Result<()> {
        let bytes = result.encode_to_vec();
        let path = self.entry_path(action_hash);
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("AC entry path missing parent"))?;
        fs::create_dir_all(parent)?;
        let tmp = parent.join(format!(
            "{action_hash}.tmp.{}",
            uuid::Uuid::new_v4().simple()
        ));
        let write_result = (|| -> io::Result<()> {
            let mut file = fs::File::create(&tmp)?;
            file.write_all(&bytes)?;
            drop(file);
            fs::rename(&tmp, &path)?;
            Ok(())
        })();
        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
        let size = bytes.len() as u64;
        {
            let mut idx = self.index.lock().expect("ac index lock");
            idx.next_tick += 1;
            let tick = idx.next_tick;
            if let Some(old) = idx
                .entries
                .insert(action_hash.to_owned(), AcEntry { size, tick })
            {
                idx.total_bytes = idx.total_bytes.saturating_sub(old.size);
            }
            idx.total_bytes = idx.total_bytes.saturating_add(size);
        }
        self.evict_if_needed();
        Ok(())
    }

    /// Deletes a stale or incomplete AC entry.
    pub fn remove(&self, action_hash: &str) {
        let _ = fs::remove_file(self.entry_path(action_hash));
        let mut idx = self.index.lock().expect("ac index lock");
        if let Some(old) = idx.entries.remove(action_hash) {
            idx.total_bytes = idx.total_bytes.saturating_sub(old.size);
        }
    }

    /// Scans AC entries on disk whose mtime >= `since_epoch_secs` (or all if `None`).
    pub fn scan_since(
        &self,
        since_epoch_secs: Option<u64>,
    ) -> io::Result<Vec<(String, re::ActionResult)>> {
        scan_ac_root_since(&self.root, since_epoch_secs)
    }

    fn evict_if_needed(&self) {
        if self.max_bytes == 0 {
            return;
        }
        let to_remove: Vec<String> = {
            let mut idx = self.index.lock().expect("ac index lock");
            if idx.total_bytes <= self.max_bytes {
                return;
            }
            let target = self.max_bytes.saturating_mul(9) / 10;
            let mut candidates: Vec<(u64, String, u64)> = idx
                .entries
                .iter()
                .map(|(h, e)| (e.tick, h.clone(), e.size))
                .collect();
            candidates.sort_by_key(|(tick, _, _)| *tick);
            let mut evicted = Vec::new();
            for (_, hash, size) in candidates {
                if idx.total_bytes <= target {
                    break;
                }
                idx.entries.remove(&hash);
                idx.total_bytes = idx.total_bytes.saturating_sub(size);
                evicted.push(hash);
            }
            evicted
        };
        for hash in to_remove {
            let _ = fs::remove_file(self.entry_path(&hash));
        }
    }
}

/// Reads a single AC entry strictly read-only from `<data_dir>/ac/<ab>/<hash>`
/// without creating directories or touching mtime. Propagates permission errors.
pub fn read_ac_entry_readonly(
    data_dir: &Path,
    action_hash: &str,
) -> io::Result<Option<re::ActionResult>> {
    if !is_valid_sha256_hex(action_hash) {
        return Ok(None);
    }
    let path = data_dir
        .join("ac")
        .join(&action_hash[..2])
        .join(action_hash);
    let bytes = match fs::read(&path) {
        Ok(b) => b,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    Ok(re::ActionResult::decode(bytes.as_slice()).ok())
}

/// Scans `<data_dir>/ac` strictly read-only for entries with mtime >= `since_epoch_secs`
/// (or all entries if `None`). Propagates `PermissionDenied` instead of silently skipping.
pub fn scan_ac_dir_since(
    data_dir: &Path,
    since_epoch_secs: Option<u64>,
) -> io::Result<Vec<(String, re::ActionResult)>> {
    scan_ac_root_since(&data_dir.join("ac"), since_epoch_secs)
}

fn scan_ac_root_since(
    ac_root: &Path,
    since_epoch_secs: Option<u64>,
) -> io::Result<Vec<(String, re::ActionResult)>> {
    let cutoff = since_epoch_secs.map(|secs| UNIX_EPOCH + std::time::Duration::from_secs(secs));
    let mut found = Vec::new();
    let shards = match fs::read_dir(ac_root) {
        Ok(rd) => rd,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(found),
        Err(err) => return Err(err),
    };
    for shard_res in shards {
        let shard = match shard_res {
            Ok(s) => s,
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => return Err(err),
            Err(_) => continue,
        };
        if !shard.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let files = match fs::read_dir(shard.path()) {
            Ok(rd) => rd,
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => return Err(err),
            Err(_) => continue,
        };
        for file_res in files {
            let file = match file_res {
                Ok(f) => f,
                Err(err) if err.kind() == io::ErrorKind::PermissionDenied => return Err(err),
                Err(_) => continue,
            };
            let name = file.file_name();
            let Some(hash) = name.to_str() else {
                continue;
            };
            if !is_valid_sha256_hex(hash) {
                continue;
            }
            let meta = match file.metadata() {
                Ok(m) => m,
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) if err.kind() == io::ErrorKind::PermissionDenied => return Err(err),
                Err(_) => continue,
            };
            if !meta.is_file() {
                continue;
            }
            if let Some(min_time) = cutoff {
                let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
                if mtime < min_time {
                    continue;
                }
            }
            match fs::read(file.path()) {
                Ok(bytes) => {
                    if let Ok(res) = re::ActionResult::decode(bytes.as_slice()) {
                        found.push((hash.to_owned(), res));
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) if err.kind() == io::ErrorKind::PermissionDenied => return Err(err),
                Err(_) => continue,
            }
        }
    }
    Ok(found)
}

/// Collects every non-empty CAS digest referenced by `result` (direct outputs,
/// stdout/stderr, and `output_directories[*].tree_digest`).
pub fn direct_result_digests(result: &re::ActionResult) -> Vec<DigestKey> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |d: Option<&re::Digest>| {
        if let Some(d) = d
            && let Ok(key) = DigestKey::from_proto(d)
            && !key.is_empty()
            && seen.insert(key.clone())
        {
            out.push(key);
        }
    };
    for f in &result.output_files {
        push(f.digest.as_ref());
    }
    for dir in &result.output_directories {
        push(dir.tree_digest.as_ref());
        push(dir.root_directory_digest.as_ref());
    }
    push(result.stdout_digest.as_ref());
    push(result.stderr_digest.as_ref());
    out
}

/// Collects every CAS digest referenced by `result`, expanding any
/// `output_directories[*].tree_digest` `Tree` protobufs using `read_blob`.
/// Returns `None` if a referenced `Tree` blob is missing or corrupt.
pub fn collect_all_result_digests_with<F>(
    result: &re::ActionResult,
    mut read_blob: F,
) -> Option<Vec<DigestKey>>
where
    F: FnMut(&DigestKey) -> io::Result<Option<Bytes>>,
{
    let mut all = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |d: &re::Digest| -> bool {
        let Ok(key) = DigestKey::from_proto(d) else {
            return false;
        };
        if !key.is_empty() && seen.insert(key.clone()) {
            all.push(key);
        }
        true
    };

    for f in &result.output_files {
        if let Some(d) = f.digest.as_ref()
            && !push(d)
        {
            return None;
        }
    }
    if let Some(d) = result.stdout_digest.as_ref()
        && !push(d)
    {
        return None;
    }
    if let Some(d) = result.stderr_digest.as_ref()
        && !push(d)
    {
        return None;
    }
    for dir in &result.output_directories {
        if let Some(d) = dir.root_directory_digest.as_ref()
            && !push(d)
        {
            return None;
        }
        if let Some(td) = dir.tree_digest.as_ref() {
            if !push(td) {
                return None;
            }
            let Ok(tree_key) = DigestKey::from_proto(td) else {
                return None;
            };
            let bytes = read_blob(&tree_key).ok()??;
            let tree = re::Tree::decode(bytes.as_ref()).ok()?;
            for directory in tree.root.iter().chain(tree.children.iter()) {
                for file in &directory.files {
                    if let Some(fd) = file.digest.as_ref()
                        && !push(fd)
                    {
                        return None;
                    }
                }
                for subdir in &directory.directories {
                    if let Some(sd) = subdir.digest.as_ref()
                        && !push(sd)
                    {
                        return None;
                    }
                }
            }
        }
    }
    Some(all)
}

/// Collects every CAS digest referenced by `result`, expanding any
/// `output_directories[*].tree_digest` `Tree` protobufs from `cas`.
/// Returns `None` if a referenced `Tree` blob is missing or corrupt.
pub fn collect_all_result_digests_local(
    result: &re::ActionResult,
    cas: &LocalCas,
) -> Option<Vec<DigestKey>> {
    collect_all_result_digests_with(result, |d| cas.get_bytes(d))
}

/// Checks whether every blob referenced by `result` (including files inside
/// output directory trees) exists in `cas`.
pub fn is_complete_local(result: &re::ActionResult, cas: &LocalCas) -> bool {
    let Some(digests) = collect_all_result_digests_local(result, cas) else {
        return false;
    };
    digests.iter().all(|d| cas.contains(d))
}
