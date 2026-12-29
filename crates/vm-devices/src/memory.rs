/// A machine's memory, by the addresses the machine knows it at. The machine
/// may write to it at any moment, so what was read once may read otherwise
/// the next time: a value that is checked is read once and kept.
pub trait Memory {
    /// Whether all `length` bytes from `address` are memory.
    fn holds(&self, address: u64, length: u64) -> bool;

    /// Reads bytes it [`Self::holds`].
    fn read(&self, address: u64, into: &mut [u8]);

    /// Writes bytes it [`Self::holds`].
    fn write(&self, address: u64, from: &[u8]);

    /// Reads a number the machine wrote last, after all it wrote before.
    fn load(&self, address: u64) -> u16;

    /// Writes a number the machine sees only after all written before.
    fn store(&self, address: u64, value: u16);

    /// Everything stored before this is seen before anything is loaded
    /// after it.
    fn fence(&self);
}

/// Bytes of it that lie side by side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Segment {
    pub address: u64,
    pub length: u32,
}
