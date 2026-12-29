//! A sandbox's life explored over the real deciding code of its devices and
//! of the sandbox itself, on a provider of each kind.

use models::sandbox::Kind;
use models::{Bounds, SandboxLife, check, walk};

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
    let mut worlds = Vec::new();
    for kind in [Kind::Forgets, Kind::Keeps] {
        for put_backs in [0, 1] {
            let everything = SandboxLife::everything(kind, put_backs);
            // A deletion comes early on most walks and ends them, so what
            // takes many steps is looked for without.
            worlds.push(SandboxLife {
                deletes: false,
                ..everything.clone()
            });
            worlds.push(everything);
        }
    }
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
    walks(10_000);
}

#[test]
#[ignore = "nightly bounds: minutes on every core"]
fn every_promise_holds_on_many_walks_with_everything_going_wrong() {
    walks(300_000);
}
