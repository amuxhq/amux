//! The core's checkpoint and recorded inputs as a dump carries them:
//! written again with every protocol message, every text and every content
//! byte inside them through a redactor, and every type, number and id kept,
//! so the copy restores and replays as the original does.
//!
//! The core decodes no agent's bodies and knows no redaction rules, so the
//! caller brings the store's [`Redactor`]. The values are walked by
//! serialization: a protocol message is written by `codec` as its encoding
//! in hex, and says so on its way through, so the redactor sees it whole
//! and by name; a blob's hash is written as hex and handed over as bytes;
//! every other string is handed over with the name of the field and the
//! type that hold it, so the redactor decides by name what each one is.

use std::cell::Cell;

use serde::ser::{
    self, Serialize, SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant,
    SerializeTuple, SerializeTupleStruct, SerializeTupleVariant, Serializer,
};
pub use store::redact::Redactor;

use crate::RestoreError;
use crate::io::{Input, Recorded};

/// What the next string written is, when it is not free text.
#[derive(Clone, Copy)]
pub(crate) enum Opaque {
    /// A protocol message's encoding in hex, with its package and name.
    Message(&'static str, &'static str),
    /// Hex of an id: kept as it is.
    Verbatim,
    /// Hex of a blob's hash.
    Hash,
    /// Hex of what must never leave this machine: written as zeros.
    Secret,
}

thread_local! {
    // The initializer is already `const`, but on the Android target Clippy
    // reads the macro's expansion there and asks for it anyway. `expect`
    // rather than `allow`, so the attribute fails once Clippy stops misreading
    // it.
    #[cfg_attr(
        target_os = "android",
        expect(
            clippy::missing_const_for_thread_local,
            reason = "Clippy misreads the Android expansion of an initializer that is already const"
        )
    )]
    static NEXT: Cell<Option<Opaque>> = const { Cell::new(None) };
}

/// Writes `text` through `to`, marked as `what` for a redacting writer.
pub(crate) fn write_opaque<S: Serializer>(
    what: Opaque,
    text: &str,
    to: S,
) -> Result<S::Ok, S::Error> {
    NEXT.with(|next| next.set(Some(what)));
    let written = to.serialize_str(text);
    NEXT.with(|next| next.set(None));
    written
}

/// Writes raw `bytes` through `to`, marked as `what` for a redacting writer
/// on binary serializers (such as `postcard`).
pub(crate) fn write_opaque_bytes<S: Serializer>(
    what: Opaque,
    bytes: &[u8],
    to: S,
) -> Result<S::Ok, S::Error> {
    NEXT.with(|next| next.set(Some(what)));
    let written = to.serialize_bytes(bytes);
    NEXT.with(|next| next.set(None));
    written
}

/// A [checkpoint](crate::Daemon::checkpoint) with its state redacted; one
/// that does not decode is refused.
pub fn checkpoint(checkpoint: &[u8], redactor: &dyn Redactor) -> Result<Vec<u8>, RestoreError> {
    let parts = crate::checkpoint_parts(checkpoint)?;
    postcard::to_allocvec(&Redacting::value(&parts, redactor)).map_err(RestoreError::of)
}

impl Input {
    /// This input with its messages and text redacted.
    pub fn redacted(&self, redactor: &dyn Redactor) -> Input {
        redacted(self, redactor)
    }
}

impl Recorded {
    /// This line of the input ring with its messages and text redacted.
    pub fn redacted(&self, redactor: &dyn Redactor) -> Recorded {
        redacted(self, redactor)
    }
}

/// A value written as binary through the redactor and read back.
fn redacted<T: Serialize + serde::de::DeserializeOwned>(value: &T, redactor: &dyn Redactor) -> T {
    let bytes =
        postcard::to_allocvec(&Redacting::value(value, redactor)).expect("a core value serializes");
    postcard::from_bytes(&bytes).expect("a redacted core value reads back as its type")
}

/// Where a value sits: the redactor, and the type and field that hold it.
/// A field with no name of its own, such as a newtype variant's, is named
/// by its variant; an element of a sequence or map, by its container's
/// field.
#[derive(Clone, Copy)]
struct At<'r> {
    redactor: &'r dyn Redactor,
    holder: &'static str,
    field: &'static str,
}

impl<'r> At<'r> {
    fn top(redactor: &'r dyn Redactor) -> At<'r> {
        At {
            redactor,
            holder: "",
            field: "",
        }
    }

    fn field(self, holder: &'static str, field: &'static str) -> At<'r> {
        At {
            holder,
            field,
            ..self
        }
    }
}

/// A serializer that hands each string to the redactor on its way to
/// `inner`.
struct Redacting<'r, S> {
    inner: S,
    at: At<'r>,
}

/// A value whose strings go through the redactor when it is serialized.
struct Value<'r, T: ?Sized> {
    value: &'r T,
    at: At<'r>,
}

impl<'r> Redacting<'r, ()> {
    fn value<T: ?Sized>(value: &'r T, redactor: &'r dyn Redactor) -> Value<'r, T> {
        Value {
            value,
            at: At::top(redactor),
        }
    }
}

impl<T: Serialize + ?Sized> Serialize for Value<'_, T> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        self.value.serialize(Redacting {
            inner: to,
            at: self.at,
        })
    }
}

/// Whether a string is a typed value written as text, which reads back
/// only as itself: an address or a uuid. Each is kept, as an address and
/// an id are wherever a field names them.
fn typed(text: &str) -> bool {
    text.parse::<std::net::SocketAddr>().is_ok()
        || text.parse::<std::net::IpAddr>().is_ok()
        || uuid::Uuid::try_parse(text).is_ok()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

/// The compound serializers, each element wrapped the same way.
struct Compound<'r, C> {
    inner: C,
    at: At<'r>,
}

impl<'r, S: Serializer> Serializer for Redacting<'r, S> {
    type Ok = S::Ok;
    type Error = S::Error;
    type SerializeSeq = Compound<'r, S::SerializeSeq>;
    type SerializeTuple = Compound<'r, S::SerializeTuple>;
    type SerializeTupleStruct = Compound<'r, S::SerializeTupleStruct>;
    type SerializeTupleVariant = Compound<'r, S::SerializeTupleVariant>;
    type SerializeMap = Compound<'r, S::SerializeMap>;
    type SerializeStruct = Compound<'r, S::SerializeStruct>;
    type SerializeStructVariant = Compound<'r, S::SerializeStructVariant>;

    fn is_human_readable(&self) -> bool {
        self.inner.is_human_readable()
    }

    fn serialize_str(self, text: &str) -> Result<S::Ok, S::Error> {
        match NEXT.with(|next| next.take()) {
            Some(Opaque::Message(package, name)) => {
                let Some(bytes) = unhex(text) else {
                    return Err(ser::Error::custom("a message that is not hex"));
                };
                let redacted = self
                    .at
                    .redactor
                    .message(&format!("{package}.{name}"), &bytes);
                self.inner.serialize_str(&hex(&redacted))
            }
            Some(Opaque::Verbatim) => self.inner.serialize_str(text),
            Some(Opaque::Hash) => {
                let Some(bytes) = unhex(text) else {
                    return Err(ser::Error::custom("a hash that is not hex"));
                };
                self.inner
                    .serialize_str(&hex(&self.at.redactor.hash(&bytes)))
            }
            Some(Opaque::Secret) => self.inner.serialize_str(&"0".repeat(text.len())),
            None if typed(text) => self.inner.serialize_str(text),
            None => self.inner.serialize_str(&self.at.redactor.text(
                self.at.holder,
                self.at.field,
                text,
            )),
        }
    }

    fn serialize_bool(self, v: bool) -> Result<S::Ok, S::Error> {
        self.inner.serialize_bool(v)
    }
    fn serialize_i8(self, v: i8) -> Result<S::Ok, S::Error> {
        self.inner.serialize_i8(v)
    }
    fn serialize_i16(self, v: i16) -> Result<S::Ok, S::Error> {
        self.inner.serialize_i16(v)
    }
    fn serialize_i32(self, v: i32) -> Result<S::Ok, S::Error> {
        self.inner.serialize_i32(v)
    }
    fn serialize_i64(self, v: i64) -> Result<S::Ok, S::Error> {
        self.inner.serialize_i64(v)
    }
    fn serialize_i128(self, v: i128) -> Result<S::Ok, S::Error> {
        self.inner.serialize_i128(v)
    }
    fn serialize_u8(self, v: u8) -> Result<S::Ok, S::Error> {
        self.inner.serialize_u8(v)
    }
    fn serialize_u16(self, v: u16) -> Result<S::Ok, S::Error> {
        self.inner.serialize_u16(v)
    }
    fn serialize_u32(self, v: u32) -> Result<S::Ok, S::Error> {
        self.inner.serialize_u32(v)
    }
    fn serialize_u64(self, v: u64) -> Result<S::Ok, S::Error> {
        self.inner.serialize_u64(v)
    }
    fn serialize_u128(self, v: u128) -> Result<S::Ok, S::Error> {
        self.inner.serialize_u128(v)
    }
    fn serialize_f32(self, v: f32) -> Result<S::Ok, S::Error> {
        self.inner.serialize_f32(v)
    }
    fn serialize_f64(self, v: f64) -> Result<S::Ok, S::Error> {
        self.inner.serialize_f64(v)
    }
    fn serialize_char(self, v: char) -> Result<S::Ok, S::Error> {
        self.inner.serialize_char(v)
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<S::Ok, S::Error> {
        match NEXT.with(|next| next.take()) {
            Some(Opaque::Message(package, name)) => {
                let redacted = self.at.redactor.message(&format!("{package}.{name}"), v);
                self.inner.serialize_bytes(&redacted)
            }
            Some(Opaque::Verbatim) | None => self.inner.serialize_bytes(v),
            Some(Opaque::Hash) => self.inner.serialize_bytes(&self.at.redactor.hash(v)),
            Some(Opaque::Secret) => self.inner.serialize_bytes(&vec![0; v.len()]),
        }
    }
    fn serialize_none(self) -> Result<S::Ok, S::Error> {
        self.inner.serialize_none()
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<S::Ok, S::Error> {
        self.inner.serialize_some(&Value { value, at: self.at })
    }
    fn serialize_unit(self) -> Result<S::Ok, S::Error> {
        self.inner.serialize_unit()
    }
    fn serialize_unit_struct(self, name: &'static str) -> Result<S::Ok, S::Error> {
        self.inner.serialize_unit_struct(name)
    }
    fn serialize_unit_variant(
        self,
        name: &'static str,
        index: u32,
        variant: &'static str,
    ) -> Result<S::Ok, S::Error> {
        self.inner.serialize_unit_variant(name, index, variant)
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        name: &'static str,
        value: &T,
    ) -> Result<S::Ok, S::Error> {
        self.inner
            .serialize_newtype_struct(name, &Value { value, at: self.at })
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        name: &'static str,
        index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<S::Ok, S::Error> {
        let at = self.at.field(name, variant);
        self.inner
            .serialize_newtype_variant(name, index, variant, &Value { value, at })
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, S::Error> {
        Ok(Compound {
            inner: self.inner.serialize_seq(len)?,
            at: self.at,
        })
    }
    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, S::Error> {
        Ok(Compound {
            inner: self.inner.serialize_tuple(len)?,
            at: self.at,
        })
    }
    fn serialize_tuple_struct(
        self,
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleStruct, S::Error> {
        Ok(Compound {
            inner: self.inner.serialize_tuple_struct(name, len)?,
            at: self.at,
        })
    }
    fn serialize_tuple_variant(
        self,
        name: &'static str,
        index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleVariant, S::Error> {
        Ok(Compound {
            inner: self
                .inner
                .serialize_tuple_variant(name, index, variant, len)?,
            at: self.at.field(name, variant),
        })
    }
    fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, S::Error> {
        Ok(Compound {
            inner: self.inner.serialize_map(len)?,
            at: self.at,
        })
    }
    fn serialize_struct(
        self,
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStruct, S::Error> {
        Ok(Compound {
            inner: self.inner.serialize_struct(name, len)?,
            at: self.at.field(name, self.at.field),
        })
    }
    fn serialize_struct_variant(
        self,
        name: &'static str,
        index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStructVariant, S::Error> {
        Ok(Compound {
            inner: self
                .inner
                .serialize_struct_variant(name, index, variant, len)?,
            at: self.at.field(variant, self.at.field),
        })
    }
}

impl<C: SerializeSeq> SerializeSeq for Compound<'_, C> {
    type Ok = C::Ok;
    type Error = C::Error;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), C::Error> {
        let value = Value { value, at: self.at };
        self.inner.serialize_element(&value)
    }
    fn end(self) -> Result<C::Ok, C::Error> {
        self.inner.end()
    }
}

impl<C: SerializeTuple> SerializeTuple for Compound<'_, C> {
    type Ok = C::Ok;
    type Error = C::Error;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), C::Error> {
        let value = Value { value, at: self.at };
        self.inner.serialize_element(&value)
    }
    fn end(self) -> Result<C::Ok, C::Error> {
        self.inner.end()
    }
}

impl<C: SerializeTupleStruct> SerializeTupleStruct for Compound<'_, C> {
    type Ok = C::Ok;
    type Error = C::Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), C::Error> {
        let value = Value { value, at: self.at };
        self.inner.serialize_field(&value)
    }
    fn end(self) -> Result<C::Ok, C::Error> {
        self.inner.end()
    }
}

impl<C: SerializeTupleVariant> SerializeTupleVariant for Compound<'_, C> {
    type Ok = C::Ok;
    type Error = C::Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), C::Error> {
        let value = Value { value, at: self.at };
        self.inner.serialize_field(&value)
    }
    fn end(self) -> Result<C::Ok, C::Error> {
        self.inner.end()
    }
}

impl<C: SerializeMap> SerializeMap for Compound<'_, C> {
    type Ok = C::Ok;
    type Error = C::Error;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), C::Error> {
        let key = Value {
            value: key,
            at: self.at,
        };
        self.inner.serialize_key(&key)
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), C::Error> {
        let value = Value { value, at: self.at };
        self.inner.serialize_value(&value)
    }
    fn end(self) -> Result<C::Ok, C::Error> {
        self.inner.end()
    }
}

impl<C: SerializeStruct> SerializeStruct for Compound<'_, C> {
    type Ok = C::Ok;
    type Error = C::Error;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), C::Error> {
        let value = Value {
            value,
            at: self.at.field(self.at.holder, key),
        };
        self.inner.serialize_field(key, &value)
    }
    fn skip_field(&mut self, key: &'static str) -> Result<(), C::Error> {
        self.inner.skip_field(key)
    }
    fn end(self) -> Result<C::Ok, C::Error> {
        self.inner.end()
    }
}

impl<C: SerializeStructVariant> SerializeStructVariant for Compound<'_, C> {
    type Ok = C::Ok;
    type Error = C::Error;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), C::Error> {
        let value = Value {
            value,
            at: self.at.field(self.at.holder, key),
        };
        self.inner.serialize_field(key, &value)
    }
    fn skip_field(&mut self, key: &'static str) -> Result<(), C::Error> {
        self.inner.skip_field(key)
    }
    fn end(self) -> Result<C::Ok, C::Error> {
        self.inner.end()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use prost::Message as _;
    use store::Sqlite;

    use super::*;
    use crate::{AgentId, Daemon, HostId, StartOptions};

    const PLANTED: &[u8] = b"PLANTED";

    /// Replaces the planted word in place, so every message stays one, and
    /// remembers the message names and the fields it was handed.
    #[derive(Default)]
    struct Swap {
        names: RefCell<BTreeSet<String>>,
        fields: RefCell<BTreeSet<String>>,
    }

    fn swap(bytes: &[u8]) -> Vec<u8> {
        let mut out = bytes.to_vec();
        for at in 0..out.len().saturating_sub(PLANTED.len() - 1) {
            if out[at..].starts_with(PLANTED) {
                out[at..at + PLANTED.len()].copy_from_slice(b"REMOVED");
            }
        }
        out
    }

    impl Redactor for Swap {
        fn message(&self, name: &str, bytes: &[u8]) -> Vec<u8> {
            self.names.borrow_mut().insert(name.to_owned());
            swap(bytes)
        }
        fn text(&self, holder: &str, field: &str, text: &str) -> String {
            self.fields.borrow_mut().insert(format!("{holder}.{field}"));
            String::from_utf8(swap(text.as_bytes())).expect("still text")
        }
        fn hash(&self, bytes: &[u8]) -> Vec<u8> {
            bytes.iter().map(|byte| !byte).collect()
        }
    }

    fn holds(bytes: &[u8]) -> bool {
        bytes.windows(PLANTED.len()).any(|window| window == PLANTED)
    }

    fn own(name: &str) -> wire::HostEntry {
        wire::HostEntry {
            host: Some(wire::Host {
                host_id: vec![7; 16],
                name: name.to_owned(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn a_redacted_checkpoint_restores_with_its_messages_and_text_redacted() {
        let store = Sqlite::open_in_memory(*b"own-host-0000000").expect("a store opens");
        let mut daemon = Daemon::new(
            store,
            StartOptions {
                replicas: PathBuf::from("/home/PLANTED/replicas"),
                budget: crate::StepBudget::UNLIMITED,
                ..StartOptions::default()
            },
        );
        daemon.step(
            Input::OwnHost(Box::new(own("the desk PLANTED"))),
            &mut Vec::new(),
        );
        let checkpoint = daemon.checkpoint();
        assert!(holds(&checkpoint));

        let redactor = Swap::default();
        let redacted = super::checkpoint(&checkpoint, &redactor).expect("it redacts");
        assert!(!holds(&redacted), "the planted word is gone");
        assert!(
            redactor.names.borrow().contains("amux.v1.HostEntry"),
            "the host's entry went through as its message: {:?}",
            redactor.names.borrow()
        );
        let store = Sqlite::open_in_memory(*b"own-host-0000000").expect("a store opens");
        let restored = Daemon::restore(&redacted, store, PathBuf::new())
            .expect("the redacted checkpoint restores");
        let again = restored.checkpoint();
        let kept = own("the desk REMOVED").encode_to_vec();
        assert!(
            again
                .windows(kept.len())
                .any(|window| window == kept.as_slice()),
            "the restored core holds the redacted entry"
        );
    }

    #[test]
    fn a_redacted_input_keeps_its_ids_and_reads_back() {
        let redactor = Swap::default();
        let host = HostId([0x50; 16]);
        let input = Input::AttemptEnded {
            host,
            attempt: crate::AttemptId(3),
            outcome: crate::AttemptOutcome::Failed("refused by PLANTED".into()),
        };
        assert_eq!(
            input.redacted(&redactor),
            Input::AttemptEnded {
                host,
                attempt: crate::AttemptId(3),
                outcome: crate::AttemptOutcome::Failed("refused by REMOVED".into()),
            }
        );
        assert!(
            redactor.fields.borrow().contains("AttemptOutcome.Failed"),
            "a newtype variant's text is named by its variant: {:?}",
            redactor.fields.borrow()
        );
        let read = Recorded::Read {
            agent: AgentId([1; 16]),
            seen: 42,
            failed: Some("disk PLANTED".into()),
        };
        let line = serde_json::to_string(&Recorded::input(&input)).unwrap();
        assert_eq!(
            serde_json::from_str::<Recorded>(&line).unwrap(),
            Recorded::Input(Box::new(input)),
            "a borrowed input writes the line an owned one reads back as"
        );
        assert_eq!(
            read.redacted(&redactor),
            Recorded::Read {
                agent: AgentId([1; 16]),
                seen: 42,
                failed: Some("disk REMOVED".into()),
            }
        );
        assert!(
            redactor.fields.borrow().contains("Read.failed"),
            "a struct variant's field is named with its variant: {:?}",
            redactor.fields.borrow()
        );
    }

    #[test]
    fn a_review_write_keeps_no_comment_words_snippet_or_path() {
        use crate::payload::ClientRequest;
        use crate::reviews::{Anchor, Change, Put, Write};

        let redactor = Swap::default();
        let write = |word: &str| Input::ClientCall {
            call: crate::CallId(5),
            request: ClientRequest::Review(Box::new(Write {
                agent: AgentId([1; 16]),
                changes: vec![Change::Put(Box::new(Put {
                    comment: vec![2; 16],
                    anchor: Anchor {
                        commit: "c0ffee".into(),
                        path: format!("src/{word}.rs"),
                        start: 3,
                        end: 4,
                    },
                    text: format!("rename the {word} key"),
                    snippet: vec![wire::experimental::ReviewLine {
                        text: format!("let key = \"{word}\";"),
                        new_line: 3,
                        ..Default::default()
                    }],
                    scope: vec![wire::experimental::ReviewDefinition {
                        label: format!("fn {word}"),
                        ..Default::default()
                    }],
                }))],
            })),
        };
        let planted = write("PLANTED");
        let carries = |input: &Input| {
            let line = serde_json::to_string(&Recorded::input(input)).unwrap();
            line.contains("PLANTED") || line.contains(&hex(PLANTED))
        };
        assert!(carries(&planted), "the line carries the words");
        let redacted = planted.redacted(&redactor);
        assert!(!carries(&redacted), "the planted words are gone");
        assert_eq!(redacted, write("REMOVED"), "every id and number is kept");
        let names = redactor.names.borrow();
        assert!(
            names.contains("amux.experimental.ReviewLine")
                && names.contains("amux.experimental.ReviewDefinition"),
            "the snippet and the scope went through as their messages: {names:?}"
        );
        let fields = redactor.fields.borrow();
        assert!(
            fields.contains("Put.text") && fields.contains("Anchor.path"),
            "the words and the path went through by name: {fields:?}"
        );
    }

    #[test]
    fn a_typed_value_written_as_text_is_kept() {
        // A redactor that empties every text it is handed, the worst it can
        // do: what reads back only as itself still reads back.
        struct Empty;
        impl Redactor for Empty {
            fn text(&self, _: &str, _: &str, _: &str) -> String {
                String::new()
            }
            fn message(&self, _: &str, bytes: &[u8]) -> Vec<u8> {
                bytes.to_vec()
            }
            fn hash(&self, bytes: &[u8]) -> Vec<u8> {
                bytes.to_vec()
            }
        }
        let input = Input::AttemptEnded {
            host: HostId([0x50; 16]),
            attempt: crate::AttemptId(3),
            outcome: crate::AttemptOutcome::Linked {
                addr: Some("10.0.0.4:7000".parse().unwrap()),
            },
        };
        assert_eq!(input.redacted(&Empty), input);
    }

    #[test]
    fn a_kept_blobs_hash_goes_to_the_redactor_as_bytes_and_its_bytes_as_their_length() {
        use crate::CallId;
        use crate::payload::ClientRequest;

        let redactor = Swap::default();
        let kept = |hash: u8, bytes: &[u8]| {
            Recorded::Input(Box::new(Input::ClientCall {
                call: CallId(4),
                request: ClientRequest::KeepBlob {
                    agent_id: vec![1; 16],
                    hash: vec![hash; 32],
                    bytes: bytes.to_vec(),
                },
            }))
        };
        let planted = kept(8, b"+token = PLANTED\n");
        let line = serde_json::to_string(&planted).unwrap();
        assert!(
            !line.contains("PLANTED") && !line.contains(&hex(PLANTED)),
            "the line carries no byte of the blob: {line}"
        );
        assert_eq!(
            planted.redacted(&redactor),
            kept(!8, &[0; 17]),
            "the hash went through the redactor and the bytes read back as their length"
        );
    }
}
