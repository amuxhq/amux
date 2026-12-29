//! A stand-in for the amux binary in the supervisor tests.
//!
//! `fake-amux supervise` runs the real supervisor with short timings, so
//! everything an update does to the binary, the lock and the child is the
//! shipped code. `fake-amux daemon` is a scripted daemon: it takes the
//! activation pipe the way `amux daemon` does and then behaves as the
//! behaviour file for its version says. Every process appends what it did
//! to `$FAKE_AMUX_DIR/events`, one line each: `<what> <version> <pid>`.
//!
//! Behaviour files are `$FAKE_AMUX_DIR/behave-<version>`, holding one of:
//! `prepare` (the default: prepare, wait for go, run until end of file on
//! the pipe or the OS's stop, SIGTERM on Unix), `exit` (exit before
//! preparing), `hang` (never prepare), `ignore-term` (prepare and then
//! ignore the stop: the OS's, and the pipe's end of file, which is the stop
//! on Windows) and `crash-after-go` (exit once after go, rewriting the file
//! to `prepare`).
//!
//! The version is the binary's stamp, so a re-stamped copy is another
//! release.

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use node::supervisor::{Inherited, Params, SuperviseOptions, UpdatePolicy, UpdateSource};

pub const DIR_ENV: &str = "FAKE_AMUX_DIR";
pub const MANIFEST_ENV: &str = "FAKE_AMUX_MANIFEST";
/// Set for a supervisor that keeps the machine awake.
pub const KEEP_AWAKE_ENV: &str = "FAKE_AMUX_KEEP_AWAKE";

/// Whether a supervisor signals its daemon after the word on its pipe.
const SIGNALLED_TOO: bool = cfg!(unix);

fn dir() -> PathBuf {
    PathBuf::from(std::env::var_os(DIR_ENV).expect("FAKE_AMUX_DIR is set"))
}

fn event(what: &str) {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir().join("events"))
        .expect("the events file opens");
    // One write, so a reader never sees half a line.
    let line = format!("{what} {} {}\n", node::version(), std::process::id());
    file.write_all(line.as_bytes())
        .expect("the events file takes a line");
}

/// Notes why the supervisor said it stops this, if it did.
fn told(ending: node::Ending) -> bool {
    match ending {
        node::Ending::ForGood => event("told-for-good"),
        node::Ending::Restart => event("told-restart"),
        node::Ending::SupervisorGone => return false,
    }
    true
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("daemon") => {
            // SAFETY: no other thread exists yet.
            let pipe = unsafe { node::InheritedPipe::take() }.expect("the pipe is readable");
            daemon(pipe);
        }
        Some("supervise") => {
            let inherit = match args.get(1).map(String::as_str) {
                Some("--inherit") => Some(
                    Inherited::parse(args.get(2).expect("a state")).expect("a handed-over state"),
                ),
                _ => None,
            };
            supervise(inherit);
        }
        other => panic!("fake-amux: unknown mode {other:?}"),
    }
}

fn behaviour() -> String {
    std::fs::read_to_string(dir().join(format!("behave-{}", node::version())))
        .map(|text| text.trim().to_owned())
        .unwrap_or_else(|_| "prepare".to_owned())
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a runtime")
}

fn daemon(pipe: Option<node::InheritedPipe>) {
    event("start");
    let behaviour = behaviour();
    match behaviour.as_str() {
        "exit" => {
            event("exit");
            std::process::exit(3);
        }
        "hang" => loop {
            std::thread::sleep(Duration::from_secs(3600));
        },
        _ => {}
    }
    runtime().block_on(async move {
        // Listening from the start, as the stop latches: one during the
        // activation is heard once it's done. Registered here, before
        // preparing: the spawned wait registers only once it first runs,
        // and a stop landing before then would end the process unheard.
        os::signal::listen().expect("the stop handlers register");
        let mut stopped = tokio::spawn(os::signal::terminated());
        let mut pipe = pipe.map(|pipe| pipe.into_pipe().expect("the pipe opens"));
        if let Some(pipe) = pipe.as_mut() {
            event("prepared");
            if let Err(error) = pipe.activate().await {
                event(&format!("no-go:{}", error.to_string().replace(' ', "_")));
                std::process::exit(5);
            }
        }
        event("go");
        if behaviour == "crash-after-go" {
            let file = dir().join(format!("behave-{}", node::version()));
            std::fs::write(file, "prepare").expect("the behaviour file is writable");
            event("crash");
            std::process::exit(4);
        }
        let closed = async move {
            match pipe {
                Some(pipe) => pipe.ends().await,
                None => std::future::pending().await,
            }
        };
        tokio::pin!(closed);
        // The pipe closing is the stop on Windows, and is ignored as the OS's
        // stop (SIGTERM, the supervisor's on Unix) is; each then can't be
        // heard again.
        let mut open = true;
        let mut listening = true;
        loop {
            tokio::select! {
                ending = &mut closed, if open => {
                    if told(ending) && SIGNALLED_TOO {
                        open = false;
                        continue;
                    }
                    if behaviour == "ignore-term" {
                        event("ignored-term");
                        open = false;
                        continue;
                    }
                    event("eof");
                    std::process::exit(0);
                }
                stop = &mut stopped, if listening => {
                    stop.expect("the listener runs").expect("the stop handlers register");
                    // It was said before the signal, and may be read after it.
                    let word = tokio::time::timeout(Duration::from_secs(1), &mut closed);
                    if open && let Ok(ending) = word.await {
                        told(ending);
                        open = false;
                    }
                    if behaviour == "ignore-term" {
                        event("ignored-term");
                        listening = false;
                        continue;
                    }
                    event("term");
                    std::process::exit(0);
                }
            }
        }
    });
}

fn supervise(inherited: Option<Inherited>) {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();
    event(if inherited.is_some() {
        "supervise-inherited"
    } else {
        "supervise"
    });
    let source = std::env::var(MANIFEST_ENV)
        .ok()
        .map(|manifest_url| UpdateSource {
            channel: "stable".to_owned(),
            keys: node::release::feed_keys(&manifest_url, "stable")
                .expect("debug builds trust the test key from a loopback feed"),
            manifest_url,
        });
    let updates = Arc::new(move || UpdatePolicy {
        auto: source.is_some(),
        source: source.clone(),
    });
    let options = SuperviseOptions {
        binary: std::env::current_exe().expect("the binary's path"),
        args: Vec::new(),
        data_dir: dir().join("data"),
        running: node::version().parse().expect("a semver stamp"),
        target: node::release::TARGET.to_owned(),
        updates,
        keep_awake: Arc::new(|| std::env::var_os(KEEP_AWAKE_ENV).is_some()),
        clock: Arc::new(agent_dir::SystemClock),
        params: Params {
            check_interval: Duration::from_millis(300),
            rollback_after: 3,
            start_deadline: Duration::from_secs(2),
            stop_deadline: Duration::from_secs(1),
            backoff_first: Duration::from_millis(100),
            backoff_max: Duration::from_millis(800),
            backoff_reset: Duration::from_secs(5),
            ..Params::default()
        },
        inherited,
    };
    let result = runtime().block_on(node::supervisor::supervise(options));
    event("supervisor-exit");
    if let Err(error) = result {
        eprintln!("fake-amux supervise: {error}");
        std::process::exit(1);
    }
}
