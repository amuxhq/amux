use std::collections::HashMap;

use vm_devices::plan::MEMORY;
use vm_devices::{BLOCK, Disk, Memory as _, Reader, SECTOR, Ticket, Work, Writer};

use crate::world::{Dice, Driver, Pages, QUEUE, begin, cut, finish};

const SIZE: usize = 256 << 10;
/// Each request has a room of its own in memory.
const ROOMS: u64 = MEMORY + QUEUE;
const ROOM: u64 = 0x5000;
const MOST: u64 = 32;

/// A request the system waits for.
struct Asked {
    room: u64,
    what: What,
}

enum What {
    Read { from: u64, length: usize },
    Write { to: u64, bytes: Vec<u8> },
    Flush,
    Free { from: u64, length: u64 },
}

struct Story {
    memory: Pages,
    disk: Disk,
    driver: Driver,
    /// The file as it is, and which work on it was handed out.
    file: Vec<u8>,
    under_way: Vec<(Ticket, Work)>,
    /// What the system would find: each byte may be any of these, more than
    /// one where a write failed halfway or was freed.
    may_be: Vec<Vec<u8>>,
    asked: HashMap<u16, Asked>,
    rooms: Vec<u64>,
}

pub fn story(dice: &mut Dice) {
    let memory = Pages::new((QUEUE + ROOM * MOST) as usize);
    let mut disk = Disk::new(SIZE as u64, false, "disk");
    begin(&mut disk, &memory);
    let driver = Driver::new(&mut disk, &memory, 0, MEMORY);
    finish(&mut disk, &memory);
    let mut story = Story {
        memory,
        disk,
        driver,
        file: vec![0; SIZE],
        under_way: Vec::new(),
        may_be: vec![vec![0]; SIZE],
        asked: HashMap::new(),
        rooms: (0..MOST).map(|room| ROOMS + room * ROOM).collect(),
    };
    for _ in 0..400 {
        match dice.below(10) {
            0..4 => story.ask(dice),
            4..8 => story.work(dice),
            8 => story.hear(),
            _ if dice.one_in(4) => story.sleep(dice),
            _ => {}
        }
    }
    while !story.asked.is_empty() {
        let was_asked = story.asked.len();
        while !story.under_way.is_empty() {
            story.work(dice);
        }
        story.hear();
        assert!(story.asked.len() < was_asked, "requests nobody answers");
    }
}

impl Story {
    /// Asks for something no request under way touches, as a filesystem does.
    fn ask(&mut self, dice: &mut Dice) {
        let Some(room) = self.rooms.pop() else {
            return;
        };
        let sectors = SIZE as u64 / SECTOR;
        let first = dice.below(sectors);
        let count = 1 + dice.below((sectors - first).min(16));
        let (at, length) = (first * SECTOR, count * SECTOR);
        let is_free = self.asked.values().all(|one| match &one.what {
            What::Read { from, length: has } => at + length <= *from || *from + *has as u64 <= at,
            What::Write { to, bytes } => at + length <= *to || *to + bytes.len() as u64 <= at,
            What::Free { from, length: has } => at + length <= *from || *from + has <= at,
            What::Flush => true,
        });
        if !is_free {
            self.rooms.push(room);
            return;
        }
        let (kind, what) = match dice.below(8) {
            0..3 => (
                0,
                What::Read {
                    from: at,
                    length: length as usize,
                },
            ),
            3..6 => (
                1,
                What::Write {
                    to: at,
                    bytes: dice.bytes(length as usize),
                },
            ),
            6 => (4, What::Flush),
            _ => (11, What::Free { from: at, length }),
        };
        // The header, the answer, and the data at the end of the room.
        let mut header = [0; 16];
        header[0] = kind;
        if kind != 4 && kind != 11 {
            header[8..].copy_from_slice(&first.to_le_bytes());
        }
        self.memory.write(room, &header);
        self.memory.write(room + 16, &[0xff]);
        let data = room + 0x100;
        let mut readable = cut(dice, room, 16, 3);
        let mut writable = Vec::new();
        match &what {
            What::Read { length, .. } => writable = cut(dice, data, *length as u32, 20),
            What::Write { bytes, .. } => {
                self.memory.write(data, bytes);
                readable.extend(cut(dice, data, bytes.len() as u32, 20));
            }
            What::Free { from, length } => {
                self.memory.write(data, &(from / SECTOR).to_le_bytes());
                let sectors = (length / SECTOR) as u32;
                self.memory.write(data + 8, &sectors.to_le_bytes());
                self.memory.write(data + 12, &[0; 4]);
                readable.extend(cut(dice, data, 16, 2));
            }
            What::Flush => {}
        }
        writable.extend(cut(dice, room + 16, 1, 1));
        let before = self.driver.added();
        let Some(head) = self.driver.add(&self.memory, dice, &readable, &writable) else {
            self.rooms.push(room);
            return;
        };
        self.asked.insert(head, Asked { room, what });
        self.driver.ring(&mut self.disk, &self.memory, before);
        self.collect();
    }

    fn collect(&mut self) {
        while let Some(next) = self.disk.next(&self.memory) {
            self.under_way.push(next);
        }
    }

    /// One piece of work gets done, whichever, or fails with some of it done.
    fn work(&mut self, dice: &mut Dice) {
        if self.under_way.is_empty() {
            return;
        }
        let at = dice.below(self.under_way.len() as u64) as usize;
        let (ticket, work) = self.under_way.swap_remove(at);
        let went_well = !dice.one_in(20);
        let share = |length: u64, dice: &mut Dice| match went_well {
            true => length,
            false => dice.below(length),
        };
        match work {
            Work::Read { from, into } => {
                let mut at = from as usize;
                for segment in into.all() {
                    let length = segment.length as usize;
                    self.memory
                        .write(segment.address, &self.file[at..at + length]);
                    at += length;
                }
            }
            Work::Write { to, from } => {
                let mut bytes = Vec::new();
                for segment in from.all() {
                    let some = self.memory.get(segment.address, segment.length as usize);
                    bytes.extend(some);
                }
                bytes.truncate(share(bytes.len() as u64, dice) as usize);
                self.file[to as usize..][..bytes.len()].copy_from_slice(&bytes);
            }
            Work::Free { from, length } => {
                assert!(from.is_multiple_of(BLOCK) && length.is_multiple_of(BLOCK));
                self.file[from as usize..][..share(length, dice) as usize].fill(0);
            }
            Work::Flush => {}
        }
        self.disk.done(&self.memory, ticket, went_well);
        self.collect();
    }

    /// The system reads its answers and checks them.
    fn hear(&mut self) {
        while let Some((head, _)) = self.driver.take(&self.memory) {
            let asked = self.asked.remove(&head).expect("it was asked");
            let answer = self.memory.get(asked.room + 16, 1)[0];
            assert!(answer <= 1, "answered {answer}");
            let went_well = answer == 0;
            match asked.what {
                What::Read { from, length } if went_well => {
                    let read = self.memory.get(asked.room + 0x100, length);
                    for (at, byte) in read.into_iter().enumerate() {
                        let may_be = &self.may_be[from as usize + at];
                        assert!(may_be.contains(&byte), "read wrong at {at} of {from}");
                    }
                }
                What::Write { to, bytes } => {
                    for (at, byte) in bytes.into_iter().enumerate() {
                        let may_be = &mut self.may_be[to as usize + at];
                        if went_well {
                            may_be.clear();
                        }
                        may_be.push(byte);
                    }
                }
                What::Free { from, length } => {
                    for may_be in &mut self.may_be[from as usize..][..length as usize] {
                        may_be.push(0);
                    }
                }
                What::Read { .. } | What::Flush => {}
            }
            self.rooms.push(asked.room);
        }
    }

    /// The machine sleeps with requests waiting and answers unread, once what
    /// was under way is done, and wakes with devices that know only what was
    /// saved.
    fn sleep(&mut self, dice: &mut Dice) {
        while !self.under_way.is_empty() {
            self.work(dice);
        }
        let mut to = Writer::default();
        self.disk.save(&mut to);
        let was_calling = self.disk.is_calling();
        let saved = to.finish();
        let mut disk = Disk::new(SIZE as u64, false, "disk");
        let mut from = Reader::new(&saved).unwrap();
        disk.load(&mut from, &self.memory).unwrap();
        from.finish().unwrap();
        self.disk = disk;
        assert_eq!(self.disk.is_calling(), was_calling);
        self.collect();
    }
}
