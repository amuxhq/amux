//! The devices before a pretend system and a pretend Mac, both decided by a
//! seed: work is done in any order, fails, or is still under way as the
//! machine is put to sleep; what is saved is loaded into new devices; and a
//! system gone wrong writes rubbish. Each story checks what the system inside
//! would find against what it did.
//!
//! `SEED=7` runs one seed of each story, `SEEDS=5000` that many,
//! from `FIRST=1000`.

#[path = "integration/disk.rs"]
mod disk;
#[path = "integration/hostile.rs"]
mod hostile;
#[path = "integration/socket.rs"]
mod socket;
#[path = "integration/world.rs"]
mod world;

/// Runs a story for many seeds, saying which one failed.
fn seeds(story: impl Fn(&mut world::Dice) + std::panic::RefUnwindSafe) {
    let number = |name| {
        std::env::var(name)
            .ok()
            .and_then(|value| value.parse().ok())
    };
    let seeds = match number("SEED") {
        Some(seed) => seed..seed + 1,
        None => {
            let first = number("FIRST").unwrap_or(0);
            first..first + number("SEEDS").unwrap_or(200)
        }
    };
    for seed in seeds {
        let ran = std::panic::catch_unwind(|| story(&mut world::Dice(seed)));
        assert!(ran.is_ok(), "SEED={seed} fails");
    }
}

#[test]
fn a_disk_holds_what_was_written_whatever_happens_in_between() {
    seeds(disk::story);
}

#[test]
fn a_connection_carries_every_byte_in_order_and_ends_as_it_was_ended() {
    seeds(socket::story);
}

#[test]
fn no_rubbish_in_a_queue_reaches_past_the_machine_or_stops_the_engine() {
    seeds(hostile::story);
}
