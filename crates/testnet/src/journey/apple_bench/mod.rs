//! The chat benchmarks of the Apple clients: how opening, switching,
//! streaming into, paging back through and opening a folded part of a chat
//! feel on the Mac (`bench-mac`) and on the iPhone app in the simulator
//! (`bench-phone`), measured through what a person sees rather than through
//! the code that draws it, so a run before a change and a run after it
//! compare without the harness changing.
//!
//! Both play the same chats (`fixture`) into one served host: a short chat,
//! a long one and one still streaming. The host is built once per
//! invocation: each turn sent as a person would, steered, stopped or failed
//! where the fixture says. Then each run measures in a fresh client: the Mac
//! test bundle in a process of its own, the phone app installed fresh and
//! paired again. Every number is taken inside the client; the driver keeps
//! them, takes each metric's median over the runs and its spread, and writes
//! `target/bench/<client>.json` with a table on standard output.
//! docs/PERFORMANCE.md, "The chat benchmarks", says what each case is.

mod fixture;
pub(crate) mod mac;
pub(crate) mod phone;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use net_harness::door::Control;
use net_harness::{AgentDecl, HostDecl, Topology};
use provider_fakes::script::{Outcome, Script, Step, Tool, ToolClass};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use self::fixture::{ChatFixture, Dealer, FixtureStep, TurnEnd};
use super::{door, root};

/// The served host every client pairs with or attaches to.
pub(crate) const HOST: &str = "desk";
pub(crate) const LONG: &str = "long";
pub(crate) const SHORT: &str = "short";
pub(crate) const STREAM: &str = "stream";
/// Where the benchmarks write, under the checkout.
const OUTPUT: &str = "target/bench";

/// One number a run measured.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Sample {
    pub case: String,
    pub variant: String,
    pub metric: String,
    pub unit: String,
    pub value: f64,
}

/// The chats, read from a folder another generator wrote or dealt here,
/// and written beside the report either way, so a reader can see what was
/// measured.
pub(crate) struct Fixtures {
    pub short: ChatFixture,
    pub long: ChatFixture,
    pub stream: ChatFixture,
}

impl Fixtures {
    pub(crate) fn load(from: Option<&Path>, out: &Path) -> Result<Fixtures, String> {
        let read = |name: &str| -> Result<Option<ChatFixture>, String> {
            let Some(dir) = from else { return Ok(None) };
            let path = dir.join(format!("{name}.json"));
            let text = std::fs::read_to_string(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            serde_json::from_str(&text)
                .map(Some)
                .map_err(|error| format!("{}: {error}", path.display()))
        };
        let fixtures = Fixtures {
            short: read("short")?.unwrap_or_else(fixture::short),
            long: read("long")?.unwrap_or_else(fixture::long),
            stream: read("stream")?.unwrap_or_else(fixture::stream),
        };
        std::fs::create_dir_all(out).map_err(|error| error.to_string())?;
        for chat in [&fixtures.short, &fixtures.long, &fixtures.stream] {
            let path = out.join(format!("{}.json", chat.name));
            let text = serde_json::to_string(chat).map_err(|error| error.to_string())?;
            std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
        }
        Ok(fixtures)
    }
}

/// How one turn is sent: its prompt (the first goes with the agent's
/// creation), and what the driver does while it runs.
#[derive(Clone, Debug)]
struct Planned {
    prompt: String,
    /// Steer with this text once the turn reaches the mark.
    steer: Option<String>,
    /// Interrupt once the turn reaches the mark.
    stop: bool,
}

/// An agent's chat as the driver builds it.
#[derive(Clone, Debug)]
pub(crate) struct Plan {
    agent: String,
    turns: Vec<Planned>,
    /// The live turn's prompt, sent after the history, which leaves the
    /// turn waiting for its first stretch's cue.
    live: Option<String>,
}

/// The gate a run opens to start its stretch of streaming, counted from 1.
pub(crate) fn stream_gate(run: usize) -> String {
    format!("stream-{run}")
}

/// The mark the live turn touches once a run's stretch has all arrived.
pub(crate) fn stream_done(marks: &Path, run: usize) -> PathBuf {
    marks.join(format!("stream-{run}-done"))
}

/// The mark file a turn's script touches once it reaches the point the
/// driver acts at.
fn mark(marks: &Path, agent: &str, turn: usize, what: &str) -> PathBuf {
    marks.join(format!("{agent}-{turn}-{what}"))
}

/// The fixture as fake headless Claude plays it, and the plan the driver
/// sends it by. A failed turn leaves no turn end in the script: the
/// provider ends it itself, and what follows is the next turn's.
fn compile(chat: &ChatFixture, agent: &str, marks: &Path, runs: usize) -> (Script, Plan) {
    let mut steps = Vec::new();
    let mut planned = Vec::new();
    for (at, turn) in chat.turns.iter().enumerate() {
        let number = at + 1;
        let mut steer = None;
        played(&turn.steps, agent, number, marks, &mut steps, &mut steer);
        let stop = turn.end == TurnEnd::Stopped;
        // Said just before the turn's last step, so the driver knows the
        // turn it sent is the one playing: an agent at rest straight after
        // a prompt is sent may not have started it yet.
        steps.push(touch(&mark(marks, agent, number, "end")));
        match &turn.end {
            TurnEnd::Done => {
                steps.push(Step::Text {
                    chunks: vec![turn.answer.clone().unwrap_or_default()],
                });
                steps.push(Step::TurnEnd);
            }
            TurnEnd::Failed { reason } => steps.push(Step::AuthFailed {
                message: reason.clone(),
            }),
            // The interrupt skips the rest of the turn to its end, as
            // Claude drops what it had not done.
            TurnEnd::Stopped => {
                steps.push(touch(&mark(marks, agent, number, "stop")));
                steps.push(Step::WaitFor {
                    path: format!("never-{agent}-{number}").into(),
                });
                steps.push(Step::TurnEnd);
            }
        }
        planned.push(Planned {
            prompt: turn.prompt.clone(),
            steer,
            stop,
        });
    }
    let mut chunk_ms = 0;
    let live = chat.live.as_ref().map(|live| {
        let number = chat.turns.len() + 1;
        let mut ignored = None;
        played(&live.steps, agent, number, marks, &mut steps, &mut ignored);
        steps.push(touch(&mark(marks, agent, number, "live")));
        let mut dealer = Dealer::new(chat.seed ^ 0x51);
        let pause = 1_000 / live.stream.rate.max(1);
        // The answer's pieces arrive this far apart, as a model writes.
        chunk_ms = 20;
        for run in 1..=runs {
            steps.push(Step::WaitFor {
                path: stream_gate(run).into(),
            });
            for second in 0..live.stream.seconds {
                let arrivals = fixture::stream_second(&live.stream, run, second, &mut dealer);
                steps.extend(
                    arrivals
                        .burst
                        .into_iter()
                        .filter_map(|step| step_of(step, None)),
                );
                for step in arrivals.paced {
                    match step {
                        FixtureStep::Message { text } => {
                            let words: Vec<&str> = text.split_inclusive(' ').collect();
                            let chunks = words
                                .chunks(words.len().div_ceil(5).max(1))
                                .map(|piece| piece.concat())
                                .collect();
                            steps.push(Step::Text { chunks });
                        }
                        other => steps.extend(step_of(other, None)),
                    }
                    steps.push(Step::Pause { ms: pause });
                }
            }
            steps.push(touch(&stream_done(marks, run)));
        }
        steps.push(Step::Text {
            chunks: vec!["The stream is done.".to_owned()],
        });
        steps.push(Step::TurnEnd);
        live.prompt.clone()
    });
    let script = Script {
        steps,
        chunk_ms,
        ..Script::default()
    };
    (
        script,
        Plan {
            agent: agent.to_owned(),
            turns: planned,
            live,
        },
    )
}

/// A turn's steps as the provider plays them. The call a steer follows
/// waits on the steer's gate, after a mark that says the turn has reached
/// it.
fn played(
    given: &[FixtureStep],
    agent: &str,
    number: usize,
    marks: &Path,
    steps: &mut Vec<Step>,
    steer: &mut Option<String>,
) {
    for (at, step) in given.iter().enumerate() {
        let steered = match given.get(at + 1) {
            Some(FixtureStep::Steer { text }) => Some(text.clone()),
            _ => None,
        };
        if let Some(text) = steered {
            *steer = Some(text);
            steps.push(touch(&mark(marks, agent, number, "steer")));
            steps.extend(step_of(
                step.clone(),
                Some(format!("steer-{agent}-{number}").into()),
            ));
        } else {
            steps.extend(step_of(step.clone(), None));
        }
    }
}

fn touch(path: &Path) -> Step {
    Step::Spawn {
        command: format!("touch '{}'", path.display()),
    }
}

fn step_of(step: FixtureStep, wait_for: Option<PathBuf>) -> Option<Step> {
    match step {
        FixtureStep::Thinking { text } => Some(Step::Thinking { text }),
        FixtureStep::Message { text } => Some(Step::Text { chunks: vec![text] }),
        FixtureStep::Call {
            tool,
            input,
            output,
            error,
        } => {
            let class = match tool.as_str() {
                "Bash" | "Edit" | "Write" => ToolClass::Consequential,
                _ => ToolClass::Exploration,
            };
            Some(Step::Tool(Tool {
                name: Some(tool),
                class,
                input: Some(input),
                outcome: Outcome {
                    output,
                    error,
                    pieces: None,
                    ms: None,
                },
                wait_for,
            }))
        }
        FixtureStep::Steer { .. } => None,
    }
}

/// The served host: the three chats on one machine with a LAN listener, so
/// a phone can pair with it. Each script is a file beside the topology.
pub(crate) fn write_topology(
    fixtures: &Fixtures,
    work: &Path,
    runs: usize,
) -> Result<(PathBuf, Vec<Plan>), String> {
    let marks = work.join("marks");
    let _ = std::fs::remove_dir_all(&marks);
    std::fs::create_dir_all(&marks).map_err(|error| error.to_string())?;
    let mut topology = Topology::new().host_decl(HostDecl {
        name: HOST.to_owned(),
        lan: true,
        ..HostDecl::default()
    });
    let mut plans = Vec::new();
    for (agent, chat) in [
        (LONG, &fixtures.long),
        (SHORT, &fixtures.short),
        (STREAM, &fixtures.stream),
    ] {
        let (script, plan) = compile(chat, agent, &marks, runs);
        let file = format!("{agent}.script.json");
        std::fs::write(
            work.join(&file),
            serde_json::to_string(&script).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        let mut decl = AgentDecl::new(agent, HOST).prompt(&plan.turns[0].prompt);
        decl.script_file = Some(file.into());
        topology = topology.agent(decl);
        plans.push(plan);
    }
    let path = work.join("topology.json");
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&topology).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    Ok((path, plans))
}

/// Plays every chat's turns into the served host, the three agents at once,
/// each turn sent once the last is at rest, as a person sends them.
pub(crate) fn build_chats(
    control: std::net::SocketAddr,
    plans: &[Plan],
    marks: &Path,
) -> Result<(), String> {
    let began = Instant::now();
    let built: Vec<Result<(), String>> = std::thread::scope(|scope| {
        let building: Vec<_> = plans
            .iter()
            .map(|plan| scope.spawn(move || build_chat(control, plan, marks)))
            .collect();
        building
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or(Err("a chat's builder panicked".to_owned()))
            })
            .collect()
    });
    for result in built {
        result?;
    }
    println!(
        "bench: the chats were built in {:.0} s",
        began.elapsed().as_secs_f64()
    );
    Ok(())
}

fn build_chat(control: std::net::SocketAddr, plan: &Plan, marks: &Path) -> Result<(), String> {
    let call =
        |request: &Control, seconds: u64| door(control, request, Duration::from_secs(seconds));
    let agent = &plan.agent;
    for (at, turn) in plan.turns.iter().enumerate() {
        let number = at + 1;
        // The first prompt went with the agent's creation.
        let input = if at == 0 {
            None
        } else {
            let sent = call(
                &Control::Send {
                    agent: agent.clone(),
                    text: turn.prompt.clone(),
                },
                120,
            )?;
            sent["input_id"].as_str().map(str::to_owned)
        };
        if let Some(text) = &turn.steer {
            await_mark(&mark(marks, agent, number, "steer"))?;
            call(
                &Control::Steer {
                    agent: agent.clone(),
                    text: text.clone(),
                },
                120,
            )?;
            call(
                &Control::OpenGate {
                    name: format!("steer-{agent}-{number}"),
                },
                60,
            )?;
        }
        if turn.stop {
            await_mark(&mark(marks, agent, number, "stop"))?;
            call(
                &Control::Interrupt {
                    agent: agent.clone(),
                },
                120,
            )?;
        }
        await_mark(&mark(marks, agent, number, "end"))
            .map_err(|error| format!("{agent} turn {number}: {error}"))?;
        call(
            &Control::Settle {
                agent: agent.clone(),
                input,
                timeout_ms: Some(600_000),
            },
            660,
        )
        .map_err(|error| format!("{agent} turn {number}: {error}"))?;
    }
    if let Some(prompt) = &plan.live {
        call(
            &Control::Send {
                agent: agent.clone(),
                text: prompt.clone(),
            },
            120,
        )?;
        await_mark(&mark(marks, agent, plan.turns.len() + 1, "live"))?;
    }
    println!("bench: {agent} built, {} turns", plan.turns.len());
    Ok(())
}

pub(crate) fn await_mark(path: &Path) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(600);
    while !path.exists() {
        if Instant::now() > deadline {
            return Err(format!("the script never reached {}", path.display()));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // The touch is detached; the step after it is already being played.
    std::thread::sleep(Duration::from_millis(200));
    Ok(())
}

/// The folders a client's benchmark writes in.
pub(crate) struct Output {
    pub root: PathBuf,
    /// The fixtures, topology, scripts and marks.
    pub work: PathBuf,
    /// Each run's own files.
    pub client: PathBuf,
}

impl Output {
    pub(crate) fn new(client: &str) -> Result<Output, String> {
        let root = root().join(OUTPUT);
        let work = root.join(format!("{client}-work"));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).map_err(|error| error.to_string())?;
        let client = root.join(client);
        let _ = std::fs::remove_dir_all(&client);
        std::fs::create_dir_all(&client).map_err(|error| error.to_string())?;
        Ok(Output { root, work, client })
    }
}

/// Every run's samples gathered by metric, each metric's median over the
/// runs and how far the runs spread, written as `<client>.json` and printed
/// as a table.
pub(crate) fn report(
    client: &str,
    runs: &[Vec<Sample>],
    notes: &[String],
    output: &Output,
) -> Result<(), String> {
    let sha = git(&["rev-parse", "HEAD"]);
    let dirty = !git(&["status", "--porcelain", "--untracked-files=no"]).is_empty();
    let date = jiff::Timestamp::now().to_string();
    let machine = std::process::Command::new("sysctl")
        .args(["-n", "hw.model"])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_default();
    let mut order: Vec<(String, String, String)> = Vec::new();
    let mut gathered: BTreeMap<(String, String, String), (String, Vec<f64>)> = BTreeMap::new();
    for run in runs {
        for sample in &reduced(run) {
            let key = (
                sample.case.clone(),
                sample.variant.clone(),
                sample.metric.clone(),
            );
            if !order.contains(&key) {
                order.push(key.clone());
            }
            gathered
                .entry(key)
                .or_insert_with(|| (sample.unit.clone(), Vec::new()))
                .1
                .push(sample.value);
        }
    }
    let mut results = Vec::new();
    let mut table = vec![
        "| case | variant | metric | median | unit | runs | spread |".to_owned(),
        "| --- | --- | --- | --- | --- | --- | --- |".to_owned(),
    ];
    for key in &order {
        let (unit, values) = &gathered[key];
        let median = median(values);
        let low = values.iter().copied().fold(f64::INFINITY, f64::min);
        let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let spread = if median.abs() > f64::EPSILON {
            (high - low) / median.abs() * 100.0
        } else {
            0.0
        };
        results.push(json!({
            "case": key.0, "variant": key.1, "client": client, "metric": key.2,
            "value": round(median), "unit": unit, "runs": values.iter().map(|v| round(*v)).collect::<Vec<_>>(),
            "min": round(low), "max": round(high), "spread_percent": round(spread),
            "git_sha": sha, "date": date,
        }));
        table.push(format!(
            "| {} | {} | {} | {} | {} | {} | {} |",
            key.0,
            key.1,
            key.2,
            shown(median),
            unit,
            values
                .iter()
                .map(|v| shown(*v))
                .collect::<Vec<_>>()
                .join(", "),
            if values.len() > 1 {
                format!("{}–{} ({spread:.0}%)", shown(low), shown(high))
            } else {
                "one run".to_owned()
            }
        ));
    }
    let document = json!({
        "client": client, "git_sha": sha, "dirty": dirty, "date": date, "machine": machine,
        "runs": runs.len(), "notes": notes, "results": results,
    });
    let path = output.root.join(format!("{client}.json"));
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&document).map_err(|error| error.to_string())? + "\n",
    )
    .map_err(|error| format!("{}: {error}", path.display()))?;
    let text = table.join("\n") + "\n";
    std::fs::write(output.root.join(format!("{client}.md")), &text)
        .map_err(|error| error.to_string())?;
    println!("\n{text}");
    for note in notes {
        println!("note: {note}");
    }
    println!("wrote {}", path.display());
    Ok(())
}

/// A run's samples with each metric taken several times in the run (the
/// warm opens, the switches) reduced to its median, in first-taken order.
fn reduced(run: &[Sample]) -> Vec<Sample> {
    let mut out: Vec<Sample> = Vec::new();
    let mut values: Vec<Vec<f64>> = Vec::new();
    for sample in run {
        match out.iter().position(|kept| {
            kept.case == sample.case
                && kept.variant == sample.variant
                && kept.metric == sample.metric
        }) {
            Some(at) => values[at].push(sample.value),
            None => {
                out.push(sample.clone());
                values.push(vec![sample.value]);
            }
        }
    }
    for (sample, values) in out.iter_mut().zip(values) {
        sample.value = median(&values);
    }
    out
}

fn git(args: &[&str]) -> String {
    std::process::Command::new("git")
        .args(args)
        .current_dir(root())
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_default()
}

pub(crate) fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    match sorted.len() {
        0 => 0.0,
        n if n % 2 == 1 => sorted[n / 2],
        n => (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0,
    }
}

fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn shown(value: f64) -> String {
    if value.abs() >= 100.0 || value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

/// A run's samples as a client wrote them: `[{case, variant, metric, unit,
/// value}]`.
pub(crate) fn samples_of(value: &Value) -> Result<Vec<Sample>, String> {
    serde_json::from_value(value.clone()).map_err(|error| format!("a run's samples: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_failed_turn_leaves_no_turn_end() {
        let marks = Path::new("/tmp/marks");
        let long = fixture::long();
        let (script, plan) = compile(&long, LONG, marks, 1);
        assert_eq!(plan.turns.len(), fixture::LONG_TURNS);
        let ends = script
            .steps
            .iter()
            .filter(|step| matches!(step, Step::TurnEnd))
            .count();
        // Every turn but the failed one ends in the script.
        assert_eq!(ends, fixture::LONG_TURNS - 1);
        assert!(plan.turns[fixture::STOPPED_TURN - 1].stop);
        assert_eq!(
            plan.turns
                .iter()
                .filter(|turn| turn.steer.is_some())
                .count(),
            6
        );
    }

    #[test]
    fn each_run_has_a_stretch_of_its_own() {
        let stream = fixture::stream();
        let (script, plan) = compile(&stream, STREAM, Path::new("/tmp/marks"), 3);
        assert!(plan.live.is_some());
        let gates: Vec<String> = script
            .steps
            .iter()
            .filter_map(|step| match step {
                Step::WaitFor { path } => Some(path.display().to_string()),
                _ => None,
            })
            .collect();
        assert_eq!(gates, ["stream-1", "stream-2", "stream-3"]);
    }

    #[test]
    fn the_median_of_an_even_count_is_between_the_middle_two() {
        assert_eq!(median(&[3.0, 1.0, 2.0, 10.0]), 2.5);
        assert_eq!(median(&[5.0]), 5.0);
    }

    #[test]
    fn a_metric_taken_several_times_in_a_run_counts_once_as_its_median() {
        let sample = |variant: &str, value: f64| Sample {
            case: "open".to_owned(),
            variant: variant.to_owned(),
            metric: "first frame".to_owned(),
            unit: "ms".to_owned(),
            value,
        };
        let run = [
            sample("warm", 9.0),
            sample("cold", 4.0),
            sample("warm", 1.0),
            sample("warm", 2.0),
        ];
        let reduced = reduced(&run);
        let values: Vec<(&str, f64)> = reduced
            .iter()
            .map(|sample| (sample.variant.as_str(), sample.value))
            .collect();
        assert_eq!(values, [("warm", 2.0), ("cold", 4.0)]);
    }
}
