//! Hypervisor.framework: the few calls used, checked and with names.
//!
//! A process has one virtual machine, so nothing here says which.

use std::arch::asm;
use std::ffi::c_void;
use std::ptr::null_mut;

use anyhow::{Result, bail};
use vm_devices::plan::{DISTRIBUTOR, MEMORY, REDISTRIBUTORS};

type Return = i32;
type Object = *mut c_void;

#[link(name = "Hypervisor", kind = "framework")]
unsafe extern "C" {
    fn hv_vm_create(config: Object) -> Return;
    fn hv_vm_map(address: *mut c_void, at: u64, size: usize, flags: u64) -> Return;
    fn hv_vm_unmap(at: u64, size: usize) -> Return;
    fn hv_vcpus_exit(vcpus: *const u64, count: u32) -> Return;
    fn hv_vcpu_create(vcpu: *mut u64, exit: *mut *const Exit, config: Object) -> Return;
    fn hv_vcpu_run(vcpu: u64) -> Return;
    fn hv_vcpu_get_reg(vcpu: u64, register: u32, value: *mut u64) -> Return;
    fn hv_vcpu_set_reg(vcpu: u64, register: u32, value: u64) -> Return;
    fn hv_vcpu_get_simd_fp_reg(vcpu: u64, register: u32, value: *mut u128) -> Return;
    fn hv_vcpu_set_simd_fp_reg();
    fn hv_vcpu_get_sys_reg(vcpu: u64, register: u16, value: *mut u64) -> Return;
    fn hv_vcpu_set_sys_reg(vcpu: u64, register: u16, value: u64) -> Return;
    fn hv_vcpu_set_vtimer_offset(vcpu: u64, offset: u64) -> Return;
    fn hv_gic_config_create() -> Object;
    fn hv_gic_config_set_distributor_base(config: Object, at: u64) -> Return;
    fn hv_gic_config_set_redistributor_base(config: Object, at: u64) -> Return;
    fn hv_gic_get_redistributor_size(size: *mut usize) -> Return;
    fn hv_gic_create(config: Object) -> Return;
    fn hv_gic_set_spi(interrupt: u32, level: bool) -> Return;
    fn hv_gic_get_icc_reg(vcpu: u64, register: u16, value: *mut u64) -> Return;
    fn hv_gic_set_icc_reg(vcpu: u64, register: u16, value: u64) -> Return;
    fn hv_gic_state_create() -> Object;
    fn hv_gic_state_get_size(state: Object, size: *mut usize) -> Return;
    fn hv_gic_state_get_data(state: Object, data: *mut c_void) -> Return;
    fn hv_gic_set_state(data: *const c_void, size: usize) -> Return;
}

unsafe extern "C" {
    fn mach_absolute_time() -> u64;
    fn os_release(object: Object);
}

/// Why a processor stopped running, written by the framework.
#[repr(C)]
#[derive(Clone, Copy)]
struct Exit {
    reason: u32,
    syndrome: u64,
    virtual_address: u64,
    physical_address: u64,
}

const DENIED: Return = 0xfae9_4007_u32 as i32;

fn check(what: &str, returned: Return) -> Result<()> {
    match returned {
        0 => Ok(()),
        DENIED => bail!("{what}: this program isn't signed to run virtual machines"),
        other => bail!("{what}: {other:#x}"),
    }
}

/// The Mac's clock that a machine's own runs at.
pub fn now() -> u64 {
    // SAFETY: it only reads a counter.
    unsafe { mach_absolute_time() }
}

/// Makes this process's machine.
pub fn make_machine() -> Result<()> {
    // SAFETY: no configuration is the default one.
    check("a virtual machine", unsafe { hv_vm_create(null_mut()) })
}

/// Gives the machine `size` bytes of this process's memory from `from`.
///
/// # Safety
///
/// They stay mapped for as long as the process lives.
pub unsafe fn map(from: *mut u8, at: u64, size: u64) -> Result<()> {
    const READ_WRITE_EXECUTE: u64 = 7;
    // SAFETY: the caller's promise.
    let mapped = unsafe { hv_vm_map(from.cast(), at, size as usize, READ_WRITE_EXECUTE) };
    check("the machine's memory", mapped)
}

/// Takes memory away from the machine again.
pub fn unmap(at: u64, size: u64) -> Result<()> {
    // SAFETY: the machine faults where it had it, and nothing else does.
    let unmapped = unsafe { hv_vm_unmap(at, size as usize) };
    check("the machine's memory", unmapped)
}

/// Makes the machine's interrupt controller, before any processor, and
/// answers how much room each processor's part of it takes.
pub fn make_controller() -> Result<u64> {
    let mut size = 0;
    // SAFETY: the configuration is made, used and released here.
    unsafe {
        let config = hv_gic_config_create();
        let placed = hv_gic_config_set_distributor_base(config, DISTRIBUTOR);
        check("the interrupt controller's place", placed)?;
        let placed = hv_gic_config_set_redistributor_base(config, REDISTRIBUTORS);
        check("the interrupt controller's place", placed)?;
        check("the interrupt controller", hv_gic_create(config))?;
        os_release(config);
        check("its size", hv_gic_get_redistributor_size(&mut size))?;
    }
    Ok(size as u64)
}

/// Raises or lowers a device's interrupt.
pub fn interrupt(which: u32, is_raised: bool) {
    // SAFETY: it takes two numbers.
    let set = unsafe { hv_gic_set_spi(which, is_raised) };
    assert_eq!(set, 0, "interrupt {which} is one of the machine's");
}

/// All there is to know of the interrupt controller but what is in the
/// processors' own registers. None of them runs.
pub fn save_controller() -> Result<Vec<u8>> {
    // SAFETY: the state is made, read whole and released here.
    unsafe {
        let state = hv_gic_state_create();
        if state.is_null() {
            bail!("the interrupt controller can't be saved");
        }
        let mut size = 0;
        check("its state", hv_gic_state_get_size(state, &mut size))?;
        let mut data = vec![0; size];
        let got = hv_gic_state_get_data(state, data.as_mut_ptr().cast());
        os_release(state);
        check("its state", got)?;
        Ok(data)
    }
}

/// Puts that back, once every processor is made and before any runs.
pub fn load_controller(state: &[u8]) -> Result<()> {
    // SAFETY: it is read for its length, and refused if it isn't one.
    let set = unsafe { hv_gic_set_state(state.as_ptr().cast(), state.len()) };
    check("the interrupt controller's state", set)
}

/// Makes these processors stop running, or not start.
pub fn stop(processors: &[u64]) {
    // SAFETY: they are processors, which live as long as the process.
    let stopped = unsafe { hv_vcpus_exit(processors.as_ptr(), processors.len() as u32) };
    assert_eq!(stopped, 0);
}

/// Whether there may be memory at an address: devices are all below it.
fn is_memory(at: u64) -> bool {
    at >= MEMORY
}

/// A processor, used only on the thread that made it.
pub struct Processor {
    id: u64,
    exit: *const Exit,
    /// What this register holds in a processor that has just started.
    control: u64,
}

/// Why it stopped running.
#[derive(Clone, Copy, Debug)]
pub enum Stopped {
    /// It was made to.
    Asked,
    /// It read or wrote where there is no memory. A read is answered into a
    /// register, which it is left waiting for.
    Read {
        at: u64,
        width: u32,
        into: u32,
    },
    Write {
        at: u64,
        width: u32,
        value: u64,
    },
    /// It called what it runs on.
    Called([u64; 4]),
    /// It used a register the framework leaves out.
    Register,
}

const PC: u32 = 31;
const STATUS: u32 = 34;
const GENERAL: u32 = 35;
const VECTORS: u32 = 32;
/// What a processor starts in: the system's own level, all interrupts off.
const STARTS: u64 = 0x3c5;

const MPIDR: u16 = 0xc005;
const SCTLR: u16 = 0xc080;

/// Everything of a processor the system inside can set. The clock's come
/// last, once it has been set, and after what decides what they do.
const SYSTEM: [u16; 38] = [
    SCTLR, 0xc081, 0xc082, 0xc100, 0xc101, 0xc102, // SCTLR ACTLR CPACR TTBR0 TTBR1 TCR
    0xc108, 0xc109, 0xc10a, 0xc10b, 0xc110, 0xc111, // APIA APIB APDA
    0xc112, 0xc113, 0xc118, 0xc119, // APDB APGA
    0xc200, 0xc201, 0xc208, 0xe208, // SPSR ELR SP_EL0 SP_EL1
    0xc288, 0xc289, 0xc290, 0xc300, 0xc3a0, // AFSR0 AFSR1 ESR FAR PAR
    0xc510, 0xc518, 0xc600, 0xc681, 0xc684, // MAIR AMAIR VBAR CONTEXTIDR TPIDR
    0xd000, 0xde82, 0xde83, 0xc708, // CSSELR TPIDR_EL0 TPIDRRO CNTKCTL
    0xdf1a, 0xdf19, 0xdf12, 0xdf11, // CNTV_CVAL CNTV_CTL CNTP_CVAL CNTP_CTL
];
/// The same of its side of the interrupt controller. What lets interrupts in
/// comes last.
const CONTROLLER: [u16; 9] = [
    0xc665, 0xc664, 0xc230, 0xc643, 0xc663, 0xc644,
    0xc648, // SRE CTLR PMR BPR0 BPR1 AP0R0 AP1R0
    0xc666, 0xc667, // IGRPEN0 IGRPEN1
];

/// All a processor holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registers {
    pub general: [u64; GENERAL as usize],
    pub vectors: [u128; VECTORS as usize],
    pub system: [u64; SYSTEM.len()],
    pub controller: [u64; CONTROLLER.len()],
}

impl Default for Registers {
    fn default() -> Self {
        Registers {
            general: [0; GENERAL as usize],
            vectors: [0; VECTORS as usize],
            system: [0; SYSTEM.len()],
            controller: [0; CONTROLLER.len()],
        }
    }
}

impl Processor {
    /// Makes the processor called `number`, for this thread.
    pub fn new(number: usize) -> Result<Self> {
        let (mut id, mut exit) = (0, std::ptr::null());
        // SAFETY: both are written before it returns.
        let made = unsafe { hv_vcpu_create(&mut id, &mut exit, null_mut()) };
        check("a processor", made)?;
        let mut processor = Processor {
            id,
            exit,
            control: 0,
        };
        // The bit that is always set, and its number.
        processor.set_system(MPIDR, 1 << 31 | number as u64)?;
        processor.control = processor.system(SCTLR)?;
        Ok(processor)
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    /// Sets the machine's clock: it is behind the Mac's by this much.
    pub fn set_clock(&self, behind: u64) -> Result<()> {
        // SAFETY: a processor of this thread.
        let set = unsafe { hv_vcpu_set_vtimer_offset(self.id, behind) };
        check("the machine's clock", set)
    }

    /// Has it start at `at`, with this in its first register.
    pub fn start(&self, at: u64, with: u64) -> Result<()> {
        // One that was on before has what it was left with.
        self.set_system(SCTLR, self.control)?;
        self.set(STATUS, STARTS)?;
        self.set(PC, at)?;
        self.set(0, with)
    }

    /// Runs it until there is something to do for it.
    pub fn run(&self) -> Result<Stopped> {
        const CANCELLED: u32 = 0;
        const EXCEPTION: u32 = 1;
        // SAFETY: a processor of this thread, and what it writes as it stops
        // lives as long as it does.
        let exit = unsafe {
            check("a processor", hv_vcpu_run(self.id))?;
            self.exit.read_volatile()
        };
        match exit.reason {
            CANCELLED => Ok(Stopped::Asked),
            EXCEPTION => self.exception(&exit),
            other => bail!("a processor stopped for reason {other}"),
        }
    }

    fn exception(&self, exit: &Exit) -> Result<Stopped> {
        const WAITS: u64 = 0x01;
        const CALLS: u64 = 0x16;
        const CALLS_SECURE: u64 = 0x17;
        const REGISTER: u64 = 0x18;
        const CODE: u64 = 0x20;
        const DATA: u64 = 0x24;
        let what = exit.syndrome;
        // A register's number of 31 is the one that is always zero.
        let register = |from: u64| (what >> from & 31) as u32;
        match what >> 26 & 63 {
            CALLS | CALLS_SECURE => {
                // Only the first kind has moved on past the call.
                if what >> 26 & 63 == CALLS_SECURE {
                    self.go_on()?;
                }
                let all = [self.get(0)?, self.get(1)?, self.get(2)?, self.get(3)?];
                Ok(Stopped::Called(all))
            }
            // It was just being given back, and is there again.
            DATA | CODE if is_memory(exit.physical_address) => Ok(Stopped::Asked),
            DATA if what >> 24 & 1 == 1 => {
                let at = exit.physical_address;
                let width = 1 << (what >> 22 & 3);
                let register = register(16);
                let is_write = what >> 6 & 1 == 1;
                self.go_on()?;
                Ok(if is_write {
                    let value = if register == 31 {
                        0
                    } else {
                        self.get(register)?
                    };
                    Stopped::Write { at, width, value }
                } else {
                    Stopped::Read {
                        at,
                        width,
                        into: register,
                    }
                })
            }
            REGISTER => {
                // Debugging and counting registers, mostly: they read as
                // nothing and ignore what is written.
                if what & 1 == 1 && register(5) != 31 {
                    self.set(register(5), 0)?;
                }
                self.go_on()?;
                Ok(Stopped::Register)
            }
            WAITS => {
                self.go_on()?;
                Ok(Stopped::Register)
            }
            _ => bail!(
                "a processor stopped at {:#x} for {what:#x}, address {:#x}",
                self.get(PC)?,
                exit.physical_address
            ),
        }
    }

    fn go_on(&self) -> Result<()> {
        self.set(PC, self.get(PC)? + 4)
    }

    /// Answers a call, or a read.
    pub fn answer(&self, register: u32, value: u64) -> Result<()> {
        if register == 31 {
            return Ok(());
        }
        self.set(register, value)
    }

    pub fn save(&self) -> Result<Registers> {
        let mut all = Registers::default();
        for (register, value) in all.general.iter_mut().enumerate() {
            *value = self.get(register as u32)?;
        }
        for (register, value) in all.vectors.iter_mut().enumerate() {
            // SAFETY: a processor of this thread, and room for one value.
            let got = unsafe { hv_vcpu_get_simd_fp_reg(self.id, register as u32, value) };
            check("a vector register", got)?;
        }
        for (&register, value) in SYSTEM.iter().zip(&mut all.system) {
            *value = self.system(register)?;
        }
        for (&register, value) in CONTROLLER.iter().zip(&mut all.controller) {
            // SAFETY: a processor of this thread, and room for one value.
            let got = unsafe { hv_gic_get_icc_reg(self.id, register, value) };
            check("an interrupt register", got)?;
        }
        Ok(all)
    }

    /// Puts all of them back. The clock is set before.
    pub fn load(&self, all: &Registers) -> Result<()> {
        for (register, &value) in all.general.iter().enumerate() {
            self.set(register as u32, value)?;
        }
        for (register, &value) in all.vectors.iter().enumerate() {
            self.set_vector(register as u32, value)?;
        }
        for (&register, &value) in SYSTEM.iter().zip(&all.system) {
            self.set_system(register, value)?;
        }
        for (&register, &value) in CONTROLLER.iter().zip(&all.controller) {
            // SAFETY: a processor of this thread.
            let set = unsafe { hv_gic_set_icc_reg(self.id, register, value) };
            check("an interrupt register", set)?;
        }
        Ok(())
    }

    /// The value goes in a vector register of the Mac's own, which Rust has
    /// no type for in a foreign function.
    fn set_vector(&self, register: u32, value: u128) -> Result<()> {
        let set: u64;
        // SAFETY: the call as C makes it, for a processor of this thread.
        unsafe {
            asm!(
                "ldr q0, [{value}]",
                "blr {call}",
                value = in(reg) &value,
                call = in(reg) hv_vcpu_set_simd_fp_reg as *const (),
                inout("x0") self.id => set,
                in("x1") u64::from(register),
                clobber_abi("C"),
            );
        }
        check("a vector register", set as Return)
    }

    fn get(&self, register: u32) -> Result<u64> {
        let mut value = 0;
        // SAFETY: a processor of this thread, and room for one value.
        let got = unsafe { hv_vcpu_get_reg(self.id, register, &mut value) };
        check("a register", got)?;
        Ok(value)
    }

    fn set(&self, register: u32, value: u64) -> Result<()> {
        // SAFETY: a processor of this thread.
        check("a register", unsafe {
            hv_vcpu_set_reg(self.id, register, value)
        })
    }

    fn system(&self, register: u16) -> Result<u64> {
        let mut value = 0;
        // SAFETY: a processor of this thread, and room for one value.
        let got = unsafe { hv_vcpu_get_sys_reg(self.id, register, &mut value) };
        check("a system register", got)?;
        Ok(value)
    }

    fn set_system(&self, register: u16, value: u64) -> Result<()> {
        // SAFETY: a processor of this thread.
        let set = unsafe { hv_vcpu_set_sys_reg(self.id, register, value) };
        check("a system register", set)
    }
}
