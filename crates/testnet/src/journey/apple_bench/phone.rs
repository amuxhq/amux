//! `testnet journey bench-phone`: the iPhone app's chat benchmarks, on the
//! leased golden simulator. The served host is built once; each run installs
//! the optimised `Measured` app afresh, pairs it with the host by the link
//! the host prints, and plays the steps through the door's `bench` verb,
//! which times each inside the app.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use net_harness::door::Control;
use serde_json::{Value, json};

use super::{
    Fixtures, HOST, LONG, Output, SHORT, STREAM, Sample, await_mark, build_chats, report,
    stream_done, stream_gate, write_topology,
};
use crate::journey::driver::Driver as _;
use crate::journey::phone::{Launch, PhoneJourney, Setup, Target, ask, golden_device};
use crate::journey::{door, root};

/// The optimised app `just bench-phone` builds, as the phone's performance
/// suite measures it.
const APP: &str = "target/ios/Measured-iphonesimulator/Amux.app";
/// Warm opens, switches and folded parts taken in a run.
const REPEATS: usize = 5;
const PAGES: usize = 20;
const STREAM_SECONDS: f64 = 30.0;

pub(crate) struct Asked {
    pub runs: usize,
    pub fixtures: Option<PathBuf>,
}

pub(crate) fn run(asked: Asked) -> ExitCode {
    match measure(asked) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("bench-phone: {error}");
            ExitCode::FAILURE
        }
    }
}

fn measure(asked: Asked) -> Result<(), String> {
    let app = root().join(APP);
    if !app.is_dir() {
        return Err(format!(
            "{} is not built; `just bench-phone` builds it",
            app.display()
        ));
    }
    let output = Output::new("phone")?;
    let fixtures = Fixtures::load(asked.fixtures.as_deref(), &output.work.join("fixtures"))?;
    let (topology, plans) = write_topology(&fixtures, &output.work, asked.runs)?;
    let marks = output.work.join("marks");
    let (device, udid) = golden_device()?;
    let mut journey = PhoneJourney::serve(
        Setup {
            topology,
            output: output.client.join("journey"),
            goldens: output.client.clone(),
            app,
        },
        &Target::Simulator(udid),
    )?;
    // Measured as it ships, glass and all.
    journey.flat = false;
    let measured = (|| {
        build_chats(journey.ready.control, &plans, &marks)?;
        let mut runs = Vec::new();
        for run in 1..=asked.runs {
            let samples = one_run(&mut journey, run)?;
            await_mark(&stream_done(&marks, run))?;
            println!("bench-phone: run {run} done");
            runs.push(samples);
        }
        Ok::<_, String>(runs)
    })();
    match &measured {
        Ok(_) => journey.finish(&[]),
        Err(error) => journey.fail(error),
    }
    let closed = journey.close();
    let runs = measured?;
    closed?;
    report(
        "phone",
        &runs,
        &[
            format!("the Measured app (optimised Swift, the development bridge) on {device}"),
            "each run installs the app afresh and pairs it with the served host over its LAN \
             listener, whose daemon is the checkout's debug build: its first opens are cold"
                .to_owned(),
            "the phone folds runs of steps but not finished turns today: its folded part is a run"
                .to_owned(),
        ],
        &output,
    )
}

fn one_run(journey: &mut PhoneJourney, run: usize) -> Result<Vec<Sample>, String> {
    journey.launch(Launch {
        geometry: false,
        ..Launch::default()
    })?;
    let (pairing, link) = journey.pairing_link(HOST)?;
    journey.pair(&link)?;
    pairing.wait(Duration::from_secs(30))?;
    for agent in [LONG, SHORT, STREAM] {
        journey.app_within(
            json!({"kind": "awaitAgent", "agent": agent, "seconds": 120}),
            Duration::from_secs(130),
        )?;
    }
    journey.app_within(
        json!({"kind": "awaitReconciled", "seconds": 60}),
        Duration::from_secs(90),
    )?;
    std::thread::sleep(Duration::from_secs(2));
    let mut samples = Vec::new();
    let mut take = |case: &str, variant: &str, values: &Value| {
        for (metric, value) in values.as_object().into_iter().flatten() {
            if let Some(value) = value.as_f64() {
                samples.push(Sample {
                    case: case.to_owned(),
                    variant: variant.to_owned(),
                    metric: metric.clone(),
                    unit: unit(metric).to_owned(),
                    value,
                });
            }
        }
    };
    let step = |journey: &PhoneJourney, action: &str, agent: Option<&str>, count: Option<usize>| {
        bench(
            journey,
            json!({"kind": "bench", "action": action, "agent": agent, "count": count}),
        )
    };

    // 1. Opening: each chat cold, then warm from home.
    step(journey, "home", None, None)?;
    take(
        "open",
        "cold long",
        &step(journey, "open", Some(LONG), None)?,
    );
    step(journey, "home", None, None)?;
    take(
        "open",
        "cold short",
        &step(journey, "open", Some(SHORT), None)?,
    );
    for _ in 0..REPEATS {
        step(journey, "home", None, None)?;
        take(
            "open",
            "warm long",
            &step(journey, "open", Some(LONG), None)?,
        );
        step(journey, "home", None, None)?;
        take(
            "open",
            "warm short",
            &step(journey, "open", Some(SHORT), None)?,
        );
    }

    // 2. Switching between the two, both ways: back to home and the other
    // chat's row, as a phone switches.
    for _ in 0..REPEATS {
        take(
            "switch",
            "to long",
            &step(journey, "switch", Some(LONG), None)?,
        );
        take(
            "switch",
            "to short",
            &step(journey, "switch", Some(SHORT), None)?,
        );
    }

    // 5. The long chat's newest folded parts.
    step(journey, "switch", Some(LONG), None)?;
    take(
        "expand",
        "folded run, long",
        &step(journey, "expand", None, Some(REPEATS))?,
    );

    // 4. Back through the long chat's history, from a fresh page.
    step(journey, "home", None, None)?;
    step(journey, "open", Some(LONG), None)?;
    take(
        "scroll",
        "long, up to 20 pages",
        &step(journey, "scroll", None, Some(PAGES))?,
    );

    // 3. Streaming into the live turn while the reader follows: the watch
    // starts, then the stretch's gate opens.
    step(journey, "home", None, None)?;
    step(journey, "open", Some(STREAM), None)?;
    let address = journey.door();
    let watching = std::thread::spawn(move || {
        ask(
            address,
            &json!({"kind": "bench", "action": "watch", "seconds": STREAM_SECONDS}),
            Duration::from_secs_f64(STREAM_SECONDS + 60.0),
        )
    });
    std::thread::sleep(Duration::from_millis(300));
    door(
        journey.ready.control,
        &Control::OpenGate {
            name: stream_gate(run),
        },
        Duration::from_secs(30),
    )?;
    let watched = watching
        .join()
        .map_err(|_| "the stream's watch panicked".to_owned())??;
    take("stream", "live turn, 30 s", &values(&watched)?);
    journey.quit()?;
    Ok(samples)
}

/// One bench step through the door, its numbers.
fn bench(journey: &PhoneJourney, request: Value) -> Result<Value, String> {
    let reply = journey.app_within(request.clone(), Duration::from_secs(300))?;
    values(&reply).map_err(|error| format!("{request}: {error}"))
}

fn values(reply: &Value) -> Result<Value, String> {
    match reply["kind"].as_str() {
        Some("benchmark") => Ok(reply["values"].clone()),
        _ => Err(format!("the app answered {reply}")),
    }
}

fn unit(metric: &str) -> &'static str {
    match metric {
        "bytes received" => "KB",
        "busy" | "hitch time" => "ms/s",
        "memory growth" => "MB",
        "pages" | "opened" | "frames over budget" | "revisions" | "following" | "folded turns"
        | "reached the start" => "count",
        _ => "ms",
    }
}
