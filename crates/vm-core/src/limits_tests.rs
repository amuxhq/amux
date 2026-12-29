use super::*;

const GB: u64 = 1024;

const ROOM: Room = Room {
    memory_mib: 32 * GB,
    computer_mib: 1024 * GB,
    pressure: Pressure::None,
    disk_bytes: 100 * GIB,
    held_bytes: 0,
    free_bytes: 1000 * GIB,
};

/// One of 8 GB that has been awake for a while.
fn holds(mib: u64) -> Awake {
    Awake {
        held_mib: mib,
        since: Duration::from_secs(600),
        ..Awake::starting(8 * GB, None)
    }
}

fn grows(held_mib: u64, grows_mib: u64) -> Awake {
    Awake {
        grows_mib,
        ..holds(held_mib)
    }
}

/// How many are awake at once that each have `held` when they are let in one
/// after the other.
fn fit(room: &Room, held: u64) -> usize {
    let mut awake = Vec::new();
    let one = Awake::starting(8 * GB, Some(held));
    while admit(room, &awake, &one, &[], false) == Admission::Go {
        awake.push(holds(held));
    }
    awake.len()
}

#[test]
fn machines_are_counted_at_what_they_use() {
    for (held, awake) in [(8 * GB, 4), (3 * GB + 512, 7), (GB, 25)] {
        assert_eq!(fit(&ROOM, held), awake, "{held} each");
    }
}

/// The limit would let it in, and other programs have taken the memory.
#[test]
fn what_the_computer_uses_itself_counts() {
    let room = Room {
        computer_mib: 16 * GB + 512,
        ..ROOM
    };
    assert_eq!(fit(&room, 8 * GB), 2);
    let two = [holds(8 * GB); 2];
    let next = Awake::starting(8 * GB, None);
    let said = |room: &Room| admit(room, &two, &next, &[], false);
    assert_eq!(said(&room), Admission::Wait(Full::ComputersMemory));
    let under = |pressure| said(&Room { pressure, ..ROOM });
    assert_eq!(under(Pressure::Warning), Admission::Go);
    let full = Admission::Wait(Full::ComputersMemory);
    assert_eq!(under(Pressure::Critical), full);
}

/// What it does in its first minute isn't known yet.
#[test]
fn one_that_just_started_counts_as_what_it_slept_with() {
    let after = |secs, slept_with_mib| {
        let one = Awake {
            held_mib: 100,
            since: Duration::from_secs(secs),
            ..Awake::starting(8 * GB, slept_with_mib)
        };
        one.counted()
    };
    assert_eq!(after(59, None), 2 * GB);
    assert_eq!(after(59, Some(5 * GB)), 5 * GB);
    assert_eq!(after(60, Some(5 * GB)), 100);
}

/// Two that have 8 GB may each have to be saved, and a tenth is left for them
/// to write to, both of what they may have and of what the computer has.
#[test]
fn the_disk_keeps_room_to_save_all() {
    let next = Awake::starting(8 * GB, Some(8 * GB));
    let at = |room: Room| admit(&room, &[holds(8 * GB)], &next, &[], false);
    let held = |held_bytes| Room { held_bytes, ..ROOM };
    assert_eq!(at(held(74 * GIB)), Admission::Go);
    assert_eq!(at(held(74 * GIB + 1)), Admission::Wait(Full::Disk));
    let free = |free_bytes| Room { free_bytes, ..ROOM };
    assert_eq!(at(free(31 * GIB)), Admission::Go);
    assert_eq!(at(free(31 * GIB - 1)), Admission::Wait(Full::ComputersDisk));
    let none = |free_bytes| admit(&free(free_bytes), &[], &next, &[], false);
    let wanted = ROOM.wants_free(8 * GB);
    assert_eq!(none(wanted), Admission::Go);
    assert_eq!(none(wanted - 1), Admission::Wait(Full::ComputersDisk));
}

#[test]
fn the_longest_asleep_give_up_their_memory_first_and_recent_ones_never() {
    let file = |hours: u32, gib| Asleep {
        since: OLD_ENOUGH_TO_DROP * hours,
        bytes: gib * GIB,
        is_paused: false,
    };
    let files = [file(2, 3), file(0, 9), file(5, 3), file(3, 3)];
    let next = Awake::starting(8 * GB, None);
    let at = |held_bytes| admit(&Room { held_bytes, ..ROOM }, &[], &next, &files, false);
    assert_eq!(at(82 * GIB), Admission::Go);
    assert_eq!(at(84 * GIB), Admission::Drop(vec![2]));
    assert_eq!(at(87 * GIB), Admission::Drop(vec![2, 3]));
    assert_eq!(at(92 * GIB), Admission::Wait(Full::Disk));

    // While they run, only what can't be saved puts them to sleep.
    let awake = [holds(8 * GB); 2];
    let at = |held_bytes, files: &[Asleep]| {
        let room = Room { held_bytes, ..ROOM };
        disk_relief(&room, &awake, files)
    };
    assert_eq!(at(79 * GIB, &files), None);
    assert_eq!(at(80 * GIB, &files), Some(DiskRelief::Drop(vec![2])));
    assert_eq!(at(80 * GIB, &[]), Some(DiskRelief::AllSleep));
    let paused = [Asleep {
        is_paused: true,
        ..file(5, 30)
    }];
    assert_eq!(at(80 * GIB, &paused), Some(DiskRelief::AllSleep));
}

#[test]
fn the_step_that_harms_least_comes_first() {
    let next = Awake::starting(8 * GB, None);
    let step = |awake: &[Awake], waits| relief(&ROOM, awake, &next, waits);
    let trimmed = |one: Awake, secs| Awake {
        trimmed: Some(Duration::from_secs(secs)),
        ..one
    };
    let asked = |one: Awake, secs| Awake {
        asked: Some(Duration::from_secs(secs)),
        ..one
    };
    let watched = |one: Awake| Awake {
        is_watched: true,
        ..one
    };
    assert_eq!(step(&[holds(8 * GB), holds(6 * GB)], false), None);

    // One more would not fit.
    let tight = [
        holds(6 * GB + 512),
        holds(7 * GB),
        holds(6 * GB),
        holds(5 * GB),
    ];
    assert_eq!(step(&tight, false), Some(Relief::Trim(1)));
    let done = tight.map(|one| trimmed(one, 59));
    assert_eq!(step(&done, false), None);
    assert_eq!(step(&done, true), Some(Relief::AskToSleep(3)));
    let long_ago = tight.map(|one| trimmed(one, 60));
    assert_eq!(step(&long_ago, false), Some(Relief::Trim(1)));

    // Not every one could reach its full size.
    let fuller = [
        watched(holds(6 * GB)),
        asked(holds(7 * GB), 70),
        asked(holds(7 * GB), 90),
        asked(holds(5 * GB), 59),
        holds(6 * GB),
    ];
    assert_eq!(step(&fuller, false), Some(Relief::AskToSleep(4)));
    let looked_at = fuller.map(|one| watched(asked(one, 59 + one.held_mib / GB)));
    assert_eq!(step(&looked_at, false), Some(Relief::AskToSleep(2)));
    let asked_all = fuller.map(|one| asked(one, 59));
    assert_eq!(step(&asked_all, false), Some(Relief::Trim(2)));

    // Two are about to take all there is.
    let full = [
        grows(8 * GB, 0),
        grows(7 * GB, 100),
        grows(7 * GB, 900),
        grows(6 * GB, 800),
        holds(3 * GB + 1),
    ];
    assert_eq!(step(&full, false), Some(Relief::Pause(2)));
    let mut seen = full;
    seen[2] = watched(seen[2]);
    assert_eq!(step(&seen, false), Some(Relief::Pause(3)));
    // What is being saved is enough, unless the others are fast.
    seen = full;
    seen[2].is_leaving = true;
    assert_eq!(step(&seen, false), Some(Relief::Pause(3)));
    seen[3].grows_mib = 10;
    assert!(!matches!(step(&seen, false), Some(Relief::Pause(_))));
}

/// It was let in with room for all of it, and takes it to the last byte.
#[test]
fn one_that_grows_alone_is_left_to() {
    let mut awake = vec![holds(GB); 24];
    awake.push(grows(7 * GB + 512, 512));
    let next = Awake::starting(8 * GB, None);
    let step = relief(&ROOM, &awake, &next, false);
    assert!(!matches!(step, Some(Relief::Pause(_))), "{step:?}");
}

#[test]
fn those_that_were_stopped_go_before_others() {
    let paused = |secs, is_watched| Paused {
        since: Duration::from_secs(secs),
        one: Awake {
            is_watched,
            ..Awake::starting(8 * GB, Some(4 * GB))
        },
    };
    let all = [paused(80, false), paused(90, false), paused(61, true)];
    assert_eq!(next_to_go_on(&all), Some(2));
    assert_eq!(next_to_go_on(&all[..2]), Some(1));
    assert_eq!(next_to_go_on(&[paused(59, true)]), None);
    let waits = [Asleep {
        since: Duration::ZERO,
        bytes: 0,
        is_paused: true,
    }];
    let at = |turn| admit(&ROOM, &[], &all[0].one, &waits, turn);
    assert_eq!(at(false), Admission::Wait(Full::Memory));
    assert_eq!(at(true), Admission::Go);
}

#[test]
fn what_machines_are_kept_in_grows_before_it_is_full() {
    let room = |free_bytes| Room {
        disk_bytes: 100 * GIB,
        free_bytes,
        ..ROOM
    };
    let at = |free_bytes, now: u64, free_in_it: u64| {
        let to = pool(
            &room(free_bytes * GIB),
            now * GIB,
            free_in_it * GIB,
            &[],
            8 * GB,
        );
        to.map(|to| to / GIB)
    };
    assert_eq!(first_pool(100 * GIB), 40 * GIB);
    assert_eq!(first_pool(30 * GIB), 30 * GIB);
    // Room for 8 GB and a tenth of a hundred.
    assert_eq!(at(500, 40, 18), None);
    assert_eq!(at(500, 40, 17), Some(50));
    assert_eq!(at(500, 40, 2), Some(60));
    assert_eq!(at(500, 95, 2), Some(100));
    assert_eq!(at(500, 100, 2), None);
    // The computer keeps some for itself.
    assert_eq!(at(10, 40, 2), Some(43));
    assert_eq!(at(7, 40, 2), None);
}
