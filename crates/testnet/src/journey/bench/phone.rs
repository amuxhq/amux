//! `testnet journey bench-phone`: the iPhone app's chat benchmarks, on the
//! leased golden simulator. The served host is built once; each run installs
//! the optimised `Measured` app afresh, pairs it with the host by the link
//! the host prints, and plays the steps through the door's `bench` verb,
//! which times each inside the app and names its numbers as every client's
//! benchmark does.

use std::process::ExitCode;
use std::time::Duration;

use serde_json::{Value, json};
use test_chats::bench::Recorder;

use super::{
    HOST, LONG, Output, SHORT, STREAM, Sample, chats_note, play_chats, record, report,
    settle_stream, start_stream, write_topology,
};
use crate::journey::android_bench::host_model;
use crate::journey::device::connected;
use crate::journey::driver::Driver as _;
use crate::journey::phone::{
    Launch, PhoneJourney, Setup, Target, ask, device_app_name, golden_device,
};
use crate::journey::root;

/// The optimised app `just bench-phone` builds, as the phone's performance
/// suite measures it.
const APP: &str = "target/ios/Measured-iphonesimulator/Amux.app";
/// Warm opens, switches and folded parts taken in a run.
const REPEATS: usize = 5;
const STREAM_SECONDS: f64 = 30.0;

pub(crate) fn run(runs: usize, device: bool) -> ExitCode {
    match measure(runs, device) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("bench-phone: {error}");
            ExitCode::FAILURE
        }
    }
}

fn measure(runs: usize, device: bool) -> Result<(), String> {
    let app = match device {
        true => root()
            .join("target/ios/Measured-iphoneos")
            .join(device_app_name()),
        false => root().join(APP),
    };
    if !app.is_dir() {
        return Err(format!(
            "{} is not built; `just bench-phone` builds it",
            app.display()
        ));
    }
    let output = Output::new("phone")?;
    let topology = write_topology(&output.work, runs)?;
    let (device, target) = if device {
        let phone = connected()?;
        let named = format!("{} (iOS {})", phone.model, phone.os_version);
        (named, Target::Phone(phone))
    } else {
        let (device, udid) = golden_device()?;
        (device, Target::Simulator(udid))
    };
    let mut journey = PhoneJourney::serve(
        Setup {
            topology,
            output: output.client.join("journey"),
            goldens: output.client.clone(),
            app,
        },
        &target,
    )?;
    // Measured as it ships, glass and all.
    journey.flat = false;
    let mut recorder = Recorder::new("phone");
    let measured = (|| {
        play_chats(journey.ready.control, &output.work)?;
        for run in 1..=runs {
            let samples = one_run(&mut journey)?;
            record(&mut recorder, &samples);
            println!("bench-phone: run {run} done");
        }
        Ok::<_, String>(())
    })();
    match &measured {
        Ok(_) => journey.finish(&[]),
        Err(error) => journey.fail(error),
    }
    let closed = journey.close();
    measured?;
    closed?;
    chats_note(&mut recorder);
    recorder.note(format!(
        "the Measured app (optimised Swift, -O3 Rust bridge) on {device}; each run installs \
         the app afresh and pairs it with the served host over its LAN listener, whose daemon is \
         built in release, so its first opens are cold"
    ));
    recorder.note(
        "warm opens are from home, switches back through home; the phone folds runs of \
         steps but not finished turns today, so its folded part is a run",
    );
    report(
        &recorder,
        runs,
        &format!("{device} on {}", host_model()),
        &output,
    )
}

fn one_run(journey: &mut PhoneJourney) -> Result<Vec<Sample>, String> {
    journey.launch(Launch {
        ..Launch::default()
    })?;
    let gate = journey.gate(HOST)?;
    journey.pair_through(HOST, &gate)?;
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
    let mut take = |case: &str, values: &Value| {
        for (metric, value) in values.as_object().into_iter().flatten() {
            if let Some(value) = value.as_f64() {
                samples.push(Sample {
                    case: case.to_owned(),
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
    take("open cold long", &step(journey, "open", Some(LONG), None)?);
    step(journey, "home", None, None)?;
    take(
        "open cold short",
        &step(journey, "open", Some(SHORT), None)?,
    );
    for _ in 0..REPEATS {
        step(journey, "home", None, None)?;
        take("open warm long", &step(journey, "open", Some(LONG), None)?);
        step(journey, "home", None, None)?;
        take(
            "open warm short",
            &step(journey, "open", Some(SHORT), None)?,
        );
    }

    // 2. Switching between the two, both ways: back to home and the other
    // chat's row, as a phone switches.
    for _ in 0..REPEATS {
        take(
            "switch short to long",
            &step(journey, "switch", Some(LONG), None)?,
        );
        take(
            "switch long to short",
            &step(journey, "switch", Some(SHORT), None)?,
        );
    }

    // 5. The long chat's newest folded parts.
    step(journey, "switch", Some(LONG), None)?;
    take(
        "open folded long",
        &step(journey, "expand", None, Some(REPEATS))?,
    );

    // Idle: five seconds with the long chat open at rest.
    step(journey, "home", None, None)?;
    step(journey, "open", Some(LONG), None)?;
    take(
        "idle open long",
        &bench(
            journey,
            json!({"kind": "bench", "action": "idle", "seconds": 5.0}),
        )?,
    );

    // 3. Streaming into the long chat's copy while the reader follows: the
    // watch starts, then the run's streaming turn is sent.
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
    let input = start_stream(journey.ready.control)?;
    let watched = watching
        .join()
        .map_err(|_| "the stream's watch panicked".to_owned())??;
    take("stream into long", &values(&watched)?);
    settle_stream(journey.ready.control, input)?;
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
        "bytes received" => "bytes",
        "main-thread busy" | "hitch time" => "ms/s",
        "main-thread CPU" => "%",
        "memory growth" | "memory footprint" => "MiB",
        "pages" | "opened" | "frames over budget" | "revisions" | "following" | "folded turns"
        | "reached the start" => "count",
        _ => "ms",
    }
}
