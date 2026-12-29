use super::*;

fn member(n: u8) -> MemberId {
    MemberId([n; 16])
}

fn key(kind: Kind) -> Key {
    Key {
        kind,
        id: "/trees/fix".to_owned(),
    }
}

fn plan() -> Plan {
    Plan {
        repository: "/source/amux".to_owned(),
        branch: "fix".to_owned(),
        from: StartFrom::Checkout,
    }
}

/// The core, stepped one input at a time, with its invariants checked after
/// each step and the views it publishes set apart from the jobs it asks for.
struct Run {
    core: Workspaces,
    published: Vec<View>,
}

impl Run {
    fn new() -> Self {
        Self {
            core: Workspaces::new(),
            published: Vec::new(),
        }
    }

    /// The outputs of one step, publications aside.
    fn step(&mut self, input: Input) -> Vec<Output> {
        let mut out = Vec::new();
        self.core.step(input, &mut out);
        if let Err(broken) = self.core.check_invariants() {
            panic!("{broken}");
        }
        out.into_iter()
            .filter(|output| match output {
                Output::Publish { view } => {
                    self.published.push(view.clone());
                    false
                }
                _ => true,
            })
            .collect()
    }

    fn create(&mut self, n: u8) -> Vec<Output> {
        self.step(Input::Create {
            member: member(n),
            workspace: key(Kind::Git),
            plan: plan(),
        })
    }

    fn made(&mut self, result: Result<(), String>) -> Vec<Output> {
        self.step(Input::Made {
            workspace: key(Kind::Git),
            result,
        })
    }

    fn added(&mut self, n: u8, kind: Kind, made_here: bool) -> Vec<Output> {
        self.step(Input::Added {
            member: member(n),
            workspace: key(kind),
            made_here,
        })
    }

    fn launching(&mut self, n: u8) -> Vec<Output> {
        self.step(Input::Launching { member: member(n) })
    }

    fn removed(&mut self, n: u8, discard: bool) -> Vec<Output> {
        self.removed_before(n, discard, &[])
    }

    /// Member `n` removed ahead of `descendants`, which follow it.
    fn removed_before(&mut self, n: u8, discard: bool, descendants: &[u8]) -> Vec<Output> {
        self.step(Input::Removed {
            member: member(n),
            discard,
            descendants: descendants.iter().copied().map(member).collect(),
        })
    }

    fn deleted(&mut self, removal: Removal) -> Vec<Output> {
        self.step(Input::Deleted {
            workspace: key(Kind::Git),
            removal,
        })
    }

    fn made_here(&self, n: u8) -> bool {
        self.core.view_of(member(n)).unwrap().made_here
    }

    /// A worktree this host made, with member 1 launched in it.
    fn running() -> Self {
        let mut run = Self::new();
        run.create(1);
        run.launching(1);
        assert_eq!(run.made(Ok(())), vec![launch(1)]);
        run
    }
}

fn launch(n: u8) -> Output {
    Output::Launch { member: member(n) }
}

fn delete(discard: bool) -> Output {
    Output::Delete {
        workspace: key(Kind::Git),
        discard,
    }
}

fn not_made(out: &[Output], n: u8) -> bool {
    matches!(out, [Output::NotMade { member: m, .. }] if *m == member(n))
}

#[test]
fn a_new_worktree_is_made_before_its_agent_launches_and_goes_with_its_last_one() {
    let mut run = Run::new();
    assert_eq!(
        run.create(1),
        vec![Output::Make {
            workspace: key(Kind::Git),
            plan: plan(),
        }]
    );
    assert!(run.published.last().unwrap().creating);
    assert_eq!(run.launching(1), vec![], "no launch before it is made");
    assert_eq!(run.made(Ok(())), vec![launch(1)]);
    assert!(!run.published.last().unwrap().creating);

    run.added(2, Kind::Git, true);
    assert_eq!(run.launching(2), vec![launch(2)], "it is there");
    assert_eq!(run.removed(1, false), vec![], "another is in it");
    assert_eq!(run.removed(2, false), vec![delete(false)]);
    assert_eq!(run.deleted(Removal::Removed), vec![]);
    assert_eq!(run.core.keys().count(), 0);
}

#[test]
fn a_folder_or_a_worktree_made_by_hand_is_never_made_or_removed() {
    for kind in [Kind::Folder, Kind::Git] {
        let mut run = Run::new();
        assert_eq!(run.added(1, kind, false), vec![]);
        assert_eq!(run.launching(1), vec![launch(1)]);
        assert_eq!(run.removed(1, true), vec![]);
        assert_eq!(run.core.keys().count(), 0);
    }
}

#[test]
fn consent_covers_only_the_members_its_delete_takes_with_it() {
    // A parent's delete agrees to discard, and its child in the same
    // worktree follows it without saying so.
    let mut run = Run::running();
    run.added(2, Kind::Git, true);
    assert_eq!(run.removed_before(1, true, &[2]), vec![]);
    assert_eq!(run.removed(2, false), vec![delete(true)]);

    // Another agent's work there was not the first delete's to give up.
    let mut run = Run::running();
    run.added(2, Kind::Git, true);
    assert_eq!(run.removed(1, true), vec![]);
    assert_eq!(run.removed(2, false), vec![delete(false)]);

    // Nor is that of one that joined after the consent was given.
    let mut run = Run::running();
    run.added(2, Kind::Git, true);
    run.removed_before(1, true, &[2]);
    run.added(3, Kind::Git, true);
    run.removed(2, false);
    assert_eq!(run.removed(3, false), vec![delete(false)]);
}

#[test]
fn a_kept_worktree_is_no_longer_this_hosts_and_is_never_deleted_again() {
    let mut run = Run::running();
    run.removed(1, false);
    assert_eq!(run.deleted(Removal::Kept), vec![]);
    run.added(2, Kind::Git, false);
    assert!(!run.made_here(2));
    assert_eq!(run.launching(2), vec![launch(2)]);
    assert_eq!(run.removed(2, true), vec![]);
}

#[test]
fn a_workspace_that_could_not_be_made_refuses_launches_and_goes_with_its_member() {
    let mut run = Run::new();
    run.create(1);
    run.launching(1);
    assert_eq!(
        run.made(Err("no such branch".to_owned())),
        vec![Output::NotMade {
            member: member(1),
            detail: "no such branch".to_owned()
        }]
    );
    assert!(not_made(&run.launching(1), 1));
    // Whatever it left is this host's to remove.
    assert_eq!(run.removed(1, false), vec![delete(false)]);
}

#[test]
fn a_delete_or_a_launch_given_up_while_it_is_made_counts_once_it_is() {
    let mut run = Run::new();
    run.create(1);
    run.launching(1);
    run.step(Input::GaveUp { member: member(1) });
    assert_eq!(run.made(Ok(())), vec![]);

    let mut run = Run::new();
    run.create(1);
    assert_eq!(run.removed(1, true), vec![]);
    assert_eq!(run.made(Ok(())), vec![delete(true)]);
}

#[test]
fn an_agent_that_joins_a_worktree_being_deleted_waits_for_what_becomes_of_it() {
    let mut run = Run::running();
    run.removed(1, false);
    run.added(2, Kind::Git, true);
    assert_eq!(run.launching(2), vec![], "no launch before the answer");
    assert_eq!(run.deleted(Removal::Kept), vec![launch(2)]);
    assert!(!run.made_here(2));

    let mut run = Run::running();
    run.removed(1, false);
    run.added(2, Kind::Git, true);
    run.launching(2);
    assert!(not_made(&run.deleted(Removal::Removed), 2));
    assert!(not_made(&run.launching(2), 2));
}

#[test]
fn a_restarted_daemon_deletes_the_worktrees_it_made_that_nobody_is_in() {
    let mut run = Run::new();
    run.added(1, Kind::Git, true);
    let other = Key {
        kind: Kind::Git,
        id: "/trees/old".to_owned(),
    };
    let swept = run.step(Input::Swept {
        owned: vec![key(Kind::Git), other.clone()],
    });
    assert_eq!(
        swept,
        vec![Output::Delete {
            workspace: other,
            discard: false
        }]
    );
    assert_eq!(run.launching(1), vec![launch(1)]);
}
