//! The machine's memory, and which of it to save.

use std::fs::File;
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::FileExt as _;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering, fence};
use std::{io, slice};

use anyhow::{Context as _, Result, bail};
use vm_devices::Memory;
use vm_devices::plan::{MEMORY, PAGE};

use crate::hv;

/// How many pages are asked about at once.
const ASKED: usize = 8192;
/// How much is written at once.
const PIECE: usize = 4 << 20;

/// All of a machine's memory. It is the machine's: any of it may change while
/// it is read, so nothing here makes a reference into it while the machine
/// runs.
pub struct Ram {
    start: *mut u8,
    size: u64,
    /// It is a private view of a memory file, where what was never written
    /// still is.
    is_loaded: bool,
    /// The pages that are no longer of that file: they were given back, and
    /// are empty until they are written again. A bit for each.
    given_back: Vec<AtomicU64>,
}

// SAFETY: it is a place in memory that lives as long as the process, read and
// written only through raw pointers.
unsafe impl Send for Ram {}
// SAFETY: as above.
unsafe impl Sync for Ram {}

unsafe extern "C" {
    fn mach_vm_page_range_query(
        task: u32,
        start: u64,
        size: u64,
        dispositions: u64,
        count: *mut u64,
    ) -> i32;
    static mach_task_self_: u32;
}

impl Ram {
    /// Memory that takes room only once it is written, or a private view of
    /// `loaded`: read from the file as it is first used, and never written
    /// there.
    pub fn new(size: u64, loaded: Option<&File>) -> Result<Self> {
        assert!(size > 0 && size.is_multiple_of(PAGE));
        if let Some(file) = loaded
            && file.metadata()?.len() != size
        {
            bail!("the memory file isn't of this machine");
        }
        let (kind, file) = match loaded {
            Some(file) => (libc::MAP_PRIVATE, file.as_raw_fd()),
            None => (libc::MAP_PRIVATE | libc::MAP_ANON, -1),
        };
        let access = libc::PROT_READ | libc::PROT_WRITE;
        // SAFETY: a new mapping, which is never undone.
        let start = unsafe {
            libc::mmap(
                null_mut(),
                size as usize,
                access,
                kind | libc::MAP_NORESERVE,
                file,
                0,
            )
        };
        if start == libc::MAP_FAILED {
            return Err(io::Error::last_os_error()).context("the machine's memory");
        }
        Ok(Ram {
            start: start.cast(),
            size,
            is_loaded: loaded.is_some(),
            given_back: (0..(size / PAGE).div_ceil(64))
                .map(|_| AtomicU64::new(0))
                .collect(),
        })
    }

    pub fn start(&self) -> *mut u8 {
        self.start
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// Where an address of the machine's is here.
    pub fn place(&self, address: u64, length: u64) -> *mut u8 {
        assert!(self.holds(address, length));
        // SAFETY: it is inside the mapping.
        unsafe { self.start.add((address - MEMORY) as usize) }
    }

    /// Lets the Mac have the whole pages among these, which the machine has
    /// freed. They are there again, and empty, the moment this is done.
    ///
    /// What was mapped is kept for as long as the machine has it, whatever
    /// is done to it here, so it is taken from the machine first.
    pub fn give_back(&self, address: u64, length: u64) -> Result<()> {
        let from = address.next_multiple_of(PAGE);
        let end = (address + length) / PAGE * PAGE;
        if end <= from {
            return Ok(());
        }
        let place = self.place(from, end - from);
        hv::unmap(from, end - from)?;
        // SAFETY: it takes the place of what is there, which nobody uses:
        // the machine has freed it, and no device was asked to write there.
        let new = unsafe {
            libc::mmap(
                place.cast(),
                (end - from) as usize,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_NORESERVE | libc::MAP_FIXED,
                -1,
                0,
            )
        };
        // A machine with a hole in it can't go on.
        assert_eq!(new, place.cast(), "{}", io::Error::last_os_error());
        // SAFETY: it is as much a part of the machine's memory as it was.
        unsafe { hv::map(place, from, end - from)? };
        for page in (from - MEMORY) / PAGE..(end - MEMORY) / PAGE {
            self.given_back[(page / 64) as usize].fetch_or(1 << (page % 64), Ordering::Relaxed);
        }
        Ok(())
    }

    fn is_given_back(&self, page: u64) -> bool {
        self.given_back[(page / 64) as usize].load(Ordering::Relaxed) >> (page % 64) & 1 == 1
    }

    /// Writes what `to` doesn't have yet: what was written since it was
    /// loaded from the file `to` is a copy of, or else all that was ever
    /// written. Answers how many bytes that was. The machine doesn't run.
    pub fn save(&self, to: &File) -> Result<u64> {
        if !self.is_loaded {
            to.set_len(self.size)?;
        }
        if to.metadata()?.len() != self.size {
            bail!("the memory file isn't of this machine");
        }
        let mut saved = 0;
        let mut run: Option<(u64, u64)> = None;
        let mut pages = vec![0; ASKED];
        for first in (0..self.size / PAGE).step_by(ASKED) {
            let count = ASKED.min((self.size / PAGE - first) as usize);
            self.ask(first, &mut pages[..count])?;
            for (at, &page) in (first..).zip(&pages[..count]) {
                let is_changed = self.is_changed(at, page);
                match &mut run {
                    Some((_, end)) if is_changed && *end == at => *end += 1,
                    _ if is_changed => {
                        saved += self.save_run(to, run.replace((at, at + 1)))?;
                    }
                    _ => {}
                }
            }
        }
        Ok(saved + self.save_run(to, run)?)
    }

    /// What macOS knows of each page from the one numbered `first`.
    fn ask(&self, first: u64, pages: &mut [i32]) -> Result<()> {
        let mut count = pages.len() as u64;
        // SAFETY: the pages are in the mapping, and there is room for one
        // answer for each.
        let asked = unsafe {
            mach_vm_page_range_query(
                mach_task_self_,
                self.start as u64 + first * PAGE,
                count * PAGE,
                pages.as_mut_ptr() as u64,
                &mut count,
            )
        };
        if asked != 0 || count != pages.len() as u64 {
            bail!("macOS doesn't say which memory changed: {asked}");
        }
        Ok(())
    }

    /// A page of a private view is a copy of its own once it was written.
    /// It may since have been compressed or swapped, which only happens to
    /// such copies: a page as the file has it is dropped and read again.
    ///
    /// One that was given back since differs from the file whether or not it
    /// was written: it is empty.
    fn is_changed(&self, at: u64, page: i32) -> bool {
        const PRESENT: i32 = 0x1;
        const PAGED_OUT: i32 = 0x10;
        const COPIED: i32 = 0x20;
        if self.is_loaded {
            return page & (COPIED | PAGED_OUT) != 0 || self.is_given_back(at);
        }
        page & (PRESENT | PAGED_OUT) != 0
    }

    fn save_run(&self, to: &File, run: Option<(u64, u64)>) -> Result<u64> {
        let Some((first, end)) = run else {
            return Ok(0);
        };
        assert!(first < end && end <= self.size / PAGE);
        // SAFETY: it is inside the mapping, and the machine doesn't run.
        let bytes = unsafe {
            slice::from_raw_parts(
                self.start.add((first * PAGE) as usize),
                ((end - first) * PAGE) as usize,
            )
        };
        // Zeroes take no room in the file.
        let mut saved = 0;
        let mut at = 0;
        let page = PAGE as usize;
        while at < bytes.len() {
            let is_empty = |at: usize| is_zero(&bytes[at..at + page]);
            let empty = is_empty(at);
            let mut end = at + page;
            while end < bytes.len() && end - at < PIECE && is_empty(end) == empty {
                end += page;
            }
            let offset = first * PAGE + at as u64;
            if empty {
                punch(to, offset, (end - at) as u64)?;
            } else {
                to.write_all_at(&bytes[at..end], offset)?;
                saved += (end - at) as u64;
            }
            at = end;
        }
        Ok(saved)
    }

    /// Every page the file has otherwise than memory, for a check of
    /// [`Self::save`].
    pub fn differs(&self, from: &File) -> Result<Vec<u64>> {
        let mut found = Vec::new();
        let mut there = vec![0; PIECE];
        for offset in (0..self.size).step_by(PIECE) {
            let length = PIECE.min((self.size - offset) as usize);
            from.read_exact_at(&mut there[..length], offset)?;
            // SAFETY: it is inside the mapping, and the machine doesn't run.
            let here = unsafe { slice::from_raw_parts(self.start.add(offset as usize), length) };
            for (at, page) in here.chunks(PAGE as usize).enumerate() {
                let start = at * PAGE as usize;
                if *page != there[start..start + page.len()] {
                    found.push(offset / PAGE + at as u64);
                }
            }
        }
        Ok(found)
    }
}

fn is_zero(page: &[u8]) -> bool {
    // SAFETY: any bytes are numbers too.
    let (before, numbers, after) = unsafe { page.align_to::<u128>() };
    assert!(before.is_empty() && after.is_empty());
    numbers
        .chunks(8)
        .all(|some| some.iter().fold(0, |all, one| all | one) == 0)
}

/// Gives back the room of whole blocks of a file, which read as zeroes from
/// then on.
pub fn punch(file: &File, from: u64, length: u64) -> io::Result<()> {
    let hole = libc::fpunchhole_t {
        fp_flags: 0,
        reserved: 0,
        fp_offset: from as i64,
        fp_length: length as i64,
    };
    // SAFETY: it reads the hole while it is called.
    let punched = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_PUNCHHOLE, &hole) };
    if punched == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

impl Memory for Ram {
    fn holds(&self, address: u64, length: u64) -> bool {
        address
            .checked_sub(MEMORY)
            .and_then(|offset| offset.checked_add(length))
            .is_some_and(|end| end <= self.size)
    }

    fn read(&self, address: u64, into: &mut [u8]) {
        let from = self.place(address, into.len() as u64);
        // SAFETY: both are as long, and apart: `into` is no memory of the
        // machine's.
        unsafe { from.copy_to_nonoverlapping(into.as_mut_ptr(), into.len()) };
    }

    fn write(&self, address: u64, from: &[u8]) {
        let to = self.place(address, from.len() as u64);
        // SAFETY: as in `read`.
        unsafe { to.copy_from_nonoverlapping(from.as_ptr(), from.len()) };
    }

    fn load(&self, address: u64) -> u16 {
        self.number(address).load(Ordering::Acquire)
    }

    fn store(&self, address: u64, value: u16) {
        self.number(address).store(value, Ordering::Release);
    }

    fn fence(&self) {
        fence(Ordering::SeqCst);
    }
}

impl Ram {
    fn number(&self, address: u64) -> &AtomicU16 {
        assert!(address.is_multiple_of(2));
        let at = self.place(address, 2).cast();
        // SAFETY: it is aligned, in the mapping, and may change at any time.
        unsafe { AtomicU16::from_ptr(at) }
    }
}
