use vm_devices::plan::MEMORY;
use vm_devices::{Disk, Got, Memory as _, Socket, Stands, Work};

use crate::world::{Dice, Driver, ENTRIES, Pages, QUEUE, Registers, begin, finish};

const SIZE: u64 = 4 * QUEUE;

/// A system that writes anything anywhere: into its queues, its packets and
/// the registers. [`Pages`] stops whatever reaches past memory, and the
/// devices' own checks whatever would confuse them.
pub fn story(dice: &mut Dice) {
    let memory = Pages::new(SIZE as usize);
    if dice.one_in(2) {
        let mut disk = Disk::new(1 << 20, dice.one_in(2), "disk");
        let mut under_way = Vec::new();
        for _ in 0..20 {
            restart(&mut disk, &memory, 1);
            for _ in 0..30 {
                scribble(dice, &memory, &mut disk);
                while let Some((ticket, work)) = disk.next(&memory) {
                    let segments = match &work {
                        Work::Read { into, .. } => into.all(),
                        Work::Write { from, .. } => from.all(),
                        Work::Flush | Work::Free { .. } => &[],
                    };
                    for one in segments {
                        assert!(memory.holds(one.address, one.length.into()));
                    }
                    under_way.push(ticket);
                }
                while !under_way.is_empty() && !dice.one_in(3) {
                    disk.done(&memory, under_way.pop().unwrap(), !dice.one_in(3));
                }
            }
        }
    } else {
        let mut socket = Socket::default();
        for _ in 0..20 {
            restart(&mut socket, &memory, 3);
            for _ in 0..30 {
                scribble(dice, &memory, &mut socket);
                socket.rang(&memory);
                if dice.one_in(4) {
                    socket.dial(&memory, 1024);
                }
                while let Some(line) = socket.changed() {
                    if let Stands::Asked(_) = socket.stands(line) {
                        socket.answer(&memory, line, dice.one_in(2));
                    }
                    let held = socket.held(line).len();
                    socket.took(&memory, line, held);
                    socket.send(&memory, line, |piece| match dice.below(4) {
                        0 => Got::None,
                        1 => Got::End,
                        2 => Got::Broken,
                        _ => Got::Bytes(piece.len()),
                    });
                    if socket.stands(line) == Stands::Over && socket.held(line).is_empty() {
                        socket.free_line(line);
                    }
                }
            }
        }
    }
}

fn restart(device: &mut impl Registers, memory: &Pages, queues: u32) {
    begin(device, memory);
    for number in 0..queues {
        Driver::new(device, memory, number, MEMORY + u64::from(number) * QUEUE);
    }
    finish(device, memory);
}

/// Writes something nearly right, so that it gets past the first check.
fn scribble(dice: &mut Dice, memory: &Pages, device: &mut impl Registers) {
    for queue in 0..3 {
        let at = MEMORY + queue * QUEUE;
        for _ in 0..8 {
            let entry = at + dice.below(ENTRIES.into()) * 16;
            let address = match dice.below(8) {
                0 => dice.next(),
                1 => MEMORY + SIZE - dice.below(64),
                _ => MEMORY + 3 * QUEUE + dice.below(QUEUE / 2),
            };
            let length = match dice.below(6) {
                0 => dice.next() as u32,
                1 => 16 * dice.below(200) as u32,
                2 => 512,
                _ => dice.below(5000) as u32,
            };
            memory.write(entry, &address.to_le_bytes());
            memory.write(entry + 8, &length.to_le_bytes());
            let kinds = if dice.one_in(4) { 8 } else { 4 };
            let flags = dice.below(kinds) as u16;
            memory.write(entry + 12, &flags.to_le_bytes());
            let next = dice.below(u64::from(ENTRIES) + 1) as u16;
            memory.write(entry + 14, &next.to_le_bytes());
        }
        let ring = at + 0x400;
        for place in 0..u64::from(ENTRIES) {
            if dice.one_in(3) {
                let past = u64::from(dice.one_in(50));
                let head = dice.below(u64::from(ENTRIES) + past) as u16;
                memory.write(ring + 4 + place * 2, &head.to_le_bytes());
            }
        }
        let count = memory.u16(ring + 2);
        let more = if dice.one_in(40) { 1000 } else { dice.below(4) };
        memory.store(ring + 2, count.wrapping_add(more as u16));
    }
    // Packets and disk requests that make some sense.
    for _ in 0..12 {
        let at = MEMORY + 3 * QUEUE + dice.below(QUEUE / 2);
        let mut packet = dice.bytes(44);
        if dice.one_in(2) {
            packet[..8].copy_from_slice(&3_u64.to_le_bytes());
            packet[8..16].copy_from_slice(&2_u64.to_le_bytes());
            for at in [16, 20] {
                let port = dice.below(4) as u32;
                packet[at..at + 4].copy_from_slice(&port.to_le_bytes());
            }
            packet[24..28].copy_from_slice(&(dice.below(3000) as u32).to_le_bytes());
            packet[28..30].copy_from_slice(&1_u16.to_le_bytes());
            packet[30..32].copy_from_slice(&(dice.below(9) as u16).to_le_bytes());
        } else {
            let kind = [0, 1, 4, 8, 11, 13][dice.below(6) as usize];
            packet[..4].copy_from_slice(&u32::to_le_bytes(kind));
            packet[8..16].copy_from_slice(&dice.below(3000).to_le_bytes());
        }
        memory.write(at, &packet);
    }
    if dice.one_in(10) {
        let offset = dice.below(0x80) * 4;
        device.write(memory, offset, dice.next() as u32);
    } else {
        device.write(memory, 0x050, dice.below(4) as u32);
    }
}
