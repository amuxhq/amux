//! Outbound REAPI v2 gRPC client used by `proxy` mode to forward Linux actions
//! and sync missing blobs with an upstream `forge server` (e.g. `nova:50051`).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_util::stream;
use prost::Message as _;
use tokio::sync::Semaphore;
use tonic::transport::{Channel, Endpoint};

use crate::cas::LocalCas;
use crate::digest::DigestKey;
use crate::proto::{bytestream, longrunning, re};

const MAX_GRPC_MSG_BYTES: usize = 64 * 1024 * 1024;
const BATCH_THRESHOLD_BYTES: u64 = 2 * 1024 * 1024;
const BATCH_MAX_TOTAL_BYTES: u64 = 3 * 1024 * 1024;
const CHUNK_SIZE: usize = 512 * 1024;

/// Outbound gRPC client to an upstream REAPI v2 server (`nova:50051`).
///
/// Connections are established lazily so starting `forge proxy` while
/// offline never blocks or fails; individual RPCs fail cleanly with
/// `Status::unavailable` when the upstream is unreachable.
pub struct UpstreamClient {
    channel: Channel,
    instance_name: String,
    os_family: String,
    sem: Arc<Semaphore>,
    outputs: Mutex<Outputs>,
}

/// The outputs Buck2 was told of that upstream holds.
struct Outputs {
    /// When Buck2 last asked or was told about each.
    last: HashMap<DigestKey, Instant>,
    pruned: Instant,
}

/// How long an output nobody asks about is remembered. A running Buck2 asks
/// about each blob it relies on many times a day (docs/BUILD.md).
const OUTPUT_MEMORY: Duration = Duration::from_secs(24 * 60 * 60);

impl UpstreamClient {
    pub fn connect_lazy(
        uri: &str,
        instance_name: String,
        os_family: String,
        max_concurrency: usize,
    ) -> anyhow::Result<Arc<Self>> {
        let endpoint = Endpoint::from_shared(uri.to_owned())?
            .connect_timeout(Duration::from_secs(3))
            .tcp_nodelay(true)
            .http2_keep_alive_interval(Duration::from_secs(30))
            .keep_alive_timeout(Duration::from_secs(10))
            .initial_connection_window_size(16 * 1024 * 1024)
            .initial_stream_window_size(4 * 1024 * 1024);
        let channel = endpoint.connect_lazy();
        Ok(Arc::new(Self {
            channel,
            instance_name,
            os_family,
            sem: Arc::new(Semaphore::new(max_concurrency.max(1))),
            outputs: Mutex::new(Outputs {
                last: HashMap::new(),
                pruned: Instant::now(),
            }),
        }))
    }

    pub fn os_family(&self) -> &str {
        &self.os_family
    }

    fn cas_client(
        &self,
    ) -> re::content_addressable_storage_client::ContentAddressableStorageClient<Channel> {
        re::content_addressable_storage_client::ContentAddressableStorageClient::new(
            self.channel.clone(),
        )
        .max_decoding_message_size(MAX_GRPC_MSG_BYTES)
        .max_encoding_message_size(MAX_GRPC_MSG_BYTES)
    }

    fn ac_client(&self) -> re::action_cache_client::ActionCacheClient<Channel> {
        re::action_cache_client::ActionCacheClient::new(self.channel.clone())
            .max_decoding_message_size(MAX_GRPC_MSG_BYTES)
            .max_encoding_message_size(MAX_GRPC_MSG_BYTES)
    }

    fn exec_client(&self) -> re::execution_client::ExecutionClient<Channel> {
        re::execution_client::ExecutionClient::new(self.channel.clone())
            .max_decoding_message_size(MAX_GRPC_MSG_BYTES)
            .max_encoding_message_size(MAX_GRPC_MSG_BYTES)
    }

    fn bs_client(&self) -> bytestream::byte_stream_client::ByteStreamClient<Channel> {
        bytestream::byte_stream_client::ByteStreamClient::new(self.channel.clone())
            .max_decoding_message_size(MAX_GRPC_MSG_BYTES)
            .max_encoding_message_size(MAX_GRPC_MSG_BYTES)
    }

    /// Queries the upstream Action Cache. Returns `Ok(None)` on `NotFound`.
    pub async fn get_action_result(
        &self,
        action_digest: &DigestKey,
    ) -> Result<Option<re::ActionResult>, tonic::Status> {
        let _permit = self.sem.acquire().await.expect("upstream semaphore");
        let req = re::GetActionResultRequest {
            instance_name: self.instance_name.clone(),
            action_digest: Some(action_digest.to_proto()),
            ..Default::default()
        };
        match self.ac_client().get_action_result(req).await {
            Ok(resp) => Ok(Some(resp.into_inner())),
            Err(status) if status.code() == tonic::Code::NotFound => Ok(None),
            Err(status) => Err(status),
        }
    }

    /// Returns the subset of `digests` that the upstream CAS does not hold.
    pub async fn find_missing_blobs(
        &self,
        digests: &[DigestKey],
    ) -> Result<HashSet<DigestKey>, tonic::Status> {
        let mut missing = HashSet::new();
        for chunk in digests.chunks(1000) {
            let _permit = self.sem.acquire().await.expect("upstream semaphore");
            let req = re::FindMissingBlobsRequest {
                instance_name: self.instance_name.clone(),
                blob_digests: chunk.iter().map(DigestKey::to_proto).collect(),
                digest_function: re::digest_function::Value::Sha256 as i32,
            };
            let resp = self
                .cas_client()
                .find_missing_blobs(req)
                .await?
                .into_inner();
            for d in resp.missing_blob_digests {
                if let Ok(key) = DigestKey::from_proto(&d) {
                    missing.insert(key);
                }
            }
        }
        Ok(missing)
    }

    /// Remembers that Buck2 is being told upstream holds `digests`.
    pub fn announce(&self, digests: Vec<DigestKey>) {
        let now = Instant::now();
        let mut outputs = self.outputs.lock().expect("upstream outputs lock");
        if now.duration_since(outputs.pruned) > OUTPUT_MEMORY / 24 {
            outputs
                .last
                .retain(|_, last| now.duration_since(*last) < OUTPUT_MEMORY);
            outputs.pruned = now;
        }
        outputs
            .last
            .extend(digests.into_iter().map(|digest| (digest, now)));
    }

    /// Which of `digests`, absent here, Buck2 has to upload: all but the
    /// outputs it was told upstream holds, as long as upstream still does.
    /// Only those are asked about, so a build that needs nothing of
    /// upstream's neither waits for it nor needs it reachable, and asking
    /// keeps them from being evicted there.
    pub async fn absent(&self, digests: Vec<DigestKey>) -> Result<Vec<DigestKey>, tonic::Status> {
        let (announced, mut absent): (Vec<_>, Vec<_>) = {
            let outputs = self.outputs.lock().expect("upstream outputs lock");
            digests
                .into_iter()
                .partition(|d| outputs.last.contains_key(d))
        };
        if announced.is_empty() {
            return Ok(absent);
        }
        let lost = self.find_missing_blobs(&announced).await?;
        let now = Instant::now();
        let mut outputs = self.outputs.lock().expect("upstream outputs lock");
        for digest in announced {
            if lost.contains(&digest) {
                outputs.last.remove(&digest);
                absent.push(digest);
            } else {
                outputs.last.insert(digest, now);
            }
        }
        Ok(absent)
    }

    /// Downloads a blob from upstream CAS and stores it in `local_cas`.
    /// Returns `Ok(false)` if upstream reports `NotFound`.
    pub async fn fetch_blob(
        &self,
        digest: &DigestKey,
        local_cas: &Arc<LocalCas>,
    ) -> Result<bool, tonic::Status> {
        if digest.is_empty() || local_cas.contains(digest) {
            return Ok(true);
        }
        let _permit = self.sem.acquire().await.expect("upstream semaphore");
        if digest.size <= BATCH_THRESHOLD_BYTES {
            let req = re::BatchReadBlobsRequest {
                instance_name: self.instance_name.clone(),
                digests: vec![digest.to_proto()],
                acceptable_compressors: vec![re::compressor::Value::Identity as i32],
                digest_function: re::digest_function::Value::Sha256 as i32,
            };
            let resp = self.cas_client().batch_read_blobs(req).await?.into_inner();
            if let Some(entry) = resp.responses.into_iter().next() {
                let code = entry.status.as_ref().map(|s| s.code).unwrap_or(0);
                if code == tonic::Code::NotFound as i32 {
                    return Ok(false);
                }
                if code != 0 {
                    let msg = entry.status.map(|s| s.message).unwrap_or_default();
                    return Err(tonic::Status::new(tonic::Code::from_i32(code), msg));
                }
                let data = maybe_decompress(entry.data, entry.compressor)?;
                let cas = Arc::clone(local_cas);
                let d = digest.clone();
                tokio::task::spawn_blocking(move || cas.put_bytes_verified(&d, &data))
                    .await
                    .map_err(|e| tonic::Status::internal(e.to_string()))?
                    .map_err(|e| tonic::Status::internal(e.to_string()))?;
                return Ok(true);
            }
            return Ok(false);
        }

        // Large blob: stream via ByteStream Read (zstd compressed over tailnet).
        let resource_name = if self.instance_name.is_empty() {
            format!("compressed-blobs/zstd/{}/{}", digest.hash, digest.size)
        } else {
            format!(
                "{}/compressed-blobs/zstd/{}/{}",
                self.instance_name, digest.hash, digest.size
            )
        };
        let req = bytestream::ReadRequest {
            resource_name,
            read_offset: 0,
            read_limit: 0,
        };
        let mut stream = match self.bs_client().read(req).await {
            Ok(resp) => resp.into_inner(),
            Err(status) if status.code() == tonic::Code::NotFound => return Ok(false),
            Err(status) => return Err(status),
        };
        let mut compressed = Vec::new();
        while let Some(chunk) = stream.message().await? {
            compressed.extend_from_slice(&chunk.data);
        }
        let cas = Arc::clone(local_cas);
        let d = digest.clone();
        tokio::task::spawn_blocking(move || -> Result<(), tonic::Status> {
            let decoded = zstd::stream::decode_all(compressed.as_slice())
                .map_err(|e| tonic::Status::internal(format!("zstd decode: {e}")))?;
            cas.put_bytes_verified(&d, &decoded)
                .map_err(|e| tonic::Status::internal(e.to_string()))
        })
        .await
        .map_err(|e| tonic::Status::internal(e.to_string()))??;
        Ok(true)
    }

    /// Uploads all local blobs in `digests` that upstream is missing.
    pub async fn sync_missing_to_upstream(
        &self,
        digests: &[DigestKey],
        local_cas: &Arc<LocalCas>,
    ) -> Result<(), tonic::Status> {
        if digests.is_empty() {
            return Ok(());
        }
        let missing = self.find_missing_blobs(digests).await?;
        if missing.is_empty() {
            return Ok(());
        }
        let mut small = Vec::new();
        let mut large = Vec::new();
        for d in missing {
            if d.is_empty() {
                continue;
            }
            if d.size <= BATCH_THRESHOLD_BYTES {
                small.push(d);
            } else {
                large.push(d);
            }
        }

        // Batch small blobs together up to BATCH_MAX_TOTAL_BYTES.
        let mut batch_reqs = Vec::new();
        let mut batch_bytes = 0u64;
        for d in small {
            let cas = Arc::clone(local_cas);
            let dc = d.clone();
            let Some(data) = tokio::task::spawn_blocking(move || cas.get_bytes(&dc))
                .await
                .map_err(|e| tonic::Status::internal(e.to_string()))?
                .map_err(|e| tonic::Status::internal(e.to_string()))?
            else {
                continue;
            };
            if batch_bytes + d.size > BATCH_MAX_TOTAL_BYTES && !batch_reqs.is_empty() {
                self.flush_batch_upload(std::mem::take(&mut batch_reqs))
                    .await?;
                batch_bytes = 0;
            }
            batch_bytes += d.size;
            batch_reqs.push(re::batch_update_blobs_request::Request {
                digest: Some(d.to_proto()),
                data: data.to_vec(),
                compressor: re::compressor::Value::Identity as i32,
            });
        }
        if !batch_reqs.is_empty() {
            self.flush_batch_upload(batch_reqs).await?;
        }

        // Upload large blobs concurrently (bounded by semaphore) via zstd ByteStream.
        let mut handles = Vec::new();
        for d in large {
            let channel = self.channel.clone();
            let instance_name = self.instance_name.clone();
            let sem = Arc::clone(&self.sem);
            let cas = Arc::clone(local_cas);
            handles.push(tokio::spawn(async move {
                let _permit = sem.acquire().await.expect("upstream semaphore");
                upload_large_blob(channel, &instance_name, &d, &cas).await
            }));
        }
        for handle in handles {
            handle
                .await
                .map_err(|e| tonic::Status::internal(e.to_string()))??;
        }
        Ok(())
    }

    async fn flush_batch_upload(
        &self,
        requests: Vec<re::batch_update_blobs_request::Request>,
    ) -> Result<(), tonic::Status> {
        let _permit = self.sem.acquire().await.expect("upstream semaphore");
        let req = re::BatchUpdateBlobsRequest {
            instance_name: self.instance_name.clone(),
            requests,
            digest_function: re::digest_function::Value::Sha256 as i32,
        };
        let resp = self
            .cas_client()
            .batch_update_blobs(req)
            .await?
            .into_inner();
        for r in resp.responses {
            if let Some(st) = r.status
                && st.code != 0
            {
                return Err(tonic::Status::new(
                    tonic::Code::from_i32(st.code),
                    format!("upstream BatchUpdateBlobs failed: {}", st.message),
                ));
            }
        }
        Ok(())
    }

    /// Forwards an `ExecuteRequest` to the upstream server and returns its `Operation` stream.
    pub async fn execute(
        &self,
        mut req: re::ExecuteRequest,
    ) -> Result<tonic::Streaming<longrunning::Operation>, tonic::Status> {
        req.instance_name = self.instance_name.clone();
        Ok(self.exec_client().execute(req).await?.into_inner())
    }
}

async fn upload_large_blob(
    channel: Channel,
    instance_name: &str,
    digest: &DigestKey,
    local_cas: &Arc<LocalCas>,
) -> Result<(), tonic::Status> {
    let cas = Arc::clone(local_cas);
    let d = digest.clone();
    let compressed: Bytes = tokio::task::spawn_blocking(move || -> Result<Bytes, tonic::Status> {
        let Some(raw) = cas
            .get_bytes(&d)
            .map_err(|e| tonic::Status::internal(e.to_string()))?
        else {
            return Err(tonic::Status::not_found(format!(
                "local blob {d} vanished before upload"
            )));
        };
        let comp = zstd::bulk::compress(&raw, 3)
            .map_err(|e| tonic::Status::internal(format!("zstd compress: {e}")))?;
        Ok(Bytes::from(comp))
    })
    .await
    .map_err(|e| tonic::Status::internal(e.to_string()))??;

    let upload_id = uuid::Uuid::new_v4();
    let resource_name = if instance_name.is_empty() {
        format!(
            "uploads/{upload_id}/compressed-blobs/zstd/{}/{}",
            digest.hash, digest.size
        )
    } else {
        format!(
            "{instance_name}/uploads/{upload_id}/compressed-blobs/zstd/{}/{}",
            digest.hash, digest.size
        )
    };

    let mut chunks = Vec::new();
    let total = compressed.len();
    let mut offset = 0usize;
    while offset < total || chunks.is_empty() {
        let end = (offset + CHUNK_SIZE).min(total);
        let finish_write = end == total;
        chunks.push(bytestream::WriteRequest {
            resource_name: if offset == 0 {
                resource_name.clone()
            } else {
                String::new()
            },
            write_offset: offset as i64,
            finish_write,
            data: compressed.slice(offset..end).to_vec(),
        });
        offset = end;
        if finish_write {
            break;
        }
    }

    let mut client = bytestream::byte_stream_client::ByteStreamClient::new(channel)
        .max_decoding_message_size(MAX_GRPC_MSG_BYTES)
        .max_encoding_message_size(MAX_GRPC_MSG_BYTES);
    client.write(stream::iter(chunks)).await?;
    Ok(())
}

/// Collects every digest in `action_digest` + `command_digest` + the recursive
/// `input_root_digest` tree that exists locally in `local_cas`.
pub fn collect_local_action_inputs(
    action_digest: &DigestKey,
    action: &re::Action,
    local_cas: &LocalCas,
) -> Vec<DigestKey> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |key: DigestKey| -> bool {
        if !key.is_empty() && seen.insert(key.clone()) {
            out.push(key);
            true
        } else {
            false
        }
    };
    push(action_digest.clone());
    if let Some(cmd) = action.command_digest.as_ref()
        && let Ok(key) = DigestKey::from_proto(cmd)
    {
        push(key);
    }
    if let Some(root) = action.input_root_digest.as_ref()
        && let Ok(root_key) = DigestKey::from_proto(root)
    {
        let mut stack = vec![root_key];
        while let Some(dir_key) = stack.pop() {
            if !push(dir_key.clone()) {
                continue;
            }
            let Ok(Some(bytes)) = local_cas.get_bytes(&dir_key) else {
                continue;
            };
            let Ok(dir) = re::Directory::decode(bytes.as_ref()) else {
                continue;
            };
            for file in dir.files {
                if let Some(fd) = file.digest
                    && let Ok(fk) = DigestKey::from_proto(&fd)
                {
                    push(fk);
                }
            }
            for sub in dir.directories {
                if let Some(sd) = sub.digest
                    && let Ok(sk) = DigestKey::from_proto(&sd)
                {
                    stack.push(sk);
                }
            }
        }
    }
    out
}

fn maybe_decompress(data: Vec<u8>, compressor: i32) -> Result<Vec<u8>, tonic::Status> {
    if compressor == re::compressor::Value::Zstd as i32 {
        zstd::stream::decode_all(data.as_slice())
            .map_err(|e| tonic::Status::internal(format!("zstd decode: {e}")))
    } else {
        Ok(data)
    }
}
