//! How an input's protocol messages are written where inputs are recorded:
//! raw encoded protobuf bytes on binary serializers (`postcard`, used by
//! `core-ring` and checkpoints) and hex strings on human-readable serializers
//! (such as JSON). Each payload is marked as what it is on its way out, so a
//! dump's redaction redacts a message as that message and leaves an id alone.

use std::fmt;
use std::sync::Arc;

use serde::de::{self, Error as _, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use store::AgentKey;

use crate::redact::{Opaque, write_opaque, write_opaque_bytes};

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(DIGITS[usize::from(byte >> 4)] as char);
        text.push(DIGITS[usize::from(byte & 0xf)] as char);
    }
    text
}

fn unhex<E: de::Error>(text: &str) -> Result<Vec<u8>, E> {
    fn digit<E: de::Error>(byte: u8) -> Result<u8, E> {
        match byte {
            b'0'..=b'9' => Ok(byte - b'0'),
            b'a'..=b'f' => Ok(byte - b'a' + 10),
            _ => Err(E::custom("not a hex digit")),
        }
    }
    if !text.len().is_multiple_of(2) {
        return Err(E::custom("an odd number of hex digits"));
    }
    text.as_bytes()
        .chunks(2)
        .map(|pair| Ok(digit::<E>(pair[0])? << 4 | digit::<E>(pair[1])?))
        .collect()
}

struct RawBytes(Vec<u8>);

impl<'de> Deserialize<'de> for RawBytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BytesVisitor;
        impl<'de> Visitor<'de> for BytesVisitor {
            type Value = RawBytes;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a byte buffer")
            }

            fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                Ok(RawBytes(v.to_vec()))
            }

            fn visit_byte_buf<E: de::Error>(self, v: Vec<u8>) -> Result<Self::Value, E> {
                Ok(RawBytes(v))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut bytes = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(byte) = seq.next_element()? {
                    bytes.push(byte);
                }
                Ok(RawBytes(bytes))
            }
        }
        deserializer.deserialize_byte_buf(BytesVisitor)
    }
}

fn read_bytes<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
    if from.is_human_readable() {
        unhex::<D::Error>(&String::deserialize(from)?)
    } else {
        Ok(RawBytes::deserialize(from)?.0)
    }
}

fn read_opt_bytes<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Vec<u8>>, D::Error> {
    if from.is_human_readable() {
        Option::<String>::deserialize(from)?
            .map(|text| unhex::<D::Error>(&text))
            .transpose()
    } else {
        Ok(Option::<RawBytes>::deserialize(from)?.map(|raw| raw.0))
    }
}

/// A message as its marked raw protobuf bytes (binary) or marked hex (text).
struct Encoded<'a, T>(&'a T);

impl<T: prost::Message + prost::Name> Serialize for Encoded<'_, T> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let bytes = self.0.encode_to_vec();
        let what = Opaque::Message(T::PACKAGE, T::NAME);
        if to.is_human_readable() {
            write_opaque(what, &hex(&bytes), to)
        } else {
            write_opaque_bytes(what, &bytes, to)
        }
    }
}

/// An id's bytes, marked to be kept as they are.
struct Id<'a>(&'a [u8]);

impl Serialize for Id<'_> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        if to.is_human_readable() {
            write_opaque(Opaque::Verbatim, &hex(self.0), to)
        } else {
            write_opaque_bytes(Opaque::Verbatim, self.0, to)
        }
    }
}

/// A blob's hash: the hash of a person's file, which a dump writes as an
/// alias.
pub(crate) mod hash {
    use super::*;

    pub(crate) fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        if to.is_human_readable() {
            write_opaque(Opaque::Hash, &hex(bytes), to)
        } else {
            write_opaque_bytes(Opaque::Hash, bytes, to)
        }
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        read_bytes(from)
    }
}

/// What a pairing code carries. A code can go on working after a report was
/// written, so a report's copy of it is zeros, and printing one says nothing.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Secret(pub Vec<u8>);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret")
    }
}

impl Serialize for Secret {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        if to.is_human_readable() {
            write_opaque(Opaque::Secret, &hex(&self.0), to)
        } else {
            write_opaque_bytes(Opaque::Secret, &self.0, to)
        }
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Secret, D::Error> {
        read_bytes(from).map(Secret)
    }
}

/// Bytes the core only sizes and hands on, such as an upload's: recorded
/// as their length, so a blob is not copied into the ring beside the file
/// a job writes, and read back as that many zero bytes. The step depends
/// on the length and the hash, which travel beside, and a replay carries
/// out no job.
pub(crate) mod sized {
    use super::*;

    pub(crate) fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_u64(bytes.len() as u64)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        let len = u64::deserialize(from)?;
        usize::try_from(len)
            .map(|len| vec![0; len])
            .map_err(|_| D::Error::custom("a length past this machine"))
    }
}

fn decode<'de, T: prost::Message + Default, D: Deserializer<'de>>(
    bytes: &[u8],
) -> Result<T, D::Error> {
    T::decode(bytes).map_err(D::Error::custom)
}

/// One message.
pub(crate) mod message {
    use super::*;

    pub(crate) fn serialize<T: prost::Message + prost::Name, S: Serializer>(
        message: &T,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        Encoded(message).serialize(to)
    }

    pub(crate) fn deserialize<'de, T: prost::Message + Default, D: Deserializer<'de>>(
        from: D,
    ) -> Result<T, D::Error> {
        decode::<T, D>(&read_bytes(from)?)
    }
}

/// One message, boxed, kept boxed so the enum holding it stays small.
pub(crate) mod boxed {
    use super::*;

    #[expect(clippy::borrowed_box, reason = "serde hands the field over as it is")]
    pub(crate) fn serialize<T: prost::Message + prost::Name, S: Serializer>(
        message: &Box<T>,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        Encoded(message.as_ref()).serialize(to)
    }

    pub(crate) fn deserialize<'de, T: prost::Message + Default, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Box<T>, D::Error> {
        decode::<T, D>(&read_bytes(from)?).map(Box::new)
    }
}

/// A boxed message, or none.
pub(crate) mod optional_boxed {
    use super::*;

    pub(crate) fn serialize<T: prost::Message + prost::Name, S: Serializer>(
        message: &Option<Box<T>>,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        message.as_deref().map(Encoded).serialize(to)
    }

    pub(crate) fn deserialize<'de, T: prost::Message + Default, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Option<Box<T>>, D::Error> {
        read_opt_bytes(from)?
            .map(|bytes| decode::<T, D>(&bytes).map(Box::new))
            .transpose()
    }
}

/// One message shared between the subscribers it goes to.
pub(crate) mod shared {
    use super::*;

    pub(crate) fn serialize<T: prost::Message + prost::Name, S: Serializer>(
        message: &Arc<T>,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        Encoded(message.as_ref()).serialize(to)
    }

    pub(crate) fn deserialize<'de, T: prost::Message + Default, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Arc<T>, D::Error> {
        decode::<T, D>(&read_bytes(from)?).map(Arc::new)
    }
}

/// A message, or none.
pub(crate) mod optional {
    use super::*;

    pub(crate) fn serialize<T: prost::Message + prost::Name, S: Serializer>(
        message: &Option<T>,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        message.as_ref().map(Encoded).serialize(to)
    }

    pub(crate) fn deserialize<'de, T: prost::Message + Default, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Option<T>, D::Error> {
        read_opt_bytes(from)?
            .map(|bytes| decode::<T, D>(&bytes))
            .transpose()
    }
}

/// Messages in order.
pub(crate) mod messages {
    use super::*;

    pub(crate) fn serialize<T: prost::Message + prost::Name, S: Serializer>(
        messages: &[T],
        to: S,
    ) -> Result<S::Ok, S::Error> {
        to.collect_seq(messages.iter().map(Encoded))
    }

    pub(crate) fn deserialize<'de, T: prost::Message + Default, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Vec<T>, D::Error> {
        if from.is_human_readable() {
            Vec::<String>::deserialize(from)?
                .iter()
                .map(|text| decode::<T, D>(&unhex::<D::Error>(text)?))
                .collect()
        } else {
            Vec::<RawBytes>::deserialize(from)?
                .iter()
                .map(|raw| decode::<T, D>(&raw.0))
                .collect()
        }
    }
}

/// Journal frames `(offset, Step)` in order.
pub(crate) mod frames {
    use super::*;

    pub(crate) fn serialize<T: prost::Message + prost::Name, S: Serializer>(
        frames: &[(u64, T)],
        to: S,
    ) -> Result<S::Ok, S::Error> {
        to.collect_seq(frames.iter().map(|(offset, msg)| (*offset, Encoded(msg))))
    }

    pub(crate) fn deserialize<'de, T: prost::Message + Default, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Vec<(u64, T)>, D::Error> {
        if from.is_human_readable() {
            Vec::<(u64, String)>::deserialize(from)?
                .into_iter()
                .map(|(offset, text)| Ok((offset, decode::<T, D>(&unhex::<D::Error>(&text)?)?)))
                .collect()
        } else {
            Vec::<(u64, RawBytes)>::deserialize(from)?
                .into_iter()
                .map(|(offset, raw)| Ok((offset, decode::<T, D>(&raw.0)?)))
                .collect()
        }
    }
}

/// A protocol enumeration, by its number.
pub(crate) mod numbered {
    use super::*;

    pub(crate) fn serialize<T: Copy + Into<i32>, S: Serializer>(
        value: &T,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        (*value).into().serialize(to)
    }

    pub(crate) fn deserialize<'de, T: TryFrom<i32>, D: Deserializer<'de>>(
        from: D,
    ) -> Result<T, D::Error> {
        let number = i32::deserialize(from)?;
        T::try_from(number).map_err(|_| D::Error::custom(format!("no value numbered {number}")))
    }
}

/// An agent by its host and id.
pub(crate) mod agent_key {
    use super::*;

    pub(crate) fn serialize<S: Serializer>(key: &AgentKey, to: S) -> Result<S::Ok, S::Error> {
        (Id(&key.host), Id(&key.agent)).serialize(to)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<AgentKey, D::Error> {
        if from.is_human_readable() {
            let (host, agent) = <(String, String)>::deserialize(from)?;
            Ok(AgentKey::new(
                unhex::<D::Error>(&host)?,
                unhex::<D::Error>(&agent)?,
            ))
        } else {
            let (host, agent) = <(RawBytes, RawBytes)>::deserialize(from)?;
            Ok(AgentKey::new(host.0, agent.0))
        }
    }
}

/// When clients last used each replica, by agent, in key order so the same
/// map always reads back as the same entry.
pub(crate) mod last_used {
    use std::collections::HashMap;

    use super::*;

    pub(crate) fn serialize<S: Serializer>(
        used: &HashMap<AgentKey, i64>,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        let mut rows: Vec<(&[u8], &[u8], i64)> = used
            .iter()
            .map(|(key, at)| (key.host.as_slice(), key.agent.as_slice(), *at))
            .collect();
        rows.sort();
        to.collect_seq(
            rows.into_iter()
                .map(|(host, agent, at)| (Id(host), Id(agent), at)),
        )
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<HashMap<AgentKey, i64>, D::Error> {
        if from.is_human_readable() {
            <Vec<(String, String, i64)>>::deserialize(from)?
                .into_iter()
                .map(|(host, agent, at)| {
                    Ok((
                        AgentKey::new(unhex::<D::Error>(&host)?, unhex::<D::Error>(&agent)?),
                        at,
                    ))
                })
                .collect()
        } else {
            <Vec<(RawBytes, RawBytes, i64)>>::deserialize(from)?
                .into_iter()
                .map(|(host, agent, at)| Ok((AgentKey::new(host.0, agent.0), at)))
                .collect()
        }
    }
}
