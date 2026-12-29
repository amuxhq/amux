//! The machine's devices, each behind a lock of its own, and the threads that
//! read and write its disks.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Write as _};
use std::os::fd::AsRawFd as _;
use std::path::Path;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use anyhow::{Context as _, Result};
use vm_devices::plan::{DISKS, PRINTER, device_at, interrupt};
use vm_devices::{
    AT_ONCE, Console, Disk, Random, Reader, Returned, Segments, Socket, Ticket, Work, Writer,
    Wrong, Wrote,
};

use crate::hv;
use crate::ram::{Ram, punch};

const CONSOLE: usize = 0;
const RANDOM: usize = 1;
const RETURNED: usize = 2;
const SOCKET: usize = 3;
const FIRST_DISK: usize = 4;
/// Enough for the reads a build waits for together. A Mac's disk is done with
/// one in less time than it takes to start another thread.
const HANDS: usize = 4;
/// How much of what the machine prints is kept: the last of it is what says
/// why it stopped.
const PRINTED: u64 = 1 << 20;

/// A device, and whether its interrupt is raised.
struct Wired<D> {
    device: D,
    is_raised: bool,
}

impl<D> Wired<D> {
    fn new(device: D) -> Mutex<Self> {
        Mutex::new(Wired {
            device,
            is_raised: false,
        })
    }

    fn wire(&mut self, number: usize, is_calling: bool) {
        if self.is_raised != is_calling {
            self.is_raised = is_calling;
            hv::interrupt(interrupt(number), is_calling);
        }
    }
}

struct Plate {
    disk: Mutex<Wired<Disk>>,
    file: File,
}

pub struct Board {
    pub ram: Ram,
    console: Mutex<Wired<Console>>,
    random: Mutex<Wired<Random>>,
    returned: Mutex<Wired<Returned>>,
    socket: Mutex<Wired<Socket>>,
    disks: Vec<Plate>,
    printed: Mutex<Printed>,
    to_do: Mutex<VecDeque<(usize, Ticket, Work)>>,
    came: Condvar,
    /// Every disk may have come to rest.
    rests: Condvar,
    /// Has the thread that holds the Mac's ends of connections look again.
    wake_lines: Box<dyn Fn() + Send + Sync>,
}

/// A disk as the machine is to have it.
pub struct Given {
    pub file: File,
    pub is_read_only: bool,
}

struct Printed {
    to: File,
    count: u64,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Board {
    pub fn new(
        ram: Ram,
        disks: Vec<Given>,
        printed: &Path,
        wake_lines: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Self> {
        assert!(disks.len() <= DISKS);
        let mut plates = Vec::with_capacity(disks.len());
        for (at, disk) in disks.into_iter().enumerate() {
            let size = disk.file.metadata()?.len();
            let name = format!("disk{at}");
            plates.push(Plate {
                disk: Wired::new(Disk::new(size, disk.is_read_only, &name)),
                file: disk.file,
            });
        }
        Ok(Board {
            ram,
            console: Wired::new(Console::default()),
            random: Wired::new(Random::default()),
            returned: Wired::new(Returned::default()),
            socket: Wired::new(Socket::default()),
            disks: plates,
            printed: Mutex::new(Printed {
                to: File::create(printed).context("the console's file")?,
                count: 0,
            }),
            to_do: Mutex::new(VecDeque::with_capacity(DISKS * AT_ONCE)),
            came: Condvar::new(),
            rests: Condvar::new(),
            wake_lines,
        })
    }

    pub fn devices(&self) -> usize {
        FIRST_DISK + self.disks.len()
    }

    /// Starts the threads that do the disks' work.
    pub fn start(&'static self) {
        for _ in 0..HANDS {
            std::thread::spawn(|| self.work());
        }
    }

    pub fn read(&self, address: u64, width: u32) -> u64 {
        // The early printer is always ready: nothing in it, nothing to come.
        if address & !0xfff == PRINTER {
            return if address & 0xfff == 0x18 { 0x90 } else { 0 };
        }
        let Some((device, offset)) = device_at(address) else {
            return 0;
        };
        let whole = offset & !3;
        let value = match device {
            CONSOLE => lock(&self.console).device.read(whole),
            RANDOM => lock(&self.random).device.read(whole),
            RETURNED => lock(&self.returned).device.read(whole),
            SOCKET => lock(&self.socket).device.read(whole),
            disk => match self.disks.get(disk - FIRST_DISK) {
                Some(plate) => lock(&plate.disk).device.read(whole),
                None => 0,
            },
        };
        let part = u64::from(value) >> ((offset - whole) * 8);
        match width {
            1 => part & 0xff,
            2 => part & 0xffff,
            _ => part,
        }
    }

    pub fn write(&self, address: u64, value: u64) {
        if address & !0xfff == PRINTER {
            if address & 0xfff == 0 {
                self.print(&[value as u8]);
            }
            return;
        }
        let Some((number, offset)) = device_at(address) else {
            return;
        };
        let (ram, value) = (&self.ram, value as u32);
        match number {
            CONSOLE => {
                let mut one = lock(&self.console);
                if let Wrote::Rang(_) = one.device.write(ram, offset, value) {
                    one.device.rang(ram, |bytes| self.print(bytes));
                }
                let is_calling = one.device.is_calling();
                one.wire(number, is_calling);
            }
            RANDOM => {
                let mut one = lock(&self.random);
                if let Wrote::Rang(_) = one.device.write(ram, offset, value) {
                    one.device.rang(ram, fill_random);
                }
                let is_calling = one.device.is_calling();
                one.wire(number, is_calling);
            }
            RETURNED => {
                let mut one = lock(&self.returned);
                if let Wrote::Rang(_) = one.device.write(ram, offset, value) {
                    one.device.rang(ram, |address, length| {
                        ram.give_back(address, length)
                            .expect("the machine's memory can be taken and given");
                    });
                }
                let is_calling = one.device.is_calling();
                one.wire(number, is_calling);
            }
            SOCKET => {
                let wrote = {
                    let mut one = lock(&self.socket);
                    let wrote = one.device.write(ram, offset, value);
                    if let Wrote::Rang(_) = wrote {
                        one.device.rang(ram);
                    }
                    let is_calling = one.device.is_calling();
                    one.wire(number, is_calling);
                    wrote
                };
                if wrote != Wrote::Nothing {
                    (self.wake_lines)();
                }
            }
            disk => {
                let disk = disk - FIRST_DISK;
                let Some(plate) = self.disks.get(disk) else {
                    return;
                };
                let mut one = lock(&plate.disk);
                if let Wrote::Rang(_) = one.device.write(ram, offset, value) {
                    self.take_on(disk, &mut one);
                }
                let is_calling = one.device.is_calling();
                one.wire(number, is_calling);
            }
        }
    }

    /// Uses the socket, on behalf of the Mac's side of it.
    pub fn with_socket<T>(&self, uses: impl FnOnce(&mut Socket, &Ram) -> T) -> T {
        let mut one = lock(&self.socket);
        let used = uses(&mut one.device, &self.ram);
        let is_calling = one.device.is_calling();
        one.wire(SOCKET, is_calling);
        used
    }

    fn print(&self, bytes: &[u8]) {
        let mut printed = lock(&self.printed);
        // What can't be written is lost, which the machine can't help.
        for piece in bytes.chunks(PRINTED as usize) {
            if printed.count + piece.len() as u64 > PRINTED {
                let _ = io::Seek::rewind(&mut printed.to);
                let _ = printed.to.set_len(0);
                printed.count = 0;
            }
            let _ = printed.to.write_all(piece);
            printed.count += piece.len() as u64;
        }
    }

    /// Hands over all a disk has to do.
    fn take_on(&self, number: usize, disk: &mut Wired<Disk>) {
        while let Some((ticket, work)) = disk.device.next(&self.ram) {
            lock(&self.to_do).push_back((number, ticket, work));
            self.came.notify_one();
        }
    }

    fn work(&self) {
        loop {
            let (number, ticket, work) = {
                let mut to_do = lock(&self.to_do);
                loop {
                    if let Some(next) = to_do.pop_front() {
                        break next;
                    }
                    to_do = self
                        .came
                        .wait(to_do)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            let plate = &self.disks[number];
            let done = self.carry_out(&plate.file, &work);
            if let Err(error) = &done {
                eprintln!("disk {number}: {error}");
            }
            let mut disk = lock(&plate.disk);
            disk.device.done(&self.ram, ticket, done.is_ok());
            self.take_on(number, &mut disk);
            let is_calling = disk.device.is_calling();
            disk.wire(FIRST_DISK + number, is_calling);
            if disk.device.under_way() == 0 {
                self.rests.notify_all();
            }
        }
    }

    fn carry_out(&self, file: &File, work: &Work) -> io::Result<()> {
        match work {
            Work::Read { from, into } => self.copy(file, *from, into, libc::preadv),
            Work::Write { to, from } => self.copy(file, *to, from, libc::pwritev),
            Work::Flush => flush(file),
            Work::Free { from, length } => punch(file, *from, *length),
        }
    }

    fn copy(
        &self,
        file: &File,
        mut offset: u64,
        with: &Segments,
        how: unsafe extern "C" fn(i32, *const libc::iovec, i32, libc::off_t) -> isize,
    ) -> io::Result<()> {
        let mut places = [libc::iovec {
            iov_base: std::ptr::null_mut(),
            iov_len: 0,
        }; vm_devices::SEGMENTS];
        let mut count = 0;
        for segment in with.all() {
            places[count] = libc::iovec {
                iov_base: self
                    .ram
                    .place(segment.address, segment.length.into())
                    .cast(),
                iov_len: segment.length as usize,
            };
            count += 1;
        }
        let mut left = &mut places[..count];
        while !left.is_empty() {
            // SAFETY: every place is in the machine's memory, which stays.
            let moved = unsafe {
                how(
                    file.as_raw_fd(),
                    left.as_ptr(),
                    left.len() as i32,
                    offset as i64,
                )
            };
            match moved {
                -1 => {
                    let error = io::Error::last_os_error();
                    if error.kind() != io::ErrorKind::Interrupted {
                        return Err(error);
                    }
                }
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                moved => {
                    offset += moved as u64;
                    let mut moved = moved as usize;
                    while let Some(first) = left.first_mut() {
                        if moved < first.iov_len {
                            // SAFETY: still inside the same place.
                            first.iov_base = unsafe { first.iov_base.byte_add(moved) };
                            first.iov_len -= moved;
                            break;
                        }
                        moved -= first.iov_len;
                        left = &mut left[1..];
                    }
                }
            }
        }
        Ok(())
    }

    /// Waits until nothing is under way on any disk. No processor runs, so
    /// nothing more comes.
    pub fn rest(&self) {
        for plate in &self.disks {
            let mut disk = lock(&plate.disk);
            while disk.device.under_way() > 0 {
                disk = self
                    .rests
                    .wait(disk)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
    }

    /// What is known of every device. They rest.
    pub fn save(&self, to: &mut Writer) {
        lock(&self.console).device.save(to);
        lock(&self.random).device.save(to);
        lock(&self.returned).device.save(to);
        lock(&self.socket).device.save(to);
        to.u8(self.disks.len() as u8);
        for plate in &self.disks {
            lock(&plate.disk).device.save(to);
        }
    }

    pub fn load(&self, from: &mut Reader<'_>) -> Result<(), Wrong> {
        let ram = &self.ram;
        lock(&self.console).device.load(from, ram)?;
        lock(&self.random).device.load(from, ram)?;
        lock(&self.returned).device.load(from, ram)?;
        lock(&self.socket).device.load(from, ram)?;
        if usize::from(from.u8()?) != self.disks.len() {
            return Err(Wrong);
        }
        for plate in &self.disks {
            lock(&plate.disk).device.load(from, ram)?;
        }
        Ok(())
    }

    /// Goes on where the machine slept: interrupts that were raised are
    /// again, and what it asked for just before is done.
    pub fn wake(&self) {
        for (number, plate) in self.disks.iter().enumerate() {
            let mut disk = lock(&plate.disk);
            self.take_on(number, &mut disk);
            let is_calling = disk.device.is_calling();
            disk.wire(FIRST_DISK + number, is_calling);
        }
        self.with_socket(|socket, ram| socket.woke(ram));
        macro_rules! wire {
            ($($device:ident $number:ident)*) => {$(
                let mut one = lock(&self.$device);
                let is_calling = one.device.is_calling();
                one.wire($number, is_calling);
            )*};
        }
        wire!(console CONSOLE random RANDOM returned RETURNED);
    }
}

/// As safe as what any program on a Mac asks for: past the Mac's own memory,
/// and in the disk's hands. A power cut may still lose it, as it may lose
/// what the Mac's own databases wrote.
fn flush(file: &File) -> io::Result<()> {
    // SAFETY: it takes a file that is open.
    if unsafe { libc::fsync(file.as_raw_fd()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn fill_random(piece: &mut [u8]) {
    for some in piece.chunks_mut(256) {
        // SAFETY: it writes as many bytes as there are.
        let got = unsafe { libc::getentropy(some.as_mut_ptr().cast(), some.len()) };
        assert_eq!(got, 0, "the Mac has random numbers");
    }
}
