use crate::memory::Memory;
use crate::queue::{Broken, Chain, ENTRIES, Queue};
use crate::saved::{Reader, Writer, Wrong};

/// The size of the window each device has into the machine's addresses.
pub const WINDOW: u64 = 0x200;

const MAGIC: u32 = u32::from_le_bytes(*b"virt");
const VENDOR: u32 = u32::from_le_bytes(*b"amux");
/// virtio 1.0 and later.
const MODERN: u32 = 2;

/// What every device here can do, and every driver has to.
const VERSION_1: u64 = 1 << 32;
const INDIRECT: u64 = 1 << 28;
const EVENT_INDEX: u64 = 1 << 29;
const ALWAYS: u64 = VERSION_1 | EVENT_INDEX;

const DRIVER_OK: u32 = 4;
const FEATURES_OK: u32 = 8;
const NEEDS_RESET: u32 = 64;

const USED_A_QUEUE: u32 = 1;
const CHANGED: u32 = 2;

/// Which device it is and what it can do.
#[derive(Clone, Copy, Debug)]
pub struct Kind {
    pub id: u32,
    pub features: u64,
    pub queues: usize,
}

/// What the machine did by writing to a register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrote {
    Nothing,
    /// There is something in this queue.
    Rang(usize),
    /// The driver starts over, and what was under way is forgotten.
    Reset,
}

/// The registers a machine finds a device by, sets it up with and hears from
/// it through (virtio 1.2, "Virtio Over MMIO"), and its queues.
#[derive(Clone, Debug)]
pub struct Window<const QUEUES: usize> {
    kind: Kind,
    status: u32,
    /// Which half of the features, and which queue, the next write is about.
    offered_half: u32,
    taken_half: u32,
    queue: u32,
    features: u64,
    interrupt: u32,
    pub(crate) queues: [Queue; QUEUES],
}

impl<const QUEUES: usize> Window<QUEUES> {
    pub fn new(mut kind: Kind) -> Self {
        assert_eq!(kind.queues, QUEUES);
        kind.features |= ALWAYS | INDIRECT;
        Window {
            kind,
            status: 0,
            offered_half: 0,
            taken_half: 0,
            queue: 0,
            features: 0,
            interrupt: 0,
            queues: std::array::from_fn(|_| Queue::default()),
        }
    }

    pub fn has(&self, feature: u64) -> bool {
        self.features & feature != 0
    }

    /// Whether the machine is to be interrupted.
    pub fn is_calling(&self) -> bool {
        self.interrupt != 0
    }

    pub fn is_running(&self) -> bool {
        self.status & (DRIVER_OK | NEEDS_RESET) == DRIVER_OK
    }

    pub fn read(&self, offset: u64) -> u32 {
        let half = |value: u64, which: u32| match which {
            0 => value as u32,
            1 => (value >> 32) as u32,
            _ => 0,
        };
        let queue = self.queues.get(self.queue as usize);
        match offset {
            0x000 => MAGIC,
            0x004 => MODERN,
            0x008 => self.kind.id,
            0x00c => VENDOR,
            0x010 => half(self.kind.features, self.offered_half),
            0x034 => queue.map_or(0, |_| ENTRIES.into()),
            0x044 => queue.map_or(0, |queue| queue.is_ready.into()),
            0x060 => self.interrupt,
            0x070 => self.status,
            // There is no memory to share, which a length of all ones says.
            0x0b0..=0x0bc => u32::MAX,
            _ => 0,
        }
    }

    pub fn write(&mut self, memory: &impl Memory, offset: u64, value: u32) -> Wrote {
        match offset {
            0x014 => self.offered_half = value,
            0x020 if self.status & FEATURES_OK == 0 => match self.taken_half {
                0 => self.features = self.features >> 32 << 32 | u64::from(value),
                1 => self.features = self.features & 0xffff_ffff | u64::from(value) << 32,
                _ => {}
            },
            0x024 => self.taken_half = value,
            0x030 => self.queue = value,
            0x050 if self.is_running() && (value as usize) < QUEUES => {
                return Wrote::Rang(value as usize);
            }
            0x064 => self.interrupt &= !value,
            0x070 => return self.write_status(value),
            0x038 | 0x044 | 0x080..=0x0a4 => self.write_queue(memory, offset, value),
            _ => {}
        }
        Wrote::Nothing
    }

    fn write_status(&mut self, value: u32) -> Wrote {
        if value == 0 {
            *self = Window {
                queues: std::array::from_fn(|_| Queue::default()),
                ..Window::new(self.kind)
            };
            return Wrote::Reset;
        }
        let mut status = value & !NEEDS_RESET | self.status & NEEDS_RESET;
        let is_right = self.features & !self.kind.features == 0 && self.features & ALWAYS == ALWAYS;
        // Left out, this tells the driver that it asked for what isn't there.
        if !is_right {
            status &= !FEATURES_OK;
        }
        if status & FEATURES_OK == 0 {
            status &= !DRIVER_OK;
        }
        self.status = status;
        Wrote::Nothing
    }

    fn write_queue(&mut self, memory: &impl Memory, offset: u64, value: u32) {
        let Some(queue) = self.queues.get_mut(self.queue as usize) else {
            return;
        };
        if offset == 0x044 {
            if value == 0 {
                queue.is_ready = false;
            } else if !queue.is_ready && !queue.make_ready(memory) {
                self.is_broken();
            }
            return;
        }
        if queue.is_ready {
            return;
        }
        let low = |now: u64| now >> 32 << 32 | u64::from(value);
        let high = |now: u64| now & 0xffff_ffff | u64::from(value) << 32;
        match offset {
            0x038 => queue.entries = u16::try_from(value).unwrap_or(0),
            0x080 => queue.descriptors = low(queue.descriptors),
            0x084 => queue.descriptors = high(queue.descriptors),
            0x090 => queue.available = low(queue.available),
            0x094 => queue.available = high(queue.available),
            0x0a0 => queue.used = low(queue.used),
            0x0a4 => queue.used = high(queue.used),
            _ => {}
        }
    }

    /// Takes nothing more from the machine until it has reset the device.
    pub fn is_broken(&mut self) {
        self.status |= NEEDS_RESET;
        self.interrupt |= CHANGED;
    }

    /// The next request in a queue, once the machine has been told to ring
    /// for one that comes later.
    pub fn take(&mut self, memory: &impl Memory, queue: usize) -> Option<Chain> {
        if !self.is_running() {
            return None;
        }
        loop {
            match self.queues[queue].take(memory) {
                Ok(Some(chain)) => return Some(chain),
                Ok(None) if self.queues[queue].listen(memory) => {}
                Ok(None) => return None,
                Err(Broken) => {
                    self.is_broken();
                    return None;
                }
            }
        }
    }

    pub fn put(&mut self, memory: &impl Memory, queue: usize, head: u16, written: u32) {
        self.queues[queue].put(memory, head, written);
    }

    /// Interrupts the machine if it waits for what was put back.
    pub fn call(&mut self, memory: &impl Memory, queue: usize) {
        if self.queues[queue].is_waited_for(memory) {
            self.interrupt |= USED_A_QUEUE;
        }
    }

    /// Answers every request in a queue with what `answer` says it wrote.
    pub fn answer<M: Memory>(
        &mut self,
        memory: &M,
        queue: usize,
        mut answer: impl FnMut(&Chain) -> u32,
    ) {
        while let Some(chain) = self.take(memory, queue) {
            let written = answer(&chain);
            self.put(memory, queue, chain.head(), written);
        }
        self.call(memory, queue);
    }

    pub fn save(&self, to: &mut Writer) {
        to.u32(self.kind.id);
        for value in [
            self.status,
            self.offered_half,
            self.taken_half,
            self.queue,
            self.interrupt,
        ] {
            to.u32(value);
        }
        to.u64(self.features);
        for queue in &self.queues {
            queue.save(to);
        }
    }

    pub fn load(&mut self, from: &mut Reader<'_>, memory: &impl Memory) -> Result<(), Wrong> {
        if from.u32()? != self.kind.id {
            return Err(Wrong);
        }
        for value in [
            &mut self.status,
            &mut self.offered_half,
            &mut self.taken_half,
            &mut self.queue,
            &mut self.interrupt,
        ] {
            *value = from.u32()?;
        }
        self.features = from.u64()?;
        if self.features & !self.kind.features != 0 {
            return Err(Wrong);
        }
        for queue in &mut self.queues {
            *queue = Queue::load(from, memory)?;
        }
        Ok(())
    }
}
