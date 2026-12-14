//! `chat-bench`: the chat benchmarks of the terminal client and of the
//! daemon's wire (docs/PERFORMANCE.md, "The chat benchmarks"), and the
//! benchmark chats written out as JSON, to read what every client's
//! benchmark plays.
//!
//! Each benchmark serves the chats from a net in a process of its own
//! (`testnet serve`, found beside this binary with amux and the fakes),
//! plays them in, and measures through the client and the bytes it
//! receives: never through a build's internals, so the same benchmark
//! measures any build. It runs a number of times and writes the medians to
//! `target/bench/<client>.json` with a table on standard output.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

mod bridge_bench;
mod core_bench;
mod proxy;
mod screen;
mod served;
mod tui_bench;
mod wire_bench;

#[derive(Parser)]
#[command(about = "The chat benchmarks of the terminal client and the daemon's wire")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Write the benchmark chats as JSON: short.json, long.json,
    /// stream.json and catch-up.json.
    Fixture {
        #[arg(long, default_value = "target/bench/chats")]
        out: PathBuf,
    },
    /// The terminal client's cases: open cold and warm, switch, scroll
    /// back, open a fold, stream into a long live turn.
    Tui {
        #[arg(long, default_value_t = 3)]
        runs: usize,
        #[arg(long, default_value = "target/bench/tui.json")]
        out: PathBuf,
    },
    /// The wire's case: bytes to open on this node and on a copy, the
    /// curve against the chat's size, and a copy's catch-up.
    Wire {
        #[arg(long, default_value_t = 3)]
        runs: usize,
        #[arg(long, default_value = "target/bench/wire.json")]
        out: PathBuf,
    },
    /// The apps' core under a driver: how long the main thread waits for it,
    /// and is kept by it, typing while a long chat streams.
    Core {
        #[arg(long, default_value_t = 3)]
        runs: usize,
        #[arg(long, default_value = "target/bench/core.json")]
        out: PathBuf,
    },
    /// Stateless FFI bridge micro-benchmarks: JSON round-trip vs direct Rust
    /// for per-keystroke requests (`AskReduce`, `CommandMatches`,
    /// `FormProblems`, `HighlightBlock`) and delta payloads.
    Bridge {
        #[arg(long, default_value_t = 5)]
        runs: usize,
        #[arg(long, default_value = "target/bench/bridge.json")]
        out: PathBuf,
    },
    /// Print a benchmark's file as its table.
    Table { file: PathBuf },
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("chat-bench: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> anyhow::Result<()> {
    match command {
        Command::Fixture { out } => fixture(&out),
        Command::Table { file } => {
            let report: test_chats::bench::Report = serde_json::from_slice(&std::fs::read(file)?)?;
            println!("{}", report.table());
            Ok(())
        }
        Command::Tui { runs, out } => bench("tui", runs, &out, |recorder| {
            Box::pin(tui_bench::run(recorder))
        }),
        Command::Wire { runs, out } => bench("wire", runs, &out, |recorder| {
            Box::pin(wire_bench::run(recorder))
        }),
        Command::Core { runs, out } => bench("core", runs, &out, |recorder| {
            Box::pin(core_bench::run(recorder))
        }),
        Command::Bridge { runs, out } => bench("bridge", runs, &out, |recorder| {
            Box::pin(bridge_bench::run(recorder))
        }),
    }
}

type Case<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + 'a>>;

fn bench(
    client: &str,
    runs: usize,
    out: &std::path::Path,
    case: impl for<'a> Fn(&'a mut test_chats::bench::Recorder) -> Case<'a>,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let mut recorder = test_chats::bench::Recorder::new(client);
    for run in 1..=runs {
        eprintln!("{client}: run {run} of {runs}");
        runtime.block_on(case(&mut recorder))?;
    }
    let machine = os::system::machine_model().unwrap_or_else(|_| std::env::consts::OS.to_owned());
    let report = recorder.report(runs, &machine);
    report.write(out)?;
    println!("{}", report.table());
    eprintln!("{client}: wrote {}", out.display());
    Ok(())
}

fn fixture(out: &std::path::Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(out)?;
    let stream = test_chats::Chat {
        name: "stream".to_owned(),
        seed: test_chats::SEED,
        turns: vec![test_chats::stream()],
    };
    for chat in [
        test_chats::short(),
        test_chats::long(),
        stream,
        test_chats::catch_up(),
    ] {
        let path = out.join(format!("{}.json", chat.name));
        std::fs::write(&path, serde_json::to_vec_pretty(&chat)?)?;
        let tools: usize = chat.turns.iter().map(test_chats::Turn::tool_calls).sum();
        println!(
            "{}: {} turns, {} items ({tools} tool calls), {} KB",
            path.display(),
            chat.turns.len(),
            chat.items(),
            chat.bytes() / 1_000
        );
    }
    Ok(())
}
