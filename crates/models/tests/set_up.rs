//! Setting a repository up explored over the real code that decides it.

use models::set_up::Plant;
use models::{Bounds, Outcome, SetUpLife, check};

const MOST: usize = 20_000_000;

fn holds(model: SetUpLife) {
    for refreshes in [false, true] {
        let model = SetUpLife {
            refreshes,
            ..model.clone()
        };
        let bounds = Bounds::exhaustive().threads(models::threads());
        let verdict = check(&model, bounds.at_most(MOST));
        println!("{model:?}: {verdict}");
        verdict.assert_holds();
    }
}

#[test]
fn every_promise_holds_at_ci_bounds() {
    holds(SetUpLife::ci());
}

#[test]
#[ignore = "nightly bounds: minutes on every core"]
fn every_promise_holds_at_nightly_bounds() {
    holds(SetUpLife::nightly());
}

#[track_caller]
fn finds(plant: Plant, sentence: &str) {
    let model = SetUpLife {
        plant: Some(plant),
        ..SetUpLife::ci()
    };
    let verdict = check(&model, Bounds::depth(14).at_most(1_500_000));
    let Some(Outcome::Fails(path)) = verdict.outcome(sentence) else {
        panic!("{plant:?} is not found\n{verdict}");
    };
    println!("{plant:?}: {}", path.actions.join(", "));
}

#[test]
fn a_task_that_starts_between_two_trials_is_caught() {
    finds(
        Plant::StartsBetweenTrials,
        "a task starts only once its repository's setup passed or was given up",
    );
}

#[test]
fn a_disk_kept_with_a_secret_on_it_is_caught() {
    finds(
        Plant::KeepsUnclean,
        "a disk is kept only of a machine that passed, with no secret on it",
    );
}

#[test]
fn a_machine_made_before_it_is_written_down_is_caught() {
    finds(
        Plant::MakesUnwritten,
        "no more than one machine tries a script at a time",
    );
}
