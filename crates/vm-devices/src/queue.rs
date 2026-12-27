use std::num::Wrapping;

use crate::memory::{Memory, Segment};
use crate::saved::{Reader, Writer, Wrong};

/// The most entries a queue has.
pub const ENTRIES: u16 = 256;
/// The most segments one request has.
pub const SEGMENTS: usize = 128;

const DESCRIPTOR: u64 = 16;
const NEXT: u16 = 1;
const WRITABLE: u16 = 2;
const INDIRECT: u16 = 4;

/// The machine wrote something into a queue that no driver would. Nothing
/// more is taken from the device's queues until the machine resets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Broken;

/// What a machine asks of a device, and gets answers in: a ring of requests
/// it fills, and one the device puts them back on (virtio 1.2, "Split
/// virtqueues").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Queue {
    pub(crate) entries: u16,
    pub(crate) is_ready: bool,
    pub(crate) descriptors: u64,
    pub(crate) available: u64,
    pub(crate) used: u64,
    /// Requests taken and put back since the queue was made ready.
    taken: Wrapping<u16>,
    put: Wrapping<u16>,
    /// Of those put back, how many the machine was last asked about.
    asked: Wrapping<u16>,
}

/// One request: what it says, then where the answer goes.
#[derive(Clone, Debug)]
pub struct Chain {
    head: u16,
    segments: [Segment; SEGMENTS],
    /// How many there are, and how many of them, first, are to be read.
    count: usize,
    readable: usize,
}

impl Chain {
    pub fn head(&self) -> u16 {
        self.head
    }

    pub fn readable(&self) -> &[Segment] {
        &self.segments[..self.readable]
    }

    pub fn writable(&self) -> &[Segment] {
        &self.segments[self.readable..self.count]
    }

    /// Reads from `offset` into what is to be read, or answers that it is
    /// shorter.
    pub fn read(&self, memory: &impl Memory, offset: u64, into: &mut [u8]) -> bool {
        let mut at = 0;
        let whole = parts(self.readable(), offset, into.len() as u64, |segment| {
            let length = segment.length as usize;
            memory.read(segment.address, &mut into[at..at + length]);
            at += length;
        });
        assert!(!whole || at == into.len());
        whole
    }

    /// Writes from `offset` into what is to be written, or answers that it
    /// is shorter.
    pub fn write(&self, memory: &impl Memory, offset: u64, from: &[u8]) -> bool {
        let mut at = 0;
        let whole = parts(self.writable(), offset, from.len() as u64, |segment| {
            let length = segment.length as usize;
            memory.write(segment.address, &from[at..at + length]);
            at += length;
        });
        assert!(!whole || at == from.len());
        whole
    }
}

pub fn length(segments: &[Segment]) -> u64 {
    segments.iter().map(|one| u64::from(one.length)).sum()
}

/// Goes over the `length` bytes from `offset` of `segments`, unless they
/// have fewer.
pub fn parts(
    segments: &[Segment],
    offset: u64,
    length: u64,
    mut each: impl FnMut(Segment),
) -> bool {
    if self::length(segments) < offset + length {
        return false;
    }
    let (mut skip, mut left) = (offset, length);
    for segment in segments {
        let has = u64::from(segment.length);
        if left == 0 {
            break;
        }
        if skip >= has {
            skip -= has;
            continue;
        }
        let some = (has - skip).min(left);
        each(Segment {
            address: segment.address + skip,
            length: some as u32,
        });
        left -= some;
        skip = 0;
    }
    assert_eq!(left, 0);
    true
}

impl Queue {
    /// Makes it ready where the machine said it is, or answers that it can't
    /// be there.
    pub(crate) fn make_ready(&mut self, memory: &impl Memory) -> bool {
        let entries = u64::from(self.entries);
        let is_right = self.entries.is_power_of_two()
            && self.entries <= ENTRIES
            && self.descriptors.is_multiple_of(16)
            && self.available.is_multiple_of(2)
            && self.used.is_multiple_of(4)
            && memory.holds(self.descriptors, entries * DESCRIPTOR)
            && memory.holds(self.available, 6 + entries * 2)
            && memory.holds(self.used, 6 + entries * 8);
        self.is_ready = is_right;
        is_right
    }

    /// Takes the next request, if there is one.
    pub fn take(&mut self, memory: &impl Memory) -> Result<Option<Chain>, Broken> {
        if !self.is_ready {
            return Ok(None);
        }
        let waiting = Wrapping(memory.load(self.available + 2)) - self.taken;
        if waiting.0 == 0 {
            return Ok(None);
        }
        if waiting.0 > self.entries {
            return Err(Broken);
        }
        let place = u64::from(self.taken.0 % self.entries);
        let head = memory.load(self.available + 4 + place * 2);
        let chain = self.chain(memory, head)?;
        self.taken += 1;
        assert!((self.taken - self.put).0 <= self.entries);
        Ok(Some(chain))
    }

    /// Leaves the request taken last for later, untouched.
    pub fn leave(&mut self, chain: Chain) {
        assert!(self.taken != self.put, "there is none to leave");
        drop(chain);
        self.taken -= 1;
    }

    fn chain(&self, memory: &impl Memory, head: u16) -> Result<Chain, Broken> {
        let mut chain = Chain {
            head,
            segments: [Segment::default(); SEGMENTS],
            count: 0,
            readable: 0,
        };
        let (mut table, mut entries) = (self.descriptors, u32::from(self.entries));
        let mut next = head;
        let mut is_indirect = false;
        loop {
            if u32::from(next) >= entries {
                return Err(Broken);
            }
            let mut bytes = [0; DESCRIPTOR as usize];
            memory.read(table + u64::from(next) * DESCRIPTOR, &mut bytes);
            let address = u64::from_le_bytes(bytes[..8].try_into().unwrap());
            let length = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
            let flags = u16::from_le_bytes(bytes[12..14].try_into().unwrap());
            let after = u16::from_le_bytes(bytes[14..].try_into().unwrap());
            if !memory.holds(address, u64::from(length)) {
                return Err(Broken);
            }
            if flags & INDIRECT != 0 {
                // The rest of the request is a table of its own, once.
                let is_right = !is_indirect
                    && chain.count == 0
                    && flags & NEXT == 0
                    && length > 0
                    && u64::from(length).is_multiple_of(DESCRIPTOR);
                if !is_right {
                    return Err(Broken);
                }
                (table, entries, next) = (address, length / DESCRIPTOR as u32, 0);
                is_indirect = true;
                continue;
            }
            // This also ends one that goes round in circles.
            if chain.count == SEGMENTS {
                return Err(Broken);
            }
            let is_writable = flags & WRITABLE != 0;
            if !is_writable {
                if chain.readable != chain.count {
                    return Err(Broken);
                }
                chain.readable += 1;
            }
            chain.segments[chain.count] = Segment { address, length };
            chain.count += 1;
            if flags & NEXT == 0 {
                return Ok(chain);
            }
            next = after;
        }
    }

    /// Puts a request back, answered with `written` bytes.
    pub fn put(&mut self, memory: &impl Memory, head: u16, written: u32) {
        assert!(self.is_ready);
        assert!(self.taken != self.put, "it was never taken");
        let place = u64::from(self.put.0 % self.entries);
        let mut bytes = [0; 8];
        bytes[..4].copy_from_slice(&u32::from(head).to_le_bytes());
        bytes[4..].copy_from_slice(&written.to_le_bytes());
        memory.write(self.used + 4 + place * 8, &bytes);
        self.put += 1;
        memory.store(self.used + 2, self.put.0);
    }

    /// Has the machine ring for the next request, and answers whether one
    /// came before it knew.
    pub fn listen(&self, memory: &impl Memory) -> bool {
        self.is_ready && self.listen_past(memory, self.taken.0)
    }

    /// Has the machine ring once it has made more than `count` requests in
    /// all, and answers whether it already has.
    pub fn listen_past(&self, memory: &impl Memory, count: u16) -> bool {
        assert!(self.is_ready);
        let entries = u64::from(self.entries);
        memory.store(self.used + 4 + entries * 8, count);
        memory.fence();
        self.made(memory) != count
    }

    /// How many requests the machine has made in all.
    pub fn made(&self, memory: &impl Memory) -> u16 {
        assert!(self.is_ready);
        memory.load(self.available + 2)
    }

    /// Whether the machine wants to be told of what was put back since it
    /// was last asked.
    pub fn is_waited_for(&mut self, memory: &impl Memory) -> bool {
        if !self.is_ready || self.asked == self.put {
            return false;
        }
        memory.fence();
        let entries = u64::from(self.entries);
        let at = Wrapping(memory.load(self.available + 4 + entries * 2));
        let before = std::mem::replace(&mut self.asked, self.put);
        // The one it waits for is among them.
        self.put - at - Wrapping(1) < self.put - before
    }

    /// Requests taken and not put back.
    pub fn under_way(&self) -> u16 {
        (self.taken - self.put).0
    }

    pub(crate) fn save(&self, to: &mut Writer) {
        assert_eq!(self.under_way(), 0, "nothing under way is saved");
        to.u16(self.entries);
        to.bool(self.is_ready);
        for address in [self.descriptors, self.available, self.used] {
            to.u64(address);
        }
        for count in [self.taken, self.put, self.asked] {
            to.u16(count.0);
        }
    }

    pub(crate) fn load(from: &mut Reader<'_>, memory: &impl Memory) -> Result<Self, Wrong> {
        let mut queue = Queue {
            entries: from.u16()?,
            is_ready: from.bool()?,
            descriptors: from.u64()?,
            available: from.u64()?,
            used: from.u64()?,
            taken: Wrapping(from.u16()?),
            put: Wrapping(from.u16()?),
            asked: Wrapping(from.u16()?),
        };
        let is_right = queue.under_way() == 0 && (!queue.is_ready || queue.make_ready(memory));
        is_right.then_some(queue).ok_or(Wrong)
    }
}
