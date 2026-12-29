use std::collections::HashMap;

use vm_devices::plan::MEMORY;
use vm_devices::{Got, Line, Memory as _, Reader, Segment, Socket, Stands, Writer, Wrote};

use crate::world::{Dice, Driver, ENTRIES, Pages, QUEUE, begin, finish};

const ROOMS: u64 = MEMORY + 3 * QUEUE;
/// What each packet has: as much as Linux gives those it receives.
const ROOM: u64 = 0x1000;
const HEADER: usize = 44;
const EVENT: usize = 4;
/// How much the system holds for each connection.
const HOLDS: u32 = 9000;
/// The port somebody listens on, on either side, and one nobody does.
const LISTENS: u32 = 1025;
const NOBODY: u32 = 9;
/// The most each has to say.
const MOST: u64 = 60_000;

/// Somebody at one end of a connection. It says its own number and then
/// what follows from it, so whoever hears it can tell whether it is whole.
struct Speaker {
    says: Vec<u8>,
    said: usize,
    has_ended: bool,
    heard: Vec<u8>,
    heard_end: bool,
    /// It was refused, or the machine slept: it may be cut off anywhere.
    is_cut: bool,
}

fn speech(number: u64) -> Vec<u8> {
    let mut dice = Dice(number);
    let most = if dice.one_in(3) { 40 } else { MOST };
    let count = dice.below(most) as usize;
    let mut says = number.to_le_bytes().to_vec();
    says.extend(dice.bytes(count));
    says
}

impl Speaker {
    fn new(number: u64) -> Self {
        Speaker {
            says: speech(number),
            said: 0,
            has_ended: false,
            heard: Vec::new(),
            heard_end: false,
            is_cut: false,
        }
    }

    fn left(&self) -> usize {
        self.says.len() - self.said
    }

    /// What it heard is the first of somebody's speech, or all of it.
    fn check(&self) {
        let Some((number, _)) = self.heard.split_first_chunk() else {
            assert!(self.is_cut, "it heard nobody");
            return;
        };
        let whole = speech(u64::from_le_bytes(*number));
        assert!(whole.starts_with(&self.heard), "it heard something else");
        assert!(self.is_cut || self.heard.len() == whole.len(), "cut off");
    }
}

/// The system's end of a connection.
struct Inside {
    who: Speaker,
    is_open: bool,
    /// The Mac dialled it, and it hasn't answered.
    owes_answer: bool,
    /// Something came for it after it was gone.
    owes_reset: bool,
    is_gone: bool,
    taken: u32,
    other_holds: u32,
    other_took: u32,
}

struct Story {
    memory: Pages,
    socket: Socket,
    /// To the machine, from it, and events.
    drivers: [Driver; 3],
    rooms: HashMap<(usize, u16), u64>,
    free: Vec<u64>,
    /// By the machine's port and the Mac's.
    inside: Vec<((u32, u32), Inside)>,
    outside: Vec<(Option<Line>, Speaker)>,
    count: u64,
    /// The Mac's ports up to here were dialled from before the machine slept.
    slept_at: u32,
    dialled: u32,
}

pub fn story(dice: &mut Dice) {
    const PACKETS: u64 = 200;
    let memory = Pages::new((3 * QUEUE + ROOM * PACKETS) as usize);
    let mut socket = Socket::default();
    begin(&mut socket, &memory);
    let drivers = [0, 1, 2].map(|number| {
        let at = MEMORY + u64::from(number) * QUEUE;
        Driver::new(&mut socket, &memory, number, at)
    });
    finish(&mut socket, &memory);
    let mut story = Story {
        memory,
        socket,
        drivers,
        rooms: HashMap::new(),
        free: (0..PACKETS).map(|room| ROOMS + room * ROOM).collect(),
        inside: Vec::new(),
        outside: Vec::new(),
        count: 0,
        slept_at: 0,
        dialled: 0,
    };
    story.give(dice, 2, 8, EVENT);
    let sleeps = dice.one_in(3);
    for _ in 0..600 {
        match dice.below(16) {
            0 if story.count < 24 => story.dial_out(dice),
            1 if story.count < 24 => story.dial_in(dice),
            2..5 => story.give_room(dice, 40),
            5..9 => story.hear(dice),
            9..12 => story.speak(dice),
            12..15 => story.serve(dice),
            15 if sleeps && dice.one_in(20) => story.sleep(),
            _ => {}
        }
    }
    // Everybody finishes what they have to say.
    for _ in 0..2000 {
        story.give_room(dice, ENTRIES.into());
        story.hear(dice);
        story.speak(dice);
        story.serve(dice);
        if story.is_over() {
            break;
        }
    }
    assert!(story.is_over(), "something never ends");
    for (_, one) in &story.inside {
        one.who.check();
    }
    for (_, who) in &story.outside {
        who.check();
    }
}

impl Story {
    fn speaker(&mut self, dice: &mut Dice) -> Speaker {
        self.count += 1;
        Speaker::new(dice.next())
    }

    /// The system dials the Mac.
    fn dial_out(&mut self, dice: &mut Dice) {
        let port = if dice.one_in(5) { NOBODY } else { LISTENS };
        let key = (5000 + self.count as u32, port);
        let who = self.speaker(dice);
        let one = Inside {
            who,
            is_open: false,
            owes_answer: false,
            owes_reset: false,
            is_gone: false,
            taken: 0,
            other_holds: 0,
            other_took: 0,
        };
        self.inside.push((key, one));
        if !self.send(dice, self.inside.len() - 1, 1, 0, &[]) {
            self.inside.pop();
        }
    }

    /// A program dials the system.
    fn dial_in(&mut self, dice: &mut Dice) {
        let port = if dice.one_in(5) { NOBODY } else { LISTENS };
        if let Some(line) = self.socket.dial(&self.memory, port) {
            self.dialled += 1;
            let mut who = self.speaker(dice);
            who.is_cut = port == NOBODY;
            self.outside.push((Some(line), who));
        }
    }

    /// The system gives room for packets to it.
    fn give_room(&mut self, dice: &mut Dice, most: u64) {
        // A few are kept to say something with.
        let most = most.min((self.free.len() as u64).saturating_sub(80));
        let count = dice.below(most + 1);
        self.give(dice, 0, count, ROOM as usize);
    }

    fn give(&mut self, dice: &mut Dice, which: usize, count: u64, length: usize) {
        let before = self.drivers[which].added();
        for _ in 0..count {
            self.add(dice, which, length, None);
        }
        let rang = self.drivers[which].ring(&mut self.socket, &self.memory, before);
        if rang != Wrote::Nothing {
            self.socket.rang(&self.memory);
        }
    }

    fn add(&mut self, dice: &mut Dice, which: usize, length: usize, bytes: Option<&[u8]>) -> bool {
        let Some(address) = self.free.pop() else {
            return false;
        };
        let mut segments = vec![Segment {
            address,
            length: length as u32,
        }];
        // Its first part apart, as some versions of Linux have it.
        if length > HEADER && dice.one_in(2) {
            segments[0].length = HEADER as u32;
            segments.push(Segment {
                address: address + HEADER as u64,
                length: (length - HEADER) as u32,
            });
        }
        let (readable, writable) = match bytes {
            Some(bytes) => {
                self.memory.write(address, bytes);
                (&segments[..], &[][..])
            }
            None => (&[][..], &segments[..]),
        };
        let head = self.drivers[which].add(&self.memory, dice, readable, writable);
        match head {
            Some(head) => self.rooms.insert((which, head), address),
            None => {
                self.free.push(address);
                return false;
            }
        };
        true
    }

    /// The system sends a packet, if it has room to.
    fn send(&mut self, dice: &mut Dice, at: usize, what: u16, flags: u32, bytes: &[u8]) -> bool {
        while let Some((head, _)) = self.drivers[1].take(&self.memory) {
            self.free.push(self.rooms.remove(&(1, head)).unwrap());
        }
        let (key, one) = &self.inside[at];
        let mut packet = Vec::with_capacity(HEADER + bytes.len());
        packet.extend(3_u64.to_le_bytes());
        packet.extend(2_u64.to_le_bytes());
        for value in [key.0, key.1, bytes.len() as u32] {
            packet.extend(value.to_le_bytes());
        }
        packet.extend(1_u16.to_le_bytes());
        packet.extend(what.to_le_bytes());
        for value in [flags, HOLDS, one.taken] {
            packet.extend(value.to_le_bytes());
        }
        packet.extend(bytes);
        let before = self.drivers[1].added();
        let is_sent = self.add(dice, 1, packet.len(), Some(&packet));
        if is_sent && self.drivers[1].ring(&mut self.socket, &self.memory, before) != Wrote::Nothing
        {
            self.socket.rang(&self.memory);
        }
        is_sent
    }

    /// The system reads every packet it got, answering as Linux does.
    fn hear(&mut self, dice: &mut Dice) {
        while let Some((head, length)) = self.drivers[2].take(&self.memory) {
            let room = self.rooms.remove(&(2, head)).unwrap();
            assert_eq!(self.memory.get(room, length as usize), [0; 4]);
            self.free.push(room);
            for (_, one) in &mut self.inside {
                one.who.is_cut |= !one.is_gone;
                one.is_gone = true;
            }
            // Only now that it has acted on it.
            self.give(dice, 2, 1, EVENT);
        }
        while let Some((head, length)) = self.drivers[0].take(&self.memory) {
            let room = self.rooms.remove(&(0, head)).unwrap();
            let packet = self.memory.get(room, length as usize);
            self.free.push(room);
            self.hear_one(&packet);
        }
    }

    fn hear_one(&mut self, packet: &[u8]) {
        let number = |at: usize| u32::from_le_bytes(packet[at..at + 4].try_into().unwrap());
        let (mac, machine) = (number(16), number(20));
        assert_eq!(packet.len(), HEADER + number(24) as usize);
        let what = u16::from_le_bytes(packet[30..32].try_into().unwrap());
        let key = (machine, mac);
        let found = self.inside.iter_mut().find(|(one, _)| *one == key);
        if what == 1 {
            assert!(found.is_none());
            self.count += 1;
            let mut who = Speaker::new(u64::from(mac));
            who.is_cut = machine == NOBODY || mac < self.slept_at;
            let one = Inside {
                who,
                is_open: machine == LISTENS,
                owes_answer: true,
                owes_reset: false,
                is_gone: false,
                taken: 0,
                other_holds: number(36),
                other_took: number(40),
            };
            self.inside.push((key, one));
            return;
        }
        let (_, one) = found.expect("a packet for nobody");
        if one.is_gone {
            one.owes_reset = what != 3;
            return;
        }
        one.other_holds = number(36);
        one.other_took = number(40);
        match what {
            2 => one.is_open = true,
            3 => {
                one.is_gone = true;
                // Of one that was let in, the end of the story tells whether
                // it was cut off.
                one.who.is_cut |= !one.is_open;
            }
            4 => one.who.heard_end = true,
            5 => {
                assert!(one.is_open && !one.who.heard_end);
                one.who.heard.extend(&packet[HEADER..]);
                let waiting = one.who.heard.len() as u32 - one.taken;
                assert!(waiting <= HOLDS, "more came than there was room for");
            }
            6 => {}
            other => panic!("packet {other}"),
        }
    }

    /// The system's programs read, write and hang up.
    fn speak(&mut self, dice: &mut Dice) {
        for at in 0..self.inside.len() {
            let one = &self.inside[at].1;
            if one.is_gone {
                if one.owes_reset {
                    self.inside[at].1.owes_reset = !self.send(dice, at, 3, 0, &[]);
                }
                continue;
            }
            if one.owes_answer {
                let what = if one.is_open { 2 } else { 3 };
                let is_sent = self.send(dice, at, what, 0, &[]);
                let one = &mut self.inside[at].1;
                one.owes_answer = !is_sent;
                one.is_gone = is_sent && !one.is_open;
                continue;
            }
            if !one.is_open {
                continue;
            }
            let waiting = u64::from(one.who.heard.len() as u32 - one.taken);
            let reads = dice.below(waiting + 1) as u32;
            self.inside[at].1.taken += reads;
            if reads > 0 {
                self.send(dice, at, 6, 0, &[]);
            }
            let one = &self.inside[at].1;
            let room = one.other_holds - (one.who.said as u32 - one.other_took);
            let count = one
                .who
                .left()
                .min(room as usize)
                .min(ROOM as usize - HEADER);
            if count > 0 {
                let count = 1 + dice.below(count as u64) as usize;
                let bytes = one.who.says[one.who.said..][..count].to_vec();
                if self.send(dice, at, 5, 0, &bytes) {
                    self.inside[at].1.who.said += count;
                }
            } else if one.who.left() == 0 && !one.who.has_ended {
                self.inside[at].1.who.has_ended = self.send(dice, at, 4, 2, &[]);
            }
        }
    }

    /// The Mac's side does what it can, a bit at a time.
    fn serve(&mut self, dice: &mut Dice) {
        while let Some(line) = self.socket.changed() {
            if let Stands::Asked(port) = self.socket.stands(line) {
                let is_there = port == LISTENS;
                if is_there {
                    let who = self.speaker(dice);
                    self.outside.push((Some(line), who));
                }
                self.socket.answer(&self.memory, line, is_there);
            }
            let is_known = self.outside.iter().any(|(one, _)| *one == Some(line));
            if self.socket.stands(line) == Stands::Over && !is_known {
                self.socket.free_line(line);
            }
        }
        for (place, who) in &mut self.outside {
            let Some(line) = *place else {
                continue;
            };
            let held = self.socket.held(line);
            if !held.is_empty() {
                let count = 1 + dice.below(held.len() as u64) as usize;
                who.heard.extend(&held[..count]);
                self.socket.took(&self.memory, line, count);
            }
            who.heard_end |= self.socket.is_done(line);
            match self.socket.stands(line) {
                Stands::Over if self.socket.held(line).is_empty() => {
                    self.socket.free_line(line);
                    *place = None;
                    // Dialled before the system knew it had slept, and ended
                    // as it did, before a word was said.
                    who.is_cut |= who.heard.is_empty() && self.slept_at > 0;
                }
                Stands::Open if !who.has_ended => {
                    let mut most = dice.below(20_000) as usize;
                    self.socket.send(&self.memory, line, |piece| {
                        if who.left() == 0 {
                            who.has_ended = true;
                            return Got::End;
                        }
                        let count = piece.len().min(who.left()).min(most);
                        if count == 0 {
                            return Got::None;
                        }
                        piece[..count].copy_from_slice(&who.says[who.said..][..count]);
                        who.said += count;
                        most -= count;
                        Got::Bytes(count)
                    });
                }
                _ => {}
            }
        }
    }

    /// The machine sleeps, and wakes with none of its connections.
    fn sleep(&mut self) {
        let mut to = Writer::default();
        self.socket.save(&mut to);
        let saved = to.finish();
        self.socket = Socket::default();
        let mut from = Reader::new(&saved).unwrap();
        self.socket.load(&mut from, &self.memory).unwrap();
        from.finish().unwrap();
        self.socket.woke(&self.memory);
        self.slept_at = (1 << 30) + self.dialled;
        for (line, who) in &mut self.outside {
            who.is_cut |= line.take().is_some();
        }
        // The system has yet to hear of it, and may be told otherwise first.
        for (_, one) in &mut self.inside {
            one.who.is_cut |= !one.is_gone;
        }
    }

    fn is_over(&self) -> bool {
        self.outside.iter().all(|(line, _)| line.is_none())
            && self.inside.iter().all(|(_, one)| one.is_gone)
    }
}
