//! A sandbox's life explored over the real deciding code of its devices and
//! of the sandbox itself, on a provider of each kind.

use models::sandbox::{Kind, Plant};
use models::{Bounds, Outcome, SandboxLife, check, walk};

/// More states than any world here generates, repeats included, so one that
/// grew fails before it fills a machine's memory.
const MOST: usize = 60_000_000;
const NIGHTLY_MOST: usize = 600_000_000;

fn holds(models: Vec<SandboxLife>, most: usize) {
    let bounds = Bounds::exhaustive()
        .threads(models::threads())
        .at_most(most);
    for model in models {
        let verdict = check(&model, bounds);
        println!("{model:?}: {verdict}");
        verdict.assert_holds();
    }
}

#[test]
fn every_promise_holds_where_a_sandbox_stops_itself_at_ci_bounds() {
    holds(SandboxLife::ci(Kind::Forgets), MOST);
}

#[test]
fn every_promise_holds_where_a_device_stops_it_at_ci_bounds() {
    holds(SandboxLife::ci(Kind::Keeps), MOST);
}

#[test]
#[ignore = "nightly bounds: minutes on every core"]
fn every_promise_holds_where_a_sandbox_stops_itself_at_nightly_bounds() {
    holds(SandboxLife::nightly(Kind::Forgets), NIGHTLY_MOST);
}

#[test]
#[ignore = "nightly bounds: minutes on every core"]
fn every_promise_holds_where_a_device_stops_it_at_nightly_bounds() {
    holds(SandboxLife::nightly(Kind::Keeps), NIGHTLY_MOST);
}

/// Follows `seeds` walks of the world with everything in it, on every core.
fn walks(seeds: u64) {
    let worlds = [Kind::Forgets, Kind::Keeps]
        .into_iter()
        .flat_map(|kind| [0, 1].map(|put_backs| SandboxLife::everything(kind, put_backs)));
    for model in worlds {
        let threads = models::threads();
        std::thread::scope(|scope| {
            for first in 0..threads {
                let model = &model;
                scope.spawn(move || {
                    for seed in (first as u64..seeds).step_by(threads) {
                        let walk = walk(model, Bounds::depth(300), seed);
                        assert!(walk.failure.is_none(), "{model:?}\n{walk}");
                    }
                });
            }
        });
    }
}

#[test]
fn every_promise_holds_on_walks_with_everything_going_wrong() {
    walks(100_000);
}

#[test]
#[ignore = "nightly bounds: minutes on every core"]
fn every_promise_holds_on_many_walks_with_everything_going_wrong() {
    walks(10_000_000);
}

/// Explores `model` with `plant` put in, which is to break `sentence`.
#[track_caller]
fn finds(plant: Plant, model: SandboxLife, sentence: &str) {
    let model = SandboxLife {
        plant: Some(plant),
        ..model
    };
    let bounds = Bounds::exhaustive()
        .threads(models::threads())
        .at_most(2_000_000);
    let verdict = check(&model, bounds);
    let Some(Outcome::Fails(path)) = verdict.outcome(sentence) else {
        panic!("{plant:?} was not found: {verdict}");
    };
    println!(
        "{plant:?}: {} steps, {:?}",
        path.actions.len(),
        verdict.measured
    );
}

fn quiet() -> SandboxLife {
    SandboxLife::quiet(Kind::Forgets)
}

fn message() -> SandboxLife {
    SandboxLife {
        messages: 1,
        ..quiet()
    }
}

#[test]
fn deleting_an_unfamiliar_machine_is_caught() {
    finds(
        Plant::DeletesUnfamiliar,
        quiet(),
        "a machine of a sandbox no device here has heard of is never deleted",
    );
}

#[test]
fn a_message_taken_after_the_mark_of_a_clean_end_is_caught() {
    finds(
        Plant::AcceptsAtRest,
        message(),
        "what a sandbox took is in its chat after every sleep it ended cleanly before",
    );
}

#[test]
fn writing_while_the_mark_is_there_is_caught() {
    finds(
        Plant::WritesWhileMarked,
        quiet(),
        "what a sandbox took is in its chat after every sleep it ended cleanly before",
    );
}

#[test]
fn a_mark_left_over_from_before_a_wake_is_caught_by_the_next_power_cut() {
    finds(
        Plant::KeepsMarkAwake,
        SandboxLife {
            cuts: 1,
            ..message()
        },
        "a device that is linked holds the sandbox's chat as the sandbox has it",
    );
}

#[test]
fn sleeping_without_the_mark_is_caught() {
    finds(
        Plant::SleepsUnmarked,
        message(),
        "devices drop their copies only when the sandbox may really have gone back",
    );
}

#[test]
fn a_machine_named_only_as_it_is_asked_for_is_caught() {
    finds(
        Plant::NamesTooLate,
        SandboxLife { lost: 1, ..quiet() },
        "left alone, a sandbox has one machine at most",
    );
}

#[test]
fn a_machine_made_by_each_device_is_caught() {
    finds(
        Plant::AnybodyMakes,
        message(),
        "left alone, a sandbox has one machine at most",
    );
}

#[test]
fn making_a_lost_machine_again_is_caught() {
    finds(
        Plant::ForgetsItWasThere,
        SandboxLife {
            vanishes: true,
            ..message()
        },
        "a machine that had the sandbox's work is never made again, empty, in its place",
    );
}

#[test]
fn an_agent_that_starts_before_setup_ended_is_caught() {
    finds(
        Plant::StartsBeforeSetUp,
        quiet(),
        "the agent starts only once setup passed, gave up or was skipped",
    );
}

#[test]
fn a_removal_undone_by_a_device_that_missed_it_is_caught() {
    finds(
        Plant::TellsOverNewer,
        SandboxLife {
            removes: true,
            ..message()
        },
        "a removed device controls nothing once the sandbox has heard",
    );
}

#[test]
fn a_removal_forgotten_over_a_restart_is_caught() {
    finds(
        Plant::ForgetsNews,
        SandboxLife {
            removes: true,
            types: 1,
            offs: 1,
            ..quiet()
        },
        "left alone, an awake sandbox has heard of a removal its devices know",
    );
}

#[test]
fn a_deletion_undone_by_a_device_that_missed_it_is_caught() {
    finds(
        Plant::DeletesInPlace,
        SandboxLife {
            deletes: true,
            ..quiet()
        },
        "left alone, a deleted sandbox has no machine",
    );
}

#[test]
fn a_machine_made_after_its_sandbox_was_deleted_and_left_is_caught() {
    finds(
        Plant::LeavesDeleted,
        SandboxLife {
            deletes: true,
            lost: 1,
            ..quiet()
        },
        "left alone, a deleted sandbox has no machine",
    );
}
