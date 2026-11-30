//! `testnet journey bench-mac`: the Mac's chat benchmarks. The served host is
//! built once; each run is the bench bundle's `ChatBench` in a test runner
//! of its own, with the app's model attached to the host as the Mac app
//! attaches to its daemon (`AMUX_CONFIG`), and its window drawn past the edge
//! of every display. Nothing reaches the desktop.

use std::fs::File;
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use net_harness::Binaries;
use net_harness::door::{Control, Readiness};

use super::{
    Fixtures, HOST, Output, Sample, await_mark, build_chats, report, samples_of, stream_done,
    stream_gate, write_topology,
};
use crate::journey::{door, root};

/// The bench bundle `just bench-mac` builds: the app's sources and the
/// benchmark, optimised as the app ships.
const BUNDLE: &str = "target/mac/AmuxMacBench.xctest";
/// Where the served net lives: short, so its sockets' paths fit.
const SCRATCH: &str = "/tmp/amux-bench-mac";
/// The longest one run may take.
const RUN_LIMIT: Duration = Duration::from_secs(20 * 60);

pub(crate) struct Asked {
    pub runs: usize,
    pub fixtures: Option<PathBuf>,
}

pub(crate) fn run(asked: Asked) -> ExitCode {
    match measure(asked) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("bench-mac: {error}");
            ExitCode::FAILURE
        }
    }
}

fn measure(asked: Asked) -> Result<(), String> {
    let root = root();
    let bundle = root.join(BUNDLE);
    if !bundle.is_dir() {
        return Err(format!(
            "{} is not built; `just bench-mac` builds it",
            bundle.display()
        ));
    }
    let output = Output::new("mac")?;
    let fixtures = Fixtures::load(asked.fixtures.as_deref(), &output.work.join("fixtures"))?;
    let (topology, plans) = write_topology(&fixtures, &output.work, asked.runs)?;
    let marks = output.work.join("marks");
    let mut served = Served::start(&topology, &output.client)?;
    let measured = (|| {
        build_chats(served.ready.control, &plans, &marks)?;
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
        let mut runs = Vec::new();
        for run in 1..=asked.runs {
            let samples = one_run(run, &bundle, &config, &served.ready, &output.client)?;
            await_mark(&stream_done(&marks, run))?;
            runs.push(samples);
        }
        Ok::<_, String>(runs)
    })();
    served.shutdown();
    let runs = measured?;
    report(
        "mac",
        &runs,
        &[
            "the Mac app's sources and the benchmark built optimised (the bench bundle), attached to \
             a served host whose daemon is the checkout's debug build"
                .to_owned(),
            "each run is a fresh test process: its first opens are cold".to_owned(),
        ],
        &output,
    )
}

/// One run of the bench in a test runner of its own: the stream's gate is
/// opened when the run says it is watching.
fn one_run(
    run: usize,
    bundle: &Path,
    config: &Path,
    ready: &Readiness,
    output: &Path,
) -> Result<Vec<Sample>, String> {
    let dir = output.join(format!("run-{run}"));
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let log = File::create(dir.join("xctest.log")).map_err(|error| error.to_string())?;
    let mut child = Command::new("xcrun")
        .args(["xctest", "-XCTest", "AmuxMacBench.ChatBench"])
        .arg(bundle)
        .env("AMUX_CONFIG", config)
        .env("AMUX_BENCH_MAC", &dir)
        .env_remove("AMUX_LOG")
        .stdout(log.try_clone().map_err(|error| error.to_string())?)
        .stderr(log)
        .spawn()
        .map_err(|error| format!("xcrun xctest: {error}"))?;
    let began = Instant::now();
    let mut cued = false;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        if !cued && dir.join("cue-stream").exists() {
            door(
                ready.control,
                &Control::OpenGate {
                    name: stream_gate(run),
                },
                Duration::from_secs(30),
            )?;
            cued = true;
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
    let samples = dir.join("samples.json");
    if !status.success() || !samples.is_file() {
        return Err(format!(
            "run {run} failed ({status}); {}",
            dir.join("xctest.log").display()
        ));
    }
    let text = std::fs::read_to_string(&samples).map_err(|error| error.to_string())?;
    let value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    println!(
        "bench-mac: run {run} took {:.0} s",
        began.elapsed().as_secs_f64()
    );
    samples_of(&value)
}

/// `testnet serve` on the bench's topology, in a process of its own.
struct Served {
    process: Option<Child>,
    ready: Readiness,
}

impl Served {
    fn start(topology: &Path, output: &Path) -> Result<Served, String> {
        let scratch = Path::new(SCRATCH);
        let _ = std::fs::remove_dir_all(scratch);
        std::fs::create_dir_all(scratch).map_err(|error| error.to_string())?;
        let binaries = Binaries::for_driver()?;
        let testnet = std::env::current_exe().map_err(|error| error.to_string())?;
        let mut process = Command::new(testnet)
            .arg("serve")
            .arg(topology)
            .arg("--root-in")
            .arg(scratch)
            .current_dir(root())
            .env_remove("AMUX_LOG")
            .env_remove("AMUX_CONFIG")
            .env("TMPDIR", scratch)
            .env("AMUX_TEST_DISCOVERY_MODE", "disabled")
            .env(net_harness::PREBUILT_ENV, binaries.dir())
            .stdout(Stdio::piped())
            .stderr(File::create(output.join("testnet.log")).map_err(|error| error.to_string())?)
            .spawn()
            .map_err(|error| format!("testnet serve: {error}"))?;
        let stdout = process.stdout.take().expect("piped");
        let (sent, readiness) = mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = BufReader::new(stdout).read_line(&mut line);
            let _ = sent.send(line);
        });
        let ready = match readiness.recv_timeout(Duration::from_secs(300)) {
            Ok(line) if !line.is_empty() => serde_json::from_str::<Readiness>(&line)
                .map_err(|error| format!("readiness: {error}")),
            Ok(_) => Err("testnet exited before readiness".to_owned()),
            Err(_) => Err("testnet readiness timed out".to_owned()),
        };
        match ready {
            Ok(ready) => Ok(Served {
                process: Some(process),
                ready,
            }),
            Err(error) => {
                let _ = process.kill();
                let _ = process.wait();
                Err(error)
            }
        }
    }

    fn shutdown(&mut self) {
        let Some(mut process) = self.process.take() else {
            return;
        };
        let _ = door(
            self.ready.control,
            &Control::Shutdown,
            Duration::from_secs(30),
        );
        let deadline = Instant::now() + Duration::from_secs(60);
        while process.try_wait().ok().flatten().is_none() {
            if Instant::now() > deadline {
                let _ = process.kill();
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = process.wait();
        let _ = std::fs::remove_dir_all(SCRATCH);
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        self.shutdown();
    }
}
