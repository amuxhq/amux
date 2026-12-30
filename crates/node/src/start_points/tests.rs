use std::collections::BTreeSet;

use git_facts::Branch;

use super::github::Branches;
use super::*;

fn here(branches: &[(&str, Branch)]) -> Here {
    let branches = branches.iter().cloned();
    Here {
        default_branch: "main".into(),
        branches: branches.map(|(name, at)| (name.to_owned(), at)).collect(),
    }
}

fn branch(worked_at: i64, here: Option<&str>, origin: Option<&str>, unpushed: u32) -> Branch {
    Branch {
        worked_at,
        here: here.map(str::to_owned),
        origin: origin.map(str::to_owned),
        unpushed,
        checked_out: false,
    }
}

fn said(answer: &ListStartPointsResponse) -> Vec<(&str, u32, bool)> {
    let branches = answer.branches.iter();
    branches
        .map(|at| (&*at.name, at.unpushed_commits, at.only_here))
        .collect()
}

#[test]
fn what_github_has_is_joined_to_what_the_checkout_knows() {
    let here = here(&[
        ("main", branch(90, Some("m"), Some("m"), 0)),
        ("mine", branch(50, Some("b"), None, 2)),
        ("pushed since", branch(40, Some("c"), None, 1)),
        ("merged", branch(30, Some("d"), Some("d"), 0)),
        ("long gone", branch(20, None, Some("e"), 0)),
        ("ahead", branch(10, Some("f"), Some("g"), 1)),
    ]);
    let alone = answer(Some(&here), None, &AskedAs::default());
    assert_eq!(alone.default_branch, "main");
    assert_eq!(
        said(&alone),
        [
            ("mine", 2, true),
            ("pushed since", 1, true),
            ("merged", 0, false),
            ("long gone", 0, false),
            ("ahead", 1, false),
        ]
    );
    assert_eq!(alone.no_pull_requests, None, "it is still asked");

    let there = |name: &str, commit: &str, at| (name.to_owned(), (commit.to_owned(), at));
    let there = OnGitHub {
        default_branch: "trunk".into(),
        branches: Branches {
            there: BTreeMap::from([
                there("trunk", "t", Some(99)),
                there("main", "m", None),
                there("pushed since", "c", Some(41)),
                there("ahead", "g", None),
                there("new", "n", Some(60)),
                there("old", "o", None),
            ]),
            deleted: BTreeSet::new(),
            all: true,
        },
        ..OnGitHub::default()
    };
    let whole = answer(Some(&here), Some(&there), &AskedAs::default());
    assert_eq!(whole.default_branch, "trunk", "it was renamed");
    assert_eq!(
        said(&whole),
        [
            ("main", 0, false),
            ("new", 0, false),
            ("mine", 2, true),
            ("pushed since", 0, false),
            ("merged", 0, true),
            ("ahead", 1, false),
            ("old", 0, false),
        ]
    );
}

#[test]
fn a_repository_of_thousands_of_branches_answers_the_newest() {
    let many: Vec<(String, Branch)> = (0..MOST as i64 + 50)
        .map(|n| (format!("b{n}"), branch(n, None, Some("x"), 0)))
        .collect();
    let many: Vec<_> = many
        .iter()
        .map(|(name, at)| (&**name, at.clone()))
        .collect();
    let answer = answer(Some(&here(&many)), None, &AskedAs::default());
    assert_eq!(answer.branches.len(), MOST);
    assert_eq!(answer.branches[0].name, format!("b{}", MOST + 49));
}
