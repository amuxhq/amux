//! What is written of a machine beside its memory. Read back only by the
//! same version: another starts the machine from its disk.

use sha2::{Digest as _, Sha256};

/// Changes with anything about what is saved or what a saved machine
/// counts on.
pub const VERSION: u32 = 1;
const MAGIC: [u8; 8] = *b"AMUXVM\r\n";
const HASH: usize = 32;

/// It isn't one this version wrote whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wrong;

#[derive(Debug)]
pub struct Writer(Vec<u8>);

impl Default for Writer {
    fn default() -> Self {
        let mut to = Writer(MAGIC.to_vec());
        to.u32(VERSION);
        to
    }
}

impl Writer {
    pub fn u8(&mut self, value: u8) {
        self.0.push(value);
    }

    pub fn bool(&mut self, value: bool) {
        self.u8(value.into());
    }

    pub fn u16(&mut self, value: u16) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn u32(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn u64(&mut self, value: u64) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn u128(&mut self, value: u128) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn bytes(&mut self, bytes: &[u8]) {
        self.u32(u32::try_from(bytes.len()).expect("a part is small"));
        self.0.extend_from_slice(bytes);
    }

    pub fn finish(mut self) -> Vec<u8> {
        let hash = Sha256::digest(&self.0);
        self.0.extend_from_slice(&hash);
        self.0
    }
}

#[derive(Debug)]
pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub fn new(saved: &'a [u8]) -> Result<Self, Wrong> {
        let end = saved.len().checked_sub(HASH).ok_or(Wrong)?;
        let (saved, hash) = saved.split_at(end);
        if Sha256::digest(saved)[..] != *hash {
            return Err(Wrong);
        }
        let mut from = Reader(saved);
        if from.take(MAGIC.len())? != MAGIC || from.u32()? != VERSION {
            return Err(Wrong);
        }
        Ok(from)
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8], Wrong> {
        let (taken, rest) = self.0.split_at_checked(length).ok_or(Wrong)?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Wrong> {
        self.take(N)?.try_into().map_err(|_| Wrong)
    }

    pub fn u8(&mut self) -> Result<u8, Wrong> {
        Ok(self.array::<1>()?[0])
    }

    pub fn bool(&mut self) -> Result<bool, Wrong> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Wrong),
        }
    }

    pub fn u16(&mut self) -> Result<u16, Wrong> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Result<u32, Wrong> {
        self.array().map(u32::from_le_bytes)
    }

    pub fn u64(&mut self) -> Result<u64, Wrong> {
        self.array().map(u64::from_le_bytes)
    }

    pub fn u128(&mut self) -> Result<u128, Wrong> {
        self.array().map(u128::from_le_bytes)
    }

    pub fn bytes(&mut self) -> Result<&'a [u8], Wrong> {
        let length = self.u32()?;
        self.take(length as usize)
    }

    pub fn finish(self) -> Result<(), Wrong> {
        self.0.is_empty().then_some(()).ok_or(Wrong)
    }
}
