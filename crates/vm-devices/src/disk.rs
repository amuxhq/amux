use crate::memory::{Memory, Segment};
use crate::queue::{Chain, SEGMENTS, length, parts};
use crate::saved::{Reader, Writer, Wrong};
use crate::window::{Kind, Window, Wrote};

/// The most reads and writes under way at once.
pub const AT_ONCE: usize = 64;
/// What a disk's size and every place on it are told in.
pub const SECTOR: u64 = 512;
/// The Mac gives a file's room back in blocks of this size.
pub const BLOCK: u64 = 4096;
/// The most one request frees, so that none keeps others waiting for long.
const MOST_FREED: u64 = 1 << 30;

const HEADER: u64 = 16;
/// How long the name is that a disk is known by inside.
const NAME: usize = 20;

const SEGMENTS_MAX: u64 = 1 << 2;
const READ_ONLY: u64 = 1 << 5;
const FLUSHES: u64 = 1 << 9;
const DISCARDS: u64 = 1 << 13;

const READ: u32 = 0;
const WRITE: u32 = 1;
const FLUSH: u32 = 4;
const GET_NAME: u32 = 8;
const DISCARD: u32 = 11;

const DONE: u8 = 0;
const FAILED: u8 = 1;
const UNKNOWN: u8 = 2;

/// Where in the machine's memory a read goes or a write comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segments {
    segments: [Segment; SEGMENTS],
    count: usize,
}

impl Segments {
    fn of(all: &[Segment], offset: u64, length: u64) -> Self {
        let mut some = Segments {
            segments: [Segment::default(); SEGMENTS],
            count: 0,
        };
        let whole = parts(all, offset, length, |segment| {
            some.segments[some.count] = segment;
            some.count += 1;
        });
        assert!(whole);
        some
    }

    pub fn all(&self) -> &[Segment] {
        &self.segments[..self.count]
    }
}

/// What is to be done with the disk's file.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(clippy::large_enum_variant, reason = "there are few, and none is kept")]
pub enum Work {
    Read {
        from: u64,
        into: Segments,
    },
    Write {
        to: u64,
        from: Segments,
    },
    /// Every write that is done stays done, whatever happens to the Mac.
    Flush,
    /// What is there may be lost, and its room given back.
    Free {
        from: u64,
        length: u64,
    },
}

/// Names one piece of work until it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(u8);

#[derive(Clone, Copy, Debug)]
struct UnderWay {
    head: u16,
    /// Where the answer goes, after this many bytes of what is read.
    answer: u64,
    read: u32,
    /// The machine reset the disk since.
    is_forgotten: bool,
}

#[derive(Debug)]
pub struct Disk {
    window: Window<1>,
    sectors: u64,
    is_read_only: bool,
    name: [u8; NAME],
    under_way: [Option<UnderWay>; AT_ONCE],
}

impl Disk {
    /// A disk of `size` bytes, known inside by `name`.
    pub fn new(size: u64, is_read_only: bool, name: &str) -> Self {
        assert!(size.is_multiple_of(SECTOR));
        let mut features = SEGMENTS_MAX | FLUSHES;
        features |= if is_read_only { READ_ONLY } else { DISCARDS };
        let mut bytes = [0; NAME];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        Disk {
            window: Window::new(Kind {
                id: 2,
                features,
                queues: 1,
            }),
            sectors: size / SECTOR,
            is_read_only,
            name: bytes,
            under_way: [None; AT_ONCE],
        }
    }

    pub fn is_calling(&self) -> bool {
        self.window.is_calling()
    }

    pub fn read(&self, offset: u64) -> u32 {
        match offset {
            0x100 => self.sectors as u32,
            0x104 => (self.sectors >> 32) as u32,
            // The most segments of data beside the header and the answer.
            0x10c => SEGMENTS as u32 - 2,
            // Freeing: the most at once, in how many pieces, and aligned how.
            0x124 => (MOST_FREED / SECTOR) as u32,
            0x128 => 1,
            0x12c => (BLOCK / SECTOR) as u32,
            offset => self.window.read(offset),
        }
    }

    pub fn write(&mut self, memory: &impl Memory, offset: u64, value: u32) -> Wrote {
        let wrote = self.window.write(memory, offset, value);
        if wrote == Wrote::Reset {
            for one in self.under_way.iter_mut().flatten() {
                one.is_forgotten = true;
            }
        }
        wrote
    }

    pub fn under_way(&self) -> usize {
        self.under_way.iter().flatten().count()
    }

    /// The next thing to do, until there is none or as many are under way as
    /// may be. Work under way together may be done in any order: the machine
    /// waits for one before it asks for another that depends on it.
    pub fn next(&mut self, memory: &impl Memory) -> Option<(Ticket, Work)> {
        while let Some(free) = self.under_way.iter().position(Option::is_none) {
            let Some(chain) = self.window.take(memory, 0) else {
                break;
            };
            let read = length(chain.writable()).saturating_sub(1);
            match self.work(memory, &chain) {
                Ok(work) => {
                    let mut answer = 0;
                    parts(chain.writable(), read, 1, |byte| answer = byte.address);
                    self.under_way[free] = Some(UnderWay {
                        head: chain.head(),
                        answer,
                        read: read as u32,
                        is_forgotten: false,
                    });
                    return Some((Ticket(free as u8), work));
                }
                Err(answer) => {
                    let written = if chain.write(memory, read, &[answer]) {
                        read as u32 + 1
                    } else {
                        0
                    };
                    self.window.put(memory, 0, chain.head(), written);
                }
            }
        }
        self.window.call(memory, 0);
        None
    }

    /// What a request asks for, or its answer.
    fn work(&self, memory: &impl Memory, chain: &Chain) -> Result<Work, u8> {
        let mut header = [0; HEADER as usize];
        if !chain.read(memory, 0, &mut header) {
            return Err(FAILED);
        }
        let kind = u32::from_le_bytes(header[..4].try_into().unwrap());
        let sector = u64::from_le_bytes(header[8..].try_into().unwrap());
        let given = length(chain.readable()) - HEADER;
        let wanted = length(chain.writable()).checked_sub(1).ok_or(FAILED)?;
        let is_on_disk = |sector: u64, length: u64| {
            length.is_multiple_of(SECTOR)
                && sector
                    .checked_add(length / SECTOR)
                    .is_some_and(|end| end <= self.sectors)
        };
        match kind {
            READ if is_on_disk(sector, wanted) => Ok(Work::Read {
                from: sector * SECTOR,
                into: Segments::of(chain.writable(), 0, wanted),
            }),
            WRITE if !self.is_read_only && is_on_disk(sector, given) => Ok(Work::Write {
                to: sector * SECTOR,
                from: Segments::of(chain.readable(), HEADER, given),
            }),
            FLUSH => Ok(Work::Flush),
            DISCARD if !self.is_read_only => {
                let mut what = [0; 16];
                if given != 16 || !chain.read(memory, HEADER, &mut what) {
                    return Err(FAILED);
                }
                let sector = u64::from_le_bytes(what[..8].try_into().unwrap());
                let count = u32::from_le_bytes(what[8..12].try_into().unwrap());
                let length = u64::from(count) * SECTOR;
                if !is_on_disk(sector, length) || length > MOST_FREED {
                    return Err(FAILED);
                }
                // What of it is whole blocks: the rest is somebody else's.
                let from = (sector * SECTOR).next_multiple_of(BLOCK);
                let end = (sector * SECTOR + length) / BLOCK * BLOCK;
                if end <= from {
                    return Err(DONE);
                }
                Ok(Work::Free {
                    from,
                    length: end - from,
                })
            }
            GET_NAME => {
                let name = &self.name[..NAME.min(wanted as usize)];
                chain.write(memory, 0, name);
                Err(DONE)
            }
            READ | WRITE | DISCARD => Err(FAILED),
            _ => Err(UNKNOWN),
        }
    }

    /// Tells the machine how a piece of work went. There may be more to do
    /// after it.
    pub fn done(&mut self, memory: &impl Memory, ticket: Ticket, went_well: bool) {
        let one = self.under_way[usize::from(ticket.0)].take();
        let one = one.expect("it is under way until it is done, once");
        if one.is_forgotten {
            return;
        }
        memory.write(one.answer, &[if went_well { DONE } else { FAILED }]);
        self.window.put(memory, 0, one.head, one.read + 1);
        self.window.call(memory, 0);
    }

    pub fn save(&self, to: &mut Writer) {
        assert_eq!(self.under_way(), 0, "nothing under way is saved");
        to.u64(self.sectors);
        to.bool(self.is_read_only);
        self.window.save(to);
    }

    pub fn load(&mut self, from: &mut Reader<'_>, memory: &impl Memory) -> Result<(), Wrong> {
        if from.u64()? != self.sectors || from.bool()? != self.is_read_only {
            return Err(Wrong);
        }
        self.window.load(from, memory)
    }
}
