//! The bounded ring of a core's inputs since its last checkpoint, on disk,
//! so the core's state can be rebuilt and a dump can replay what it was fed.
//!
//! The ring is segments named by the global offset of their first byte, as
//! the journal is. Each segment starts with a checkpoint beside it,
//! `<offset>.checkpoint`: the core's whole state before the segment's first
//! input. A segment rotates once it reaches its size; the newest two are
//! kept, so a dump is the last two segments plus the checkpoint at each
//! one's start. The state at any moment is the newest checkpoint with its
//! segment's inputs fed through the core again.
//!
//! Each entry in a segment is a compact length-prefixed binary frame:
//! `[u32 little-endian payload length][postcard-encoded payload]`. Writes
//! are buffered in memory up to [`BUFFER_BYTES`] and flushed on rotation,
//! explicit [`Ring::flush`], or drop.

mod limit;
mod shared;
mod step;
pub mod trust;
mod window;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek as _, SeekFrom, Write as _};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

pub use limit::{Admitted, DumpKind, DumpLimit, with_suppressed};
use serde::Serialize;
use serde::de::DeserializeOwned;
pub use shared::{
    CarrierKind, ChannelError, ChannelId, HostId, LinkId, PairOthers, PairingStatus, PeerAddress,
    PublicKey, Route, Source, TRUST_REVOKED, WaitingAsk,
};
pub use step::{Check, DumpReason, SlowStep, StepBudget, StepStart, Violation, finish_step};
pub use window::{WINDOW_INPUTS, Window};

/// Segments kept.
const KEEP: usize = 2;
const CHECKPOINT: &str = "checkpoint";
/// Buffer capacity for segment appends: absorbs bursts of steps into fewer
/// syscalls while staying small enough that flushes are sub-millisecond.
const BUFFER_BYTES: usize = 64 * 1024;

/// How a ring puts a checkpoint in place: whole, replacing any file at the
/// path, so a reader sees no checkpoint or all of it. The drivers pass
/// `os::fs::write_durably`, which this crate, held to the cores' rules,
/// does not depend on.
pub type WriteFile = fn(&Path, &[u8]) -> io::Result<()>;

/// The writer of one ring of `T`s.
pub struct Ring<T> {
    dir: PathBuf,
    write: WriteFile,
    segment_bytes: u64,
    /// The global offset of the next byte (including bytes still in `buf`).
    offset: u64,
    /// The open segment's start offset and underlying file handle.
    segment: (u64, File),
    /// Buffered bytes not yet flushed to `segment.1`.
    buf: Vec<u8>,
    inputs: PhantomData<fn(&T)>,
}

impl<T> Drop for Ring<T> {
    fn drop(&mut self) {
        if !self.buf.is_empty() {
            let _ = self.segment.1.write_all(&self.buf);
            self.buf.clear();
        }
    }
}

/// One or more binary frames buffered to append to a [`Ring`] in one write.
#[derive(Default)]
pub struct Batch {
    bytes: Vec<u8>,
}

impl Batch {
    pub fn new() -> Self {
        Self::default()
    }

    /// Encodes one length-prefixed `postcard` frame into the batch.
    pub fn push<U: Serialize + ?Sized>(&mut self, item: &U) -> io::Result<()> {
        let payload = postcard::to_allocvec(item).map_err(io::Error::other)?;
        let len = u32::try_from(payload.len())
            .map_err(|_| io::Error::other("a ring entry exceeds 4 GiB"))?;
        self.bytes.extend_from_slice(&len.to_le_bytes());
        self.bytes.extend_from_slice(&payload);
        Ok(())
    }

    /// The encoded bytes held by this batch.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Consumes the batch and returns its encoded bytes.
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

/// What a ring holds for resuming: the newest checkpoint and the inputs
/// written after it.
pub struct Saved<T> {
    pub checkpoint: Vec<u8>,
    pub inputs: Vec<T>,
}

impl<T: Serialize + DeserializeOwned> Ring<T> {
    /// Opens the ring in `dir`, `ring_bytes` across the segments it keeps,
    /// starting a new segment whose checkpoint is `checkpoint`: every
    /// process starts its own segment from the state it resumed. Each
    /// checkpoint is written with `write`.
    pub fn open(
        dir: PathBuf,
        ring_bytes: u64,
        checkpoint: &[u8],
        write: WriteFile,
    ) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let offset = match journal::segments(&dir)?.last() {
            Some(&start) => start + fs::metadata(journal::segment_path(&dir, start))?.len(),
            None => 0,
        };
        let segment = start_segment(&dir, offset, checkpoint, write)?;
        let ring = Self {
            dir,
            write,
            segment_bytes: (ring_bytes / KEEP as u64).max(1),
            offset,
            segment: (offset, segment),
            buf: Vec::new(),
            inputs: PhantomData,
        };
        ring.prune()?;
        Ok(ring)
    }

    /// Whether the open segment is full, so the next input starts a new one
    /// after [`Ring::rotate`].
    pub fn full(&self) -> bool {
        self.offset - self.segment.0 >= self.segment_bytes
    }

    /// Flushes any buffered bytes to the open segment file on disk. On error,
    /// any partially written bytes on disk are truncated back to the last
    /// completed flush so a subsequent flush or [`Ring::undo`] never leaves a
    /// torn frame in the segment.
    pub fn flush(&mut self) -> io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        if let Err(error) = self.segment.1.write_all(&self.buf) {
            let start = self.segment.0;
            let disk_offset = self.offset.saturating_sub(self.buf.len() as u64);
            let disk_relative = disk_offset.saturating_sub(start);
            let _ = journal::truncate(&journal::segment_path(&self.dir, start), disk_relative);
            let _ = self.segment.1.seek(SeekFrom::End(0));
            return Err(error);
        }
        self.buf.clear();
        Ok(())
    }

    /// Starts a new segment at `checkpoint`, the state now. Segments older
    /// than the two newest are dropped.
    pub fn rotate(&mut self, checkpoint: &[u8]) -> io::Result<()> {
        self.flush()?;
        let file = start_segment(&self.dir, self.offset, checkpoint, self.write)?;
        self.segment = (self.offset, file);
        self.prune()
    }

    /// The global offset of the next input.
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// Appends one input. A failed write leaves the ring as it was, since a
    /// torn frame would hide every input written after it from a resume.
    pub fn append(&mut self, input: &T) -> io::Result<()> {
        self.append_as(input)
    }

    /// Appends one entry that reads back as a `T`, for a writer that holds
    /// what it records borrowed. Fails as [`Ring::append`] does.
    pub fn append_as<U: Serialize + ?Sized>(&mut self, input: &U) -> io::Result<()> {
        let mut batch = Batch::new();
        batch.push(input)?;
        self.append_batch(&batch)
    }

    /// Appends a pre-encoded batch of binary frames in a single write, so a
    /// live reader copying the segment never sees an input without the
    /// entries that belong to its step. A failed write leaves the ring as it
    /// was.
    pub fn append_batch(&mut self, batch: &Batch) -> io::Result<()> {
        if batch.bytes.is_empty() {
            return Ok(());
        }
        let mark = self.offset;
        if self.buf.len() + batch.bytes.len() > BUFFER_BYTES
            && !self.buf.is_empty()
            && let Err(error) = self.flush()
        {
            self.undo(mark);
            return Err(error);
        }
        if batch.bytes.len() >= BUFFER_BYTES {
            if let Err(error) = self.segment.1.write_all(&batch.bytes) {
                self.undo(mark);
                return Err(error);
            }
        } else {
            self.buf.extend_from_slice(&batch.bytes);
        }
        self.offset += batch.bytes.len() as u64;
        Ok(())
    }

    /// Takes the open segment back to `offset`, forgetting the inputs after
    /// it: whatever they led to never took effect, so a resume must not
    /// count them. Discards any buffered bytes beyond `offset` without
    /// writing them to disk. Best effort; a rotation since `offset` keeps
    /// what it wrote.
    pub fn undo(&mut self, offset: u64) {
        let start = self.segment.0;
        if offset < start {
            return;
        }
        let buf_len = self.buf.len() as u64;
        let disk_offset = self.offset.saturating_sub(buf_len);
        if offset >= disk_offset {
            let keep = (offset - disk_offset).min(buf_len) as usize;
            self.buf.truncate(keep);
            // If a prior flush partially wrote to the file before failing,
            // align the on-disk file length with `disk_offset` too.
            let disk_relative = disk_offset - start;
            let _ = journal::truncate(&journal::segment_path(&self.dir, start), disk_relative);
            let _ = self.segment.1.seek(SeekFrom::End(0));
            self.offset = disk_offset + self.buf.len() as u64;
            return;
        }
        // Rolling back past already-flushed bytes: discard the entire buffer
        // and truncate the segment file on disk.
        self.buf.clear();
        let relative = offset - start;
        if journal::truncate(&journal::segment_path(&self.dir, start), relative).is_ok() {
            let _ = self.segment.1.seek(SeekFrom::End(0));
            self.offset = offset;
        }
    }

    fn prune(&self) -> io::Result<()> {
        let starts = journal::segments(&self.dir)?;
        let excess = starts.len().saturating_sub(KEEP);
        for start in &starts[..excess] {
            fs::remove_file(journal::segment_path(&self.dir, *start))?;
            match fs::remove_file(checkpoint_path(&self.dir, *start)) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

/// The newest checkpoint in `dir` and the inputs after it; None when the
/// ring holds none. A torn last frame, from a process that died mid-write, is
/// cut.
pub fn saved<T: DeserializeOwned>(dir: &Path) -> io::Result<Option<Saved<T>>> {
    Ok(newest(dir)?.map(|(checkpoint, segment)| Saved {
        checkpoint,
        inputs: inputs(&segment),
    }))
}

/// The newest checkpoint in `dir` and its segment's bytes as written,
/// unread; None when the ring holds none.
pub fn newest(dir: &Path) -> io::Result<Option<(Vec<u8>, Vec<u8>)>> {
    for start in journal::segments(dir)?.into_iter().rev() {
        let checkpoint = match fs::read(checkpoint_path(dir, start)) {
            Ok(checkpoint) => checkpoint,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let bytes = fs::read(journal::segment_path(dir, start))?;
        return Ok(Some((checkpoint, bytes)));
    }
    Ok(None)
}

/// How decoding a ring segment ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameTail {
    /// Every byte in the segment decoded into complete frames.
    Clean,
    /// Trailing bytes formed an incomplete frame (process died mid-write).
    Torn { offset: usize },
    /// A complete length-prefixed frame failed to decode as `T`.
    Malformed { offset: usize, error: String },
}

/// Decodes one segment's bytes into frames, reporting whether the tail was
/// clean, torn (incomplete final write), or held a malformed complete frame.
pub fn decode_frames<T: DeserializeOwned>(segment: &[u8]) -> (Vec<T>, FrameTail) {
    let mut out = Vec::new();
    let mut offset = 0;
    while offset < segment.len() {
        let rest = &segment[offset..];
        if rest.len() < 4 {
            return (out, FrameTail::Torn { offset });
        }
        let len = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        let payload = &rest[4..];
        if payload.len() < len {
            return (out, FrameTail::Torn { offset });
        }
        match postcard::from_bytes::<T>(&payload[..len]) {
            Ok(item) => {
                out.push(item);
                offset += 4 + len;
            }
            Err(error) => {
                return (
                    out,
                    FrameTail::Malformed {
                        offset,
                        error: error.to_string(),
                    },
                );
            }
        }
    }
    (out, FrameTail::Clean)
}

/// The inputs of one segment's bytes, in order. A torn last frame, from a
/// process that died mid-write, is cut, and so is everything after a frame
/// this build cannot decode.
pub fn inputs<T: DeserializeOwned>(segment: &[u8]) -> Vec<T> {
    decode_frames(segment).0
}

/// Where the checkpoint of the segment starting at `start` lives.
pub fn checkpoint_path(dir: &Path, start: u64) -> PathBuf {
    dir.join(format!("{}.{CHECKPOINT}", journal::segment_name(start)))
}

/// Writes the checkpoint whole with `write`, then creates the segment: a
/// segment never exists without the state it starts from.
fn start_segment(dir: &Path, start: u64, checkpoint: &[u8], write: WriteFile) -> io::Result<File> {
    write(&checkpoint_path(dir, start), checkpoint)?;
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(journal::segment_path(dir, start))
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Tick {
        at_ms: i64,
    }

    /// A whole-file write; the drivers' is os::fs::write_durably.
    const WRITE: WriteFile = |path, bytes| fs::write(path, bytes);

    /// A checkpoint the writer could not put in place starts no segment:
    /// a segment never exists without the state it starts from, and the
    /// ring rotates on from the segment it had.
    #[test]
    fn a_checkpoint_that_cannot_be_written_starts_no_segment() {
        let dir = tempfile::tempdir().unwrap();
        let facts = dir.path().join("facts");
        let refuse: WriteFile = |_, _| Err(io::Error::other("the disk is full"));
        assert!(Ring::<Tick>::open(facts.clone(), 60, b"state", refuse).is_err());
        assert!(journal::segments(&facts).unwrap().is_empty());

        let mut ring = Ring::open(facts.clone(), 60, b"state", WRITE).unwrap();
        ring.append(&Tick { at_ms: 1 }).unwrap();
        ring.write = refuse;
        assert!(ring.rotate(b"next").is_err());
        assert_eq!(journal::segments(&facts).unwrap().len(), 1);
        ring.append(&Tick { at_ms: 2 }).unwrap();
        ring.flush().unwrap();
        let saved = super::saved::<Tick>(&facts).unwrap().unwrap();
        assert_eq!(saved.checkpoint, b"state");
        assert_eq!(saved.inputs, vec![Tick { at_ms: 1 }, Tick { at_ms: 2 }]);
    }

    #[test]
    fn the_ring_rotates_by_size_keeps_two_segments_and_resumes_from_the_newest() {
        let dir = tempfile::tempdir().unwrap();
        let facts = dir.path().join("facts");
        let mut ring = Ring::open(facts.clone(), 24, b"state 0", WRITE).unwrap();
        for at in 0..10 {
            if ring.full() {
                ring.rotate(format!("state {at}").as_bytes()).unwrap();
            }
            ring.append(&Tick { at_ms: at }).unwrap();
        }
        ring.flush().unwrap();
        let segments = journal::segments(&facts).unwrap();
        assert_eq!(segments.len(), 2);
        for start in &segments {
            assert!(checkpoint_path(&facts, *start).exists());
        }
        let saved = super::saved::<Tick>(&facts).unwrap().unwrap();
        let first = saved.inputs.first().expect("a tick").at_ms;
        assert_eq!(saved.checkpoint, format!("state {first}").into_bytes());
        assert_eq!(saved.inputs.last(), Some(&Tick { at_ms: 9 }));

        // A new process starts its own segment after the last.
        drop(ring);
        let ring = Ring::<Tick>::open(facts.clone(), 24, b"resumed", WRITE).unwrap();
        assert!(!ring.full());
        let saved = super::saved::<Tick>(&facts).unwrap().unwrap();
        assert_eq!(saved.checkpoint, b"resumed");
        assert!(saved.inputs.is_empty());
    }

    #[test]
    fn a_torn_tail_is_cut_and_never_returned() {
        let dir = tempfile::tempdir().unwrap();
        let facts = dir.path().join("facts");
        let mut ring = Ring::open(facts.clone(), 1 << 20, b"state", WRITE).unwrap();
        ring.append(&Tick { at_ms: 1 }).unwrap();
        ring.append(&Tick { at_ms: 2 }).unwrap();
        drop(ring);
        let start = *journal::segments(&facts).unwrap().last().unwrap();
        let mut segment = OpenOptions::new()
            .append(true)
            .open(journal::segment_path(&facts, start))
            .unwrap();
        // Length header claiming 20 bytes, with only 3 trailing bytes.
        segment.write_all(&20u32.to_le_bytes()).unwrap();
        segment.write_all(&[1, 2, 3]).unwrap();

        let saved = super::saved::<Tick>(&facts).unwrap().unwrap();
        assert_eq!(saved.inputs, vec![Tick { at_ms: 1 }, Tick { at_ms: 2 }]);
    }

    #[test]
    fn an_undone_append_is_gone_from_the_saved_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let facts = dir.path().join("facts");
        let mut ring = Ring::open(facts.clone(), 1 << 20, b"state", WRITE).unwrap();
        ring.append(&Tick { at_ms: 1 }).unwrap();
        let mark = ring.offset();
        ring.append(&Tick { at_ms: 2 }).unwrap();
        ring.undo(mark);
        ring.append(&Tick { at_ms: 3 }).unwrap();
        ring.flush().unwrap();

        let saved = super::saved::<Tick>(&facts).unwrap().unwrap();
        assert_eq!(saved.inputs, vec![Tick { at_ms: 1 }, Tick { at_ms: 3 }]);
    }

    #[test]
    fn a_batch_appends_multiple_frames_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let facts = dir.path().join("facts");
        let mut ring = Ring::<Tick>::open(facts.clone(), 1 << 20, b"state", WRITE).unwrap();
        let mut batch = Batch::new();
        batch.push(&Tick { at_ms: 1 }).unwrap();
        batch.push(&Tick { at_ms: 2 }).unwrap();
        ring.append_batch(&batch).unwrap();
        ring.flush().unwrap();

        let saved = super::saved::<Tick>(&facts).unwrap().unwrap();
        assert_eq!(saved.inputs, vec![Tick { at_ms: 1 }, Tick { at_ms: 2 }]);
    }

    #[test]
    fn decode_frames_distinguishes_clean_torn_and_malformed() {
        let mut batch = Batch::new();
        batch.push(&Tick { at_ms: 7 }).unwrap();
        let clean = batch.into_bytes();
        let (items, tail) = super::decode_frames::<Tick>(&clean);
        assert_eq!(items, vec![Tick { at_ms: 7 }]);
        assert_eq!(tail, super::FrameTail::Clean);

        let mut torn = clean.clone();
        torn.extend_from_slice(&10u32.to_le_bytes());
        torn.extend_from_slice(&[1, 2]);
        let (items, tail) = super::decode_frames::<Tick>(&torn);
        assert_eq!(items, vec![Tick { at_ms: 7 }]);
        assert_eq!(
            tail,
            super::FrameTail::Torn {
                offset: clean.len()
            }
        );

        let mut malformed = clean.clone();
        // Complete frame claiming 0 bytes cannot decode a Tick struct.
        malformed.extend_from_slice(&0u32.to_le_bytes());
        let (items, tail) = super::decode_frames::<Tick>(&malformed);
        assert_eq!(items, vec![Tick { at_ms: 7 }]);
        assert!(matches!(
            tail,
            super::FrameTail::Malformed { offset, .. } if offset == clean.len()
        ));
    }

    #[test]
    fn undo_discards_buffered_suffix_and_truncates_flushed_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let facts = dir.path().join("facts");
        let mut ring = Ring::open(facts.clone(), 1 << 20, b"state", WRITE).unwrap();
        ring.append(&Tick { at_ms: 1 }).unwrap();
        ring.flush().unwrap();
        let after_first = ring.offset();
        ring.append(&Tick { at_ms: 2 }).unwrap();
        let after_second = ring.offset();
        ring.append(&Tick { at_ms: 3 }).unwrap();
        // Roll back only the still-buffered third entry.
        ring.undo(after_second);
        assert_eq!(ring.offset(), after_second);
        // Roll back across the flushed boundary to after_first.
        ring.undo(after_first);
        assert_eq!(ring.offset(), after_first);
        ring.append(&Tick { at_ms: 4 }).unwrap();
        drop(ring);

        let saved = super::saved::<Tick>(&facts).unwrap().unwrap();
        assert_eq!(saved.inputs, vec![Tick { at_ms: 1 }, Tick { at_ms: 4 }]);
    }

    #[test]
    fn failed_flush_truncates_partial_bytes_before_retry() {
        let dir = tempfile::tempdir().unwrap();
        let facts = dir.path().join("facts");
        let mut ring = Ring::open(facts.clone(), 1 << 20, b"state", WRITE).unwrap();
        ring.append(&Tick { at_ms: 1 }).unwrap();
        ring.flush().unwrap();
        ring.append(&Tick { at_ms: 2 }).unwrap();

        // Simulate a partial write followed by a write error: append partial
        // garbage to the segment file and replace the handle with a read-only
        // handle so `flush()` fails and must roll the segment back.
        let seg_path = journal::segment_path(&facts, ring.segment.0);
        {
            let mut raw = fs::OpenOptions::new().append(true).open(&seg_path).unwrap();
            raw.write_all(&[0xff, 0xfe, 0xfd]).unwrap();
        }
        ring.segment.1 = fs::File::open(&seg_path).unwrap();
        assert!(ring.flush().is_err());

        // Restore a writable append handle and retry flush: the rolled-back
        // garbage must be gone and both frames must read back cleanly.
        ring.segment.1 = fs::OpenOptions::new().append(true).open(&seg_path).unwrap();
        ring.flush().unwrap();
        ring.append(&Tick { at_ms: 3 }).unwrap();
        ring.flush().unwrap();

        let saved = super::saved::<Tick>(&facts).unwrap().unwrap();
        assert_eq!(
            saved.inputs,
            vec![Tick { at_ms: 1 }, Tick { at_ms: 2 }, Tick { at_ms: 3 }]
        );
    }
}
