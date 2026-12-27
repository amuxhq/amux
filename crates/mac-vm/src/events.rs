//! Waiting for any of many files, and being woken.

use std::io;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd, RawFd};
use std::ptr::null;
use std::sync::atomic::{AtomicBool, Ordering};

/// How many events are taken at once.
const TAKEN: usize = 256;
const WOKEN: usize = usize::MAX;

/// What has happened to what was watched under a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// It may have something to read, or have room to write, or have ended.
    Moved(usize),
    Woken,
}

pub struct Events {
    queue: OwnedFd,
    is_woken: AtomicBool,
}

impl Events {
    pub fn new() -> io::Result<Self> {
        // SAFETY: a new file, owned here.
        let queue = unsafe { libc::kqueue() };
        if queue == -1 {
            return Err(io::Error::last_os_error());
        }
        let events = Events {
            // SAFETY: as above.
            queue: unsafe { OwnedFd::from_raw_fd(queue) },
            is_woken: AtomicBool::new(false),
        };
        events.change(&[event(
            0,
            libc::EVFILT_USER,
            libc::EV_ADD | libc::EV_CLEAR,
            WOKEN,
        )])?;
        Ok(events)
    }

    /// Tells of a file each time it moves, until it is closed.
    pub fn watch(&self, file: RawFd, number: usize) -> io::Result<()> {
        assert_ne!(number, WOKEN);
        let flags = libc::EV_ADD | libc::EV_CLEAR;
        self.change(&[
            event(file as usize, libc::EVFILT_READ, flags, number),
            event(file as usize, libc::EVFILT_WRITE, flags, number),
        ])
    }

    /// Has [`Self::wait`] come back, from any thread.
    pub fn wake(&self) {
        if self.is_woken.swap(true, Ordering::SeqCst) {
            return;
        }
        let mut wakes = event(0, libc::EVFILT_USER, 0, WOKEN);
        wakes.fflags = libc::NOTE_TRIGGER;
        self.change(&[wakes]).expect("the event was added");
    }

    pub fn wait(&self, mut each: impl FnMut(Event)) -> io::Result<()> {
        let mut happened = [event(0, 0, 0, 0); TAKEN];
        // SAFETY: there is room for as many as it is told.
        let count = unsafe {
            libc::kevent(
                self.queue.as_raw_fd(),
                null(),
                0,
                happened.as_mut_ptr(),
                TAKEN as i32,
                null(),
            )
        };
        if count == -1 {
            let error = io::Error::last_os_error();
            return match error.kind() {
                io::ErrorKind::Interrupted => Ok(()),
                _ => Err(error),
            };
        }
        for one in &happened[..count as usize] {
            let number = one.udata as usize;
            if number == WOKEN {
                // Whatever is asked from now on wakes it again.
                self.is_woken.store(false, Ordering::SeqCst);
                each(Event::Woken);
            } else {
                each(Event::Moved(number));
            }
        }
        Ok(())
    }

    fn change(&self, changes: &[libc::kevent]) -> io::Result<()> {
        // SAFETY: it reads as many as there are.
        let changed = unsafe {
            libc::kevent(
                self.queue.as_raw_fd(),
                changes.as_ptr(),
                changes.len() as i32,
                std::ptr::null_mut(),
                0,
                null(),
            )
        };
        if changed == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

fn event(ident: usize, filter: i16, flags: u16, number: usize) -> libc::kevent {
    libc::kevent {
        ident,
        filter,
        flags,
        fflags: 0,
        data: 0,
        udata: number as *mut _,
    }
}
