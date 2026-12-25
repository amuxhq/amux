//! What the apps' benchmarks share, and the iPhone app's chat benchmarks in
//! the simulator (`bench-phone`): how opening, switching, streaming into,
//! paging back through and opening a folded part of a chat feel, measured
//! through what a person sees rather than through the code that draws it, so
//! a run before a change and a run after it compare without the harness
//! changing.
//!
//! They play the benchmark chats every client plays (`test-chats`) into one
//! served host, once per invocation: the short chat, the long one, and a
//! second copy of the long one that each run streams a new turn into, so
//! the long chat the opens measure stays the same from run to run. Then
//! each run measures in a fresh client: the phone app installed fresh and
//! paired again. Every number is taken inside the client; the driver records
//! them in the report every client's benchmark writes (`test_chats::bench`),
//! `target/bench/<client>.json` with a table on standard output.
//! docs/PERFORMANCE.md, "The chat benchmarks", says what each case is.

pub(crate) mod phone;

use std::fs::File;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use net_harness::door::{Control, Readiness};
use net_harness::{AgentDecl, Binaries, FakeKind, HostDecl, Topology};
use serde::Deserialize;
use test_chats::Chat;
use test_chats::bench::Recorder;

use super::{door, root};

/// The served host every client pairs with or attaches to.
pub(crate) const HOST: &str = "desk";
pub(crate) const LONG: &str = "long";
pub(crate) const SHORT: &str = "short";
/// The long chat again, which each run streams a turn into.
pub(crate) const STREAM: &str = "stream";
/// Where the benchmarks write, under the checkout.
const OUTPUT: &str = "target/bench";

/// One number a client measured in a run.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Sample {
    pub case: String,
    pub metric: String,
    pub unit: String,
    pub value: f64,
}

/// The served host: the three chats on one machine with a LAN listener, so
/// a phone can pair with it, each agent on the fake Claude with
/// its script in a file beside the topology. The streaming agent's script
/// holds one streaming turn for each of `runs` runs after its history.
pub(crate) fn write_topology(work: &Path, runs: usize) -> Result<PathBuf, String> {
    let mut topology = Topology::new().host_decl(HostDecl {
        name: HOST.to_owned(),
        lan: true,
        // A phone on a cable finds it by no other way.
        bonjour: true,
        ..HostDecl::default()
    });
    let streams = std::iter::repeat_n(streaming(), runs);
    for (agent, parts) in [
        (LONG, vec![test_chats::long()]),
        (SHORT, vec![test_chats::short()]),
        (
            STREAM,
            std::iter::once(test_chats::long()).chain(streams).collect(),
        ),
    ] {
        let file = work.join(format!("{agent}.script.json"));
        let script = test_chats::script(agent, &parts);
        std::fs::write(
            &file,
            serde_json::to_vec(&script).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        let mut decl = AgentDecl::new(agent, HOST).kind(FakeKind::Claude);
        decl.script_file = Some(file);
        topology = topology.agent(decl);
    }
    let path = work.join("topology.json");
    std::fs::write(
        &path,
        serde_json::to_vec_pretty(&topology).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    Ok(path)
}

/// The streaming turn as a chat of its own.
fn streaming() -> Chat {
    Chat {
        name: "stream".to_owned(),
        seed: test_chats::SEED,
        turns: vec![test_chats::stream()],
    }
}

/// Plays every chat's history into the served host through the door's
/// `PlayChat`, one after another: the door holds the net for each.
pub(crate) fn play_chats(control: SocketAddr, work: &Path) -> Result<(), String> {
    let began = Instant::now();
    for (agent, chat) in [
        (SHORT, test_chats::short()),
        (LONG, test_chats::long()),
        (STREAM, test_chats::long()),
    ] {
        let file = work.join(format!("{agent}.chat.json"));
        std::fs::write(
            &file,
            serde_json::to_vec(&chat).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        door(
            control,
            &Control::PlayChat {
                agent: agent.to_owned(),
                chat: file,
                first: 0,
            },
            Duration::from_secs(1800),
        )
        .map_err(|error| format!("playing {agent}: {error}"))?;
    }
    println!(
        "bench: the chats were played in {:.0} s",
        began.elapsed().as_secs_f64()
    );
    Ok(())
}

/// Starts a run's streaming turn; answers the input to settle on.
pub(crate) fn start_stream(control: SocketAddr) -> Result<Option<String>, String> {
    let sent = door(
        control,
        &Control::Send {
            agent: STREAM.to_owned(),
            text: test_chats::stream().prompt,
        },
        Duration::from_secs(60),
    )?;
    Ok(sent["input_id"].as_str().map(str::to_owned))
}

/// Waits for a run's streaming turn to end, so the next run starts from an
/// agent at rest.
pub(crate) fn settle_stream(control: SocketAddr, input: Option<String>) -> Result<(), String> {
    let patience = test_chats::STREAM_SECONDS as u64 * 4;
    door(
        control,
        &Control::Settle {
            agent: STREAM.to_owned(),
            input,
            timeout_ms: Some(patience * 1_000),
        },
        Duration::from_secs(patience + 30),
    )
    .map(|_| ())
}

/// The folders a client's benchmark writes in.
pub(crate) struct Output {
    /// The report's file.
    pub report: PathBuf,
    /// The chats, topology and scripts.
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
        let dir = root.join(client);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        Ok(Output {
            report: root.join(format!("{client}.json")),
            work,
            client: dir,
        })
    }
}

/// Adds one run's samples, a metric taken several times in the run (the
/// warm opens, the switches) counted once as its median.
pub(crate) fn record(recorder: &mut Recorder, run: &[Sample]) {
    let mut kept: Vec<(&Sample, Vec<f64>)> = Vec::new();
    for sample in run {
        match kept
            .iter_mut()
            .find(|(first, _)| first.case == sample.case && first.metric == sample.metric)
        {
            Some((_, values)) => values.push(sample.value),
            None => kept.push((sample, vec![sample.value])),
        }
    }
    for (sample, values) in kept {
        recorder.add(
            &sample.case,
            &sample.metric,
            test_chats::bench::median(&values),
            &sample.unit,
        );
    }
}

/// The note a chat report carries: which chats the host held.
pub(crate) fn chats_note(recorder: &mut Recorder) {
    let (short, long) = (test_chats::short(), test_chats::long());
    recorder.note(format!(
        "chats: short {} turns, {} items; long {} turns, {} items; the stream plays into a second \
         copy of the long chat, one streaming turn more each run",
        short.turns.len(),
        short.items(),
        long.turns.len(),
        long.items()
    ));
}

/// Writes the report of `runs` runs and prints its table.
pub(crate) fn report(
    recorder: &Recorder,
    runs: usize,
    machine: &str,
    output: &Output,
) -> Result<(), String> {
    let report = recorder.report(runs, machine);
    report
        .write(&output.report)
        .map_err(|error| format!("{}: {error}", output.report.display()))?;
    println!("{}", report.table());
    println!("wrote {}", output.report.display());
    Ok(())
}

/// Where the served net lives: short, so its sockets' paths fit.
fn scratch() -> PathBuf {
    let within = if cfg!(unix) {
        PathBuf::from("/tmp")
    } else {
        std::env::temp_dir()
    };
    within.join("amux-bench")
}

/// `testnet serve` on the bench's topology, in a process of its own.
pub(crate) struct Served {
    process: net_harness::served::ServedProcess,
    pub(crate) ready: Readiness,
}

impl Served {
    pub(crate) fn start(topology: &Path, output: &Path) -> Result<Served, String> {
        let scratch = scratch();
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).map_err(|error| error.to_string())?;
        let binaries = Binaries::for_driver()?;
        let testnet = std::env::current_exe().map_err(|error| error.to_string())?;
        let mut options = net_harness::served::ServeOptions::new(
            testnet,
            topology.to_path_buf(),
            binaries.dir().to_path_buf(),
        );
        options.root_in = Some(scratch.clone());
        options.current_dir = Some(root().to_path_buf());
        options.stderr = Stdio::from(
            File::create(output.join("testnet.log")).map_err(|error| error.to_string())?,
        );
        options.env_remove = vec!["AMUX_LOG".to_owned(), "AMUX_CONFIG".to_owned()];
        options.env = vec![
            ("TMPDIR".to_owned(), scratch.to_string_lossy().into_owned()),
            ("AMUX_TEST_DISCOVERY_MODE".to_owned(), "disabled".to_owned()),
        ];
        let process = net_harness::served::ServedProcess::spawn(options)?;
        let ready = process.ready.clone();
        Ok(Served { process, ready })
    }

    pub(crate) fn shutdown(&mut self) {
        self.process.shutdown();
        let _ = std::fs::remove_dir_all(scratch());
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use provider_fakes::script::{Script, Step};

    use super::*;

    #[test]
    fn the_streaming_agent_holds_the_long_chat_then_a_streaming_turn_a_run() {
        let work = tempfile::tempdir().unwrap();
        write_topology(work.path(), 3).unwrap();
        let ends = |agent: &str| {
            let file = work.path().join(format!("{agent}.script.json"));
            let script: Script = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
            script
                .steps
                .iter()
                .filter(|step| matches!(step, Step::TurnEnd | Step::AuthFailed { .. }))
                .count()
        };
        assert_eq!(ends(SHORT), test_chats::SHORT_TURNS);
        assert_eq!(ends(LONG), test_chats::LONG_TURNS);
        assert_eq!(ends(STREAM), test_chats::LONG_TURNS + 3);
    }

    #[test]
    fn a_metric_taken_several_times_in_a_run_counts_once_as_its_median() {
        let sample = |case: &str, value: f64| Sample {
            case: case.to_owned(),
            metric: "time to drawn frame".to_owned(),
            unit: "ms".to_owned(),
            value,
        };
        let mut recorder = Recorder::new("phone");
        record(
            &mut recorder,
            &[
                sample("open warm long", 9.0),
                sample("open cold long", 4.0),
                sample("open warm long", 1.0),
                sample("open warm long", 2.0),
            ],
        );
        let report = recorder.report(1, "here");
        let rows: Vec<(&str, f64)> = report
            .results
            .iter()
            .map(|row| (row.case.as_str(), row.value))
            .collect();
        assert_eq!(rows, [("open warm long", 2.0), ("open cold long", 4.0)]);
    }
}
