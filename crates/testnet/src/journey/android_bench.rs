//! The Android app's chat benchmarks (`testnet journey android-bench`):
//! the benchmark chats played into a served machine, the debug APK on the
//! pinned emulator paired with it as a person pairs, and the cases of
//! docs/PERFORMANCE.md ("The chat benchmarks") measured by the app itself
//! through its door's `bench` verbs. The app's own numbers are its main
//! thread (each message its looper dispatched, timed), its frames, its
//! memory and the bytes its uid received; this driver arranges the work and
//! records the medians in `target/bench/android.json`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use net_harness::door::Control;
use net_harness::{AgentDecl, FakeKind, HostDecl, Topology};
use serde_json::{Value, json};
use test_chats::bench::Recorder;
use test_chats::{Chat, Turn};

use super::android::{AndroidJourney, boot_emulator, debug_apk, find_adb};
use super::driver::Driver;
use super::phone::Launch;
use super::phone_stories::pair_by_asking;
use super::root;

const SCOPE: &str = "android-bench";
/// The pages scrolled back through.
const PAGES: usize = 30;
/// What a folded thing's row is tagged with: a folded run today; a folded
/// turn's line once turns fold.
const FOLD_TAGS: [&str; 2] = ["chat.row.turn", "chat.row.run"];
/// How long the app may take to open a chat before the run is stuck.
const OPEN_SECONDS: f64 = 60.0;
/// The bytes an opening goes on to receive after its first frame are
/// counted for this long more.
const SETTLE: Duration = Duration::from_secs(3);

pub(crate) fn run(runs: usize, out: PathBuf) -> ExitCode {
    match benchmarks(runs, &out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("android-bench: {error}");
            ExitCode::FAILURE
        }
    }
}

fn benchmarks(runs: usize, out: &Path) -> Result<(), String> {
    let apk = debug_apk();
    if !apk.is_file() {
        return Err(format!(
            "debug APK not found at {}; `just bench-android` builds it and names it in AMUX_ANDROID_APK",
            apk.display()
        ));
    }
    let adb = find_adb()?;
    let serial = boot_emulator()?;
    let mut recorder = Recorder::new("android");
    for run in 1..=runs {
        eprintln!("android: run {run} of {runs}");
        one_run(&mut recorder, &apk, &adb, &serial)?;
    }
    let machine = format!("{} on {}", "amux-android-1 emulator", host_model());
    let report = recorder.report(runs, &machine);
    report.write(out).map_err(|error| error.to_string())?;
    println!("{}", report.table());
    eprintln!("android: wrote {}", out.display());
    Ok(())
}

fn one_run(recorder: &mut Recorder, apk: &Path, adb: &Path, serial: &str) -> Result<(), String> {
    let short = test_chats::short();
    let long = test_chats::long();
    let stream = Chat {
        name: "stream".to_owned(),
        seed: test_chats::SEED,
        turns: vec![
            test_chats::stream(),
            test_chats::stream_ending("The still stream ends here."),
        ],
    };
    let dir = root().join("target/bench/android");
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let topology = topology(&dir, &short, &long, &stream)?;
    let mut journey = AndroidJourney::start("bench", &topology, apk, adb, serial)?;
    let measured = measure(recorder, &mut journey, &dir, &short, &long, &stream);
    if let Err(error) = &measured {
        journey.fail(error);
    }
    let closed = journey.close();
    measured.and(closed)
}

fn measure(
    recorder: &mut Recorder,
    journey: &mut AndroidJourney,
    dir: &Path,
    short: &Chat,
    long: &Chat,
    stream: &Chat,
) -> Result<(), String> {
    for (agent, chat) in [("short", short), ("long", long)] {
        let file = dir.join(format!("{agent}.chat.json"));
        std::fs::write(&file, serde_json::to_vec(chat).map_err(|e| e.to_string())?)
            .map_err(|error| error.to_string())?;
        let began = Instant::now();
        journey.request(
            Control::PlayChat {
                agent: agent.to_owned(),
                chat: file,
                first: 0,
            },
            None,
        )?;
        eprintln!(
            "android: played {agent} in {:.1} s",
            began.elapsed().as_secs_f64()
        );
    }
    journey.launch(Launch::plain())?;
    pair_by_asking(journey, "desk")?;
    for agent in ["short", "long"] {
        journey.app_within(
            json!({"kind": "awaitAgent", "agent": agent, "seconds": 60.0}),
            Duration::from_secs(90),
        )?;
    }
    recorder.note(format!(
        "chats: short {} turns, {} items; long {} turns, {} items",
        short.turns.len(),
        short.items(),
        long.turns.len(),
        long.items()
    ));
    let long_mark = last_mark(long);
    let short_mark = last_mark(short);

    // Cold: the app has opened neither since it launched.
    open(
        recorder,
        journey,
        "open cold long",
        "long",
        &long_mark,
        false,
    )?;
    home(journey)?;
    open(
        recorder,
        journey,
        "open cold short",
        "short",
        &short_mark,
        false,
    )?;
    home(journey)?;
    // Warm: each opened before and left.
    open(
        recorder,
        journey,
        "open warm long",
        "long",
        &long_mark,
        false,
    )?;
    home(journey)?;
    open(
        recorder,
        journey,
        "open warm short",
        "short",
        &short_mark,
        false,
    )?;
    // Switch: from one open chat to the other, back through the fleet as a
    // phone goes, both ways.
    open(
        recorder,
        journey,
        "switch short to long",
        "long",
        &long_mark,
        true,
    )?;
    open(
        recorder,
        journey,
        "switch long to short",
        "short",
        &short_mark,
        true,
    )?;

    open_quietly(journey, "long", &long_mark)?;
    let scrolled = bench(journey, json!({"op": "scroll", "pages": PAGES}), 300)?;
    let case = "scroll back long";
    let pages: Vec<f64> = scrolled["page_ms"]
        .as_array()
        .map(|pages| pages.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    recorder.add(case, "pages", pages.len() as f64, "count");
    recorder.add(
        case,
        "time per page",
        test_chats::bench::median(&pages),
        "ms",
    );
    recorder.add(
        case,
        "slowest page",
        pages.iter().copied().fold(0.0, f64::max),
        "ms",
    );
    probe(recorder, case, &scrolled);

    open_quietly(journey, "long", &long_mark)?;
    let folded = bench(journey, json!({"op": "fold", "tags": FOLD_TAGS}), 60)?;
    let case = "open folded long";
    if folded["found"] == true {
        recorder.add(
            case,
            "time to rows drawn",
            number(&folded["drawn_ms"]),
            "ms",
        );
        recorder.add(
            case,
            "longest main-thread stretch",
            number(&folded["longest_stretch_ms"]),
            "ms",
        );
    } else {
        recorder.note(format!(
            "open folded: no row tagged {} within six screens of the newest turn",
            FOLD_TAGS.join(" or ")
        ));
    }

    // Idle: five seconds with the long chat open at rest.
    open_quietly(journey, "long", &long_mark)?;
    bench(journey, json!({"op": "start"}), 30)?;
    std::thread::sleep(Duration::from_secs(5));
    let idled = bench(journey, json!({"op": "stop"}), 30)?;
    let idle_case = "idle open long";
    let idle_elapsed = (number(&idled["elapsed_ms"]) / 1_000.0).max(0.001);
    recorder.add(
        idle_case,
        "main-thread CPU",
        number(&idled["main_cpu_ms"]) / (idle_elapsed * 10.0),
        "%",
    );
    recorder.add(
        idle_case,
        "main-thread busy",
        number(&idled["main_busy_ms"]) / idle_elapsed,
        "ms/s",
    );
    recorder.add(idle_case, "frames drawn", number(&idled["frames"]), "count");
    recorder.add(
        idle_case,
        "frames over budget",
        number(&idled["frames_over_budget"]),
        "count",
    );

    // Streaming: the long chat open at its newest row while the streaming
    // turn arrives; then the same stream again with the marks at work held
    // still, so what their breath costs and what the stream costs are told
    // apart.
    stream_into(
        journey,
        recorder,
        &long_mark,
        &stream.turns[0],
        "stream into long",
    )?;
    bench(journey, json!({"op": "breathe", "on": false}), 30)?;
    let still = stream_into(
        journey,
        recorder,
        &stream.turns[0].mark,
        &stream.turns[1],
        "stream into long, marks still",
    );
    bench(journey, json!({"op": "breathe", "on": true}), 30)?;
    still
}

/// One streaming turn into the long chat, opened at the turn that is its
/// newest, measured from the prompt until the app shows the turn's end.
fn stream_into(
    journey: &mut AndroidJourney,
    recorder: &mut Recorder,
    newest: &str,
    turn: &Turn,
    case: &str,
) -> Result<(), String> {
    open_quietly(journey, "long", newest)?;
    bench(journey, json!({"op": "start"}), 30)?;
    let sent = journey.request(
        Control::Send {
            agent: "long".to_owned(),
            text: turn.prompt.clone(),
        },
        None,
    )?;
    // The turn's end is the host's to say: the app is asked only what it
    // shows then, so the probe counts nothing of the driver's but that.
    journey.request(
        Control::Settle {
            agent: "long".to_owned(),
            input: sent["input_id"].as_str().map(str::to_owned),
            timeout_ms: Some(test_chats::STREAM_SECONDS as u64 * 4_000),
        },
        None,
    )?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut following = false;
    while Instant::now() < deadline {
        let shown = bench(journey, json!({"op": "shows", "mark": turn.mark}), 30)?;
        if shown["shows"] == true {
            following = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let stopped = bench(journey, json!({"op": "stop"}), 30)?;
    let elapsed = (number(&stopped["elapsed_ms"]) / 1_000.0).max(0.001);
    recorder.add(
        case,
        "main-thread CPU",
        number(&stopped["main_cpu_ms"]) / (elapsed * 10.0),
        "%",
    );
    recorder.add(
        case,
        "main-thread busy",
        number(&stopped["main_busy_ms"]) / elapsed,
        "ms/s",
    );
    recorder.add(
        case,
        "main-thread work",
        number(&stopped["main_work_ms"]) / elapsed,
        "ms/s",
    );
    recorder.add(
        case,
        "frames over budget",
        number(&stopped["frames_over_budget"]),
        "count",
    );
    recorder.add(
        case,
        "frames over budget in total",
        number(&stopped["frames_over_budget_total"]),
        "count",
    );
    recorder.add(case, "frames drawn", number(&stopped["frames"]), "count");
    recorder.add(
        case,
        "longest main-thread stretch",
        number(&stopped["longest_stretch_ms"]),
        "ms",
    );
    recorder.add(
        case,
        "memory growth",
        number(&stopped["pss_growth_kb"]) / 1_024.0,
        "MiB",
    );
    recorder.add(
        case,
        "memory footprint",
        number(&stopped["pss_kb"]) / 1_024.0,
        "MiB",
    );
    recorder.add(case, "stream duration", elapsed, "s");
    if let Some(busiest) = stopped["busiest"].as_array() {
        let busiest: Vec<&str> = busiest.iter().filter_map(Value::as_str).collect();
        recorder.note(format!(
            "{case}: busiest on the main thread: {}",
            busiest.join("; ")
        ));
    }
    if let Some(stages) = stopped["frame_stages"].as_str() {
        recorder.note(format!("{case}: its frames: {stages}"));
    }
    if !following {
        recorder.note(format!(
            "{case}: the app had left the newest row (it offered New activity) \
             and did not show the stream's end; its numbers are for a reader it stopped following",
        ));
    }
    recorder.add(
        case,
        "bytes received",
        number(&stopped["rx_bytes"]),
        "bytes",
    );
    Ok(())
}

/// One opening, measured: the first frame showing `mark`, the longest the
/// main thread was busy until then, and the bytes received by then and in
/// the moments after.
fn open(
    recorder: &mut Recorder,
    journey: &mut AndroidJourney,
    case: &str,
    agent: &str,
    mark: &str,
    switch: bool,
) -> Result<(), String> {
    std::thread::sleep(Duration::from_secs(1));
    let opened = bench(
        journey,
        json!({"op": "open", "agent": agent, "mark": mark, "seconds": OPEN_SECONDS, "switch": switch}),
        OPEN_SECONDS as u64 + 30,
    )?;
    std::thread::sleep(SETTLE);
    let stopped = bench(journey, json!({"op": "stop"}), 30)?;
    recorder.add(
        case,
        "time to drawn frame",
        number(&opened["drawn_ms"]),
        "ms",
    );
    match opened["newest_ms"].as_f64() {
        Some(newest) => recorder.add(case, "time to newest turn drawn", newest, "ms"),
        None => recorder.note(format!(
            "{case}: the chat opened away from its newest turn, which no frame showed within 5 s of the first"
        )),
    }
    recorder.add(
        case,
        "longest main-thread stretch",
        number(&opened["stretch_ms"]),
        "ms",
    );
    recorder.add(
        case,
        "bytes received by the drawn frame",
        number(&opened["rx_bytes"]),
        "bytes",
    );
    recorder.add(
        case,
        "bytes received",
        number(&stopped["rx_bytes"]),
        "bytes",
    );
    if case == "open cold long" {
        recorder.add(
            case,
            "memory footprint",
            number(&stopped["pss_kb"]) / 1_024.0,
            "MiB",
        );
        // Where the footprint is, in the system's own summary of it.
        for (part, key) in [
            ("Java heap", "java_heap_kb"),
            ("native heap", "native_heap_kb"),
            ("code", "code_kb"),
            ("graphics", "graphics_kb"),
            ("stack", "stack_kb"),
            ("other", "other_kb"),
            ("system", "system_kb"),
        ] {
            recorder.add(
                case,
                &format!("memory: {part}"),
                number(&stopped[key]) / 1_024.0,
                "MiB",
            );
        }
    }
    Ok(())
}

/// The chat open at its newest row, without measuring it.
fn open_quietly(journey: &mut AndroidJourney, agent: &str, mark: &str) -> Result<(), String> {
    home(journey)?;
    bench(
        journey,
        json!({"op": "open", "agent": agent, "mark": mark, "seconds": OPEN_SECONDS}),
        OPEN_SECONDS as u64 + 30,
    )?;
    bench(journey, json!({"op": "stop"}), 30)?;
    bench(journey, json!({"op": "newest", "mark": mark}), 60)?;
    std::thread::sleep(Duration::from_secs(2));
    Ok(())
}

fn home(journey: &mut AndroidJourney) -> Result<(), String> {
    bench(journey, json!({"op": "home"}), 30).map(|_| ())
}

/// What the probe measured over a stretch, under `case`.
fn probe(recorder: &mut Recorder, case: &str, measured: &Value) {
    recorder.add(
        case,
        "longest main-thread stretch",
        number(&measured["longest_stretch_ms"]),
        "ms",
    );
    recorder.add(
        case,
        "frames over budget",
        number(&measured["frames_over_budget"]),
        "count",
    );
    recorder.add(
        case,
        "bytes received",
        number(&measured["rx_bytes"]),
        "bytes",
    );
}

fn bench(journey: &mut AndroidJourney, mut request: Value, seconds: u64) -> Result<Value, String> {
    request["kind"] = json!("bench");
    Ok(journey.app_within(request, Duration::from_secs(seconds))?)
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or(f64::NAN)
}

fn last_mark(chat: &Chat) -> String {
    chat.turns
        .last()
        .map(|turn| turn.mark.clone())
        .unwrap_or_default()
}

/// The served machine: one desk on the emulator's network, its agents on
/// the fake Claude, playing the benchmark chats.
fn topology(dir: &Path, short: &Chat, long: &Chat, stream: &Chat) -> Result<PathBuf, String> {
    let mut topology = Topology::new().scope(SCOPE).host_decl(HostDecl {
        name: "desk".to_owned(),
        lan: true,
        ..HostDecl::default()
    });
    for (name, parts) in [
        ("short", vec![short.clone()]),
        ("long", vec![long.clone(), stream.clone()]),
    ] {
        let script = dir.join(format!("{name}.script.json"));
        let text = serde_json::to_vec(&test_chats::script(name, &parts))
            .map_err(|error| error.to_string())?;
        std::fs::write(&script, text).map_err(|error| error.to_string())?;
        let mut agent = AgentDecl::new(name, "desk").kind(FakeKind::Claude);
        agent.script_file = Some(script);
        topology = topology.agent(agent);
    }
    let path = dir.join("topology.json");
    let text = serde_json::to_vec_pretty(&topology).map_err(|error| error.to_string())?;
    std::fs::write(&path, text).map_err(|error| error.to_string())?;
    Ok(path)
}

pub(crate) fn host_model() -> String {
    os::system::machine_model().unwrap_or_else(|_| std::env::consts::OS.to_owned())
}
