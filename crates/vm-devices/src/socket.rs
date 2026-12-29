//! Connections between the machine and the Mac, without a network between
//! them (virtio 1.2, "Socket Device"). Either side dials the other by a port
//! number.
//!
//! What comes from the machine is held here until the Mac's side takes it;
//! the machine is told how much room is left and never sends more. What goes
//! to the machine isn't held: it is read from the Mac's side only once the
//! machine has room for it.

use std::num::Wrapping;

use crate::memory::Memory;
use crate::queue::{Chain, length};
use crate::saved::{Reader, Writer, Wrong};
use crate::window::{Kind, Window, Wrote};

/// The most connections at once.
pub const CONNECTIONS: usize = 1024;
/// The most each holds of what the machine sent.
pub const HELD: usize = 128 << 10;
/// How many refusals wait for room at once. One too many is dropped, and its
/// sender gives up by itself.
const REFUSALS: usize = 256;

/// The machine's number, and the Mac's.
const MACHINE: u64 = 3;
const MAC: u64 = 2;
/// The Mac dials from ports from here on, one after another.
const DIALS_FROM: u32 = 1 << 30;

const TO_MACHINE: usize = 0;
const FROM_MACHINE: usize = 1;
const EVENTS: usize = 2;

const HEADER: usize = 44;
/// The most one packet to the machine carries.
const PIECE: usize = 64 << 10;

const STREAM: u16 = 1;
const REQUEST: u16 = 1;
const RESPONSE: u16 = 2;
const RESET: u16 = 3;
const SHUTDOWN: u16 = 4;
const DATA: u16 = 5;
const ROOM: u16 = 6;
const ASK_ROOM: u16 = 7;

const NO_MORE_TAKEN: u32 = 1;
const NO_MORE_SENT: u32 = 2;

/// Which connection, for as long as it isn't freed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Line(u16);

impl Line {
    pub fn number(self) -> usize {
        self.0.into()
    }
}

/// How a connection stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stands {
    #[default]
    Free,
    /// The machine dialled this port, and the Mac's side has yet to say
    /// whether anybody is there.
    Asked(u32),
    /// The Mac dialled, and the machine has yet to answer.
    Dialled,
    Open,
    /// It is over for the machine. What it sent may still be here.
    Over,
}

/// What came of asking the Mac's side for bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Got {
    Bytes(usize),
    /// None yet.
    None,
    /// There will be no more.
    End,
    /// The connection is broken.
    Broken,
}

#[derive(Clone, Copy, Debug, Default)]
struct Connection {
    stands: Stands,
    machine_port: u32,
    mac_port: u32,

    /// What the machine sent, that the Mac's side took, and that the machine
    /// knows was taken, since the start.
    came: Wrapping<u32>,
    taken: Wrapping<u32>,
    told: Wrapping<u32>,

    /// What was sent to the machine, that it took, and how much it holds.
    sent: Wrapping<u32>,
    received: Wrapping<u32>,
    holds: u32,

    /// Nothing more comes from the machine, or is taken by it.
    machine_ended: bool,
    machine_is_deaf: bool,
    mac_ended: bool,

    /// Packets the machine is owed.
    owes_request: bool,
    owes_response: bool,
    owes_room: bool,
    owes_end: bool,
}

impl Connection {
    fn held(&self) -> usize {
        (self.came - self.taken).0 as usize
    }

    fn room(&self) -> usize {
        self.holds.saturating_sub((self.sent - self.received).0) as usize
    }

    fn owes(&self) -> bool {
        self.owes_request || self.owes_response || self.owes_room || self.owes_end
    }
}

#[derive(Debug)]
pub struct Socket {
    window: Window<3>,
    connections: Box<[Connection; CONNECTIONS]>,
    /// One more than the last that isn't free.
    lines: usize,
    /// The ports of each, to find one by; the ports of one that is free or
    /// over are none.
    ports: Box<[u64; CONNECTIONS]>,
    held: Box<[u8]>,
    refusals: Vec<(u32, u32)>,
    next_port: u32,
    /// Those the Mac's side has to look at again.
    changed: Box<[bool; CONNECTIONS]>,
    lost: Lost,
    piece: Box<[u8; PIECE]>,
}

/// Whether the machine knows that its connections went as it slept. It ends
/// every connection it has as it hears of it, new ones too, so until it has,
/// nothing is sent to it or read from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lost {
    Known,
    Untold,
    /// It was told. It gives back what it was told in once it has acted on
    /// it, and has then given more than this in all.
    Told(u16),
}

const NO_PORTS: u64 = u64::MAX;

fn ports(machine: u32, mac: u32) -> u64 {
    u64::from(machine) << 32 | u64::from(mac)
}

struct Packet {
    from: u32,
    to: u32,
    length: u32,
    what: u16,
    flags: u32,
    holds: u32,
    received: u32,
}

impl Default for Socket {
    fn default() -> Self {
        Socket {
            window: Window::new(Kind {
                id: 19,
                features: 0,
                queues: 3,
            }),
            connections: vec![Connection::default(); CONNECTIONS]
                .into_boxed_slice()
                .try_into()
                .unwrap(),
            lines: 0,
            ports: Box::new([NO_PORTS; CONNECTIONS]),
            // Zeroed, so what is never used takes no memory.
            held: vec![0; CONNECTIONS * HELD].into_boxed_slice(),
            refusals: Vec::with_capacity(REFUSALS),
            next_port: DIALS_FROM,
            changed: Box::new([false; CONNECTIONS]),
            lost: Lost::Known,
            piece: Box::new([0; PIECE]),
        }
    }
}

impl Socket {
    pub fn is_calling(&self) -> bool {
        self.window.is_calling()
    }

    pub fn read(&self, offset: u64) -> u32 {
        match offset {
            0x100 => MACHINE as u32,
            0x104 => 0,
            offset => self.window.read(offset),
        }
    }

    pub fn write(&mut self, memory: &impl Memory, offset: u64, value: u32) -> Wrote {
        let wrote = self.window.write(memory, offset, value);
        if wrote == Wrote::Reset {
            self.end_all();
            self.lost = Lost::Known;
        }
        wrote
    }

    /// The connections whose standing, or what is held of them, may have
    /// moved since this was last asked.
    pub fn changed(&mut self) -> Option<Line> {
        let at = self.changed[..self.lines]
            .iter()
            .position(|&changed| changed)?;
        self.changed[at] = false;
        Some(Line(at as u16))
    }

    /// How many there may be: every one that is numbered past this is free.
    pub fn lines(&self) -> usize {
        self.lines
    }

    /// The connection numbered so, unless it is free.
    pub fn line(&self, number: usize) -> Option<Line> {
        (self.connections[number].stands != Stands::Free).then_some(Line(number as u16))
    }

    pub fn stands(&self, line: Line) -> Stands {
        self.connections[line.number()].stands
    }

    /// Reads all the machine sent.
    pub fn rang(&mut self, memory: &impl Memory) {
        if !self.knows(memory) {
            return;
        }
        while let Some(chain) = self.window.take(memory, FROM_MACHINE) {
            self.came(memory, &chain);
            self.window.put(memory, FROM_MACHINE, chain.head(), 0);
        }
        self.window.call(memory, FROM_MACHINE);
        self.send_owed(memory);
    }

    /// The Mac dials the machine at `port`, if there is a line free.
    pub fn dial(&mut self, memory: &impl Memory, port: u32) -> Option<Line> {
        let line = self.free()?;
        let mac_port = self.next_port;
        // One number after another, so that one isn't used again while the
        // machine may still think of it.
        self.next_port = mac_port.checked_add(1).unwrap_or(DIALS_FROM);
        self.open(line, port, mac_port, Stands::Dialled);
        self.connections[line.number()].owes_request = true;
        self.send_owed(memory);
        Some(line)
    }

    /// Somebody is there on the port the machine dialled, or nobody is.
    pub fn answer(&mut self, memory: &impl Memory, line: Line, is_there: bool) {
        let one = &mut self.connections[line.number()];
        assert!(matches!(one.stands, Stands::Asked(_)));
        if is_there {
            one.stands = Stands::Open;
            one.owes_response = true;
        } else {
            self.reset(line);
        }
        self.send_owed(memory);
    }

    /// What the machine sent and the Mac's side has yet to take, or the
    /// first of it.
    pub fn held(&self, line: Line) -> &[u8] {
        let one = &self.connections[line.number()];
        assert_ne!(one.stands, Stands::Free);
        let start = one.taken.0 as usize % HELD;
        let end = (start + one.held()).min(HELD);
        let base = line.number() * HELD;
        &self.held[base + start..base + end]
    }

    /// The Mac's side took the first `count` bytes of them.
    pub fn took(&mut self, memory: &impl Memory, line: Line, count: usize) {
        let one = &mut self.connections[line.number()];
        assert!(count <= one.held());
        one.taken += count as u32;
        // Telling it each time would cost more than the bytes do.
        if one.stands == Stands::Open && (one.taken - one.told).0 as usize >= HELD / 4 {
            one.owes_room = true;
            self.send_owed(memory);
        }
    }

    /// Whether the machine has sent all it will, and all of it was taken.
    pub fn is_done(&self, line: Line) -> bool {
        let one = &self.connections[line.number()];
        one.held() == 0 && (one.machine_ended || one.stands == Stands::Over)
    }

    /// Fills the room the machine has with what `read` puts in the piece it
    /// is given, until one of the two has no more. Answers whether `read`
    /// may have more once there is room.
    pub fn send(
        &mut self,
        memory: &impl Memory,
        line: Line,
        mut read: impl FnMut(&mut [u8]) -> Got,
    ) -> bool {
        self.send_owed(memory);
        let at = line.number();
        let has_more = loop {
            let one = &self.connections[at];
            if one.stands != Stands::Open || one.mac_ended {
                break false;
            }
            // It must hear that it was answered before it hears anything.
            if one.owes_response || one.room() == 0 || self.lost != Lost::Known {
                break true;
            }
            let Some(chain) = self.window.take(memory, TO_MACHINE) else {
                break true;
            };
            let fits = (length(chain.writable()) as usize).saturating_sub(HEADER);
            let most = fits.min(one.room()).min(PIECE);
            if most == 0 {
                self.window.is_broken();
                break false;
            }
            match read(&mut self.piece[..most]) {
                Got::Bytes(count) => {
                    assert!(0 < count && count <= most);
                    self.send_to(memory, at, &chain, DATA, 0, count);
                    self.connections[at].sent += count as u32;
                }
                got => {
                    self.window.queues[TO_MACHINE].leave(chain);
                    match got {
                        Got::End => self.mac_ended(line),
                        Got::Broken => self.reset(line),
                        _ => {}
                    }
                    break false;
                }
            }
        };
        self.window.call(memory, TO_MACHINE);
        self.send_owed(memory);
        has_more
    }

    /// The Mac's side takes nothing more, though there may be more to send.
    /// To the machine that is a broken connection.
    pub fn broke(&mut self, memory: &impl Memory, line: Line) {
        if self.stands(line) != Stands::Over {
            self.reset(line);
        }
        self.send_owed(memory);
    }

    /// The Mac's side is done with a connection that is over.
    pub fn free_line(&mut self, line: Line) {
        let at = line.number();
        assert_eq!(self.connections[at].stands, Stands::Over);
        assert_eq!(self.ports[at], NO_PORTS);
        self.connections[at] = Connection::default();
        self.changed[at] = false;
        while self.lines > 0 && self.connections[self.lines - 1].stands == Stands::Free {
            self.lines -= 1;
        }
    }

    /// The machine wakes with none of the connections it had.
    pub fn woke(&mut self, memory: &impl Memory) {
        self.lost = Lost::Untold;
        self.rang(memory);
    }

    /// Whether the machine knows which connections it has, once it is told.
    fn knows(&mut self, memory: &impl Memory) -> bool {
        if self.lost == Lost::Known {
            return true;
        }
        if !self.window.is_running() || !self.window.queues[EVENTS].is_ready {
            // Nobody is there to know of any.
            return false;
        }
        if self.lost == Lost::Untold {
            let given = self.window.queues[EVENTS].made(memory);
            if let Some(chain) = self.window.take(memory, EVENTS) {
                // The one event there is: every connection is gone.
                let whole = chain.write(memory, 0, &[0; 4]);
                let written = if whole { 4 } else { 0 };
                self.lost = Lost::Told(given);
                self.window.put(memory, EVENTS, chain.head(), written);
                self.window.call(memory, EVENTS);
            }
        }
        if let Lost::Told(given) = self.lost
            && self.window.queues[EVENTS].listen_past(memory, given)
        {
            self.lost = Lost::Known;
        }
        self.lost == Lost::Known
    }

    fn free(&self) -> Option<Line> {
        let mut all = self.connections.iter();
        let at = all.position(|one| one.stands == Stands::Free)?;
        Some(Line(at as u16))
    }

    fn open(&mut self, line: Line, machine_port: u32, mac_port: u32, stands: Stands) {
        let at = line.number();
        assert_eq!(self.connections[at].stands, Stands::Free);
        self.connections[at] = Connection {
            stands,
            machine_port,
            mac_port,
            ..Connection::default()
        };
        self.lines = self.lines.max(at + 1);
        self.ports[at] = ports(machine_port, mac_port);
        self.changed[at] = true;
    }

    /// It is over for the machine, as it knows or is about to be told.
    fn over(&mut self, at: usize) {
        self.ports[at] = NO_PORTS;
        self.changed[at] = true;
        let one = &mut self.connections[at];
        one.stands = Stands::Over;
        one.owes_request = false;
        one.owes_response = false;
        one.owes_room = false;
        one.owes_end = false;
    }

    fn reset(&mut self, line: Line) {
        let one = self.connections[line.number()];
        self.refuse(one.machine_port, one.mac_port);
        self.over(line.number());
    }

    fn refuse(&mut self, machine_port: u32, mac_port: u32) {
        if self.refusals.len() < REFUSALS {
            self.refusals.push((machine_port, mac_port));
        }
    }

    fn mac_ended(&mut self, line: Line) {
        let one = &mut self.connections[line.number()];
        one.mac_ended = true;
        if one.machine_ended {
            self.reset(line);
        } else {
            one.owes_end = true;
        }
    }

    fn end_all(&mut self) {
        self.refusals.clear();
        for at in 0..CONNECTIONS {
            if !matches!(self.connections[at].stands, Stands::Free | Stands::Over) {
                self.over(at);
            }
        }
    }

    /// One packet from the machine.
    fn came(&mut self, memory: &impl Memory, chain: &Chain) {
        let mut header = [0; HEADER];
        if !chain.read(memory, 0, &mut header) {
            self.window.is_broken();
            return;
        }
        let long = |at: usize| u64::from_le_bytes(header[at..at + 8].try_into().unwrap());
        let number = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
        let short = |at: usize| u16::from_le_bytes(header[at..at + 2].try_into().unwrap());
        let packet = Packet {
            from: number(16),
            to: number(20),
            length: number(24),
            what: short(30),
            flags: number(32),
            holds: number(36),
            received: number(40),
        };
        let is_ours = long(0) == MACHINE && long(8) == MAC && short(28) == STREAM;
        if !is_ours {
            if packet.what != RESET {
                self.refuse(packet.from, packet.to);
            }
            return;
        }
        let key = ports(packet.from, packet.to);
        let found = self.ports[..self.lines].iter().position(|&one| one == key);
        match found {
            Some(at) => self.came_for(memory, chain, at, &packet),
            None if packet.what == REQUEST => match self.free() {
                Some(line) if key != NO_PORTS => {
                    self.open(line, packet.from, packet.to, Stands::Asked(packet.to));
                    let one = &mut self.connections[line.number()];
                    one.holds = packet.holds;
                    one.received = Wrapping(packet.received);
                }
                _ => self.refuse(packet.from, packet.to),
            },
            None if packet.what == RESET => {}
            None => self.refuse(packet.from, packet.to),
        }
    }

    fn came_for(&mut self, memory: &impl Memory, chain: &Chain, at: usize, packet: &Packet) {
        let line = Line(at as u16);
        let one = &mut self.connections[at];
        one.holds = packet.holds;
        one.received = Wrapping(packet.received);
        self.changed[at] = true;
        match (packet.what, one.stands) {
            (RESET, _) => self.over(at),
            (RESPONSE, Stands::Dialled) => one.stands = Stands::Open,
            (DATA, Stands::Open) if !one.machine_ended => {
                let length = packet.length as usize;
                if length > HELD - one.held() || !self.keep(memory, chain, at, length) {
                    self.reset(line);
                }
            }
            (SHUTDOWN, Stands::Open) => {
                one.machine_ended |= packet.flags & NO_MORE_SENT != 0;
                one.machine_is_deaf |= packet.flags & NO_MORE_TAKEN != 0;
                // Once neither has more to say it is over, and this is how
                // the machine is told that all it sent has arrived.
                if one.machine_ended && (one.machine_is_deaf || one.mac_ended) {
                    self.reset(line);
                }
            }
            (ASK_ROOM, Stands::Open) => one.owes_room = true,
            (ROOM, Stands::Open) => {}
            _ => self.reset(line),
        }
    }

    /// Holds what a packet carries, which there is room for.
    fn keep(&mut self, memory: &impl Memory, chain: &Chain, at: usize, length: usize) -> bool {
        let one = &mut self.connections[at];
        let start = one.came.0 as usize % HELD;
        let first = length.min(HELD - start);
        let held = &mut self.held[at * HELD..(at + 1) * HELD];
        let whole = chain.read(memory, HEADER as u64, &mut held[start..start + first])
            && chain.read(memory, (HEADER + first) as u64, &mut held[..length - first]);
        if whole {
            one.came += length as u32;
        }
        whole
    }

    /// Sends what the machine is owed for as long as it has room for
    /// packets.
    fn send_owed(&mut self, memory: &impl Memory) {
        if self.lost != Lost::Known {
            return;
        }
        while let Some(&(machine_port, mac_port)) = self.refusals.first() {
            let Some(chain) = self.window.take(memory, TO_MACHINE) else {
                break;
            };
            self.refusals.remove(0);
            let packet = Packet {
                from: mac_port,
                to: machine_port,
                length: 0,
                what: RESET,
                flags: 0,
                holds: 0,
                received: 0,
            };
            self.send_packet(memory, &chain, &packet);
        }
        for at in 0..self.lines {
            while self.connections[at].owes() {
                let Some(chain) = self.window.take(memory, TO_MACHINE) else {
                    self.window.call(memory, TO_MACHINE);
                    return;
                };
                let one = &mut self.connections[at];
                let (what, flags) = if std::mem::take(&mut one.owes_request) {
                    (REQUEST, 0)
                } else if std::mem::take(&mut one.owes_response) {
                    (RESPONSE, 0)
                } else if std::mem::take(&mut one.owes_end) {
                    (SHUTDOWN, NO_MORE_SENT)
                } else {
                    (ROOM, 0)
                };
                self.send_to(memory, at, &chain, what, flags, 0);
            }
        }
        self.window.call(memory, TO_MACHINE);
    }

    /// Sends a packet of a connection, carrying the first `length` bytes of
    /// the piece.
    fn send_to(
        &mut self,
        memory: &impl Memory,
        at: usize,
        chain: &Chain,
        what: u16,
        flags: u32,
        length: usize,
    ) {
        let one = &mut self.connections[at];
        // Every packet says how much room there is.
        one.told = one.taken;
        one.owes_room = false;
        let packet = Packet {
            from: one.mac_port,
            to: one.machine_port,
            length: length as u32,
            what,
            flags,
            holds: HELD as u32,
            received: one.taken.0,
        };
        self.send_packet(memory, chain, &packet);
    }

    fn send_packet(&mut self, memory: &impl Memory, chain: &Chain, packet: &Packet) {
        let mut header = [0; HEADER];
        header[..8].copy_from_slice(&MAC.to_le_bytes());
        header[8..16].copy_from_slice(&MACHINE.to_le_bytes());
        for (at, value) in [
            (16, packet.from),
            (20, packet.to),
            (24, packet.length),
            (32, packet.flags),
            (36, packet.holds),
            (40, packet.received),
        ] {
            header[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        header[28..30].copy_from_slice(&STREAM.to_le_bytes());
        header[30..32].copy_from_slice(&packet.what.to_le_bytes());
        let length = packet.length as usize;
        let whole = chain.write(memory, 0, &header)
            && chain.write(memory, HEADER as u64, &self.piece[..length]);
        if !whole {
            self.window.is_broken();
        }
        let written = if whole { HEADER + length } else { 0 };
        self.window
            .put(memory, TO_MACHINE, chain.head(), written as u32);
    }

    /// Connections aren't saved: their other ends don't sleep.
    pub fn save(&self, to: &mut Writer) {
        to.u32(self.next_port);
        self.window.save(to);
    }

    pub fn load(&mut self, from: &mut Reader<'_>, memory: &impl Memory) -> Result<(), Wrong> {
        self.next_port = from.u32()?;
        self.window.load(from, memory)
    }
}
