//! `testnet journey`: the shared journey stories, run on the real clients
//! a person uses. Each story in `journeys/manifest.json` names the clients
//! it runs on and the served topology it runs against; a run drives the
//! client as a person would, compares what it showed with reviewed goldens
//! under `journeys/goldens/<client>/<story>/` (`UPDATE_JOURNEY_GOLDENS=1`
//! rewrites them) and asks the hosts, through the net's door, what they
//! recorded. Results land in `target/journeys/`.

mod accessibility;
mod android;
mod android_bench;
mod apple_bench;
mod common;
mod desk_bench;
mod device;
mod driver;
mod frame;
mod golden;
mod perf;
mod phone;
mod phone_acp;
mod phone_stories;
mod phone_turns;
mod terminal;
mod terminal_acp;
mod terminal_stories;
mod terminal_turns;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand};
use net_harness::door::Control;
use serde::Deserialize;
use serde_json::Value;

/// Run the shared journey stories on the real clients.
#[derive(Parser, Debug)]
#[command(name = "testnet journey")]
struct Journey {
    #[command(subcommand)]
    suite: Suite,
}

#[derive(Subcommand, Debug)]
enum Suite {
    /// The terminal client in a private tmux server: one story, or `all`,
    /// one after another, a failure not stopping the rest.
    Terminal {
        story: String,
        /// Optional `INDEX/TOTAL` shard when running `all` (0-based index).
        #[arg(long)]
        shard: Option<String>,
    },
    /// The phone app on the leased golden simulator: the named stories, or
    /// every one written for the phone, one after another.
    Phone {
        /// The phone's own stories: those the manifest declares for the
        /// phone and no other client.
        #[arg(long, conflicts_with_all = ["stories", "smoke"])]
        native: bool,
        /// The curated fast smoke subset covering core native iOS wires
        /// (pairing, live chat + decision, local-network, push-wake, resume).
        #[arg(long, conflicts_with_all = ["stories", "native"])]
        smoke: bool,
        /// Tell them on the phone plugged into this Mac, over its USB link,
        /// with the debug app built for it (`ios-build.py --device`).
        #[arg(long)]
        device: bool,
        stories: Vec<String>,
    },
    /// The Android app on the pinned emulator: the named stories, or every
    /// one written for Android, one after another.
    Android { stories: Vec<String> },
    /// The Android app's chat benchmarks on the pinned emulator
    /// (docs/PERFORMANCE.md, "The chat benchmarks"): medians of `runs`
    /// runs, written to `out`.
    AndroidBench {
        #[arg(long, default_value_t = 3)]
        runs: usize,
        #[arg(long, default_value = "target/bench/android.json")]
        out: PathBuf,
    },
    /// Every control on the app's live pages audited by a UI test for a
    /// name VoiceOver can read and at least 44 pt to hit.
    Accessibility,
    /// The Mac app's chat benchmarks (docs/PERFORMANCE.md, "The chat
    /// benchmarks"): the bench bundle, run once per run against a served
    /// host holding the benchmark chats; medians of `runs` runs, written to
    /// target/bench/mac.json.
    BenchMac {
        #[arg(long, default_value_t = 3)]
        runs: usize,
        /// Only what a key costs in the composer.
        #[arg(long)]
        typing: bool,
    },
    /// The iPhone app's chat benchmarks on the leased golden simulator,
    /// written to target/bench/phone.json.
    BenchPhone {
        #[arg(long, default_value_t = 3)]
        runs: usize,
    },
    /// What the desktop app costs: starting, memory, idling, long chats, a
    /// large file and a large review; medians of `runs` runs, written to
    /// target/bench/desk.json.
    BenchDesk {
        /// `desk-unseen`, built as it ships.
        app: PathBuf,
        /// Another app, run in turn with it: given the name of a case, it
        /// does the same and says what it took in the same lines.
        #[arg(long)]
        beside: Option<PathBuf>,
        #[arg(long, default_value_t = 3)]
        runs: usize,
        /// Only the case of this name; may be said again.
        #[arg(long = "case")]
        cases: Vec<String>,
        /// Measure nothing, and leave the host up for an app started by hand.
        #[arg(long)]
        hold: bool,
    },
    /// The optimised app measured on the enrolled Mac's simulator against
    /// the served performance network; budgets and drift per
    /// docs/PERFORMANCE.md.
    Perf {
        /// Say which machine this is and whether its baseline exists.
        #[arg(long)]
        describe: bool,
        #[arg(long, value_enum, value_name = "GROUP")]
        only: Vec<perf::Group>,
        /// Record this run's medians as the machine's baseline, after every
        /// budget passes; needs a whole run.
        #[arg(long)]
        baseline: bool,
        /// Draw every surface flat for the whole run: a diagnostic, never a
        /// baseline, that says how much of a number is the glass.
        #[arg(long)]
        flat: bool,
        /// Record the first sample of one group under Instruments (xctrace)
        /// into PATH, a .trace bundle, and export its tables beside it as
        /// XML. On a phone the recording attaches to the app, or for a
        /// launch records the whole phone. On the simulator it is of the
        /// whole Mac, with the app's pid printed to filter by: xctrace hangs
        /// attaching to a simulator process through the simulator device,
        /// and on the host it refuses the pid, but a host recording of every
        /// process carries the app with its symbols and thread names.
        #[arg(long, value_name = "PATH")]
        trace: Option<PathBuf>,
        /// The Instruments template the trace is made with, as
        /// `xcrun xctrace list templates` names it.
        #[arg(
            long,
            value_name = "NAME",
            default_value = "Time Profiler",
            requires = "trace"
        )]
        template: String,
        /// The group whose first sample the trace records.
        #[arg(
            long,
            value_enum,
            value_name = "GROUP",
            default_value = "streaming",
            requires = "trace"
        )]
        during: perf::Group,
        /// Measure on the phone plugged into this Mac over USB rather than
        /// the simulator.
        #[arg(long)]
        device: bool,
    },
}

/// `testnet journey …` with its own arguments.
pub fn main(arguments: Vec<String>) -> ExitCode {
    let journey = match Journey::try_parse_from(
        std::iter::once("testnet journey".to_owned()).chain(arguments),
    ) {
        Ok(journey) => journey,
        Err(error) => error.exit(),
    };
    match journey.suite {
        Suite::Terminal { story, shard } if story == "all" => {
            terminal_stories::run_all(shard.as_deref())
        }
        Suite::Terminal { story, .. } => terminal_stories::run(&story),
        Suite::Phone {
            native,
            smoke,
            device,
            stories,
        } => phone_stories::run(native, smoke, device, stories),
        Suite::Android { stories } => android::run(stories),
        Suite::AndroidBench { runs, out } => android_bench::run(runs, out),
        Suite::Accessibility => accessibility::run(),
        Suite::BenchMac { runs, typing } => apple_bench::mac::run(runs, typing),
        Suite::BenchDesk {
            app,
            beside,
            runs,
            cases,
            hold,
        } => desk_bench::run(desk_bench::Asked {
            app,
            beside,
            runs,
            cases,
            hold,
        }),
        Suite::BenchPhone { runs } => apple_bench::phone::run(runs),
        Suite::Perf {
            describe,
            only,
            baseline,
            flat,
            trace,
            template,
            during,
            device,
        } => perf::run(perf::Asked {
            describe,
            only,
            baseline,
            flat,
            trace: trace.map(|path| perf::Trace {
                path,
                template,
                during,
            }),
            device,
        }),
    }
}

/// The checkout the journeys, their goldens and the built binaries live in.
pub(crate) fn root() -> PathBuf {
    source_tree::crate_dir!()
        .join("../..")
        .canonicalize()
        .expect("the checkout")
}

/// One story the manifest declares.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Story {
    pub id: String,
    #[serde(default)]
    pub clients: Vec<String>,
    #[serde(default)]
    pub topology: Option<String>,
    /// The topology the phone runs the story against, where it differs.
    #[serde(default)]
    pub phone_topology: Option<String>,
    /// Every host a new installation, which the terminal client walks
    /// through setting up; otherwise each was set up long ago and the
    /// client opens on home.
    #[serde(default)]
    pub first_run: bool,
    /// When present, bulk journey runs skip this story unless
    /// `AMUX_RUN_QUARANTINED=1` is set; naming the story explicitly still
    /// runs it (`scripts/quarantine.py`).
    #[serde(default)]
    pub quarantine: Option<Value>,
}

/// Whether bulk journey runs should include quarantined stories.
pub(crate) fn run_quarantined() -> bool {
    std::env::var("AMUX_RUN_QUARANTINED").ok().as_deref() == Some("1")
}

#[derive(Deserialize)]
struct Manifest {
    journeys: Vec<Story>,
}

pub(crate) fn manifest() -> Result<Vec<Story>, String> {
    let path = root().join("journeys/manifest.json");
    let text =
        std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    serde_json::from_str::<Manifest>(&text)
        .map(|manifest| manifest.journeys)
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// The story `name` declared for `client`.
pub(crate) fn story(name: &str, client: &str) -> Result<Story, String> {
    let matching: Vec<Story> = manifest()?
        .into_iter()
        .filter(|story| story.id == name)
        .collect();
    match matching.as_slice() {
        [story] if story.clients.iter().any(|c| c == client) => Ok(story.clone()),
        _ => Err(format!("no {client} journey named {name:?}")),
    }
}

/// One control request to the net's door; the reply's value.
pub(crate) fn door(
    address: SocketAddr,
    request: &Control,
    timeout: Duration,
) -> Result<Value, String> {
    let request = serde_json::to_value(request).map_err(|error| error.to_string())?;
    crate::ctl::door::call(address, &request, timeout)
}

/// What a story found, one line per claim it proved.
pub(crate) type Proved = Result<Vec<String>, String>;

/// Prompts in a host's chat whose text is exactly `text`.
pub(crate) fn prompts<'a>(chat: &'a Value, text: &str) -> Vec<&'a Value> {
    items(chat)
        .iter()
        .filter(|item| item["text"] == text)
        .collect()
}

/// A chat's items.
pub(crate) fn items(chat: &Value) -> &[Value] {
    chat["items"].as_array().map_or(&[], Vec::as_slice)
}

/// Whether any of a chat's items holds `text`.
pub(crate) fn holds(chat: &Value, text: &str) -> bool {
    items(chat).iter().any(|item| {
        item["text"]
            .as_str()
            .is_some_and(|said| said.contains(text))
    })
}

pub(crate) fn phase(chat: &Value) -> &str {
    chat["phase"].as_str().unwrap_or_default()
}

/// The prompt the person sent is in the host's chat exactly once.
pub(crate) fn reflected_once(chat: &Value, text: &str) -> Result<(), String> {
    match prompts(chat, text).len() {
        1 => Ok(()),
        found => Err(format!(
            "{} is in the host's chat {found} times",
            quoted(text)
        )),
    }
}

/// The host never received `text`.
pub(crate) fn never_sent(chat: &Value, text: &str) -> Result<(), String> {
    if prompts(chat, text).is_empty() {
        Ok(())
    } else {
        Err(format!("the host received {}", quoted(text)))
    }
}

/// A deliberately wrong expectation must fail the same check.
pub(crate) fn negative_control(wrong: Result<(), String>) -> Result<String, String> {
    match wrong {
        Err(error) => Ok(format!("a wrong expectation fails: {error}")),
        Ok(()) => Err("the check accepted a wrong outcome".to_owned()),
    }
}

/// `text` in single quotes, as the claims name what was typed.
pub(crate) fn quoted(text: &str) -> String {
    format!("'{text}'")
}

/// Waits on an observation, every `every`, for up to `timeout`: the first
/// value `ready` accepts, or the last one with the reason.
pub(crate) fn poll<T>(
    timeout: Duration,
    every: Duration,
    mut observe: impl FnMut() -> Result<T, String>,
    mut ready: impl FnMut(&T) -> bool,
) -> Result<T, (Option<T>, String)> {
    let deadline = std::time::Instant::now() + timeout;
    let mut last = None;
    loop {
        match observe() {
            Ok(value) if ready(&value) => return Ok(value),
            Ok(value) => last = Some(value),
            Err(error) if std::time::Instant::now() >= deadline => return Err((last, error)),
            Err(_) => {}
        }
        if std::time::Instant::now() >= deadline {
            return Err((last, "timed out".to_owned()));
        }
        std::thread::sleep(every);
    }
}

/// What a run keeps beside its result: every act and what the hosts said.
#[derive(Default)]
pub(crate) struct Record {
    pub actions: Vec<String>,
    pub observations: BTreeMap<String, Value>,
}

impl Record {
    pub(crate) fn write(&self, output: &Path, result: &str) {
        let _ = std::fs::write(output.join("actions.txt"), self.actions.join("\n") + "\n");
        let observations = serde_json::to_string_pretty(&self.observations).unwrap_or_default();
        let _ = std::fs::write(output.join("observations.json"), observations + "\n");
        let _ = std::fs::write(output.join("result.txt"), result);
    }
}

/// A golden check: `actual` against the reviewed file at `path`, or the
/// file rewritten when `UPDATE_JOURNEY_GOLDENS=1` (refused in CI).
pub(crate) fn compare_golden(path: &Path, actual: &str) -> Result<(), String> {
    let update = std::env::var("UPDATE_JOURNEY_GOLDENS").is_ok_and(|value| value == "1");
    if update {
        if std::env::var_os("CI").is_some() {
            return Err("UPDATE_JOURNEY_GOLDENS is refused in CI".to_owned());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        return std::fs::write(path, actual).map_err(|error| error.to_string());
    }
    let approved = std::fs::read_to_string(path).map_err(|_| {
        format!(
            "missing journey golden {}; review with UPDATE_JOURNEY_GOLDENS=1",
            path.display()
        )
    })?;
    if approved == actual {
        return Ok(());
    }
    Err(format!(
        "journey golden differs: {}\n{}",
        path.display(),
        line_diff(&approved, actual)
    ))
}

/// A unified diff of the approved text against the actual one: `-` for a
/// line only the approved has, `+` for one only the actual has, three lines
/// of context around each change and an `@@ -line,count +line,count @@`
/// header per hunk, so a line that moved reads as one move rather than as
/// every line after it differing.
pub(crate) fn line_diff(approved: &str, actual: &str) -> String {
    const CONTEXT: usize = 3;
    let (old, new): (Vec<&str>, Vec<&str>) = (approved.lines().collect(), actual.lines().collect());
    // The longest common subsequence, from the end: `common[i][j]` is its
    // length for `old[i..]` against `new[j..]`.
    let mut common = vec![vec![0usize; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            common[i][j] = if old[i] == new[j] {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    // Every line in order, kept (' '), removed ('-') or added ('+'), with
    // where it is in the approved and in the actual text.
    let mut lines: Vec<(char, usize, usize)> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && old[i] == new[j] {
            lines.push((' ', i, j));
            (i, j) = (i + 1, j + 1);
        } else if i < old.len() && (j == new.len() || common[i + 1][j] >= common[i][j + 1]) {
            lines.push(('-', i, j));
            i += 1;
        } else {
            lines.push(('+', i, j));
            j += 1;
        }
    }
    let changed: Vec<usize> = (0..lines.len()).filter(|&at| lines[at].0 != ' ').collect();
    let mut out = Vec::new();
    let mut next = 0;
    while next < changed.len() {
        let first = changed[next].saturating_sub(CONTEXT);
        let mut last = changed[next];
        while next + 1 < changed.len() && changed[next + 1] <= last + 2 * CONTEXT + 1 {
            next += 1;
            last = changed[next];
        }
        next += 1;
        let hunk = &lines[first..=(last + CONTEXT).min(lines.len() - 1)];
        let olds = hunk.iter().filter(|line| line.0 != '+').count();
        let news = hunk.iter().filter(|line| line.0 != '-').count();
        out.push(format!(
            "@@ -{},{olds} +{},{news} @@",
            hunk[0].1 + 1,
            hunk[0].2 + 1
        ));
        for &(kind, i, j) in hunk {
            out.push(match kind {
                '-' => format!("-{}", old[i]),
                '+' => format!("+{}", new[j]),
                _ => format!(" {}", old[i]),
            });
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::line_diff;

    #[test]
    fn a_diff_shows_a_changed_line_in_its_context() {
        let approved = "a\nb\nc\nd\ne\nf\ng\nh\n";
        let actual = "a\nb\nc\nd\nE\nf\ng\nh\n";
        assert_eq!(
            line_diff(approved, actual),
            "@@ -2,7 +2,7 @@\n b\n c\n d\n-e\n+E\n f\n g\n h"
        );
    }

    #[test]
    fn a_removed_line_is_one_removal_and_the_rest_lines_up() {
        let approved = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
        let actual = "1\n2\n3\n4\n5\n6\n7\n9\n";
        assert_eq!(
            line_diff(approved, actual),
            "@@ -5,5 +5,4 @@\n 5\n 6\n 7\n-8\n 9"
        );
        assert_eq!(line_diff(approved, approved), "");
    }
}
