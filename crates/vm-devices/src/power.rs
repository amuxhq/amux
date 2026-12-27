use crate::saved::{Reader, Writer, Wrong};

/// The most processors a machine has.
pub const PROCESSORS: usize = 8;

const VERSION: u32 = 0x8400_0000;
const OFF: u32 = 0x8400_0002;
const ON: u32 = 0xc400_0003;
const IS_ON: [u32; 2] = [0x8400_0004, 0xc400_0004];
const MIGRATES: u32 = 0x8400_0006;
const SYSTEM_OFF: u32 = 0x8400_0008;
const SYSTEM_RESET: u32 = 0x8400_0009;
const FEATURES: u32 = 0x8400_000a;

const SUCCESS: i64 = 0;
const NOT_SUPPORTED: i64 = -1;
const INVALID: i64 = -2;
const ALREADY_ON: i64 = -4;

/// Which processors are on, and turning them on and off as the system inside
/// asks (Arm's PSCI 1.0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Power {
    is_on: [bool; PROCESSORS],
    count: usize,
}

/// What a processor's call leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Called {
    /// It goes on with this answer.
    Answer(i64),
    /// So does it, and another one starts.
    Start {
        processor: usize,
        at: u64,
        with: u64,
    },
    /// It stops until another starts it.
    Off,
    /// The machine is done.
    End { restart: bool },
}

impl Power {
    /// The first of `count` processors is on.
    pub fn new(count: usize) -> Self {
        assert!((1..=PROCESSORS).contains(&count));
        let mut is_on = [false; PROCESSORS];
        is_on[0] = true;
        Power { is_on, count }
    }

    pub fn is_on(&self, processor: usize) -> bool {
        self.is_on[processor]
    }

    /// `caller` calls with these in its first four registers.
    pub fn call(&mut self, caller: usize, [what, to, at, with]: [u64; 4]) -> Called {
        assert!(self.is_on[caller], "only one that is on can call");
        // A processor is known by its number, in the lowest part of its name.
        let named = usize::try_from(to).ok().filter(|&to| to < self.count);
        match what as u32 {
            VERSION => Called::Answer(1 << 16),
            // Nothing here has to be moved off a processor before it stops.
            MIGRATES => Called::Answer(2),
            FEATURES => {
                let known = [
                    VERSION,
                    OFF,
                    ON,
                    IS_ON[0],
                    IS_ON[1],
                    MIGRATES,
                    SYSTEM_OFF,
                    SYSTEM_RESET,
                    FEATURES,
                ];
                let is_known = known.contains(&(to as u32));
                Called::Answer(if is_known { SUCCESS } else { NOT_SUPPORTED })
            }
            IS_ON_32 | IS_ON_64 => Called::Answer(match named {
                Some(one) if self.is_on[one] => 0,
                Some(_) => 1,
                None => INVALID,
            }),
            ON => match named {
                None => Called::Answer(INVALID),
                Some(one) if self.is_on[one] => Called::Answer(ALREADY_ON),
                Some(processor) => {
                    self.is_on[processor] = true;
                    Called::Start {
                        processor,
                        at,
                        with,
                    }
                }
            },
            OFF => {
                self.is_on[caller] = false;
                Called::Off
            }
            SYSTEM_OFF => Called::End { restart: false },
            SYSTEM_RESET => Called::End { restart: true },
            _ => Called::Answer(NOT_SUPPORTED),
        }
    }

    pub fn save(&self, to: &mut Writer) {
        to.u8(self.count as u8);
        for is_on in self.is_on {
            to.bool(is_on);
        }
    }

    pub fn load(&mut self, from: &mut Reader<'_>) -> Result<(), Wrong> {
        if usize::from(from.u8()?) != self.count {
            return Err(Wrong);
        }
        for is_on in &mut self.is_on {
            *is_on = from.bool()?;
        }
        Ok(())
    }
}

const IS_ON_32: u32 = IS_ON[0];
const IS_ON_64: u32 = IS_ON[1];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_processor_is_started_once_until_it_stops() {
        let mut power = Power::new(4);
        let on = |to| [u64::from(ON), to, 0x4020_0000, 7];
        let started = Called::Start {
            processor: 3,
            at: 0x4020_0000,
            with: 7,
        };
        assert_eq!(power.call(0, on(3)), started);
        assert_eq!(power.call(0, on(3)), Called::Answer(ALREADY_ON));
        assert_eq!(power.call(0, on(4)), Called::Answer(INVALID));
        let is_on = [u64::from(IS_ON_64), 3, 0, 0];
        assert_eq!(power.call(0, is_on), Called::Answer(0));
        assert_eq!(power.call(3, [u64::from(OFF), 0, 0, 0]), Called::Off);
        assert_eq!(power.call(0, is_on), Called::Answer(1));
        assert_eq!(power.call(0, on(3)), started);
    }
}
