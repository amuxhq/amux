//! A worktree's lifecycle explored over the real workspace core, at the
//! bounds `just test` runs.

use models::{Bounds, WorkspaceLifecycle, check};

#[test]
fn every_promise_of_a_worktree_this_host_makes_holds() {
    let bounds = Bounds::exhaustive().threads(models::threads());
    let verdict = check(&WorkspaceLifecycle::ci(), bounds);
    println!("{verdict}");
    verdict.assert_holds();
}
