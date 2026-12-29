//! Where everything is in a machine's addresses, and telling it so.

use crate::power::PROCESSORS;
use crate::tree::Tree;
use crate::window::WINDOW;

/// The machine's memory starts here.
pub const MEMORY: u64 = 0x4000_0000;
/// The Mac's pages, which memory is mapped and saved in.
pub const PAGE: u64 = 16 << 10;
/// The most memory a machine has.
pub const LARGEST: u64 = 16 << 30;

/// The interrupt controller's two parts.
pub const DISTRIBUTOR: u64 = 0x0800_0000;
pub const REDISTRIBUTORS: u64 = 0x0a00_0000;
/// The devices' windows, one after another.
pub const WINDOWS: u64 = 0x1000_0000;
/// Where the kernel prints before it knows any device: one register it writes
/// letters to, and one that says it may.
pub const PRINTER: u64 = 0x1100_0000;

/// The description of the hardware is first in memory, then the kernel, and
/// well after it what the kernel unpacks as its first files, if anything.
pub const TREE: u64 = MEMORY;
pub const KERNEL: u64 = MEMORY + (2 << 20);
pub const FIRST_FILES: u64 = MEMORY + (256 << 20);

/// The interrupts devices have start after those processors have to
/// themselves.
pub const SHARED: u32 = 32;
/// Which of its own a processor's timers interrupt it with, in the order the
/// description wants them: secure, not secure, virtual, hypervisor.
const TIMERS: [u32; 4] = [13, 14, 11, 10];

pub const DISKS: usize = 4;
/// Console, random numbers, returned memory, socket, then the disks.
pub const DEVICES: usize = 4 + DISKS;

const LEVEL: u32 = 4;
const CONTROLLER: u32 = 1;

/// What a machine is described by.
#[derive(Clone, Copy, Debug)]
pub struct Described<'a> {
    pub memory: u64,
    pub processors: usize,
    pub devices: usize,
    /// How much room each processor's part of the interrupt controller takes.
    pub redistributor: u64,
    pub arguments: &'a str,
    pub first_files: u64,
    pub random: &'a [u8],
}

/// Which device's window an address is in, and where in it.
pub fn device_at(address: u64) -> Option<(usize, u64)> {
    let offset = address.checked_sub(WINDOWS)?;
    let device = (offset / WINDOW) as usize;
    (device < DEVICES).then_some((device, offset % WINDOW))
}

/// The interrupt a device has.
pub fn interrupt(device: usize) -> u32 {
    assert!(device < DEVICES);
    SHARED + device as u32
}

pub fn describe(what: &Described<'_>) -> Vec<u8> {
    assert!(what.memory <= LARGEST && what.memory.is_multiple_of(PAGE));
    assert!(what.processors <= PROCESSORS && what.devices <= DEVICES);
    let mut tree = Tree::default();
    tree.node("", |root| {
        root.texts("compatible", &["linux,dummy-virt"]);
        root.numbers("#address-cells", &[2]);
        root.numbers("#size-cells", &[2]);
        root.numbers("interrupt-parent", &[CONTROLLER]);
        root.node("chosen", |chosen| {
            chosen.texts("bootargs", &[what.arguments]);
            chosen.bytes("rng-seed", what.random);
            if what.first_files > 0 {
                chosen.longs("linux,initrd-start", &[FIRST_FILES]);
                chosen.longs("linux,initrd-end", &[FIRST_FILES + what.first_files]);
            }
        });
        root.node(&format!("memory@{MEMORY:x}"), |memory| {
            memory.texts("device_type", &["memory"]);
            memory.longs("reg", &[MEMORY, what.memory]);
        });
        root.node("cpus", |cpus| {
            cpus.numbers("#address-cells", &[1]);
            cpus.numbers("#size-cells", &[0]);
            for one in 0..what.processors as u32 {
                cpus.node(&format!("cpu@{one:x}"), |cpu| {
                    cpu.texts("device_type", &["cpu"]);
                    cpu.texts("compatible", &["arm,armv8"]);
                    cpu.texts("enable-method", &["psci"]);
                    cpu.numbers("reg", &[one]);
                });
            }
        });
        root.node("psci", |psci| {
            psci.texts("compatible", &["arm,psci-1.0", "arm,psci-0.2"]);
            psci.texts("method", &["hvc"]);
        });
        root.node(&format!("intc@{DISTRIBUTOR:x}"), |controller| {
            controller.texts("compatible", &["arm,gic-v3"]);
            controller.numbers("#interrupt-cells", &[3]);
            controller.bytes("interrupt-controller", &[]);
            controller.numbers("phandle", &[CONTROLLER]);
            let all = what.redistributor * what.processors as u64;
            controller.longs("reg", &[DISTRIBUTOR, 0x1_0000, REDISTRIBUTORS, all]);
        });
        root.node("timer", |timer| {
            timer.texts("compatible", &["arm,armv8-timer"]);
            timer.bytes("always-on", &[]);
            let interrupts = TIMERS.map(|one| [1, one, LEVEL]);
            timer.numbers("interrupts", interrupts.as_flattened());
        });
        for device in 0..what.devices {
            let at = WINDOWS + device as u64 * WINDOW;
            root.node(&format!("virtio_mmio@{at:x}"), |window| {
                window.texts("compatible", &["virtio,mmio"]);
                window.longs("reg", &[at, WINDOW]);
                window.numbers("interrupts", &[0, interrupt(device) - SHARED, LEVEL]);
                window.bytes("dma-coherent", &[]);
            });
        }
    });
    tree.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_in_one_window_or_none() {
        assert_eq!(device_at(WINDOWS), Some((0, 0)));
        assert_eq!(device_at(WINDOWS + 3 * WINDOW + 0x70), Some((3, 0x70)));
        assert_eq!(device_at(WINDOWS + DEVICES as u64 * WINDOW), None);
        assert_eq!(device_at(WINDOWS - 4), None);
    }
}
