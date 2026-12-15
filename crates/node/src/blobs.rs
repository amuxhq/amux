//! Blobs: content-addressed bytes whose only home is their agent's
//! directory, `agents/<id>/blobs/<sha256>` for an own agent and
//! `replicas/<host>/agents/<id>/blobs/<sha256>` for a peer's. There is no
//! table: name, mime and size ride on the attachment that references a
//! blob, and a blob lives and dies with its directory.
//!
//! PutBlob writes a person's attachment into the agent's directory before
//! the input that references it is handed over. The agent process writes
//! its own: images the model read, and its catalogue, whose hash its
//! snapshot names. GetBlob reads a file for a client, and for a peer's
//! agent keeps the origin's exact bytes, so a catalogue with fields this
//! daemon does not know keeps its hash.

use std::future::Future;
use std::io::{self, Read as _, Seek as _};
use std::ops::Range;
use std::path::{Path, PathBuf};

use daemon_core::payload::{BlobRefusal, CallError, ClientRequest, JobResult, Response};
use sha2::{Digest as _, Sha256};
use store::StoreError;
use wire::{BlobRef, ErrorCode, GetBlobRequest, GetBlobResponse, PutBlobRequest, PutBlobResponse};

use crate::HostId;
use crate::api::Caller;
use crate::changes::own_agent;
use crate::handle::Host;
use crate::install::REPLICAS;
use crate::runtime::ProfileRuntime;

#[derive(Debug, thiserror::Error)]
pub enum BlobError {
    #[error("no agent with that id")]
    NoAgent,
    #[error("a blob is written only into an agent this host runs")]
    NotOwn,
    #[error("a blob hash is 32 bytes, not {0}")]
    BadHash(usize),
    #[error(
        "{name} is {size} bytes, over the {} MB limit for an attachment",
        wire::ATTACHMENT_SIZE_LIMIT / (1024 * 1024)
    )]
    TooLarge { name: String, size: usize },
    #[error("the agent holds no blob {0}")]
    NoBlob(String),
    /// Writing failed, most often because the disk is full. Nothing is
    /// left behind.
    #[error("writing the blob: {0}")]
    Write(io::Error),
    #[error("reading the blob: {0}")]
    Read(io::Error),
    #[error("the bytes a peer sent are not the blob {0}")]
    Mismatch(String),
    /// A file of another host's agent this node has not fetched yet, and
    /// that host could not be asked for it: nothing left this host.
    #[error("{}", .0.message)]
    Unreached(wire::Error),
    /// The agent's host was asked for the file and refused, or stopped
    /// answering: its own words, or the uncertainty.
    #[error("{}", .0.message)]
    Owner(wire::Error),
    #[error("the store: {0}")]
    Store(#[from] StoreError),
    #[error("the daemon core: {0}")]
    Core(String),
}

impl BlobError {
    pub fn to_wire(&self) -> wire::Error {
        let code = match self {
            Self::NoAgent | Self::NoBlob(_) => ErrorCode::NotFound,
            Self::NotOwn => ErrorCode::FailedPrecondition,
            Self::BadHash(_) => ErrorCode::InvalidArgument,
            Self::TooLarge { .. } => ErrorCode::ResourceExhausted,
            Self::Write(error) if is_full(error) => ErrorCode::ResourceExhausted,
            Self::Write(_) | Self::Read(_) | Self::Mismatch(_) | Self::Store(_) | Self::Core(_) => {
                ErrorCode::Internal
            }
            Self::Unreached(error) | Self::Owner(error) => return error.clone(),
        };
        wire::Error {
            code: code as i32,
            message: self.to_string(),
            details: Vec::new(),
        }
    }
}

/// Refuses an attachment over [`wire::ATTACHMENT_SIZE_LIMIT`], naming the
/// limit. Clients check first; this is the daemon's own word on it, before
/// the bytes go anywhere.
pub(crate) fn within_limit(request: &PutBlobRequest) -> Result<(), BlobError> {
    if request.bytes.len() > wire::ATTACHMENT_SIZE_LIMIT {
        return Err(BlobError::TooLarge {
            name: if request.name.is_empty() {
                "the attachment".to_owned()
            } else {
                request.name.clone()
            },
            size: request.bytes.len(),
        });
    }
    Ok(())
}

fn is_full(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    )
}

/// An answer no blob call has: none at all once the core has stopped.
fn answered_with(answer: Option<Response>) -> BlobError {
    BlobError::Core(match answer {
        None => "the profile is no longer running".to_owned(),
        Some(answer) => format!("a blob call was answered with {answer:?}"),
    })
}

/// AgentService.PutBlob: writes an attachment `caller` gives one of this
/// host's agents into the agent's directory and answers its reference.
pub async fn put(
    host: &impl Host,
    caller: &Caller,
    request: PutBlobRequest,
) -> Result<PutBlobResponse, wire::Error> {
    // The owner holds the limit, whoever carried the bytes here: refused
    // before anything is looked up, in the limit's own words.
    within_limit(&request).map_err(|error| error.to_wire())?;
    let row = own_agent(host, &request.agent_id).await?;
    caller.person_or_parent(&row, "an agent adds files only to its own children")?;
    let blob = write(host, request)
        .await
        .map_err(|error| error.to_wire())?;
    Ok(PutBlobResponse { blob: Some(blob) })
}

/// Writes the attachment; the same bytes twice are one file.
pub(crate) async fn write(
    host: &impl Host,
    mut request: PutBlobRequest,
) -> Result<BlobRef, BlobError> {
    within_limit(&request)?;
    let bytes = std::mem::take(&mut request.bytes);
    let hash = Sha256::digest(&bytes).to_vec();
    let put = ClientRequest::PutBlob {
        request,
        hash,
        bytes,
    };
    match host.ask(put).await? {
        Some(Response::Written(blob)) => Ok(blob),
        other => Err(answered_with(other)),
    }
}

/// The bytes of a file this host holds for an agent, its own or a copy.
pub async fn get(host: &impl Host, request: GetBlobRequest) -> Result<GetBlobResponse, BlobError> {
    let asked = ClientRequest::GetBlob(request);
    match host.ask(asked).await? {
        Some(Response::Bytes(bytes)) => Ok(GetBlobResponse { bytes }),
        other => Err(answered_with(other)),
    }
}

impl From<CallError> for BlobError {
    /// Why the core ended a blob call without doing it.
    fn from(error: CallError) -> Self {
        match error {
            CallError::NoAgent => BlobError::NoAgent,
            CallError::NoBlob(hash) => BlobError::NoBlob(hash),
            CallError::Blob(refusal) => match refusal {
                BlobRefusal::NotOwn => BlobError::NotOwn,
                BlobRefusal::BadHash(len) => BlobError::BadHash(len),
                BlobRefusal::TooLarge { name, size } => BlobError::TooLarge {
                    name,
                    size: usize::try_from(size).unwrap_or(usize::MAX),
                },
                BlobRefusal::Write { full, words } => BlobError::Write(if full {
                    io::Error::new(io::ErrorKind::StorageFull, words)
                } else {
                    io::Error::other(words)
                }),
                BlobRefusal::Read(words) => BlobError::Read(io::Error::other(words)),
            },
            CallError::Store(words) => BlobError::Core(words),
            other => BlobError::Core(format!("{other:?}")),
        }
    }
}

/// A host that can ask another for a file: what reading a blob asks of it
/// beside its core.
pub trait Fetches: Host {
    /// The bytes of the file `hash` names in one of `owner`'s agents'
    /// directories. The caller checks them against the hash.
    fn fetch_blob(
        &self,
        owner: HostId,
        agent_id: &[u8],
        hash: &[u8],
    ) -> impl Future<Output = Result<Vec<u8>, BlobError>>;
}

impl Fetches for ProfileRuntime {
    async fn fetch_blob(
        &self,
        owner: HostId,
        agent_id: &[u8],
        hash: &[u8],
    ) -> Result<Vec<u8>, BlobError> {
        self.peer_blob(owner, agent_id, hash).await
    }
}

/// A file a conversation this node holds references: read from the agent's
/// directory here, own or copy. A file of another host's agent that this
/// node has not fetched yet is the copy filling itself: this node asks that
/// host's peer service for it as itself, so the reader's call is never passed
/// on, checks the bytes against the hash they are named by, and keeps them
/// for the next reader.
pub async fn read(host: &impl Fetches, request: GetBlobRequest) -> Result<Vec<u8>, BlobError> {
    match get(host, request.clone()).await {
        Err(BlobError::NoBlob(_)) => {}
        held => return Ok(held?.bytes),
    }
    let GetBlobRequest { agent_id, hash } = request;
    let by_id = agent_id.clone();
    let owner = host
        .read(move |store| store.agent_by_id(&by_id))
        .await?
        .filter(|row| row.agent.host != host.id().as_bytes())
        .and_then(|row| HostId::from_slice(&row.agent.host).ok())
        .ok_or_else(|| BlobError::NoBlob(hex(&hash)))?;
    let bytes = host.fetch_blob(owner, &agent_id, &hash).await?;
    keep(host, &agent_id, &hash, &bytes).await?;
    Ok(bytes)
}

/// Keeps the bytes of a replica's blob its origin sent, once they are shown
/// to be the blob.
async fn keep(
    host: &impl Host,
    agent_id: &[u8],
    hash: &[u8],
    bytes: &[u8],
) -> Result<(), BlobError> {
    if Sha256::digest(bytes)[..] != *hash {
        return Err(BlobError::Mismatch(hex(hash)));
    }
    let keep = ClientRequest::KeepBlob {
        agent_id: agent_id.to_vec(),
        hash: hash.to_vec(),
        bytes: bytes.to_vec(),
    };
    host.ask(keep).await?;
    Ok(())
}

impl ProfileRuntime {
    /// [`put`], for a caller this node itself is.
    pub async fn put_blob(&self, request: PutBlobRequest) -> Result<BlobRef, BlobError> {
        write(self, request).await
    }

    /// [`get`], for a caller this node itself is.
    pub async fn get_blob(&self, request: GetBlobRequest) -> Result<GetBlobResponse, BlobError> {
        get(self, request).await
    }

    /// As [`read`] does.
    pub(crate) async fn read_through_blob(
        &self,
        agent_id: &[u8],
        hash: &[u8],
    ) -> Result<Vec<u8>, BlobError> {
        let request = GetBlobRequest {
            agent_id: agent_id.to_vec(),
            hash: hash.to_vec(),
        };
        read(self, request).await
    }

    /// As [`keep`] does.
    pub async fn keep_replica_blob(
        &self,
        agent_id: &[u8],
        hash: &[u8],
        bytes: &[u8],
    ) -> Result<(), BlobError> {
        keep(self, agent_id, hash, bytes).await
    }

    /// A blob file was read: a replica's counts as used now.
    pub(crate) fn read_blob(&self, path: &Path) {
        if path.starts_with(self.dir().join(REPLICAS))
            && let Some(blobs) = self.replica_blobs.lock().unwrap().as_mut()
        {
            blobs.touch(path, self.clock_now());
        }
    }

    /// A blob file was written: a replica's is indexed for the sweep.
    pub(crate) fn kept_blob(&self, path: PathBuf, size: u64) {
        if path.starts_with(self.dir().join(REPLICAS))
            && let Some(blobs) = self.replica_blobs.lock().unwrap().as_mut()
        {
            blobs.insert(path, size, self.clock_now());
        }
    }
}

/// The bytes of the blob file at `path` in `range`, whole.
pub fn read_file(path: &Path, range: Range<u64>) -> Result<Vec<u8>, CallError> {
    let name = || {
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let failed = |error: io::Error| match error.kind() {
        io::ErrorKind::NotFound => CallError::NoBlob(name()),
        _ => CallError::Blob(BlobRefusal::Read(error.to_string())),
    };
    let size = std::fs::metadata(path).map_err(failed)?.len();
    let wanted = range.end.min(size).saturating_sub(range.start);
    if wanted > wire::ATTACHMENT_SIZE_LIMIT as u64 {
        return Err(CallError::Blob(BlobRefusal::TooLarge {
            name: name(),
            size: wanted,
        }));
    }
    let read = || {
        let mut file = std::fs::File::open(path)?;
        file.seek(io::SeekFrom::Start(range.start))?;
        let mut bytes = Vec::with_capacity(usize::try_from(wanted).unwrap_or(0));
        file.take(wanted).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    read().map_err(failed)
}

/// The job a put ends with: the file written, or why it was not.
pub fn kept(dir: &Path, hash: &[u8], bytes: &[u8]) -> JobResult {
    match write_blob(dir, hash, bytes) {
        Ok(()) => JobResult::Done,
        // The core tells a full drive apart by the code.
        Err(error) => {
            let message = error.to_string();
            JobResult::Refused(wire::Error {
                code: BlobError::Write(error).to_wire().code,
                message,
                details: Vec::new(),
            })
        }
    }
}

/// Writes `<dir>/<hex>` all at once ([`os::fs::replace_atomically`]), so a
/// reader sees the whole file or none; the name is the content's hash, so
/// two writers are safe. A failed write leaves no temporary file.
pub fn write_blob(dir: &Path, hash: &[u8], bytes: &[u8]) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(hex(hash));
    if std::fs::metadata(&path).is_ok_and(|meta| meta.is_file()) {
        return Ok(());
    }
    os::fs::replace_atomically(&path, bytes)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}
