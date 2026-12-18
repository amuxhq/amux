//! Local worker pool: resource-scheduled action execution, input staging,
//! process-tree containment, dynamic runtime env passthrough, and output capture.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use prost::Message as _;
use tokio::sync::{Mutex, Notify};

use crate::cas::{BlobPin, LocalCas};
use crate::digest::DigestKey;
use crate::proto::re;

const DEFAULT_TIMEOUT_SECS: u64 = 3600;
const INLINE_STDIO_LIMIT: usize = 4096;

/// Configuration for the local worker pool.
#[derive(Clone, Debug)]
pub struct WorkerConfig {
    pub worker_name: String,
    pub os_family: String,
    pub cpu: String,
    pub cores: u32,
    pub memory_kb: u64,
    pub work_dir: PathBuf,
    pub max_timeout: Duration,
    /// Optional wrapper program (e.g. `taskpolicy -b` script) prepended to every command.
    pub entrypoint: Option<PathBuf>,
    /// Static environment variables injected unless the action specifies them.
    pub base_env: BTreeMap<String, String>,
    /// Optional path to a dynamic runtime env file (`KEY=VALUE` lines or JSON object)
    /// re-read before each action execution without restarting the daemon.
    pub env_file: Option<PathBuf>,
}

struct PoolState {
    used_cores: u32,
    used_memory_kb: u64,
    next_ticket: u64,
    waiters: VecDeque<(u64, u32)>,
}

struct ResourcePermit {
    pool: Arc<ResourcePool>,
    cores: u32,
    memory_kb: u64,
}

impl Drop for ResourcePermit {
    fn drop(&mut self) {
        let mut state = self.pool.state.lock().expect("pool lock");
        state.used_cores = state.used_cores.saturating_sub(self.cores);
        state.used_memory_kb = state.used_memory_kb.saturating_sub(self.memory_kb);
        self.pool.notify.notify_waiters();
    }
}

struct ResourcePool {
    total_cores: u32,
    total_memory_kb: u64,
    state: std::sync::Mutex<PoolState>,
    notify: Notify,
}

impl ResourcePool {
    fn new(total_cores: u32, total_memory_kb: u64) -> Arc<Self> {
        Arc::new(Self {
            total_cores: total_cores.max(1),
            total_memory_kb: total_memory_kb.max(1),
            state: std::sync::Mutex::new(PoolState {
                used_cores: 0,
                used_memory_kb: 0,
                next_ticket: 0,
                waiters: VecDeque::new(),
            }),
            notify: Notify::new(),
        })
    }

    async fn acquire(self: &Arc<Self>, req_cores: u32, req_memory_kb: u64) -> ResourcePermit {
        let cores = req_cores.clamp(1, self.total_cores);
        let memory_kb = req_memory_kb.min(self.total_memory_kb);

        let ticket = {
            let mut state = self.state.lock().expect("pool lock");
            state.next_ticket += 1;
            let ticket = state.next_ticket;
            state.waiters.push_back((ticket, cores));
            ticket
        };

        struct WaiterCleanup<'a> {
            pool: &'a ResourcePool,
            ticket: u64,
            active: bool,
        }
        impl Drop for WaiterCleanup<'_> {
            fn drop(&mut self) {
                if self.active {
                    let mut state = self.pool.state.lock().expect("pool lock");
                    state.waiters.retain(|(t, _)| *t != self.ticket);
                    self.pool.notify.notify_waiters();
                }
            }
        }
        let mut cleanup = WaiterCleanup {
            pool: self,
            ticket,
            active: true,
        };

        loop {
            // Register the waiter BEFORE acquiring `self.state` so a concurrent
            // `notify_waiters()` after a permit drop can never be missed.
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let mut state = self.state.lock().expect("pool lock");
                let head_blocks =
                    state
                        .waiters
                        .front()
                        .is_some_and(|&(head_ticket, head_cores)| {
                            head_ticket != ticket && head_cores > 1
                        });
                let fits = state.used_cores + cores <= self.total_cores
                    && state.used_memory_kb + memory_kb <= self.total_memory_kb;
                if !head_blocks && fits {
                    state.waiters.retain(|(t, _)| *t != ticket);
                    state.used_cores += cores;
                    state.used_memory_kb += memory_kb;
                    cleanup.active = false;
                    self.notify.notify_waiters();
                    return ResourcePermit {
                        pool: Arc::clone(self),
                        cores,
                        memory_kb,
                    };
                }
            }
            notified.await;
        }
    }
}

/// Callback that ensures a blob exists in `LocalCas` (e.g. pulling from S3 or upstream).
pub type EnsureBlobFn = Arc<
    dyn Fn(DigestKey) -> Pin<Box<dyn Future<Output = Result<(), tonic::Status>> + Send>>
        + Send
        + Sync,
>;

/// Local REAPI v2 action executor.
pub struct LocalWorker {
    config: WorkerConfig,
    pool: Arc<ResourcePool>,
    cas: Arc<LocalCas>,
    // Track work dir cleanup guard.
    _init: Mutex<()>,
}

impl LocalWorker {
    pub fn new(config: WorkerConfig, cas: Arc<LocalCas>) -> std::io::Result<Arc<Self>> {
        fs::create_dir_all(&config.work_dir)?;
        // Clean leftover action directories from any prior crash.
        if let Ok(entries) = fs::read_dir(&config.work_dir) {
            for entry in entries.flatten() {
                let _ = os::fs::remove_work_dir(&entry.path());
            }
        }
        let pool = ResourcePool::new(config.cores, config.memory_kb);
        Ok(Arc::new(Self {
            config,
            pool,
            cas,
            _init: Mutex::new(()),
        }))
    }

    pub fn os_family(&self) -> &str {
        &self.config.os_family
    }

    pub fn cpu(&self) -> &str {
        &self.config.cpu
    }

    /// Checks whether this local worker can execute an action with `props`.
    pub fn matches_platform(&self, props: &HashMap<String, String>) -> bool {
        if let Some(os) = props.get("OSFamily")
            && os != &self.config.os_family
        {
            return false;
        }
        if let Some(cpu) = props.get("cpu")
            && !cpu.is_empty()
            && cpu != &self.config.cpu
        {
            return false;
        }
        true
    }

    /// Executes an action locally and returns `(ActionResult, optional_error_status)`.
    ///
    /// A non-zero process exit code is returned inside `ActionResult.exit_code`
    /// with `Ok((result, None))`; infrastructure errors or timeouts return
    /// `Ok((result, Some(rpc::Status)))` or `Err(tonic::Status)`.
    pub async fn execute(
        &self,
        action: &re::Action,
        command: &re::Command,
        props: &HashMap<String, String>,
        ensure_blob: EnsureBlobFn,
    ) -> Result<(re::ActionResult, Option<crate::proto::rpc::Status>), tonic::Status> {
        let queued_ts = now_timestamp();
        let req_cores: u32 = props
            .get("cpu_count")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);
        let req_mem_kb: u64 = props
            .get("memory_kb")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);

        let _permit = self.pool.acquire(req_cores, req_mem_kb).await;
        let worker_start_ts = now_timestamp();

        let action_dir = self
            .config
            .work_dir
            .join(format!("act-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&action_dir)
            .map_err(|e| tonic::Status::internal(format!("create work dir: {e}")))?;

        struct WorkDirGuard(PathBuf);
        impl Drop for WorkDirGuard {
            fn drop(&mut self) {
                let dir = self.0.clone();
                if tokio::runtime::Handle::try_current().is_ok() {
                    tokio::task::spawn_blocking(move || {
                        let _ = os::fs::remove_work_dir(&dir);
                    });
                } else {
                    let _ = os::fs::remove_work_dir(&dir);
                }
            }
        }
        let _work_guard = WorkDirGuard(action_dir.clone());

        // 1. Stage input root tree.
        let fetch_start_ts = now_timestamp();
        let mut pins = Vec::new();
        if let Some(root_digest) = action.input_root_digest.as_ref() {
            let root_key = DigestKey::from_proto(root_digest)?;
            if !root_key.is_empty() {
                stage_directory(&self.cas, &root_key, &action_dir, &ensure_blob, &mut pins).await?;
            }
        }
        let fetch_done_ts = now_timestamp();

        // 2. Prepare working directory & output parent directories.
        let exec_dir = if command.working_directory.is_empty() {
            action_dir.clone()
        } else {
            let d = action_dir.join(&command.working_directory);
            fs::create_dir_all(&d)
                .map_err(|e| tonic::Status::internal(format!("create working_directory: {e}")))?;
            d
        };

        let all_output_paths = collect_declared_outputs(command);
        for rel in &all_output_paths {
            let full = exec_dir.join(rel);
            if let Some(parent) = full.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    tonic::Status::internal(format!(
                        "create output parent {}: {e}",
                        parent.display()
                    ))
                })?;
            }
        }

        // 3. Build child process command + environment.
        let Some(program) = command.arguments.first() else {
            return Err(tonic::Status::invalid_argument(
                "Command.arguments must not be empty",
            ));
        };
        let resolved_program = resolve_program(program, &exec_dir);

        let mut cmd = if let Some(entry) = &self.config.entrypoint {
            let mut c = tokio::process::Command::new(entry);
            c.arg(&resolved_program);
            c.args(&command.arguments[1..]);
            c
        } else {
            let mut c = tokio::process::Command::new(&resolved_program);
            c.args(&command.arguments[1..]);
            c
        };

        cmd.current_dir(&exec_dir).stdin(Stdio::null()).env_clear();

        // Layer 1: static base env (PATH, Windows system vars, etc.)
        for (k, v) in &self.config.base_env {
            cmd.env(k, v);
        }
        // Layer 2: dynamic runtime env file (e.g. AMUX_SIMULATOR_UDID, AMUX_TEST_THREADS)
        if let Some(env_file) = &self.config.env_file {
            for (k, v) in read_runtime_env_file(env_file) {
                cmd.env(k, v);
            }
        }
        // Layer 3: action's own declared environment variables
        for var in &command.environment_variables {
            cmd.env(&var.name, &var.value);
        }

        // Capture stdout/stderr to files beside the action dir so huge logs never OOM.
        let stdout_path = action_dir.with_extension("stdout");
        let stderr_path = action_dir.with_extension("stderr");
        struct StdioCleanup(PathBuf, PathBuf);
        impl Drop for StdioCleanup {
            fn drop(&mut self) {
                let _ = fs::remove_file(&self.0);
                let _ = fs::remove_file(&self.1);
            }
        }
        let _stdio_guard = StdioCleanup(stdout_path.clone(), stderr_path.clone());

        let stdout_file = fs::File::create(&stdout_path)
            .map_err(|e| tonic::Status::internal(format!("create stdout capture: {e}")))?;
        let stderr_file = fs::File::create(&stderr_path)
            .map_err(|e| tonic::Status::internal(format!("create stderr capture: {e}")))?;
        cmd.stdout(Stdio::from(stdout_file))
            .stderr(Stdio::from(stderr_file));

        // 4. Spawn contained process tree & enforce timeout.
        let timeout = action_timeout(action, self.config.max_timeout);
        let exec_start_ts = now_timestamp();
        let (mut child, tree) = os::process::Tree::spawn(&mut cmd).map_err(|e| {
            tonic::Status::internal(format!(
                "failed to spawn {:?} in {}: {e}",
                resolved_program,
                exec_dir.display()
            ))
        })?;

        // Kill process tree if this future is dropped (client disconnect / cancel).
        struct TreeDropGuard {
            tree: Option<os::process::Tree>,
        }
        impl Drop for TreeDropGuard {
            fn drop(&mut self) {
                if let Some(tree) = self.tree.take() {
                    let _ = tree.kill();
                }
            }
        }
        let mut tree_guard = TreeDropGuard { tree: Some(tree) };

        let mut timed_out = false;
        let exit_code = match tokio::time::timeout(timeout, child.wait()).await {
            Ok(Ok(status)) => {
                // Ensure any lingering grandchildren in the process group/job are cleaned up.
                if let Some(tree) = tree_guard.tree.take() {
                    let _ = tree.kill();
                }
                status.code().unwrap_or_else(|| {
                    os::process::exit_signal(&status)
                        .map(|sig| 128 + sig)
                        .unwrap_or(1)
                })
            }
            Ok(Err(err)) => {
                return Err(tonic::Status::internal(format!(
                    "waiting for child process failed: {err}"
                )));
            }
            Err(_) => {
                timed_out = true;
                if let Some(tree) = tree_guard.tree.take() {
                    let _ = tree.kill();
                }
                let _ = child.wait().await;
                -1
            }
        };
        let exec_done_ts = now_timestamp();

        // Release input blob pins now that execution is done.
        drop(pins);

        // 5. Capture stdout, stderr, and declared output paths into CAS.
        let upload_start_ts = now_timestamp();
        let cas = Arc::clone(&self.cas);
        let stdout_p = stdout_path.clone();
        let stderr_p = stderr_path.clone();
        let exec_dir_c = exec_dir.clone();
        let captured = tokio::task::spawn_blocking(move || {
            capture_outputs(&cas, &exec_dir_c, &all_output_paths, &stdout_p, &stderr_p)
        })
        .await
        .map_err(|e| tonic::Status::internal(format!("capture outputs join: {e}")))?
        .map_err(|e| tonic::Status::internal(format!("capture outputs: {e}")))?;
        let upload_done_ts = now_timestamp();

        let metadata = re::ExecutedActionMetadata {
            worker: self.config.worker_name.clone(),
            queued_timestamp: Some(queued_ts),
            worker_start_timestamp: Some(worker_start_ts),
            worker_completed_timestamp: Some(upload_done_ts),
            input_fetch_start_timestamp: Some(fetch_start_ts),
            input_fetch_completed_timestamp: Some(fetch_done_ts),
            execution_start_timestamp: Some(exec_start_ts),
            execution_completed_timestamp: Some(exec_done_ts),
            output_upload_start_timestamp: Some(upload_start_ts),
            output_upload_completed_timestamp: Some(upload_done_ts),
            ..Default::default()
        };

        let result = re::ActionResult {
            output_files: captured.output_files,
            output_directories: captured.output_directories,
            output_symlinks: captured.output_symlinks,
            exit_code,
            stdout_raw: captured.stdout_raw,
            stdout_digest: captured.stdout_digest,
            stderr_raw: captured.stderr_raw,
            stderr_digest: captured.stderr_digest,
            execution_metadata: Some(metadata),
            ..Default::default()
        };

        let rpc_status = if timed_out {
            Some(crate::proto::rpc::Status {
                code: tonic::Code::DeadlineExceeded as i32,
                message: format!("action timed out after {}s", timeout.as_secs()),
                details: Vec::new(),
            })
        } else {
            None
        };

        Ok((result, rpc_status))
    }
}

/// Extracts platform properties from `Action.platform` (preferred) merged with
/// `Command.platform` (fallback).
pub fn extract_platform_properties(
    action: &re::Action,
    command: &re::Command,
) -> HashMap<String, String> {
    let mut props = HashMap::new();
    if let Some(p) = command.platform.as_ref() {
        for prop in &p.properties {
            props.insert(prop.name.clone(), prop.value.clone());
        }
    }
    if let Some(p) = action.platform.as_ref() {
        for prop in &p.properties {
            props.insert(prop.name.clone(), prop.value.clone());
        }
    }
    props
}

fn collect_declared_outputs(command: &re::Command) -> Vec<String> {
    if !command.output_paths.is_empty() {
        return command.output_paths.clone();
    }
    let mut out = Vec::with_capacity(command.output_files.len() + command.output_directories.len());
    out.extend(command.output_files.iter().cloned());
    out.extend(command.output_directories.iter().cloned());
    out
}

fn resolve_program(program: &str, exec_dir: &Path) -> PathBuf {
    let p = Path::new(program);
    if p.is_absolute() {
        return p.to_path_buf();
    }
    if program.contains('/') || program.contains('\\') {
        return exec_dir.join(p);
    }
    p.to_path_buf()
}

fn action_timeout(action: &re::Action, max_timeout: Duration) -> Duration {
    let requested = action
        .timeout
        .as_ref()
        .filter(|d| d.seconds > 0 || d.nanos > 0)
        .map(|d| Duration::new(d.seconds.max(0) as u64, d.nanos.max(0) as u32))
        .unwrap_or(Duration::from_secs(DEFAULT_TIMEOUT_SECS));
    requested.min(max_timeout)
}

fn now_timestamp() -> prost_types::Timestamp {
    let dur = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    prost_types::Timestamp {
        seconds: dur.as_secs() as i64,
        nanos: dur.subsec_nanos() as i32,
    }
}

/// Reads dynamic runtime environment overrides from `path`.
/// Supports either a JSON object (`{"KEY": "VAL"}`) or `KEY=VALUE` lines.
pub fn read_runtime_env_file(path: &Path) -> Vec<(String, String)> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.starts_with('{')
        && let Ok(map) = serde_json::from_str::<BTreeMap<String, String>>(trimmed)
    {
        return map.into_iter().collect();
    }
    trimmed
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (k, v) = line.split_once('=')?;
            Some((k.trim().to_owned(), v.to_owned()))
        })
        .collect()
}

/// Recursively stages a REAPI `Directory` tree into `dest_dir`, fetching any
/// missing blobs via `ensure_blob`.
fn stage_directory<'a>(
    cas: &'a Arc<LocalCas>,
    dir_digest: &'a DigestKey,
    dest_dir: &'a Path,
    ensure_blob: &'a EnsureBlobFn,
    pins: &'a mut Vec<BlobPin>,
) -> Pin<Box<dyn Future<Output = Result<(), tonic::Status>> + Send + 'a>> {
    Box::pin(async move {
        ensure_blob(dir_digest.clone()).await?;
        let cas_c = Arc::clone(cas);
        let dd = dir_digest.clone();
        let bytes = tokio::task::spawn_blocking(move || cas_c.get_bytes(&dd))
            .await
            .map_err(|e| tonic::Status::internal(e.to_string()))?
            .map_err(|e| tonic::Status::internal(e.to_string()))?
            .ok_or_else(|| {
                tonic::Status::failed_precondition(format!(
                    "input directory blob {dir_digest} not found in CAS"
                ))
            })?;
        let directory = re::Directory::decode(bytes.as_ref()).map_err(|e| {
            tonic::Status::invalid_argument(format!("invalid Directory proto: {e}"))
        })?;

        // Ensure all file blobs in this directory are available in LocalCas concurrently.
        let mut fetch_futs = Vec::new();
        for file in &directory.files {
            if let Some(d) = file.digest.as_ref() {
                let key = DigestKey::from_proto(d)?;
                if !key.is_empty() && !cas.contains(&key) {
                    fetch_futs.push((ensure_blob)(key));
                }
            }
        }
        if !fetch_futs.is_empty() {
            futures_util::future::try_join_all(fetch_futs).await?;
        }

        // Stage files and symlinks on blocking pool.
        let mut stage_items = Vec::with_capacity(directory.files.len());
        for file in &directory.files {
            let d = file.digest.as_ref().ok_or_else(|| {
                tonic::Status::invalid_argument(format!("FileNode {} missing digest", file.name))
            })?;
            let key = DigestKey::from_proto(d)?;
            pins.push(cas.pin(&key.hash));
            stage_items.push((key, dest_dir.join(&file.name), file.is_executable));
        }
        let symlink_items: Vec<(PathBuf, PathBuf)> = directory
            .symlinks
            .iter()
            .map(|s| (PathBuf::from(&s.target), dest_dir.join(&s.name)))
            .collect();
        let subdir_paths: Vec<PathBuf> = directory
            .directories
            .iter()
            .map(|d| dest_dir.join(&d.name))
            .collect();

        let cas_stage = Arc::clone(cas);
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            for sub in subdir_paths {
                fs::create_dir_all(&sub)?;
            }
            for (key, dst, executable) in stage_items {
                cas_stage.stage_to(&key, &dst, executable)?;
            }
            for (target, link) in symlink_items {
                os::fs::create_symlink(&target, &link)?;
            }
            Ok(())
        })
        .await
        .map_err(|e| tonic::Status::internal(e.to_string()))?
        .map_err(|e| tonic::Status::internal(format!("staging inputs: {e}")))?;

        // Recurse into subdirectories.
        for sub in &directory.directories {
            let d = sub.digest.as_ref().ok_or_else(|| {
                tonic::Status::invalid_argument(format!(
                    "DirectoryNode {} missing digest",
                    sub.name
                ))
            })?;
            let sub_key = DigestKey::from_proto(d)?;
            let sub_dest = dest_dir.join(&sub.name);
            stage_directory(cas, &sub_key, &sub_dest, ensure_blob, pins).await?;
        }
        Ok(())
    })
}

struct CapturedOutputs {
    output_files: Vec<re::OutputFile>,
    output_directories: Vec<re::OutputDirectory>,
    output_symlinks: Vec<re::OutputSymlink>,
    stdout_raw: Vec<u8>,
    stdout_digest: Option<re::Digest>,
    stderr_raw: Vec<u8>,
    stderr_digest: Option<re::Digest>,
}

fn capture_outputs(
    cas: &LocalCas,
    exec_dir: &Path,
    output_paths: &[String],
    stdout_path: &Path,
    stderr_path: &Path,
) -> std::io::Result<CapturedOutputs> {
    let (stdout_raw, stdout_digest) = capture_stdio(cas, stdout_path)?;
    let (stderr_raw, stderr_digest) = capture_stdio(cas, stderr_path)?;

    let mut output_files = Vec::new();
    let mut output_directories = Vec::new();
    let mut output_symlinks = Vec::new();

    for rel in output_paths {
        let full = exec_dir.join(rel);
        let meta = match fs::symlink_metadata(&full) {
            Ok(m) => m,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        };
        if meta.file_type().is_symlink() {
            let target = fs::read_link(&full)?;
            output_symlinks.push(re::OutputSymlink {
                path: rel.clone(),
                target: target.to_string_lossy().into_owned(),
                node_properties: None,
            });
        } else if meta.is_file() {
            let digest = cas.ingest_file(&full)?;
            output_files.push(re::OutputFile {
                path: rel.clone(),
                digest: Some(digest.to_proto()),
                is_executable: os::fs::has_execute_bit(&meta),
                contents: Vec::new(),
                node_properties: None,
            });
        } else if meta.is_dir() {
            let mut children = Vec::new();
            let root = capture_directory(cas, &full, &mut children)?;
            let root_bytes = root.encode_to_vec();
            let root_digest = cas.put_bytes(&root_bytes)?;
            let tree = re::Tree {
                root: Some(root),
                children,
            };
            let tree_bytes = tree.encode_to_vec();
            let tree_digest = cas.put_bytes(&tree_bytes)?;
            output_directories.push(re::OutputDirectory {
                path: rel.clone(),
                tree_digest: Some(tree_digest.to_proto()),
                is_topologically_sorted: false,
                root_directory_digest: Some(root_digest.to_proto()),
            });
        }
    }

    Ok(CapturedOutputs {
        output_files,
        output_directories,
        output_symlinks,
        stdout_raw,
        stdout_digest,
        stderr_raw,
        stderr_digest,
    })
}

fn capture_stdio(cas: &LocalCas, path: &Path) -> std::io::Result<(Vec<u8>, Option<re::Digest>)> {
    let meta = fs::metadata(path)?;
    if meta.len() == 0 {
        return Ok((Vec::new(), Some(DigestKey::empty().to_proto())));
    }
    let digest = cas.ingest_file(path)?;
    let raw = if meta.len() as usize <= INLINE_STDIO_LIMIT {
        fs::read(path)?
    } else {
        Vec::new()
    };
    Ok((raw, Some(digest.to_proto())))
}

fn capture_directory(
    cas: &LocalCas,
    dir: &Path,
    children: &mut Vec<re::Directory>,
) -> std::io::Result<re::Directory> {
    let mut files = Vec::new();
    let mut directories = Vec::new();
    let mut symlinks = Vec::new();

    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            let target = fs::read_link(&path)?;
            symlinks.push(re::SymlinkNode {
                name,
                target: target.to_string_lossy().into_owned(),
                node_properties: None,
            });
        } else if meta.is_file() {
            let digest = cas.ingest_file(&path)?;
            files.push(re::FileNode {
                name,
                digest: Some(digest.to_proto()),
                is_executable: os::fs::has_execute_bit(&meta),
                node_properties: None,
            });
        } else if meta.is_dir() {
            let sub = capture_directory(cas, &path, children)?;
            let sub_bytes = sub.encode_to_vec();
            let sub_digest = cas.put_bytes(&sub_bytes)?;
            children.push(sub);
            directories.push(re::DirectoryNode {
                name,
                digest: Some(sub_digest.to_proto()),
            });
        }
    }

    // REAPI v2 requires lexicographical sorting by name.
    files.sort_by(|a, b| a.name.cmp(&b.name));
    directories.sort_by(|a, b| a.name.cmp(&b.name));
    symlinks.sort_by(|a, b| a.name.cmp(&b.name));

    Ok(re::Directory {
        files,
        directories,
        symlinks,
        node_properties: None,
    })
}
