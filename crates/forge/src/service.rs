//! REAPI v2 gRPC service implementations (`Capabilities`, `CAS`, `ByteStream`,
//! `ActionCache`, `Execution`) supporting `server`, `proxy`, and `ci` modes.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write as _;
use std::pin::Pin;
use std::sync::Arc;

use bytes::Bytes;
use futures_util::Stream;
use prost::Message as _;
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};
use tokio::sync::mpsc;
use tonic::{Request, Response, Status, Streaming};

use crate::ac::{
    LocalAc, collect_all_result_digests_local, direct_result_digests, is_complete_local,
};
use crate::cas::LocalCas;
use crate::digest::{
    DigestKey, StreamCompression, hex_lower, parse_read_resource, parse_write_resource,
};
use crate::proto::{bytestream, longrunning, re, rpc, semver};
use crate::s3::S3Store;
use crate::upstream::{UpstreamClient, collect_local_action_inputs};
use crate::worker::{EnsureBlobFn, LocalWorker, extract_platform_properties};

pub const MAX_GRPC_MSG_BYTES: usize = 64 * 1024 * 1024;
const MAX_BATCH_TOTAL_BYTES: i64 = 4 * 1024 * 1024;
const READ_CHUNK_BYTES: usize = 512 * 1024;

/// Remote backing strategy for `forge`.
pub enum RemoteBacking {
    /// `server` mode (`nova`): purely local disk CAS + AC + Linux worker.
    None,
    /// `proxy` mode (dev Mac / Windows): local host execution + outbound gRPC forwarding to `nova`.
    Upstream(Arc<UpstreamClient>),
    /// `ci` mode (Blacksmith macOS / `windows-latest`): local ephemeral CAS + AC backed by S3.
    S3(Arc<S3Store>),
}

/// Shared state across all 5 REAPI v2 gRPC services.
pub struct ReBackend {
    pub cas: Arc<LocalCas>,
    pub ac: Arc<LocalAc>,
    pub worker: Arc<LocalWorker>,
    pub remote: RemoteBacking,
}

impl ReBackend {
    pub fn new(
        cas: Arc<LocalCas>,
        ac: Arc<LocalAc>,
        worker: Arc<LocalWorker>,
        remote: RemoteBacking,
    ) -> Arc<Self> {
        Arc::new(Self {
            cas,
            ac,
            worker,
            remote,
        })
    }

    /// Ensures `digest` is materialized in `self.cas`, pulling from S3 or upstream if needed.
    pub async fn ensure_local_blob(&self, digest: &DigestKey) -> Result<(), Status> {
        if digest.is_empty() || self.cas.contains(digest) {
            return Ok(());
        }
        match &self.remote {
            RemoteBacking::None => {
                Err(Status::not_found(format!("blob {digest} not found in CAS")))
            }
            RemoteBacking::S3(s3) => {
                let fetched = s3
                    .fetch_cas_blob(digest, &self.cas)
                    .await
                    .map_err(|e| Status::unavailable(format!("S3 fetch {digest}: {e}")))?;
                if fetched {
                    Ok(())
                } else {
                    Err(Status::not_found(format!(
                        "blob {digest} not found in local CAS or S3"
                    )))
                }
            }
            RemoteBacking::Upstream(up) => {
                let fetched = up.fetch_blob(digest, &self.cas).await?;
                if fetched {
                    Ok(())
                } else {
                    Err(Status::not_found(format!(
                        "blob {digest} not found in local CAS or upstream"
                    )))
                }
            }
        }
    }

    /// Checks whether every blob referenced by `result` exists (locally, or in S3 for `ci` mode).
    async fn is_action_result_complete(&self, result: &re::ActionResult) -> bool {
        match &self.remote {
            RemoteBacking::None => is_complete_local(result, &self.cas),
            RemoteBacking::Upstream(up) => {
                if is_complete_local(result, &self.cas) {
                    return true;
                }
                // In proxy mode, an output blob may live on upstream (`nova`) until materialized.
                let mut digests = direct_result_digests(result);
                // Expand any output directory trees (fetching the Tree proto if needed).
                for dir in &result.output_directories {
                    if let Some(td) = dir.tree_digest.as_ref()
                        && let Ok(tree_key) = DigestKey::from_proto(td)
                        && !tree_key.is_empty()
                    {
                        if self.ensure_local_blob(&tree_key).await.is_err() {
                            return false;
                        }
                        if let Ok(Some(bytes)) = self.cas.get_bytes(&tree_key)
                            && let Ok(tree) = re::Tree::decode(bytes.as_ref())
                        {
                            for d in tree.root.iter().chain(tree.children.iter()) {
                                for f in &d.files {
                                    if let Some(fd) = f.digest.as_ref()
                                        && let Ok(fk) = DigestKey::from_proto(fd)
                                        && !fk.is_empty()
                                    {
                                        digests.push(fk);
                                    }
                                }
                                for sub in &d.directories {
                                    if let Some(sd) = sub.digest.as_ref()
                                        && let Ok(sk) = DigestKey::from_proto(sd)
                                        && !sk.is_empty()
                                    {
                                        digests.push(sk);
                                    }
                                }
                            }
                        } else {
                            return false;
                        }
                    }
                }
                let missing_locally: Vec<DigestKey> = digests
                    .into_iter()
                    .filter(|d| !self.cas.contains(d))
                    .collect();
                if missing_locally.is_empty() {
                    return true;
                }
                match up.find_missing_blobs(&missing_locally).await {
                    Ok(still_missing) => still_missing.is_empty(),
                    Err(_) => false,
                }
            }
            RemoteBacking::S3(s3) => {
                // Collect direct digests + expand output directory trees (pulling Tree from S3 if needed).
                let mut all = HashSet::new();
                for d in direct_result_digests(result) {
                    all.insert(d);
                }
                for dir in &result.output_directories {
                    if let Some(td) = dir.tree_digest.as_ref()
                        && let Ok(tree_key) = DigestKey::from_proto(td)
                        && !tree_key.is_empty()
                    {
                        if self.ensure_local_blob(&tree_key).await.is_err() {
                            return false;
                        }
                        let Ok(Some(bytes)) = self.cas.get_bytes(&tree_key) else {
                            return false;
                        };
                        let Ok(tree) = re::Tree::decode(bytes.as_ref()) else {
                            return false;
                        };
                        for d in tree.root.iter().chain(tree.children.iter()) {
                            for f in &d.files {
                                if let Some(fd) = f.digest.as_ref()
                                    && let Ok(fk) = DigestKey::from_proto(fd)
                                    && !fk.is_empty()
                                {
                                    all.insert(fk);
                                }
                            }
                            for sub in &d.directories {
                                if let Some(sd) = sub.digest.as_ref()
                                    && let Ok(sk) = DigestKey::from_proto(sd)
                                    && !sk.is_empty()
                                {
                                    all.insert(sk);
                                }
                            }
                        }
                    }
                }
                let check_s3: Vec<DigestKey> =
                    all.into_iter().filter(|d| !self.cas.contains(d)).collect();
                if check_s3.is_empty() {
                    return true;
                }
                let futs = check_s3.into_iter().map(|d| {
                    let s3 = Arc::clone(s3);
                    async move { s3.exists(&s3.cas_key(&d.hash)).await.unwrap_or(false) }
                });
                futures_util::future::join_all(futs)
                    .await
                    .into_iter()
                    .all(|present| present)
            }
        }
    }

    /// Looks up an `ActionResult` in local AC (and S3 / upstream on local miss),
    /// always enforcing CAS completeness.
    pub async fn lookup_action_result(
        &self,
        action_digest: &DigestKey,
    ) -> Result<Option<re::ActionResult>, Status> {
        // 1. Local AC
        if let Ok(Some(result)) = self.ac.get(&action_digest.hash) {
            if self.is_action_result_complete(&result).await {
                return Ok(Some(result));
            }
            tracing::debug!("evicting incomplete local AC entry {}", action_digest.hash);
            self.ac.remove(&action_digest.hash);
        }

        // 2. Remote AC (S3 or upstream)
        match &self.remote {
            RemoteBacking::None => Ok(None),
            RemoteBacking::S3(s3) => {
                let bytes = match s3.get_bytes(&s3.ac_key(&action_digest.hash)).await {
                    Ok(Some(b)) => b,
                    Ok(None) => return Ok(None),
                    Err(err) => {
                        tracing::warn!("S3 AC get {} failed: {err}", action_digest.hash);
                        return Ok(None);
                    }
                };
                let Ok(result) = re::ActionResult::decode(bytes.as_ref()) else {
                    return Ok(None);
                };
                if self.is_action_result_complete(&result).await {
                    let _ = self.ac.put(&action_digest.hash, &result);
                    Ok(Some(result))
                } else {
                    tracing::debug!(
                        "S3 AC entry {} is incomplete; treating as miss",
                        action_digest.hash
                    );
                    Ok(None)
                }
            }
            RemoteBacking::Upstream(up) => {
                // If upstream is offline/unreachable, gracefully treat as AC miss so
                // local host actions continue uninterrupted.
                match up.get_action_result(action_digest).await {
                    Ok(Some(result)) => Ok(Some(result)),
                    Ok(None) => Ok(None),
                    Err(err) => {
                        tracing::debug!(
                            "upstream AC lookup {} unavailable ({}); treating as miss",
                            action_digest.hash,
                            err.code()
                        );
                        Ok(None)
                    }
                }
            }
        }
    }

    /// Stores a completed `ActionResult` in local AC (and in `ci` mode, uploads
    /// its CAS blobs to S3 BEFORE writing the S3 AC entry to preserve completeness!).
    pub async fn store_action_result(
        &self,
        action_digest: &DigestKey,
        result: &re::ActionResult,
    ) -> Result<(), Status> {
        self.ac
            .put(&action_digest.hash, result)
            .map_err(|e| Status::internal(format!("local AC put: {e}")))?;

        if let RemoteBacking::S3(s3) = &self.remote {
            let cas = Arc::clone(&self.cas);
            let res_clone = result.clone();
            let Some(digests) = tokio::task::spawn_blocking(move || {
                collect_all_result_digests_local(&res_clone, &cas)
            })
            .await
            .map_err(|e| Status::internal(e.to_string()))?
            else {
                tracing::warn!(
                    "local outputs incomplete for {}; skipping S3 AC write",
                    action_digest.hash
                );
                return Ok(());
            };

            // Upload all output CAS blobs to S3 BEFORE writing the AC entry.
            let upload_futs = digests.into_iter().map(|d| {
                let s3 = Arc::clone(s3);
                let cas = Arc::clone(&self.cas);
                async move {
                    if !s3.exists(&s3.cas_key(&d.hash)).await.unwrap_or(false) {
                        s3.upload_cas_blob(&d, &cas).await?;
                    }
                    Ok::<(), anyhow::Error>(())
                }
            });
            if let Err(err) = futures_util::future::try_join_all(upload_futs).await {
                tracing::warn!(
                    "S3 output upload failed for {}; skipping S3 AC write: {err}",
                    action_digest.hash
                );
                return Ok(());
            }

            let encoded = Bytes::from(result.encode_to_vec());
            if let Err(err) = s3.put_bytes(&s3.ac_key(&action_digest.hash), encoded).await {
                tracing::warn!("S3 AC put {} failed: {err}", action_digest.hash);
            }
        }
        Ok(())
    }
}

/// Wrapper implementing all 5 REAPI v2 `tonic` service traits over `Arc<ReBackend>`.
#[derive(Clone)]
pub struct ReService {
    backend: Arc<ReBackend>,
}

impl ReService {
    pub fn new(backend: Arc<ReBackend>) -> Self {
        Self { backend }
    }

    pub fn capabilities_server(&self) -> re::capabilities_server::CapabilitiesServer<Self> {
        re::capabilities_server::CapabilitiesServer::new(self.clone())
            .max_decoding_message_size(MAX_GRPC_MSG_BYTES)
            .max_encoding_message_size(MAX_GRPC_MSG_BYTES)
    }

    pub fn cas_server(
        &self,
    ) -> re::content_addressable_storage_server::ContentAddressableStorageServer<Self> {
        re::content_addressable_storage_server::ContentAddressableStorageServer::new(self.clone())
            .max_decoding_message_size(MAX_GRPC_MSG_BYTES)
            .max_encoding_message_size(MAX_GRPC_MSG_BYTES)
    }

    pub fn ac_server(&self) -> re::action_cache_server::ActionCacheServer<Self> {
        re::action_cache_server::ActionCacheServer::new(self.clone())
            .max_decoding_message_size(MAX_GRPC_MSG_BYTES)
            .max_encoding_message_size(MAX_GRPC_MSG_BYTES)
    }

    pub fn execution_server(&self) -> re::execution_server::ExecutionServer<Self> {
        re::execution_server::ExecutionServer::new(self.clone())
            .max_decoding_message_size(MAX_GRPC_MSG_BYTES)
            .max_encoding_message_size(MAX_GRPC_MSG_BYTES)
    }

    pub fn bytestream_server(&self) -> bytestream::byte_stream_server::ByteStreamServer<Self> {
        bytestream::byte_stream_server::ByteStreamServer::new(self.clone())
            .max_decoding_message_size(MAX_GRPC_MSG_BYTES)
            .max_encoding_message_size(MAX_GRPC_MSG_BYTES)
    }
}

// ---------------------------------------------------------------------------
// Capabilities
// ---------------------------------------------------------------------------

#[tonic::async_trait]
impl re::capabilities_server::Capabilities for ReService {
    async fn get_capabilities(
        &self,
        _request: Request<re::GetCapabilitiesRequest>,
    ) -> Result<Response<re::ServerCapabilities>, Status> {
        Ok(Response::new(re::ServerCapabilities {
            cache_capabilities: Some(re::CacheCapabilities {
                digest_functions: vec![re::digest_function::Value::Sha256 as i32],
                action_cache_update_capabilities: Some(re::ActionCacheUpdateCapabilities {
                    update_enabled: true,
                }),
                cache_priority_capabilities: None,
                max_batch_total_size_bytes: MAX_BATCH_TOTAL_BYTES,
                symlink_absolute_path_strategy: re::symlink_absolute_path_strategy::Value::Allowed
                    as i32,
                // Advertise IDENTITY to Buck2 (loopback needs no compression overhead);
                // ByteStream still accepts compressed-blobs/zstd/ for proxy <-> server traffic.
                supported_compressors: vec![re::compressor::Value::Identity as i32],
                supported_batch_update_compressors: vec![re::compressor::Value::Identity as i32],
            }),
            execution_capabilities: Some(re::ExecutionCapabilities {
                digest_function: re::digest_function::Value::Sha256 as i32,
                exec_enabled: true,
                execution_priority_capabilities: None,
                digest_functions: vec![re::digest_function::Value::Sha256 as i32],
            }),
            deprecated_api_version: None,
            low_api_version: Some(semver::SemVer {
                major: 2,
                minor: 0,
                patch: 0,
                prerelease: String::new(),
            }),
            high_api_version: Some(semver::SemVer {
                major: 2,
                minor: 3,
                patch: 0,
                prerelease: String::new(),
            }),
        }))
    }
}

// ---------------------------------------------------------------------------
// ContentAddressableStorage
// ---------------------------------------------------------------------------

#[tonic::async_trait]
impl re::content_addressable_storage_server::ContentAddressableStorage for ReService {
    async fn find_missing_blobs(
        &self,
        request: Request<re::FindMissingBlobsRequest>,
    ) -> Result<Response<re::FindMissingBlobsResponse>, Status> {
        let req = request.into_inner();
        let mut missing_local = Vec::new();
        for d in req.blob_digests {
            let key = DigestKey::from_proto(&d)?;
            if !self.backend.cas.contains(&key) {
                missing_local.push(key);
            }
        }

        // In `ci` mode, blobs present in S3 are not missing (Buck2 doesn't need to
        // re-upload them; local worker fetches on demand). In `proxy` mode, we report
        // against LocalCas (and sync missing inputs on Linux Execute) so offline
        // macOS builds never wait on `nova`.
        let final_missing = match &self.backend.remote {
            RemoteBacking::S3(s3) if !missing_local.is_empty() => {
                let futs = missing_local.into_iter().map(|key| {
                    let s3 = Arc::clone(s3);
                    async move {
                        let exists = s3.exists(&s3.cas_key(&key.hash)).await.unwrap_or(false);
                        if exists { None } else { Some(key) }
                    }
                });
                futures_util::future::join_all(futs)
                    .await
                    .into_iter()
                    .flatten()
                    .collect()
            }
            _ => missing_local,
        };

        Ok(Response::new(re::FindMissingBlobsResponse {
            missing_blob_digests: final_missing.iter().map(DigestKey::to_proto).collect(),
        }))
    }

    async fn batch_update_blobs(
        &self,
        request: Request<re::BatchUpdateBlobsRequest>,
    ) -> Result<Response<re::BatchUpdateBlobsResponse>, Status> {
        let req = request.into_inner();
        let mut responses = Vec::with_capacity(req.requests.len());

        for item in req.requests {
            let Some(proto_digest) = item.digest else {
                responses.push(re::batch_update_blobs_response::Response {
                    digest: None,
                    status: Some(rpc_status(tonic::Code::InvalidArgument, "missing digest")),
                });
                continue;
            };
            let key = match DigestKey::from_proto(&proto_digest) {
                Ok(k) => k,
                Err(st) => {
                    responses.push(re::batch_update_blobs_response::Response {
                        digest: Some(proto_digest),
                        status: Some(rpc_status(st.code(), st.message())),
                    });
                    continue;
                }
            };
            let data = if item.compressor == re::compressor::Value::Zstd as i32 {
                match zstd::stream::decode_all(item.data.as_slice()) {
                    Ok(d) => d,
                    Err(err) => {
                        responses.push(re::batch_update_blobs_response::Response {
                            digest: Some(proto_digest),
                            status: Some(rpc_status(
                                tonic::Code::InvalidArgument,
                                &format!("zstd decode failed: {err}"),
                            )),
                        });
                        continue;
                    }
                }
            } else {
                item.data
            };

            let cas = Arc::clone(&self.backend.cas);
            let kc = key.clone();
            let put = tokio::task::spawn_blocking(move || cas.put_bytes_verified(&kc, &data))
                .await
                .map_err(|e| Status::internal(e.to_string()))?;

            match put {
                Ok(()) => {
                    responses.push(re::batch_update_blobs_response::Response {
                        digest: Some(proto_digest),
                        status: Some(rpc_ok()),
                    });
                }
                Err(err) => {
                    responses.push(re::batch_update_blobs_response::Response {
                        digest: Some(proto_digest),
                        status: Some(rpc_status(tonic::Code::InvalidArgument, &err.to_string())),
                    });
                }
            }
        }

        Ok(Response::new(re::BatchUpdateBlobsResponse { responses }))
    }

    async fn batch_read_blobs(
        &self,
        request: Request<re::BatchReadBlobsRequest>,
    ) -> Result<Response<re::BatchReadBlobsResponse>, Status> {
        let req = request.into_inner();
        let mut responses = Vec::with_capacity(req.digests.len());

        for proto_digest in req.digests {
            let key = match DigestKey::from_proto(&proto_digest) {
                Ok(k) => k,
                Err(st) => {
                    responses.push(re::batch_read_blobs_response::Response {
                        digest: Some(proto_digest),
                        data: Vec::new(),
                        status: Some(rpc_status(st.code(), st.message())),
                        compressor: re::compressor::Value::Identity as i32,
                    });
                    continue;
                }
            };
            if let Err(st) = self.backend.ensure_local_blob(&key).await {
                responses.push(re::batch_read_blobs_response::Response {
                    digest: Some(proto_digest),
                    data: Vec::new(),
                    status: Some(rpc_status(st.code(), st.message())),
                    compressor: re::compressor::Value::Identity as i32,
                });
                continue;
            }
            let cas = Arc::clone(&self.backend.cas);
            let kc = key.clone();
            match tokio::task::spawn_blocking(move || cas.get_bytes(&kc))
                .await
                .map_err(|e| Status::internal(e.to_string()))?
            {
                Ok(Some(bytes)) => {
                    responses.push(re::batch_read_blobs_response::Response {
                        digest: Some(proto_digest),
                        data: bytes.to_vec(),
                        status: Some(rpc_ok()),
                        compressor: re::compressor::Value::Identity as i32,
                    });
                }
                Ok(None) => {
                    responses.push(re::batch_read_blobs_response::Response {
                        digest: Some(proto_digest),
                        data: Vec::new(),
                        status: Some(rpc_status(tonic::Code::NotFound, "blob not found")),
                        compressor: re::compressor::Value::Identity as i32,
                    });
                }
                Err(err) => {
                    responses.push(re::batch_read_blobs_response::Response {
                        digest: Some(proto_digest),
                        data: Vec::new(),
                        status: Some(rpc_status(tonic::Code::Internal, &err.to_string())),
                        compressor: re::compressor::Value::Identity as i32,
                    });
                }
            }
        }

        Ok(Response::new(re::BatchReadBlobsResponse { responses }))
    }

    type GetTreeStream =
        Pin<Box<dyn Stream<Item = Result<re::GetTreeResponse, Status>> + Send + 'static>>;

    async fn get_tree(
        &self,
        request: Request<re::GetTreeRequest>,
    ) -> Result<Response<Self::GetTreeStream>, Status> {
        let req = request.into_inner();
        let root = req
            .root_digest
            .ok_or_else(|| Status::invalid_argument("missing root_digest"))?;
        let root_key = DigestKey::from_proto(&root)?;
        let backend = Arc::clone(&self.backend);

        let (tx, rx) = mpsc::channel(16);
        tokio::spawn(async move {
            let mut queue = VecDeque::new();
            let mut visited = HashSet::new();
            queue.push_back(root_key);
            let mut batch = Vec::new();

            while let Some(dir_key) = queue.pop_front() {
                if dir_key.is_empty() || !visited.insert(dir_key.clone()) {
                    continue;
                }
                if let Err(err) = backend.ensure_local_blob(&dir_key).await {
                    let _ = tx.send(Err(err)).await;
                    return;
                }
                let cas = Arc::clone(&backend.cas);
                let dk = dir_key.clone();
                let bytes = match tokio::task::spawn_blocking(move || cas.get_bytes(&dk)).await {
                    Ok(Ok(Some(b))) => b,
                    Ok(Ok(None)) => {
                        let _ = tx
                            .send(Err(Status::not_found(format!(
                                "directory {dir_key} missing"
                            ))))
                            .await;
                        return;
                    }
                    Ok(Err(e)) => {
                        let _ = tx.send(Err(Status::internal(e.to_string()))).await;
                        return;
                    }
                    Err(e) => {
                        let _ = tx.send(Err(Status::internal(e.to_string()))).await;
                        return;
                    }
                };
                let dir = match re::Directory::decode(bytes.as_ref()) {
                    Ok(d) => d,
                    Err(e) => {
                        let _ = tx
                            .send(Err(Status::invalid_argument(format!(
                                "invalid Directory {dir_key}: {e}"
                            ))))
                            .await;
                        return;
                    }
                };
                for sub in &dir.directories {
                    if let Some(sd) = sub.digest.as_ref()
                        && let Ok(sk) = DigestKey::from_proto(sd)
                    {
                        queue.push_back(sk);
                    }
                }
                batch.push(dir);
                if batch.len() >= 64 {
                    let resp = re::GetTreeResponse {
                        directories: std::mem::take(&mut batch),
                        next_page_token: String::new(),
                    };
                    if tx.send(Ok(resp)).await.is_err() {
                        return;
                    }
                }
            }
            if !batch.is_empty() {
                let _ = tx
                    .send(Ok(re::GetTreeResponse {
                        directories: batch,
                        next_page_token: String::new(),
                    }))
                    .await;
            }
        });

        let stream = futures_util::stream::unfold(rx, |mut rx| async {
            rx.recv().await.map(|item| (item, rx))
        });
        Ok(Response::new(Box::pin(stream)))
    }
}

// ---------------------------------------------------------------------------
// ByteStream
// ---------------------------------------------------------------------------

#[tonic::async_trait]
impl bytestream::byte_stream_server::ByteStream for ReService {
    type ReadStream =
        Pin<Box<dyn Stream<Item = Result<bytestream::ReadResponse, Status>> + Send + 'static>>;

    async fn read(
        &self,
        request: Request<bytestream::ReadRequest>,
    ) -> Result<Response<Self::ReadStream>, Status> {
        let req = request.into_inner();
        let parsed = parse_read_resource(&req.resource_name)?;
        if req.read_offset < 0 || req.read_limit < 0 {
            return Err(Status::out_of_range("negative read_offset or read_limit"));
        }

        self.backend.ensure_local_blob(&parsed.digest).await?;
        let cas = Arc::clone(&self.backend.cas);
        let digest = parsed.digest;
        let compression = parsed.compression;
        let offset = req.read_offset as u64;
        let limit = req.read_limit as u64;

        let (tx, rx) = mpsc::channel(8);
        tokio::spawn(async move {
            let _pin = cas.pin(&digest.hash);
            if compression == StreamCompression::Zstd {
                // Compress whole blob in blocking pool, then stream slices honoring offset/limit.
                let cas_c = Arc::clone(&cas);
                let dc = digest.clone();
                let compressed =
                    match tokio::task::spawn_blocking(move || -> Result<Vec<u8>, Status> {
                        let raw = cas_c
                            .get_bytes(&dc)
                            .map_err(|e| Status::internal(e.to_string()))?
                            .ok_or_else(|| Status::not_found(format!("blob {dc} missing")))?;
                        zstd::bulk::compress(&raw, 3)
                            .map_err(|e| Status::internal(format!("zstd compress: {e}")))
                    })
                    .await
                    {
                        Ok(Ok(c)) => c,
                        Ok(Err(st)) => {
                            let _ = tx.send(Err(st)).await;
                            return;
                        }
                        Err(e) => {
                            let _ = tx.send(Err(Status::internal(e.to_string()))).await;
                            return;
                        }
                    };
                let start = (offset as usize).min(compressed.len());
                let end = if limit == 0 {
                    compressed.len()
                } else {
                    start.saturating_add(limit as usize).min(compressed.len())
                };
                let mut pos = start;
                while pos < end {
                    let next = (pos + READ_CHUNK_BYTES).min(end);
                    if tx
                        .send(Ok(bytestream::ReadResponse {
                            data: compressed[pos..next].to_vec(),
                        }))
                        .await
                        .is_err()
                    {
                        return;
                    }
                    pos = next;
                }
                return;
            }

            // Uncompressed streaming read directly from disk.
            if offset > digest.size {
                let _ = tx
                    .send(Err(Status::out_of_range("read_offset exceeds blob size")))
                    .await;
                return;
            }
            let path = cas.blob_path(&digest.hash);
            let mut file = match tokio::fs::File::open(&path).await {
                Ok(f) => f,
                Err(err) => {
                    let _ = tx
                        .send(Err(Status::not_found(format!(
                            "blob {digest} missing on disk: {err}"
                        ))))
                        .await;
                    return;
                }
            };
            if offset > 0
                && let Err(err) = file.seek(std::io::SeekFrom::Start(offset)).await
            {
                let _ = tx.send(Err(Status::internal(err.to_string()))).await;
                return;
            }
            let mut remaining = if limit == 0 {
                digest.size - offset
            } else {
                limit.min(digest.size - offset)
            };
            if remaining == 0 {
                // Empty blob: send a single empty ReadResponse chunk cleanly.
                let _ = tx
                    .send(Ok(bytestream::ReadResponse { data: Vec::new() }))
                    .await;
                return;
            }
            let mut buf = vec![0u8; READ_CHUNK_BYTES.min(remaining as usize)];
            while remaining > 0 {
                let to_read = buf.len().min(remaining as usize);
                match file.read(&mut buf[..to_read]).await {
                    Ok(0) => break,
                    Ok(n) => {
                        remaining -= n as u64;
                        if tx
                            .send(Ok(bytestream::ReadResponse {
                                data: buf[..n].to_vec(),
                            }))
                            .await
                            .is_err()
                        {
                            return;
                        }
                    }
                    Err(err) => {
                        let _ = tx.send(Err(Status::internal(err.to_string()))).await;
                        return;
                    }
                }
            }
            cas.touch(&digest.hash);
        });

        let stream = futures_util::stream::unfold(rx, |mut rx| async {
            rx.recv().await.map(|item| (item, rx))
        });
        Ok(Response::new(Box::pin(stream)))
    }

    async fn write(
        &self,
        request: Request<Streaming<bytestream::WriteRequest>>,
    ) -> Result<Response<bytestream::WriteResponse>, Status> {
        let mut stream = request.into_inner();
        let first = stream
            .message()
            .await?
            .ok_or_else(|| Status::invalid_argument("empty ByteStream Write stream"))?;
        let parsed = parse_write_resource(&first.resource_name)?;

        // Fast path: if blob is already in LocalCas, drain stream and report committed_size.
        let already_exists = self.backend.cas.contains(&parsed.digest);

        let tmp_path = self.backend.cas.tmp_dir().join(format!(
            "bs-{}-{}.tmp",
            parsed.digest.hash,
            uuid::Uuid::new_v4().simple()
        ));
        struct TempGuard(Option<std::path::PathBuf>);
        impl Drop for TempGuard {
            fn drop(&mut self) {
                if let Some(p) = self.0.take() {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
        let mut tmp_guard = TempGuard(None);

        let mut raw_buf: Vec<u8> = Vec::new();
        let mut file: Option<std::fs::File> = None;
        let mut hasher = Sha256::new();
        let mut written_wire: u64 = 0;

        if !already_exists && parsed.compression == StreamCompression::Identity {
            let f = std::fs::File::create(&tmp_path)
                .map_err(|e| Status::internal(format!("create upload temp file: {e}")))?;
            tmp_guard.0 = Some(tmp_path.clone());
            file = Some(f);
        }

        let mut finished = false;
        let mut current = Some(first);
        while let Some(msg) = current {
            if msg.write_offset < 0 || msg.write_offset as u64 != written_wire {
                return Err(Status::invalid_argument(format!(
                    "unexpected write_offset {}: expected {written_wire}",
                    msg.write_offset
                )));
            }
            if !already_exists && !msg.data.is_empty() {
                match parsed.compression {
                    StreamCompression::Identity => {
                        if let Some(f) = file.as_mut() {
                            f.write_all(&msg.data)
                                .map_err(|e| Status::internal(format!("write temp: {e}")))?;
                            hasher.update(&msg.data);
                        }
                    }
                    StreamCompression::Zstd => {
                        raw_buf.extend_from_slice(&msg.data);
                    }
                }
            }
            written_wire += msg.data.len() as u64;
            if msg.finish_write {
                finished = true;
                break;
            }
            current = stream.message().await?;
        }

        if !finished {
            return Err(Status::invalid_argument(
                "ByteStream Write ended without finish_write=true",
            ));
        }

        if !already_exists {
            match parsed.compression {
                StreamCompression::Identity => {
                    drop(file);
                    if written_wire != parsed.digest.size {
                        return Err(Status::invalid_argument(format!(
                            "size mismatch for {}: expected {}, got {written_wire}",
                            parsed.digest.hash, parsed.digest.size
                        )));
                    }
                    let actual_hash = hex_lower(&hasher.finalize());
                    if actual_hash != parsed.digest.hash {
                        return Err(Status::invalid_argument(format!(
                            "hash mismatch: expected {}, got {actual_hash}",
                            parsed.digest.hash
                        )));
                    }
                    let cas = Arc::clone(&self.backend.cas);
                    let digest = parsed.digest.clone();
                    let tmp = tmp_guard.0.take().expect("temp file created");
                    tokio::task::spawn_blocking(move || cas.commit_temp(&tmp, &digest))
                        .await
                        .map_err(|e| Status::internal(e.to_string()))?
                        .map_err(|e| Status::internal(e.to_string()))?;
                }
                StreamCompression::Zstd => {
                    let cas = Arc::clone(&self.backend.cas);
                    let digest = parsed.digest.clone();
                    tokio::task::spawn_blocking(move || -> Result<(), Status> {
                        let decoded = zstd::stream::decode_all(raw_buf.as_slice())
                            .map_err(|e| Status::invalid_argument(format!("zstd decode: {e}")))?;
                        cas.put_bytes_verified(&digest, &decoded)
                            .map_err(|e| Status::invalid_argument(e.to_string()))
                    })
                    .await
                    .map_err(|e| Status::internal(e.to_string()))??;
                }
            }
        }

        let committed_size = match parsed.compression {
            StreamCompression::Identity => parsed.digest.size as i64,
            StreamCompression::Zstd => -1,
        };
        Ok(Response::new(bytestream::WriteResponse { committed_size }))
    }

    async fn query_write_status(
        &self,
        request: Request<bytestream::QueryWriteStatusRequest>,
    ) -> Result<Response<bytestream::QueryWriteStatusResponse>, Status> {
        let parsed = parse_write_resource(&request.into_inner().resource_name)?;
        if self.backend.cas.contains(&parsed.digest) {
            return Ok(Response::new(bytestream::QueryWriteStatusResponse {
                committed_size: parsed.digest.size as i64,
                complete: true,
            }));
        }
        Err(Status::not_found("upload not found"))
    }
}

// ---------------------------------------------------------------------------
// ActionCache
// ---------------------------------------------------------------------------

#[tonic::async_trait]
impl re::action_cache_server::ActionCache for ReService {
    async fn get_action_result(
        &self,
        request: Request<re::GetActionResultRequest>,
    ) -> Result<Response<re::ActionResult>, Status> {
        let req = request.into_inner();
        let digest = req
            .action_digest
            .ok_or_else(|| Status::invalid_argument("missing action_digest"))?;
        let key = DigestKey::from_proto(&digest)?;

        let Some(result) = self.backend.lookup_action_result(&key).await? else {
            return Err(Status::not_found(format!("action result {key} not found")));
        };
        Ok(Response::new(result))
    }

    async fn update_action_result(
        &self,
        request: Request<re::UpdateActionResultRequest>,
    ) -> Result<Response<re::ActionResult>, Status> {
        let req = request.into_inner();
        let digest = req
            .action_digest
            .ok_or_else(|| Status::invalid_argument("missing action_digest"))?;
        let key = DigestKey::from_proto(&digest)?;
        let result = req
            .action_result
            .ok_or_else(|| Status::invalid_argument("missing action_result"))?;

        self.backend.store_action_result(&key, &result).await?;
        Ok(Response::new(result))
    }
}

// ---------------------------------------------------------------------------
// Execution
// ---------------------------------------------------------------------------

#[tonic::async_trait]
impl re::execution_server::Execution for ReService {
    type ExecuteStream =
        Pin<Box<dyn Stream<Item = Result<longrunning::Operation, Status>> + Send + 'static>>;
    type WaitExecutionStream =
        Pin<Box<dyn Stream<Item = Result<longrunning::Operation, Status>> + Send + 'static>>;

    async fn execute(
        &self,
        request: Request<re::ExecuteRequest>,
    ) -> Result<Response<Self::ExecuteStream>, Status> {
        let req = request.into_inner();
        let action_proto = req
            .action_digest
            .clone()
            .ok_or_else(|| Status::invalid_argument("missing action_digest"))?;
        let action_key = DigestKey::from_proto(&action_proto)?;
        let backend = Arc::clone(&self.backend);

        let (tx, rx) = mpsc::channel(8);
        tokio::spawn(async move {
            tokio::select! {
                _ = tx.closed() => {
                    tracing::debug!("execute cancelled by client for {}", action_key.hash);
                }
                _ = execute_task(backend, action_proto, &action_key, req, &tx) => {}
            }
        });

        let stream = futures_util::stream::unfold(rx, |mut rx| async {
            rx.recv().await.map(|item| (item, rx))
        });
        Ok(Response::new(Box::pin(stream)))
    }

    async fn wait_execution(
        &self,
        _request: Request<re::WaitExecutionRequest>,
    ) -> Result<Response<Self::WaitExecutionStream>, Status> {
        Err(Status::not_found(
            "operation not found (re-submit via Execute)",
        ))
    }
}

async fn execute_task(
    backend: Arc<ReBackend>,
    action_proto: re::Digest,
    action_key: &DigestKey,
    req: re::ExecuteRequest,
    tx: &mpsc::Sender<Result<longrunning::Operation, Status>>,
) {
    let op_name = format!("operations/{}", uuid::Uuid::new_v4());

    // 1. Check Action Cache unless skipped.
    if !req.skip_cache_lookup
        && let Ok(Some(cached)) = backend.lookup_action_result(action_key).await
    {
        let op = completed_operation(&op_name, &action_proto, cached, true, None);
        let _ = tx.send(Ok(op)).await;
        return;
    }

    // 2. Load Action & Command protos to determine platform routing.
    if let Err(err) = backend.ensure_local_blob(action_key).await {
        let _ = tx.send(Err(err)).await;
        return;
    }
    let action = match load_proto::<re::Action>(&backend.cas, action_key).await {
        Ok(a) => a,
        Err(err) => {
            let _ = tx.send(Err(err)).await;
            return;
        }
    };
    let cmd_proto = match action.command_digest.as_ref() {
        Some(d) => d,
        None => {
            let _ = tx
                .send(Err(Status::invalid_argument(
                    "Action missing command_digest",
                )))
                .await;
            return;
        }
    };
    let cmd_key = match DigestKey::from_proto(cmd_proto) {
        Ok(k) => k,
        Err(err) => {
            let _ = tx.send(Err(err)).await;
            return;
        }
    };
    if let Err(err) = backend.ensure_local_blob(&cmd_key).await {
        let _ = tx.send(Err(err)).await;
        return;
    }
    let command = match load_proto::<re::Command>(&backend.cas, &cmd_key).await {
        Ok(c) => c,
        Err(err) => {
            let _ = tx.send(Err(err)).await;
            return;
        }
    };
    let props = extract_platform_properties(&action, &command);

    // 3. Route by OSFamily: local worker vs upstream forwarding (`proxy` mode).
    if !backend.worker.matches_platform(&props) {
        if let RemoteBacking::Upstream(up) = &backend.remote {
            let want_os = props.get("OSFamily").map(String::as_str).unwrap_or("");
            if want_os == up.os_family() {
                forward_execute_to_upstream(&backend, up, action_key, &action, req, tx).await;
                return;
            }
        }
        let _ = tx
            .send(Err(Status::failed_precondition(format!(
                "no worker matches platform properties {props:?} (local worker is OSFamily={}, cpu={})",
                backend.worker.os_family(),
                backend.worker.cpu(),
            ))))
            .await;
        return;
    }

    // 4. Local execution.
    let _ = tx
        .send(Ok(stage_operation(
            &op_name,
            &action_proto,
            re::execution_stage::Value::Executing,
        )))
        .await;

    let ensure_backend = Arc::clone(&backend);
    let ensure_fn: EnsureBlobFn = Arc::new(move |digest: DigestKey| {
        let b = Arc::clone(&ensure_backend);
        Box::pin(async move { b.ensure_local_blob(&digest).await })
    });

    match backend
        .worker
        .execute(&action, &command, &props, ensure_fn)
        .await
    {
        Ok((result, err_status)) => {
            if err_status.is_none() && result.exit_code == 0 && !action.do_not_cache {
                let _ = backend.store_action_result(action_key, &result).await;
            }
            let op = completed_operation(&op_name, &action_proto, result, false, err_status);
            let _ = tx.send(Ok(op)).await;
        }
        Err(err) => {
            let _ = tx.send(Err(err)).await;
        }
    }
}

async fn forward_execute_to_upstream(
    backend: &Arc<ReBackend>,
    up: &Arc<UpstreamClient>,
    action_key: &DigestKey,
    action: &re::Action,
    req: re::ExecuteRequest,
    tx: &mpsc::Sender<Result<longrunning::Operation, Status>>,
) {
    // 1. Collect all local inputs (Action, Command, recursive input_root_digest)
    //    and push any blobs upstream lacks before invoking Execute.
    let cas = Arc::clone(&backend.cas);
    let ak = action_key.clone();
    let act = action.clone();
    let inputs =
        match tokio::task::spawn_blocking(move || collect_local_action_inputs(&ak, &act, &cas))
            .await
        {
            Ok(list) => list,
            Err(err) => {
                let _ = tx.send(Err(Status::internal(err.to_string()))).await;
                return;
            }
        };

    if let Err(err) = up.sync_missing_to_upstream(&inputs, &backend.cas).await {
        let _ = tx
            .send(Err(Status::unavailable(format!(
                "upstream sync failed (is nova reachable?): {}",
                err.message()
            ))))
            .await;
        return;
    }

    // 2. Forward Execute and stream Operations back to Buck2.
    let mut upstream_stream = match up.execute(req).await {
        Ok(s) => s,
        Err(err) => {
            let _ = tx.send(Err(err)).await;
            return;
        }
    };
    while let Some(item) = upstream_stream.message().await.transpose() {
        if tx.send(item).await.is_err() {
            return;
        }
    }
}

async fn load_proto<M: prost::Message + Default>(
    cas: &Arc<LocalCas>,
    key: &DigestKey,
) -> Result<M, Status> {
    let cas_c = Arc::clone(cas);
    let kc = key.clone();
    let bytes = tokio::task::spawn_blocking(move || cas_c.get_bytes(&kc))
        .await
        .map_err(|e| Status::internal(e.to_string()))?
        .map_err(|e| Status::internal(e.to_string()))?
        .ok_or_else(|| Status::not_found(format!("blob {key} not found")))?;
    M::decode(bytes.as_ref())
        .map_err(|e| Status::invalid_argument(format!("failed to decode protobuf {key}: {e}")))
}

fn stage_operation(
    name: &str,
    action_digest: &re::Digest,
    stage: re::execution_stage::Value,
) -> longrunning::Operation {
    let meta = re::ExecuteOperationMetadata {
        stage: stage as i32,
        action_digest: Some(action_digest.clone()),
        ..Default::default()
    };
    longrunning::Operation {
        name: name.to_owned(),
        metadata: prost_types::Any::from_msg(&meta).ok(),
        done: false,
        result: None,
    }
}

fn completed_operation(
    name: &str,
    action_digest: &re::Digest,
    action_result: re::ActionResult,
    cached_result: bool,
    status: Option<rpc::Status>,
) -> longrunning::Operation {
    let meta = re::ExecuteOperationMetadata {
        stage: re::execution_stage::Value::Completed as i32,
        action_digest: Some(action_digest.clone()),
        ..Default::default()
    };
    let response = re::ExecuteResponse {
        result: Some(action_result),
        cached_result,
        status: Some(status.unwrap_or_else(rpc_ok)),
        server_logs: HashMap::new(),
        message: String::new(),
    };
    longrunning::Operation {
        name: name.to_owned(),
        metadata: prost_types::Any::from_msg(&meta).ok(),
        done: true,
        result: prost_types::Any::from_msg(&response)
            .ok()
            .map(longrunning::operation::Result::Response),
    }
}

fn rpc_ok() -> rpc::Status {
    rpc::Status {
        code: tonic::Code::Ok as i32,
        message: String::new(),
        details: Vec::new(),
    }
}

fn rpc_status(code: tonic::Code, message: &str) -> rpc::Status {
    rpc::Status {
        code: code as i32,
        message: message.to_owned(),
        details: Vec::new(),
    }
}
