//! `testnet journey bench-mac`: the Mac's chat benchmarks. The served host is
//! built once; each run is the bench bundle's `ChatBench`, then its
//! `TypingBench`, each in a test runner of its own, with the app attached to the host as the Mac app
//! attaches to its daemon (`AMUX_CONFIG`), and its window drawn past the edge
//! of every display. Nothing reaches the desktop.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use net_harness::Binaries;
use net_harness::door::{Control, Readiness};
use test_chats::bench::Recorder;

use super::{
    HOST, Output, Sample, chats_note, play_chats, record, report, settle_stream, start_stream,
    write_topology,
};
use crate::journey::android_bench::host_model;
use crate::journey::{door, root};

/// The bench bundle `just bench-mac` builds: the app's sources and the
/// benchmark, optimised as the app ships.
const BUNDLE: &str = "target/mac/AmuxMacBench.xctest";
/// Where the served net lives: short, so its sockets' paths fit.
fn scratch() -> PathBuf {
    let within = if cfg!(unix) {
        PathBuf::from("/tmp")
    } else {
        std::env::temp_dir()
    };
    within.join("amux-bench")
}
/// The longest one run may take.
const RUN_LIMIT: Duration = Duration::from_secs(20 * 60);

pub(crate) fn run(runs: usize, typing: bool) -> ExitCode {
    let benches: &[&str] = match typing {
        true => &["TypingBench"],
        false => &["ChatBench", "TypingBench"],
    };
    match measure(runs, benches) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("bench-mac: {error}");
            ExitCode::FAILURE
        }
    }
}

fn measure(runs: usize, benches: &[&str]) -> Result<(), String> {
    let root = root();
    let bundle = root.join(BUNDLE);
    if !bundle.is_dir() {
        return Err(format!(
            "{} is not built; `just bench-mac` builds it",
            bundle.display()
        ));
    }
    let output = Output::new("mac")?;
    let topology = write_topology(&output.work, runs * benches.len())?;
    let mut served = Served::start(&topology, &output.client)?;
    let mut recorder = Recorder::new("mac");
    let measured = (|| {
        play_chats(served.ready.control, &output.work)?;
        door(
            served.ready.control,
            &Control::SetUp {
                host: HOST.to_owned(),
                profile: None,
            },
            Duration::from_secs(60),
        )?;
        let config = served
            .ready
            .hosts
            .iter()
            .find(|host| host.name == HOST)
            .map(|host| host.config.clone())
            .ok_or("the served net has no host")?;
        for run in 1..=runs {
            for bench in benches {
                let samples = one_run(run, bench, &bundle, &config, &served.ready, &output.client)?;
                record(&mut recorder, &samples);
            }
        }
        Ok::<_, String>(())
    })();
    served.shutdown();
    measured?;
    chats_note(&mut recorder);
    recorder.note(
        "the Mac app's sources and the benchmark built optimised (the bench bundle), attached to \
         a served host whose daemon is built in release; each run is a fresh test \
         process, so its first opens are cold",
    );
    recorder.note(
        "warm opens are from a third chat (the stream's), switches by the sidebar; scroll back \
         is up to 20 pages",
    );
    report(&recorder, runs, &host_model(), &output)
}

/// One run of the bench in a test runner of its own: the run's streaming
/// turn is sent when the run says it is watching, and has ended before the
/// next run starts.
fn one_run(
    run: usize,
    bench: &str,
    bundle: &Path,
    config: &Path,
    ready: &Readiness,
    output: &Path,
) -> Result<Vec<Sample>, String> {
    let dir = output.join(format!("{bench}-{run}"));
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let log = File::create(dir.join("xctest.log")).map_err(|error| error.to_string())?;
    let mut child = Command::new("xcrun")
        .args(["xctest", "-XCTest"])
        .arg(format!("AmuxMacBench.{bench}"))
        .arg(bundle)
        .env("AMUX_CONFIG", config)
        .env("AMUX_BENCH_MAC", &dir)
        .env_remove("AMUX_LOG")
        .stdout(log.try_clone().map_err(|error| error.to_string())?)
        .stderr(log)
        .spawn()
        .map_err(|error| format!("xcrun xctest: {error}"))?;
    let began = Instant::now();
    let mut streaming = None;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        if streaming.is_none() && dir.join("cue-stream").exists() {
            streaming = Some(start_stream(ready.control)?);
        }
        if began.elapsed() > RUN_LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "run {run} took longer than {} minutes; {}",
                RUN_LIMIT.as_secs() / 60,
                dir.join("xctest.log").display()
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    if let Some(input) = streaming {
        settle_stream(ready.control, input)?;
    }
    let samples = dir.join("samples.json");
    if !status.success() || !samples.is_file() {
        return Err(format!(
            "run {run} failed ({status}); {}",
            dir.join("xctest.log").display()
        ));
    }
    let text = std::fs::read_to_string(&samples).map_err(|error| error.to_string())?;
    let samples =
        serde_json::from_str(&text).map_err(|error| format!("{}: {error}", samples.display()))?;
    println!(
        "bench-mac: {bench}, run {run}, took {:.0} s",
        began.elapsed().as_secs_f64()
    );
    Ok(samples)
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
