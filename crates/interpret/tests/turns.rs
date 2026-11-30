//! Every recorded session keeps the provider's turns: replayed through its
//! interpreter, each session's turns open and end as the provider's did,
//! every item belongs to the turn it was written in, nothing is written
//! into a turn after it ended, and a background job's result belongs to a
//! turn. The checks are the ones every golden run makes
//! (`interpret::check_invariants`); this reads every recording at once and
//! prints, per kind, what its turns are made of.
//!
//! A kind fails here only once it is judged by the turn checks
//! (`interpret::checks::KEEPS_TURNS`); until then its table is printed with
//! its violations, for the work that brings it to the contract. Set
//! `TURNS_COVERAGE_OUT` to a directory to write each kind's table there as
//! `coverage-<kind>.txt`.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use interpret::acp::Acp;
use interpret::claude_pty::ClaudePty;
use interpret::claude_sdk::ClaudeSdk;
use interpret::codex::Codex;
use interpret::{Interpreter, TurnCoverage, checks, turn_coverage};

/// Captures that no interpreter fixture replays, by kind, with why: the
/// provider fakes' conformance reads them for what amux sends, and the
/// sessions they record hold nothing about turns another recording lacks.
const UNREPLAYED: &[(&str, &str, &str)] = &[
    (
        "claude_sdk",
        "review_attachment",
        "what a sent review hands Claude, for the provider fakes; one plain turn",
    ),
    (
        "codex",
        "review_attachment",
        "what a sent review hands Codex, for the provider fakes; one plain turn",
    ),
    (
        "codex",
        "resume",
        "how amux resumes a Codex thread, for the provider fakes; \
         recorded_child_resume replays a resumed thread's turns",
    ),
];

fn kind_dir(kind: &str) -> PathBuf {
    source_tree::crate_dir!().join("fixtures").join(kind)
}

/// Every fixture of `kind` that replays a recording, by path, and the
/// capture directories they replay.
fn recorded(kind: &str) -> (Vec<PathBuf>, BTreeSet<String>) {
    let mut fixtures = Vec::new();
    let mut captures = BTreeSet::new();
    for entry in std::fs::read_dir(kind_dir(kind)).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let fixture: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let recordings: Vec<&serde_json::Value> = fixture
            .get("recording")
            .into_iter()
            .chain(
                fixture
                    .get("incarnations")
                    .into_iter()
                    .flat_map(|all| all.as_array().into_iter().flatten()),
            )
            .collect();
        if recordings.is_empty() {
            continue;
        }
        for recording in recordings {
            let at = recording["path"].as_str().unwrap();
            if let Some(capture) = at.strip_prefix("live/") {
                captures.insert(capture.split('/').next().unwrap().to_owned());
            }
        }
        fixtures.push(path);
    }
    fixtures.sort();
    (fixtures, captures)
}

/// The capture directories of `kind` that no fixture replays and no entry
/// of [`UNREPLAYED`] explains.
fn unexplained(kind: &str, replayed: &BTreeSet<String>) -> Vec<String> {
    let live = kind_dir(kind).join("live");
    let mut missing = Vec::new();
    for entry in std::fs::read_dir(live).unwrap() {
        let path = entry.unwrap().path();
        if !path.is_dir() {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let explained = UNREPLAYED
            .iter()
            .any(|(of, capture, _)| *of == kind && *capture == name);
        if !replayed.contains(&name) && !explained {
            missing.push(name);
        }
    }
    missing.sort();
    missing
}

fn name(path: &Path) -> String {
    path.file_stem().unwrap().to_string_lossy().into_owned()
}

/// One kind's table: a row per session, the totals, then every violation
/// with its session and frame.
fn table<I: Interpreter>(kind: &str) -> (String, usize) {
    let (fixtures, captures) = recorded(kind);
    let mut out = String::new();
    let judged = checks::keeps_turns(I::KIND as i32);
    let _ = writeln!(
        out,
        "{kind}: {} recorded sessions; {}",
        fixtures.len(),
        if judged {
            "judged by the turn checks"
        } else {
            "not yet judged by the turn checks"
        }
    );
    let header = format!(
        "{:<44} {:>5} {:>4} {:>5} {:>5} {:>6} {:>7} {:>6} {:>8} {:>5} {:>6} {:>5} {:>10}",
        "session",
        "turns",
        "sub",
        "items",
        "loose",
        "prompt",
        "message",
        "notify",
        "provider",
        "empty",
        "steers",
        "named",
        "violations"
    );
    let _ = writeln!(out, "{header}");
    let mut total = TurnCoverage::default();
    let mut violations = Vec::new();
    for fixture in &fixtures {
        let coverage = turn_coverage::<I>(fixture)
            .unwrap_or_else(|error| panic!("{}: {error}", fixture.display()));
        let _ = writeln!(
            out,
            "{:<44} {:>5} {:>4} {:>5} {:>5} {:>6} {:>7} {:>6} {:>8} {:>5} {:>6} {:>5} {:>10}",
            name(fixture),
            coverage.turns,
            coverage.subagent_turns,
            coverage.items,
            coverage.loose,
            coverage.by_prompt,
            coverage.by_message,
            coverage.by_notification,
            coverage.by_provider,
            coverage.empty,
            coverage.steers,
            coverage.named,
            coverage.violations.len()
        );
        total.add(&coverage);
        violations.extend(
            coverage
                .violations
                .iter()
                .map(|violation| format!("{}: {violation}", name(fixture))),
        );
    }
    let _ = writeln!(
        out,
        "{:<44} {:>5} {:>4} {:>5} {:>5} {:>6} {:>7} {:>6} {:>8} {:>5} {:>6} {:>5} {:>10}",
        "total",
        total.turns,
        total.subagent_turns,
        total.items,
        total.loose,
        total.by_prompt,
        total.by_message,
        total.by_notification,
        total.by_provider,
        total.empty,
        total.steers,
        total.named,
        violations.len()
    );
    let arms = |arms: &std::collections::BTreeMap<String, usize>| {
        arms.iter()
            .map(|(arm, count)| format!("{arm} {count}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let _ = writeln!(out, "loose items by arm: {}", arms(&total.loose_arms));
    let _ = writeln!(
        out,
        "first items of turns not opened by an input, by arm: {}",
        arms(&total.provider_arms)
    );
    for (of, capture, why) in UNREPLAYED {
        if *of == kind {
            let _ = writeln!(out, "not replayed: {capture}: {why}");
        }
    }
    let missing = unexplained(kind, &captures);
    for capture in &missing {
        let _ = writeln!(out, "UNEXPLAINED capture no fixture replays: {capture}");
    }
    if !violations.is_empty() {
        let _ = writeln!(out, "\nviolations:");
        for violation in &violations {
            let _ = writeln!(out, "  {violation}");
        }
    }
    let failing = missing.len() + if judged { violations.len() } else { 0 };
    (out, failing)
}

#[test]
fn every_recorded_session_keeps_the_providers_turns() {
    let tables = [
        ("claude_pty", table::<ClaudePty>("claude_pty")),
        ("claude_sdk", table::<ClaudeSdk>("claude_sdk")),
        ("codex", table::<Codex>("codex")),
        ("acp", table::<Acp>("acp")),
    ];
    let out = std::env::var_os("TURNS_COVERAGE_OUT").map(PathBuf::from);
    let mut failing = 0;
    for (kind, (text, failed)) in &tables {
        println!("{text}");
        if let Some(dir) = &out {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(format!("coverage-{kind}.txt")), text).unwrap();
        }
        failing += failed;
    }
    assert_eq!(
        failing, 0,
        "a kind judged by the turn checks broke them, or a capture is neither replayed nor explained: see the tables above"
    );
}

/// A first prompt drawn while the provider is still starting opens its
/// turn in every kind: it is the turn's first item and its opener, and
/// nothing the start writes around it breaks that turn's rules. Each
/// fixture gives its prompt before the provider takes input; whether or not
/// the kind is judged by the turn checks yet, these hold. What a fixture
/// does in later turns is the kind's own to bring to the contract.
#[test]
fn a_first_prompt_drawn_while_the_provider_starts_opens_its_turn_in_every_kind() {
    let fixture = |kind: &str, name: &str| kind_dir(kind).join(format!("{name}.json"));
    let runs = [
        (
            "acp",
            turn_coverage::<Acp>(&fixture("acp", "authored-starting_prompt")),
        ),
        ("codex", turn_coverage::<Codex>(&fixture("codex", "inputs"))),
        (
            "claude_sdk",
            turn_coverage::<ClaudeSdk>(&fixture("claude_sdk", "inputs")),
        ),
        (
            "claude_pty",
            turn_coverage::<ClaudePty>(&fixture("claude_pty", "inputs")),
        ),
    ];
    for (kind, coverage) in runs {
        let coverage = coverage.unwrap_or_else(|error| panic!("{kind}: {error}"));
        assert!(
            coverage.by_prompt >= 1 && coverage.named >= 1,
            "{kind}: the drawn prompt opens and is named by its turn"
        );
        let first: Vec<&String> = coverage
            .violations
            .iter()
            .filter(|violation| {
                violation.match_indices("turn 1").any(|(at, found)| {
                    !violation[at + found.len()..].starts_with(|c: char| c.is_ascii_digit())
                })
            })
            .collect();
        assert_eq!(first, Vec::<&String>::new(), "{kind}");
    }
}
