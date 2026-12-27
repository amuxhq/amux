//! `testnet journey bench-desk APP`: what the desktop app costs, on the Mac
//! and on Windows: starting, memory, idling, long chats, streaming, a large
//! file and a large review. `APP` is `desk-unseen`, the app with its windows
//! past the edge of every display, which takes a script of steps and says
//! what they took (crates/desk-app/src/unseen.rs).
//!
//! The host is built once. Each case then runs in an app of its own, so its
//! memory is its own, and all the cases again for every run, so a busy spell
//! of the device is not all in one case. Medians go to
//! `target/bench/desk.json`, with a table (docs/PERFORMANCE.md).

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use net_harness::door::Control;
use net_harness::{AgentDecl, FakeKind, HostDecl, Topology};
use provider_fakes::script::{Script, Step};
use serde_json::Value;
use test_chats::bench::Recorder;
use test_chats::{Chat, End, Item, Turn};

use super::bench::{HOST, Output, Sample, Served, record, report};
use super::door;

/// The turns of the chat of ten thousand rows: a prompt, the line of the
/// turn and an answer each.
const TURNS: usize = 3_334;
/// Chats opened one after another, and the turns of each.
const CHATS: usize = 20;
const CHAT_TURNS: usize = 8;
/// What an agent hard at work does in an hour, as so many half-minutes of
/// streaming, told ten times as fast as they would come.
const HOUR_TURNS: usize = 20;
const HASTE: u64 = 10;
/// Pieces a reply comes in, one at a time.
const PIECES: usize = 250;
const FILE_LINES: usize = 100_000;
const FILES: usize = 300;
/// Lines of each file, and how many of them a review shows as changed: one
/// taken away and one put there for each.
const LINES: usize = 240;
const CHANGED: usize = 34;

pub(super) struct Asked {
    pub app: PathBuf,
    pub runs: usize,
    pub cases: Vec<String>,
    pub hold: bool,
}

/// What each case has the app do. A chat is in the middle of the window and a
/// tool on its right; `SEND NAME` sends that agent its next prompt.
const CASES: &[(&str, &str)] = &[
    (
        "start",
        "until chat-; took start; rest; took started and at rest",
    ),
    (
        "chats",
        "rest;
         time; open long; rest; took open a long chat;
         time; open short; rest; took open a short chat;
         time; open long; rest; took back to the long chat;
         time; open short; rest; took back to the short chat;
         CHATS
         took 20 more chats opened;
         open short; wait 20000; took 20 s after them",
    ),
    ("first", "rest; FIRSTS"),
    (
        "rows",
        "rest;
         time; open rows; rest; took open the 10,000 rows;
         time; scroll 700,400 120 200; took scroll it by 120 pt;
         time; scroll 700,400 2000 4000 Question 1:; took scroll to its start; rest;
         time; SEND rows; wait 14000; took 250 pieces arrive with all rows held;
         time; wait 10000; took 10 s idle with all rows held;
         time; scroll 700,400 -99999999; rest; took back to its end",
    ),
    (
        "idle",
        "rest; open long; rest;
         time; wait 10000; took 10 s idle;
         SEND busy; open busy; wait 2000;
         time; wait 10000; took 10 s with an agent at work",
    ),
    (
        "stream",
        "rest; open stream; rest;
         time; SEND stream; wait 30000; took 30 s of streaming",
    ),
    (
        "elsewhere",
        "rest; open short; rest;
         time; SEND stream; wait 30000; took 30 s of streaming in a chat not open",
    ),
    (
        "scroll",
        "rest; open stream; rest;
         time; SEND stream; wait 1500;
         scroll 700,400 40 600; scroll 700,400 -40 600;
         scroll 700,400 40 600; scroll 700,400 -40 600;
         took scroll while it streams",
    ),
    (
        "hour",
        "rest; open hour; rest; took before the hour;
         time; SEND hour; wait 150000; took the hour;
         wait 30000; took 30 s after the hour;
         open short; wait 20000; took another chat after the hour",
    ),
    (
        "file",
        "rest; open file; rest; key cmd+p; until Go to File; type large.rs; rest;
         time; key enter; rest; took open 100,000 lines;
         THROUGH",
    ),
    (
        "review",
        "rest; open review; rest;
         press Show tools; rest;
         time; press Review; rest; took open the review;
         THROUGH",
    ),
];

const THROUGH: &str = "time; scroll 950,500 -120 200; took scroll it by 120 pt;
     time; scroll 950,500 -2000 200; took scroll it by 2,000 pt;
     time; scroll 950,500 -99999999; rest; took to its end";

/// The steps of a case, in a window the size a person might have, and who is
/// sent a prompt in them.
fn steps(of: &str) -> (String, Option<&str>) {
    let sent = of.split("SEND ").nth(1).and_then(|it| it.split(';').next());
    let chats = (0..CHATS).map(|at| format!("open {}; rest;", chat(at)));
    let mut steps = of.replace("THROUGH", THROUGH);
    steps = steps.replace("CHATS", &chats.collect::<String>());
    // Each from a chat that ends otherwise, so its own end is what is seen.
    let firsts = (0..CHATS).map(|at| {
        format!(
            "open file; rest; time; open {}; until Answer {CHAT_TURNS} ends here.; \
             took open a chat for the first time; rest;",
            chat(at)
        )
    });
    steps = steps.replace("FIRSTS", &firsts.collect::<String>());
    if let Some(agent) = sent {
        let send = serde_json::json!({"Send": {"agent": agent, "text": "Go on with it."}});
        steps = steps.replace(&format!("SEND {agent}"), &format!("net {send}"));
    }
    (format!("size 1280x860; {steps}"), sent)
}

pub(super) fn run(asked: Asked) -> ExitCode {
    match measure(&asked) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("bench-desk: {error}");
            ExitCode::FAILURE
        }
    }
}

fn measure(asked: &Asked) -> Result<(), String> {
    let cases: Vec<_> = CASES
        .iter()
        .filter(|(name, _)| asked.cases.is_empty() || asked.cases.iter().any(|it| it == name))
        .collect();
    let output = Output::new("desk")?;
    // More than one case may send the same agent its next prompt.
    let topology = world(&output.work, asked.runs * cases.len())?;
    let mut served = Served::start(&topology, &output.client)?;
    let ready = served.ready.clone();
    let host = ready.hosts.first().ok_or("the served net has no host")?;
    let began = Instant::now();
    change(&host.dir.join("repositories/wide"))?;
    play(ready.control, &output.work)?;
    let set_up = Control::SetUp {
        host: HOST.to_owned(),
        profile: None,
    };
    door(ready.control, &set_up, Duration::from_secs(60))?;
    println!("bench-desk: the host was made in {:.0?}", began.elapsed());
    if asked.hold {
        println!("AMUX_CONFIG={}", host.config.display());
        println!("AMUX_NET_CONTROL={}", ready.control);
        println!("It is up until Enter.");
        let _ = std::io::stdin().read_line(&mut String::new());
        served.shutdown();
        return Ok(());
    }
    let mut recorder = Recorder::new("desk");
    for run in 1..=asked.runs {
        for (case, script) in &cases {
            let (steps, sent) = steps(script);
            let log = output.client.join(format!("{case}-{run}.log"));
            let mut command = Command::new(&asked.app);
            command.arg("--out").arg(&output.client).arg(steps);
            command.env("AMUX_CONFIG", &host.config);
            command.env("AMUX_NET_CONTROL", ready.control.to_string());
            let mut samples =
                one(command, &log).map_err(|why| format!("{case}: {why}; {}", log.display()))?;
            // More than one case scrolls, and says so in the same words.
            for sample in &mut samples {
                sample.case = format!("{case}: {}", sample.case);
            }
            record(&mut recorder, &samples);
            if let Some(agent) = sent {
                let settle = Control::Settle {
                    agent: agent.to_owned(),
                    input: None,
                    timeout_ms: Some(600_000),
                };
                door(ready.control, &settle, Duration::from_secs(630))?;
            }
        }
        println!("bench-desk: run {run}, {:.0?}", began.elapsed());
    }
    served.shutdown();
    let machine = super::android_bench::host_model();
    report(&recorder, asked.runs, &machine, &output)
}

/// One case in an app of its own; what it said it took.
fn one(mut command: Command, log: &Path) -> Result<Vec<Sample>, String> {
    let started = SystemTime::now().duration_since(UNIX_EPOCH);
    let started = started.unwrap_or_default().as_secs_f64() * 1000.0;
    let ran = command
        .env_remove("AMUX_LOG")
        .stdin(Stdio::null())
        .output()
        .and_then(|ran| {
            std::fs::write(log, [&ran.stdout[..], &ran.stderr].concat())?;
            Ok(ran)
        })
        .map_err(|error| error.to_string())?;
    if !ran.status.success() {
        return Err(format!("it ended with {}", ran.status));
    }
    let mut samples = Vec::new();
    for line in String::from_utf8_lossy(&ran.stdout).lines() {
        let Ok(took) = serde_json::from_str::<BTreeMap<String, Value>>(line) else {
            continue;
        };
        let Some(case) = took.get("took").and_then(Value::as_str) else {
            continue;
        };
        for (metric, value) in &took {
            let Some(value) = value.as_f64() else {
                continue;
            };
            let (metric, value, unit) = match metric.as_str() {
                "at" => ("since it was started", value - started, "ms"),
                "stretches" | "over" => (metric.as_str(), value, "count"),
                "memory" => (metric.as_str(), value, "MiB"),
                _ => (metric.as_str(), value, "ms"),
            };
            samples.push(Sample {
                case: case.to_owned(),
                metric: metric.to_owned(),
                unit: unit.to_owned(),
                value,
            });
        }
    }
    Ok(samples)
}

fn chat(at: usize) -> String {
    format!("chat-{:02}", at + 1)
}

/// The host's agents, what each plays, and its two repositories.
fn world(work: &Path, sends: usize) -> Result<PathBuf, String> {
    let mut files = BTreeMap::from([("big/src/large.rs".to_owned(), source(0, FILE_LINES))]);
    files.extend((0..FILES).map(|at| (format!("wide/{}", path(at)), source(at, LINES))));
    let host = HostDecl {
        name: HOST.to_owned(),
        no_acp: true,
        repositories: vec!["big".to_owned(), "wide".to_owned()],
        files,
        ..HostDecl::default()
    };
    let streams = |of: Turn| Chat {
        name: "stream".to_owned(),
        seed: test_chats::SEED,
        turns: vec![of; sends],
    };
    let mut plays = vec![
        ("long", vec![test_chats::long()]),
        ("short", vec![test_chats::short()]),
        (
            "stream",
            vec![test_chats::long(), streams(test_chats::stream())],
        ),
        ("rows", vec![rows(), streams(reply())]),
        ("hour", vec![test_chats::short(), streams(hour())]),
    ]
    .into_iter()
    .map(|(name, parts)| (name.to_owned(), test_chats::script(name, &parts)))
    .map(|(name, mut script)| {
        if name == "hour" {
            script.chunk_ms /= HASTE;
        }
        (name, script)
    })
    .collect::<Vec<_>>();
    plays.extend((0..CHATS).map(|at| (chat(at), test_chats::script(&chat(at), &[small(at)]))));
    let mut topology = Topology::new().host_decl(host);
    for (name, script) in plays {
        let file = work.join(format!("{name}.script.json"));
        write(&file, &script)?;
        let mut agent = AgentDecl::new(&name, HOST).kind(FakeKind::Claude);
        agent.script_file = Some(file);
        topology = topology.agent(agent);
    }
    // One that is at work for a while each time it is asked, and one in each
    // repository.
    let at_work = || [Step::Pause { ms: 20_000 }, Step::TurnEnd];
    for (name, repository, steps) in [
        ("busy", None, (0..sends).flat_map(|_| at_work()).collect()),
        ("file", Some("big"), Vec::new()),
        ("review", Some("wide"), Vec::new()),
    ] {
        let mut agent = AgentDecl::new(name, HOST).kind(FakeKind::Claude);
        agent.repository = repository.map(str::to_owned);
        agent.prompt = Some("Have a look around.".to_owned());
        let hello = Step::Text {
            chunks: vec!["It is all here.".to_owned()],
        };
        let steps = [hello, Step::TurnEnd].into_iter().chain(steps);
        agent.script = Some(Script {
            steps: steps.collect(),
            ..Script::default()
        });
        topology = topology.agent(agent);
    }
    let path = work.join("topology.json");
    write(&path, &topology)?;
    Ok(path)
}

fn write(to: &Path, what: &impl serde::Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec(what).map_err(|error| error.to_string())?;
    std::fs::write(to, bytes).map_err(|error| error.to_string())
}

/// Plays every chat's history into the host.
fn play(control: SocketAddr, work: &Path) -> Result<(), String> {
    let mut chats = vec![
        ("long".to_owned(), test_chats::long()),
        ("short".to_owned(), test_chats::short()),
        ("stream".to_owned(), test_chats::long()),
        ("hour".to_owned(), test_chats::short()),
    ];
    chats.extend((0..CHATS).map(|at| (chat(at), small(at))));
    for (agent, chat) in chats {
        let file = work.join(format!("{agent}.chat.json"));
        write(&file, &chat)?;
        let play = Control::PlayChat {
            agent: agent.clone(),
            chat: file,
            first: 0,
        };
        door(control, &play, Duration::from_secs(1800))
            .map_err(|error| format!("playing {agent}: {error}"))?;
    }
    // So many small turns are sent one by one: a player that reads the whole
    // chat again for each would take hours.
    for turn in rows().turns {
        let send = Control::Send {
            agent: "rows".to_owned(),
            text: turn.prompt,
        };
        let sent = door(control, &send, Duration::from_secs(60))?;
        let settle = Control::Settle {
            agent: "rows".to_owned(),
            input: sent["input_id"].as_str().map(str::to_owned),
            timeout_ms: Some(60_000),
        };
        door(control, &settle, Duration::from_secs(90))?;
    }
    Ok(())
}

fn small(at: usize) -> Chat {
    test_chats::generate(&chat(at), test_chats::SEED + 1 + at as u64, CHAT_TURNS)
}

/// Three rows a turn: what was asked, what it did, and what it answered.
fn rows() -> Chat {
    let turn = |at: usize| {
        let number = at + 1;
        let mark = format!("Answer {number} ends here.");
        let input = serde_json::json!({"file_path": format!("src/part_{number}.rs")});
        let read = Item::Tool {
            name: "Read".to_owned(),
            input,
            output: source(at, 6),
            error: false,
        };
        let more = match at % 4 {
            0 => "\n\n- One thing it does.\n- And **another**, in `code`.\n\n",
            1 => {
                " It reads the table once, keeps what it needs of it and lets the rest go, so that a second look costs nothing.\n\n"
            }
            _ => " ",
        };
        let answer = format!("Part {number} is right as it stands.{more}{mark}");
        Turn {
            prompt: format!("Question {number}: is this part right?"),
            items: vec![
                read,
                Item::Text {
                    chunks: vec![answer],
                },
            ],
            end: End::Done,
            mark,
        }
    };
    Chat {
        name: "rows".to_owned(),
        seed: 0,
        turns: (0..TURNS).map(turn).collect(),
    }
}

/// One answer, a few words at a time.
fn reply() -> Turn {
    let piece = |at: usize| match at % 40 {
        39 => "\n\n".to_owned(),
        _ => format!("piece {at} "),
    };
    let mark = "The reply ends here.".to_owned();
    let mut chunks: Vec<String> = (0..PIECES).map(piece).collect();
    chunks.push(mark.clone());
    Turn {
        prompt: String::new(),
        items: vec![Item::Text { chunks }],
        end: End::Done,
        mark,
    }
}

/// An hour of streaming as one turn, sooner over than it would be.
fn hour() -> Turn {
    let mut whole = test_chats::stream_ending("The hour ends here.");
    for item in &mut whole.items {
        if let Item::Pause { ms } = item {
            *ms /= HASTE;
        }
    }
    let one = whole.items.clone();
    let before = std::iter::repeat_n(one, HOUR_TURNS - 1).flatten();
    whole.items = before.chain(whole.items).collect();
    whole
}

fn path(at: usize) -> String {
    format!("src/part_{:02}/file_{at:03}.rs", at / 20)
}

/// Rust that reads as somebody's, `lines` long.
fn source(of: usize, lines: usize) -> String {
    let line = |at: usize| match at % 8 {
        0 => format!("/// What part {of} makes of step {at}."),
        1 => format!("pub fn step_{of}_{at}(given: &[u32], limit: usize) -> Option<String> {{"),
        2 => format!("    let kept: Vec<_> = given.iter().filter(|it| **it > {at}).collect();"),
        3 => "    if kept.len() > limit {".to_owned(),
        4 => format!("        return Some(format!(\"too many at {at}: {{}}\", kept.len()));"),
        5 => "    }".to_owned(),
        6 => "    kept.first().map(|it| it.to_string())".to_owned(),
        _ => "}".to_owned(),
    };
    (0..lines).map(|at| line(at) + "\n").collect()
}

/// What the agent changed since the last commit.
fn change(repository: &Path) -> Result<(), String> {
    for at in 0..FILES {
        let file = repository.join(path(at));
        let mut lines: Vec<String> = source(at, LINES).lines().map(str::to_owned).collect();
        for changed in 0..CHANGED {
            let line = changed * LINES / CHANGED;
            lines[line] = format!("{} // changed {changed}", lines[line]);
        }
        std::fs::write(&file, lines.join("\n") + "\n")
            .map_err(|error| format!("{}: {error}", file.display()))?;
    }
    Ok(())
}
