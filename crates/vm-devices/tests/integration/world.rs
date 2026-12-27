//! What the stories share: chance, memory, and the system's end of a queue,
//! written from virtio's own description and not from the devices' code.

use std::cell::RefCell;
use std::collections::VecDeque;

use vm_devices::plan::MEMORY;
use vm_devices::{Memory, Segment, Wrote};

/// Chance that comes out the same for the same seed (splitmix64).
pub struct Dice(pub u64);

impl Dice {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut out = self.0;
        out = (out ^ out >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        out = (out ^ out >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        out ^ out >> 31
    }

    pub fn below(&mut self, end: u64) -> u64 {
        self.next() % end
    }

    pub fn one_in(&mut self, many: u64) -> bool {
        self.below(many) == 0
    }

    pub fn bytes(&mut self, count: usize) -> Vec<u8> {
        (0..count).map(|_| self.next() as u8).collect()
    }
}

/// Memory that nothing may reach past.
pub struct Pages(RefCell<Vec<u8>>);

impl Pages {
    pub fn new(size: usize) -> Self {
        Pages(RefCell::new(vec![0; size]))
    }

    fn at(&self, address: u64, length: usize) -> std::ops::Range<usize> {
        assert!(
            self.holds(address, length as u64),
            "{address:#x} is outside"
        );
        let start = (address - MEMORY) as usize;
        start..start + length
    }

    pub fn get(&self, address: u64, length: usize) -> Vec<u8> {
        self.0.borrow()[self.at(address, length)].to_vec()
    }

    pub fn u16(&self, address: u64) -> u16 {
        u16::from_le_bytes(self.get(address, 2).try_into().unwrap())
    }

    pub fn u32(&self, address: u64) -> u32 {
        u32::from_le_bytes(self.get(address, 4).try_into().unwrap())
    }
}

impl Memory for Pages {
    fn holds(&self, address: u64, length: u64) -> bool {
        let size = self.0.borrow().len() as u64;
        address
            .checked_sub(MEMORY)
            .and_then(|at| at.checked_add(length))
            .is_some_and(|end| end <= size)
    }

    fn read(&self, address: u64, into: &mut [u8]) {
        into.copy_from_slice(&self.0.borrow()[self.at(address, into.len())]);
    }

    fn write(&self, address: u64, from: &[u8]) {
        let at = self.at(address, from.len());
        self.0.borrow_mut()[at].copy_from_slice(from);
    }

    fn load(&self, address: u64) -> u16 {
        self.u16(address)
    }

    fn store(&self, address: u64, value: u16) {
        self.write(address, &value.to_le_bytes());
    }

    fn fence(&self) {}
}

/// A device's registers, whichever device it is.
pub trait Registers {
    fn read(&self, offset: u64) -> u32;
    fn write(&mut self, memory: &Pages, offset: u64, value: u32) -> Wrote;
}

macro_rules! registers {
    ($($device:ty),*) => {$(
        impl Registers for $device {
            fn read(&self, offset: u64) -> u32 {
                self.read(offset)
            }

            fn write(&mut self, memory: &Pages, offset: u64, value: u32) -> Wrote {
                self.write(memory, offset, value)
            }
        }
    )*};
}
registers!(vm_devices::Disk, vm_devices::Socket);

pub const ENTRIES: u16 = 64;
/// The room one queue takes with its table, its two rings and a table for
/// each entry.
pub const QUEUE: u64 = 0x1_0000;
const TABLES: u64 = 0x1000;
/// How many segments a table of an entry's own has.
const TABLE: usize = 48;

/// The system's end of a queue.
pub struct Driver {
    number: u32,
    at: u64,
    free: VecDeque<u16>,
    added: u16,
    seen: u16,
    /// Which entries each request took.
    taken: Vec<Vec<u16>>,
}

/// Starts a device the way a driver does, and answers what it can do.
pub fn begin(device: &mut impl Registers, memory: &Pages) -> u64 {
    assert_eq!(device.read(0x000), 0x7472_6976);
    assert_eq!(device.read(0x004), 2);
    device.write(memory, 0x070, 0);
    assert_eq!(device.read(0x070), 0);
    device.write(memory, 0x070, 1);
    device.write(memory, 0x070, 3);
    let mut features = 0;
    for half in [0, 1] {
        device.write(memory, 0x014, half);
        features |= u64::from(device.read(0x010)) << (half * 32);
    }
    for half in [0, 1] {
        device.write(memory, 0x024, half);
        device.write(memory, 0x020, (features >> (half * 32)) as u32);
    }
    device.write(memory, 0x070, 11);
    assert_eq!(device.read(0x070), 11, "it takes what it offered");
    features
}

pub fn finish(device: &mut impl Registers, memory: &Pages) {
    device.write(memory, 0x070, 15);
    assert_eq!(device.read(0x070), 15);
}

impl Driver {
    pub fn new(device: &mut impl Registers, memory: &Pages, number: u32, at: u64) -> Self {
        device.write(memory, 0x030, number);
        assert!(device.read(0x034) >= ENTRIES.into());
        device.write(memory, 0x038, ENTRIES.into());
        for (offset, address) in [(0x080, at), (0x090, at + 0x400), (0x0a0, at + 0x800)] {
            device.write(memory, offset, address as u32);
            device.write(memory, offset + 4, (address >> 32) as u32);
        }
        device.write(memory, 0x044, 1);
        assert_eq!(device.read(0x044), 1);
        Driver {
            number,
            at,
            free: (0..ENTRIES).collect(),
            added: 0,
            seen: 0,
            taken: vec![Vec::new(); ENTRIES.into()],
        }
    }

    fn describe(&self, memory: &Pages, at: u64, segment: Segment, flags: u16, next: u16) {
        memory.write(at, &segment.address.to_le_bytes());
        memory.write(at + 8, &segment.length.to_le_bytes());
        memory.write(at + 12, &flags.to_le_bytes());
        memory.write(at + 14, &next.to_le_bytes());
    }

    /// Asks for something, if there is room to: what is to be read, then
    /// what is to be written. Answers what to know it by.
    pub fn add(
        &mut self,
        memory: &Pages,
        dice: &mut Dice,
        readable: &[Segment],
        writable: &[Segment],
    ) -> Option<u16> {
        let count = readable.len() + writable.len();
        let is_apart = count <= TABLE && (count > 4 || dice.one_in(2));
        let takes = if is_apart { 1 } else { count };
        if self.free.len() < takes {
            return None;
        }
        let entries: Vec<u16> = self.free.drain(..takes).collect();
        let head = entries[0];
        let table = self.at + TABLES + u64::from(head) * TABLE as u64 * 16;
        for (at, &segment) in readable.iter().chain(writable).enumerate() {
            let is_last = at + 1 == count;
            let flags = u16::from(!is_last) | u16::from(at >= readable.len()) << 1;
            let (place, next) = if is_apart {
                (table + at as u64 * 16, at as u16 + 1)
            } else {
                let place = self.at + u64::from(entries[at]) * 16;
                (place, entries.get(at + 1).copied().unwrap_or(0))
            };
            self.describe(memory, place, segment, flags, next);
        }
        if is_apart {
            let whole = Segment {
                address: table,
                length: count as u32 * 16,
            };
            self.describe(memory, self.at + u64::from(head) * 16, whole, 4, 0);
        }
        self.taken[usize::from(head)] = entries;
        let ring = self.at + 0x400;
        let place = ring + 4 + u64::from(self.added % ENTRIES) * 2;
        memory.write(place, &head.to_le_bytes());
        self.added = self.added.wrapping_add(1);
        memory.store(ring + 2, self.added);
        Some(head)
    }

    /// Rings, where the device asked to be rung since `before` were added.
    pub fn ring(&self, device: &mut impl Registers, memory: &Pages, before: u16) -> Wrote {
        let asked = memory.u16(self.at + 0x800 + 4 + u64::from(ENTRIES) * 8);
        let new = self.added.wrapping_sub(asked).wrapping_sub(1);
        if new < self.added.wrapping_sub(before) {
            device.write(memory, 0x050, self.number)
        } else {
            Wrote::Nothing
        }
    }

    pub fn added(&self) -> u16 {
        self.added
    }

    /// What was put back next, with how much was written into it.
    pub fn take(&mut self, memory: &Pages) -> Option<(u16, u32)> {
        let ring = self.at + 0x800;
        let count = memory.u16(ring + 2);
        assert!(count.wrapping_sub(self.seen) <= ENTRIES);
        if count == self.seen {
            // It waits for the next, and wants to hear of it.
            let at = self.at + 0x400 + 4 + u64::from(ENTRIES) * 2;
            memory.store(at, self.seen);
            return None;
        }
        let place = ring + 4 + u64::from(self.seen % ENTRIES) * 8;
        let (head, length) = (memory.u32(place), memory.u32(place + 4));
        self.seen = self.seen.wrapping_add(1);
        let entries = std::mem::take(&mut self.taken[head as usize]);
        assert!(!entries.is_empty(), "it was put back twice, or never asked");
        self.free.extend(entries);
        Some((head as u16, length))
    }

    /// Whether anything was put back that wasn't taken.
    pub fn has_more(&self, memory: &Pages) -> bool {
        memory.u16(self.at + 0x800 + 2) != self.seen
    }
}

/// Cuts a stretch of memory into segments.
pub fn cut(dice: &mut Dice, mut address: u64, mut length: u32, most: usize) -> Vec<Segment> {
    let mut segments = Vec::new();
    while length > 0 {
        let some = if segments.len() + 1 == most || dice.one_in(3) {
            length
        } else {
            1 + dice.below(length.into()) as u32
        };
        segments.push(Segment {
            address,
            length: some,
        });
        address += u64::from(some);
        length -= some;
    }
    segments
}
