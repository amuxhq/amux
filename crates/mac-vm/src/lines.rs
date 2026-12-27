//! The Mac's ends of the machine's connections. A program on the Mac dials
//! the machine through one socket file, saying which port; what the machine
//! dials is a socket file for each port, but for the one that opens
//! connections to the internet.

use std::io::{self, Read as _, Write as _};
use std::os::fd::AsRawFd as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use vm_devices::network::{self, WANTED, Wanted};
use vm_devices::{CONNECTIONS, Got, Line, Socket, Stands};

use crate::board::Board;
use crate::events::Events;
use crate::far::{self, Far};
use crate::ram::Ram;

/// How many programs may be saying which port they want at once.
const CALLERS: usize = 64;
/// The longest thing they say.
const SAID: usize = 32;

/// What events are numbered by: first the connections, then the callers, then
/// the one file they come through.
const FIRST_CALLER: usize = CONNECTIONS;
const DOOR: usize = FIRST_CALLER + CALLERS;
/// Numbers from here on are somebody else's.
pub const TAKEN: usize = DOOR + 1;

struct End {
    /// None for one whose wish isn't known yet, or can't be had.
    far: Option<Far>,
    has_wished: bool,
    /// What the machine is told before anything else, a byte.
    says: Option<u8>,
    /// It is being reached.
    is_reaching: bool,
    /// Something happened to it that wasn't looked at.
    has_moved: bool,
    /// There may be something to read, or room to write.
    is_readable: bool,
    is_writable: bool,
    /// It dialled, and hasn't been told that it got through.
    is_waiting: bool,
    is_shut: bool,
}

/// A program that is still saying which port it wants.
struct Caller {
    stream: UnixStream,
    said: Vec<u8>,
}

pub struct Lines {
    door: UnixListener,
    /// Where the machine finds a program: this and `_<port>`.
    path: PathBuf,
    ends: Vec<Option<End>>,
    callers: Vec<Option<Caller>>,
    is_open: bool,
}

/// Listens on a socket file that is there only once somebody may dial it.
pub fn listen(path: &Path) -> io::Result<UnixListener> {
    let new = path.with_extension("new");
    // One that was ended here left it.
    let _ = std::fs::remove_file(&new);
    let listener = UnixListener::bind(&new)?;
    std::fs::rename(&new, path)?;
    Ok(listener)
}

impl Lines {
    pub fn new(path: &Path, events: &Events) -> Result<Self> {
        let door = listen(path).context("the machine's socket")?;
        door.set_nonblocking(true)?;
        events.watch(door.as_raw_fd(), DOOR)?;
        Ok(Lines {
            door,
            path: path.to_owned(),
            ends: (0..CONNECTIONS).map(|_| None).collect(),
            callers: (0..CALLERS).map(|_| None).collect(),
            is_open: false,
        })
    }

    /// Lets programs in, once there is a machine that runs.
    pub fn open(&mut self) {
        self.is_open = true;
    }

    /// Something happened to what is watched under `number`.
    pub fn moved(&mut self, number: usize, board: &Board, events: &Events) {
        assert!(number < TAKEN);
        if number == DOOR {
            self.let_in(events);
        } else if number >= FIRST_CALLER {
            self.listen_to(number - FIRST_CALLER, board, events);
        } else if let Some(end) = &mut self.ends[number] {
            end.has_moved = true;
            end.is_readable = true;
            end.is_writable = true;
        }
    }

    fn let_in(&mut self, events: &Events) {
        while let Ok((stream, _)) = self.door.accept() {
            // One too many is closed, which says so.
            let Some(free) = self.callers.iter().position(Option::is_none) else {
                continue;
            };
            if stream.set_nonblocking(true).is_err()
                || events
                    .watch(stream.as_raw_fd(), FIRST_CALLER + free)
                    .is_err()
            {
                continue;
            }
            self.callers[free] = Some(Caller {
                stream,
                said: Vec::with_capacity(SAID),
            });
        }
    }

    /// Hears `CONNECT <port>` and a line's end, a byte at a time, so that
    /// nothing after it is taken.
    fn listen_to(&mut self, number: usize, board: &Board, events: &Events) {
        let Some(caller) = &mut self.callers[number] else {
            return;
        };
        let port = loop {
            let mut byte = [0];
            match caller.stream.read(&mut byte) {
                Ok(1) if byte == *b"\n" => {
                    let said = std::str::from_utf8(&caller.said).ok();
                    break said
                        .and_then(|said| said.strip_prefix("CONNECT "))
                        .and_then(|port| port.parse().ok());
                }
                Ok(1) if caller.said.len() < SAID => caller.said.push(byte[0]),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return,
                _ => break None,
            }
        };
        let stream = self.callers[number].take().expect("it was there").stream;
        let Some(port) = port.filter(|_| self.is_open) else {
            return;
        };
        let Some(line) = board.with_socket(|socket, ram| socket.dial(ram, port)) else {
            return;
        };
        self.put(line, Some(Far::Program(stream)), true, events);
    }

    fn put(&mut self, line: Line, far: Option<Far>, is_waiting: bool, events: &Events) {
        let place = &mut self.ends[line.number()];
        assert!(place.is_none());
        // Watched again, as itself: this replaces what a caller was.
        if let Some(far) = &far {
            let _ = events.watch(far.as_raw_fd(), line.number());
        }
        *place = Some(End {
            has_wished: far.is_some(),
            far,
            says: None,
            is_reaching: false,
            has_moved: false,
            is_readable: true,
            is_writable: true,
            is_waiting,
            is_shut: false,
        });
    }

    /// Moves everything that can move.
    pub fn serve(&mut self, board: &Board, events: &Events) {
        board.with_socket(|socket, ram| {
            for number in 0..socket.lines() {
                if let Some(end) = &mut self.ends[number]
                    && std::mem::take(&mut end.has_moved)
                    && let Some(line) = socket.line(number)
                {
                    self.look(line, socket, ram, events);
                }
            }
            while let Some(line) = socket.changed() {
                self.look(line, socket, ram, events);
            }
            for number in 0..socket.lines() {
                if let Some(end) = &mut self.ends[number]
                    && end.is_readable
                    && let Some(line) = socket.line(number)
                {
                    end.is_readable = send(end, line, socket, ram);
                }
            }
            // Sending may have ended some.
            while let Some(line) = socket.changed() {
                self.look(line, socket, ram, events);
            }
        });
    }

    /// A program that listens takes it at once, or isn't there.
    fn program_at(&self, port: u32) -> io::Result<UnixStream> {
        let mut path = self.path.clone().into_os_string();
        path.push(format!("_{port}"));
        let stream = UnixStream::connect(path)?;
        stream.set_nonblocking(true)?;
        Ok(stream)
    }

    fn look(&mut self, line: Line, socket: &mut Socket, ram: &Ram, events: &Events) {
        let number = line.number();
        if let Stands::Asked(port) = socket.stands(line) {
            let found = if port == network::PORT {
                Some(None)
            } else {
                self.program_at(port)
                    .ok()
                    .map(|one| Some(Far::Program(one)))
            };
            socket.answer(ram, line, found.is_some());
            if let Some(far) = found {
                self.put(line, far, false, events);
            }
        }
        let Some(end) = &mut self.ends[number] else {
            if socket.stands(line) == Stands::Over {
                socket.free_line(line);
            }
            return;
        };
        let stands = socket.stands(line);
        if stands == Stands::Open && end.is_waiting {
            end.is_waiting = false;
            // It fits: nothing was written to it yet.
            let far = end.far.as_mut().expect("a program dialled");
            let _ = far.write_all(format!("OK {number}\n").as_bytes());
        }
        end.reach(line, socket, ram, events);
        let is_well = take(end, line, socket, ram);
        if !is_well {
            socket.broke(ram, line);
        }
        if is_well && socket.is_done(line) && !end.is_shut {
            end.is_shut = true;
            match &end.far {
                Some(far) if !far.ends_with_us() => far.end(),
                _ => socket.broke(ram, line),
            }
        }
        let is_over = socket.stands(line) == Stands::Over;
        if is_over && (!is_well || socket.is_done(line)) {
            self.ends[number] = None;
            socket.free_line(line);
        }
    }
}

impl End {
    /// Goes on opening a connection to the internet: hears what is wanted,
    /// tries to reach it, and says how that went.
    fn reach(&mut self, line: Line, socket: &mut Socket, ram: &Ram, events: &Events) {
        if !self.has_wished {
            // It is said in one breath, or it is no wish.
            let Some(said) = socket.held(line).first_chunk::<WANTED>().copied() else {
                return;
            };
            socket.took(ram, line, WANTED);
            self.has_wished = true;
            let opened = Wanted::from_bytes(said)
                .ok_or(io::ErrorKind::InvalidInput.into())
                .and_then(|wanted| Far::open(&wanted))
                .and_then(|far| {
                    events.watch(far.as_raw_fd(), line.number())?;
                    Ok(far)
                });
            match opened {
                Ok(far) => {
                    self.far = Some(far);
                    self.is_reaching = true;
                }
                Err(error) => self.says = Some(far::why(&error) as u8),
            }
        }
        if self.is_reaching
            && let Some(far) = &self.far
            && let Some(reached) = far.reached()
        {
            self.is_reaching = false;
            self.is_readable = true;
            self.says = Some(reached as u8);
            if reached != network::Reached::Yes {
                self.far = None;
            }
        }
    }
}

/// Gives the Mac's side what the machine sent. Answers whether it still takes
/// any.
fn take(end: &mut End, line: Line, socket: &mut Socket, ram: &Ram) -> bool {
    let is_over = socket.stands(line) == Stands::Over;
    let far = end.far.as_mut().filter(|_| !end.is_reaching);
    let Some(far) = far else {
        // What it says to nobody is lost, but for a wish it isn't done with.
        if is_over || (end.has_wished && !end.is_reaching) {
            while !socket.held(line).is_empty() {
                socket.took(ram, line, socket.held(line).len());
            }
        }
        return true;
    };
    while end.is_writable {
        let held = socket.held(line);
        if held.is_empty() {
            break;
        }
        match far.write(held) {
            Ok(count) if count > 0 => socket.took(ram, line, count),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => end.is_writable = false,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            _ => return false,
        }
    }
    true
}

/// Gives the machine what the Mac's side has. Answers whether there may be
/// more that there was no room for.
fn send(end: &mut End, line: Line, socket: &mut Socket, ram: &Ram) -> bool {
    if socket.stands(line) == Stands::Dialled || end.is_reaching {
        return true;
    }
    if !end.has_wished {
        return true;
    }
    let (far, says) = (&mut end.far, &mut end.says);
    socket.send(ram, line, |piece| {
        if let Some(says) = says.take() {
            piece[0] = says;
            return Got::Bytes(1);
        }
        let Some(far) = far else {
            return Got::End;
        };
        loop {
            return match far.read(piece) {
                Ok(0) => Got::End,
                Ok(count) => Got::Bytes(count),
                Err(error) => match error.kind() {
                    io::ErrorKind::Interrupted => continue,
                    io::ErrorKind::WouldBlock => Got::None,
                    _ => Got::Broken,
                },
            };
        }
    })
}
