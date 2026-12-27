//! The devices that answer at once.

use crate::memory::Memory;
use crate::queue::length;
use crate::saved::{Reader, Writer, Wrong};
use crate::window::{Kind, Window, Wrote};

/// What the system inside prints. Nothing is typed into it.
#[derive(Debug)]
pub struct Console {
    window: Window<2>,
}

/// Random numbers from the Mac.
#[derive(Debug)]
pub struct Random {
    window: Window<1>,
}

/// Memory the system inside has freed and lets the Mac have.
#[derive(Debug)]
pub struct Returned {
    window: Window<3>,
}

/// Virtio's name for it is free page reporting.
const REPORTS: u64 = 1 << 5;
/// The queues before it are for taking memory away, which isn't done.
const REPORTED: usize = 2;
/// The console's queue for what is printed.
const PRINTED: usize = 1;
/// How much is copied at once.
const PIECE: usize = 4096;

impl Default for Console {
    fn default() -> Self {
        Console {
            window: Window::new(Kind {
                id: 3,
                features: 0,
                queues: 2,
            }),
        }
    }
}

impl Default for Random {
    fn default() -> Self {
        Random {
            window: Window::new(Kind {
                id: 4,
                features: 0,
                queues: 1,
            }),
        }
    }
}

impl Default for Returned {
    fn default() -> Self {
        Returned {
            window: Window::new(Kind {
                id: 5,
                features: REPORTS,
                queues: 3,
            }),
        }
    }
}

macro_rules! window {
    ($($device:ty),*) => {$(
        impl $device {
            pub fn is_calling(&self) -> bool {
                self.window.is_calling()
            }

            pub fn read(&self, offset: u64) -> u32 {
                self.window.read(offset)
            }

            pub fn write(&mut self, memory: &impl Memory, offset: u64, value: u32) -> Wrote {
                self.window.write(memory, offset, value)
            }

            pub fn save(&self, to: &mut Writer) {
                self.window.save(to);
            }

            pub fn load(
                &mut self,
                from: &mut Reader<'_>,
                memory: &impl Memory,
            ) -> Result<(), Wrong> {
                self.window.load(from, memory)
            }
        }
    )*};
}
window!(Console, Random, Returned);

impl Console {
    /// Hands over what was printed since.
    pub fn rang(&mut self, memory: &impl Memory, mut print: impl FnMut(&[u8])) {
        self.window.answer(memory, PRINTED, |chain| {
            let mut piece = [0; PIECE];
            for segment in chain.readable() {
                let end = segment.address + u64::from(segment.length);
                for at in (segment.address..end).step_by(PIECE) {
                    let some = &mut piece[..PIECE.min((end - at) as usize)];
                    memory.read(at, some);
                    print(some);
                }
            }
            0
        });
    }
}

impl Random {
    /// Fills what the machine wants filled, a piece of it at a time.
    pub fn rang(&mut self, memory: &impl Memory, mut fill: impl FnMut(&mut [u8])) {
        self.window.answer(memory, 0, |chain| {
            let mut piece = [0; PIECE];
            let some = &mut piece[..PIECE.min(length(chain.writable()) as usize)];
            fill(some);
            let whole = chain.write(memory, 0, some);
            assert!(whole);
            some.len() as u32
        });
    }
}

impl Returned {
    /// Hears of every stretch of memory given back. The machine uses it again
    /// without a word, and doesn't mind what is in it then.
    pub fn rang(&mut self, memory: &impl Memory, mut returned: impl FnMut(u64, u64)) {
        self.window.answer(memory, REPORTED, |chain| {
            for segment in chain.writable() {
                returned(segment.address, segment.length.into());
            }
            0
        });
    }
}
