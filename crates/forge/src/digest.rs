//! Content-addressed SHA-256 digests and ByteStream resource name parsing.

use std::fmt;
use std::io::Read as _;
use std::path::Path;

use sha2::{Digest as _, Sha256};

use crate::proto::re;

/// SHA-256 digest of the empty byte slice.
pub const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// A validated REAPI v2 SHA-256 digest.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DigestKey {
    pub hash: String,
    pub size: u64,
}

impl DigestKey {
    /// Validates and wraps a REAPI `Digest`.
    pub fn from_proto(digest: &re::Digest) -> Result<Self, tonic::Status> {
        Self::parse(&digest.hash, digest.size_bytes)
    }

    /// Validates raw hash + signed byte size.
    pub fn parse(hash: &str, size_bytes: i64) -> Result<Self, tonic::Status> {
        if size_bytes < 0 {
            return Err(tonic::Status::invalid_argument(format!(
                "negative digest size: {size_bytes}"
            )));
        }
        if !is_valid_sha256_hex(hash) {
            return Err(tonic::Status::invalid_argument(format!(
                "invalid SHA-256 digest hash: {hash:?}"
            )));
        }
        Ok(Self {
            hash: hash.to_owned(),
            size: size_bytes as u64,
        })
    }

    /// Parses `<hash>/<size>` as used in CLI arguments and ByteStream paths.
    pub fn parse_slash(spec: &str) -> Result<Self, tonic::Status> {
        let (hash, size) = spec.split_once('/').ok_or_else(|| {
            tonic::Status::invalid_argument(format!("expected <hash>/<size>: {spec}"))
        })?;
        let size_bytes: i64 = size
            .parse()
            .map_err(|_| tonic::Status::invalid_argument(format!("invalid digest size: {size}")))?;
        Self::parse(hash, size_bytes)
    }

    pub fn empty() -> Self {
        Self {
            hash: EMPTY_SHA256.to_owned(),
            size: 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.size == 0 && self.hash == EMPTY_SHA256
    }

    pub fn to_proto(&self) -> re::Digest {
        re::Digest {
            hash: self.hash.clone(),
            size_bytes: self.size as i64,
        }
    }
}

impl fmt::Display for DigestKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.hash, self.size)
    }
}

/// Returns true iff `s` is 64 lowercase hexadecimal ASCII digits.
pub fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Computes the SHA-256 digest of `bytes`.
pub fn hash_bytes(bytes: &[u8]) -> DigestKey {
    let digest = Sha256::digest(bytes);
    DigestKey {
        hash: hex_lower(&digest),
        size: bytes.len() as u64,
    }
}

/// Computes the SHA-256 digest of a file on disk.
pub fn hash_file(path: &Path) -> std::io::Result<DigestKey> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok(DigestKey {
        hash: hex_lower(&hasher.finalize()),
        size: total,
    })
}

/// Encodes raw bytes as lowercase hexadecimal.
pub fn hex_lower(bytes: &[u8]) -> String {
    const LUT: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(LUT[(b >> 4) as usize] as char);
        out.push(LUT[(b & 0x0f) as usize] as char);
    }
    out
}

/// Compression negotiated on a ByteStream resource name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamCompression {
    Identity,
    Zstd,
}

/// Parsed ByteStream Read resource name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadResource {
    pub instance_name: String,
    pub digest: DigestKey,
    pub compression: StreamCompression,
}

/// Parsed ByteStream Write resource name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteResource {
    pub instance_name: String,
    pub uuid: String,
    pub digest: DigestKey,
    pub compression: StreamCompression,
}

/// Parses `[<instance>/]blobs/<hash>/<size>` or
/// `[<instance>/]compressed-blobs/zstd/<hash>/<size>`.
pub fn parse_read_resource(name: &str) -> Result<ReadResource, tonic::Status> {
    let segments: Vec<&str> = name.split('/').collect();
    // Search from the right so an instance name containing slashes works.
    if segments.len() >= 3 && segments[segments.len() - 3] == "blobs" {
        let hash = segments[segments.len() - 2];
        let size: i64 = segments[segments.len() - 1].parse().map_err(|_| {
            tonic::Status::invalid_argument(format!("invalid size in resource_name: {name}"))
        })?;
        let digest = DigestKey::parse(hash, size)?;
        let instance_name = segments[..segments.len() - 3].join("/");
        return Ok(ReadResource {
            instance_name,
            digest,
            compression: StreamCompression::Identity,
        });
    }
    if segments.len() >= 4
        && segments[segments.len() - 4] == "compressed-blobs"
        && segments[segments.len() - 3] == "zstd"
    {
        let hash = segments[segments.len() - 2];
        let size: i64 = segments[segments.len() - 1].parse().map_err(|_| {
            tonic::Status::invalid_argument(format!("invalid size in resource_name: {name}"))
        })?;
        let digest = DigestKey::parse(hash, size)?;
        let instance_name = segments[..segments.len() - 4].join("/");
        return Ok(ReadResource {
            instance_name,
            digest,
            compression: StreamCompression::Zstd,
        });
    }
    Err(tonic::Status::invalid_argument(format!(
        "unsupported ByteStream read resource_name: {name}"
    )))
}

/// Parses `[<instance>/]uploads/<uuid>/blobs/<hash>/<size>[/...]` or
/// `[<instance>/]uploads/<uuid>/compressed-blobs/zstd/<hash>/<size>[/...]`.
pub fn parse_write_resource(name: &str) -> Result<WriteResource, tonic::Status> {
    let segments: Vec<&str> = name.split('/').collect();
    let uploads_idx = segments
        .iter()
        .position(|&s| s == "uploads")
        .ok_or_else(|| {
            tonic::Status::invalid_argument(format!(
                "missing 'uploads' in ByteStream write resource_name: {name}"
            ))
        })?;
    let instance_name = segments[..uploads_idx].join("/");
    let after = &segments[uploads_idx + 1..];
    if after.len() >= 4 && after[1] == "blobs" {
        let uuid = after[0].to_owned();
        let size: i64 = after[3].parse().map_err(|_| {
            tonic::Status::invalid_argument(format!("invalid size in resource_name: {name}"))
        })?;
        let digest = DigestKey::parse(after[2], size)?;
        return Ok(WriteResource {
            instance_name,
            uuid,
            digest,
            compression: StreamCompression::Identity,
        });
    }
    if after.len() >= 5 && after[1] == "compressed-blobs" && after[2] == "zstd" {
        let uuid = after[0].to_owned();
        let size: i64 = after[4].parse().map_err(|_| {
            tonic::Status::invalid_argument(format!("invalid size in resource_name: {name}"))
        })?;
        let digest = DigestKey::parse(after[3], size)?;
        return Ok(WriteResource {
            instance_name,
            uuid,
            digest,
            compression: StreamCompression::Zstd,
        });
    }
    Err(tonic::Status::invalid_argument(format!(
        "unsupported ByteStream write resource_name: {name}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_read_and_write_resources() {
        let h = EMPTY_SHA256;
        let r = parse_read_resource(&format!("main/blobs/{h}/0")).unwrap();
        assert_eq!(r.instance_name, "main");
        assert_eq!(r.digest, DigestKey::empty());
        assert_eq!(r.compression, StreamCompression::Identity);

        let r2 = parse_read_resource(&format!("compressed-blobs/zstd/{h}/123")).unwrap();
        assert_eq!(r2.instance_name, "");
        assert_eq!(r2.digest.size, 123);
        assert_eq!(r2.compression, StreamCompression::Zstd);

        let w = parse_write_resource(&format!("main/uploads/u1/blobs/{h}/42/extra")).unwrap();
        assert_eq!(w.instance_name, "main");
        assert_eq!(w.uuid, "u1");
        assert_eq!(w.digest.size, 42);
        assert_eq!(w.compression, StreamCompression::Identity);

        let w2 = parse_write_resource(&format!("uploads/u2/compressed-blobs/zstd/{h}/99")).unwrap();
        assert_eq!(w2.instance_name, "");
        assert_eq!(w2.uuid, "u2");
        assert_eq!(w2.digest.size, 99);
        assert_eq!(w2.compression, StreamCompression::Zstd);
    }

    #[test]
    fn rejects_invalid_digests() {
        assert!(DigestKey::parse("../etc/passwd", 10).is_err());
        assert!(DigestKey::parse(EMPTY_SHA256, -1).is_err());
        assert!(DigestKey::parse(&EMPTY_SHA256.to_uppercase(), 0).is_err());
    }
}
