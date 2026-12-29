//! UniFFI custom types and bridge projections for `wire`.
//!
//! `ByteKey` carries binary identifiers (`host_id`, `agent`, `input_id`,
//! `review_id`, `token`, blob hashes) across FFI as raw bytes while mapping to
//! value-semantic key types in Swift (`[UInt8]`) and Kotlin (`ByteKey`) so
//! `Map`/`Set` lookups and Compose structural equality work without boxing.

use std::ops::Deref;

use serde::{Deserialize, Serialize};

use crate::{BlobRef, Said, SandboxStop, Wants};

/// A binary identifier or content hash (UUID bytes, SHA-256 hash, pairing token).
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ByteKey(pub Vec<u8>);

impl std::fmt::Debug for ByteKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl ByteKey {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub fn into_vec(self) -> Vec<u8> {
        self.0
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl Deref for ByteKey {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AsRef<[u8]> for ByteKey {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl From<Vec<u8>> for ByteKey {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl From<&[u8]> for ByteKey {
    fn from(bytes: &[u8]) -> Self {
        Self(bytes.to_vec())
    }
}

impl<const N: usize> From<[u8; N]> for ByteKey {
    fn from(bytes: [u8; N]) -> Self {
        Self(bytes.to_vec())
    }
}

impl<const N: usize> From<&[u8; N]> for ByteKey {
    fn from(bytes: &[u8; N]) -> Self {
        Self(bytes.to_vec())
    }
}

impl From<ByteKey> for Vec<u8> {
    fn from(key: ByteKey) -> Self {
        key.0
    }
}

impl PartialEq<Vec<u8>> for ByteKey {
    fn eq(&self, other: &Vec<u8>) -> bool {
        self.0 == *other
    }
}

impl PartialEq<ByteKey> for Vec<u8> {
    fn eq(&self, other: &ByteKey) -> bool {
        *self == other.0
    }
}

impl PartialEq<[u8]> for ByteKey {
    fn eq(&self, other: &[u8]) -> bool {
        self.0.as_slice() == other
    }
}

impl PartialEq<&[u8]> for ByteKey {
    fn eq(&self, other: &&[u8]) -> bool {
        self.0.as_slice() == *other
    }
}

uniffi::custom_type!(ByteKey, Vec<u8>, {
    lower: |key| key.0,
    try_lift: |bytes| Ok(ByteKey(bytes)),
});

/// UniFFI record projection of prost-generated [`BlobRef`] with `ByteKey` hash.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct BlobRefView {
    pub hash: ByteKey,
    pub name: String,
    pub mime: String,
    pub size: u64,
    /// Zero, with the height, for what is not a picture.
    #[uniffi(default = 0)]
    pub width: u32,
    #[uniffi(default = 0)]
    pub height: u32,
}

uniffi::custom_type!(BlobRef, BlobRefView, {
    lower: |blob| BlobRefView {
        hash: ByteKey(blob.hash),
        name: blob.name,
        mime: blob.mime,
        size: blob.size,
        width: blob.width,
        height: blob.height,
    },
    try_lift: |view| Ok(BlobRef {
        hash: view.hash.0,
        name: view.name,
        mime: view.mime,
        size: view.size,
        width: view.width,
        height: view.height,
    }),
});

/// UniFFI enum projection of [`Wants`], lifted to pure-client `AmuxPush.Wants` / `sh.amux.push.Wants`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum WantsData {
    Run {
        command: String,
    },
    Change {
        path: String,
        files: u32,
        created: Option<bool>,
    },
    Use {
        server: String,
        tool: String,
    },
    Question {
        text: String,
    },
    Plan {
        title: String,
    },
    Access {
        reason: String,
    },
    Other {
        server: String,
        text: String,
    },
}

/// UniFFI enum projection of [`Said`], lifted to pure-client `AmuxPush.Said` / `sh.amux.push.Said`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SaidData {
    Ask {
        key: String,
        wants: WantsData,
        why: String,
        more: u32,
    },
    SignedOut,
    UsageLimit {
        resets_at_ms: Option<i64>,
    },
    Failed {
        message: String,
    },
    Died {
        detail: String,
    },
    TerminalFinished {
        terminal: String,
        command: String,
        exit_code: Option<i32>,
        duration_ms: u64,
    },
    SetUpProposed {
        repository: String,
        changes: bool,
    },
    KeyWanted {
        key: String,
        new: bool,
        changes: String,
        command: String,
    },
    SandboxStopped {
        runs_on: String,
        why: SandboxStopData,
    },
}

/// UniFFI enum projection of [`SandboxStop`], as [`SaidData`] is of [`Said`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SandboxStopData {
    Key,
    Plan,
    Refused,
    NeverAnswered,
    Gone,
}

impl From<SandboxStop> for SandboxStopData {
    fn from(why: SandboxStop) -> Self {
        match why {
            SandboxStop::Key => Self::Key,
            SandboxStop::Plan => Self::Plan,
            SandboxStop::Refused => Self::Refused,
            SandboxStop::NeverAnswered => Self::NeverAnswered,
            SandboxStop::Gone => Self::Gone,
        }
    }
}

impl From<SandboxStopData> for SandboxStop {
    fn from(why: SandboxStopData) -> Self {
        match why {
            SandboxStopData::Key => Self::Key,
            SandboxStopData::Plan => Self::Plan,
            SandboxStopData::Refused => Self::Refused,
            SandboxStopData::NeverAnswered => Self::NeverAnswered,
            SandboxStopData::Gone => Self::Gone,
        }
    }
}

impl From<Wants> for WantsData {
    fn from(wants: Wants) -> Self {
        match wants {
            Wants::Run { command } => Self::Run { command },
            Wants::Change {
                path,
                files,
                created,
            } => Self::Change {
                path,
                files,
                created,
            },
            Wants::Use { server, tool } => Self::Use { server, tool },
            Wants::Question { text } => Self::Question { text },
            Wants::Plan { title } => Self::Plan { title },
            Wants::Access { reason } => Self::Access { reason },
            Wants::Other { server, text } => Self::Other { server, text },
        }
    }
}

impl From<WantsData> for Wants {
    fn from(wants: WantsData) -> Self {
        match wants {
            WantsData::Run { command } => Self::Run { command },
            WantsData::Change {
                path,
                files,
                created,
            } => Self::Change {
                path,
                files,
                created,
            },
            WantsData::Use { server, tool } => Self::Use { server, tool },
            WantsData::Question { text } => Self::Question { text },
            WantsData::Plan { title } => Self::Plan { title },
            WantsData::Access { reason } => Self::Access { reason },
            WantsData::Other { server, text } => Self::Other { server, text },
        }
    }
}

uniffi::custom_type!(Said, SaidData, {
    lower: |said| match said {
        Said::Ask { key, wants, why, more } => SaidData::Ask {
            key,
            wants: wants.into(),
            why,
            more,
        },
        Said::SignedOut => SaidData::SignedOut,
        Said::UsageLimit { resets_at_ms } => SaidData::UsageLimit { resets_at_ms },
        Said::Failed { message } => SaidData::Failed { message },
        Said::Died { detail } => SaidData::Died { detail },
        Said::SetUpProposed {
            repository,
            changes,
        } => SaidData::SetUpProposed {
            repository,
            changes,
        },
        Said::KeyWanted {
            key,
            new,
            changes,
            command,
        } => SaidData::KeyWanted {
            key,
            new,
            changes,
            command,
        },
        Said::SandboxStopped { runs_on, why } => SaidData::SandboxStopped {
            runs_on,
            why: why.into(),
        },
        Said::TerminalFinished {
            terminal,
            command,
            exit_code,
            duration_ms,
        } => SaidData::TerminalFinished {
            terminal,
            command,
            exit_code,
            duration_ms,
        },
    },
    try_lift: |data| Ok(match data {
        SaidData::Ask { key, wants, why, more } => Said::Ask {
            key,
            wants: wants.into(),
            why,
            more,
        },
        SaidData::SignedOut => Said::SignedOut,
        SaidData::UsageLimit { resets_at_ms } => Said::UsageLimit { resets_at_ms },
        SaidData::Failed { message } => Said::Failed { message },
        SaidData::Died { detail } => Said::Died { detail },
        SaidData::SetUpProposed {
            repository,
            changes,
        } => Said::SetUpProposed {
            repository,
            changes,
        },
        SaidData::KeyWanted {
            key,
            new,
            changes,
            command,
        } => Said::KeyWanted {
            key,
            new,
            changes,
            command,
        },
        SaidData::SandboxStopped { runs_on, why } => Said::SandboxStopped {
            runs_on,
            why: why.into(),
        },
        SaidData::TerminalFinished {
            terminal,
            command,
            exit_code,
            duration_ms,
        } => Said::TerminalFinished {
            terminal,
            command,
            exit_code,
            duration_ms,
        },
    }),
});
