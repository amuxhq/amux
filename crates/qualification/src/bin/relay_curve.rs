//! Measures the relay's scaling curve on this machine and prints it.
//! `--baseline` records it as this machine's baseline; `--compare` judges
//! it against that baseline and fails outside the noise bands. Hosts link
//! over TLS on TCP, or over QUIC on UDP with `--udp`, each carrier with a
//! baseline of its own.

use anyhow::{Context, Result, bail};
use qualification::perf::Machine;
use qualification::perf::relay::{self, Carrier, Curve, CurveOptions};
use qualification::perf::warmer::{CLUSTER_WARMER_ARG, ClusterWarmer, run_cluster_warmer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Print,
    Baseline,
    Compare,
}

fn main() -> Result<()> {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    if arguments.as_slice() == [CLUSTER_WARMER_ARG] {
        return run_cluster_warmer();
    }
    if cfg!(debug_assertions) {
        bail!("the relay curve must run with the release profile");
    }
    let mut arguments = arguments.iter().map(String::as_str).collect::<Vec<_>>();
    let carrier = match arguments.iter().position(|argument| *argument == "--udp") {
        Some(at) => {
            arguments.remove(at);
            Carrier::QuicOverUdp
        }
        None => Carrier::TlsOverTcp,
    };
    let mut options = CurveOptions::full(carrier);
    let levels = taken(&mut arguments, "--levels")?;
    let rounds = taken(&mut arguments, "--rounds")?;
    let chosen = levels.is_some() || rounds.is_some();
    if let Some(levels) = levels {
        options.levels = levels
            .split(',')
            .map(|level| level.parse().context("--levels takes numbers"))
            .collect::<Result<_>>()?;
    }
    if let Some(rounds) = rounds {
        options.rounds = rounds.parse().context("--rounds takes a number")?;
    }
    let mode = match arguments.as_slice() {
        [] => Mode::Print,
        ["--baseline"] => Mode::Baseline,
        ["--compare"] => Mode::Compare,
        _ => {
            bail!("the relay curve accepts --udp, --levels, --rounds, and --baseline or --compare")
        }
    };
    if chosen && mode != Mode::Print {
        bail!("a baseline is recorded and judged at the levels and rounds every run uses");
    }
    // Only a baseline needs an enrolled machine.
    let machine = match mode {
        Mode::Print => Machine::observed()?,
        Mode::Baseline | Mode::Compare => Machine::detect()?,
    };
    let path = Curve::baseline_path(&machine, carrier);
    let baseline = match mode {
        Mode::Compare => Some(Curve::read(&path)?),
        Mode::Print | Mode::Baseline => None,
    };
    raise_open_files()?;

    let relay_runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("relay")
        .build()
        .context("start the relay's runtime")?;
    let mut warmer = ClusterWarmer::start()?;
    let curve = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("hosts")
        .build()
        .context("start the hosts' runtime")?
        .block_on(relay::run(&machine, &options, relay_runtime.handle()));
    let stopped = warmer.stop();
    let curve = curve?;
    stopped?;

    curve.print();
    match mode {
        Mode::Print => {}
        Mode::Baseline => {
            curve.write(&path)?;
            println!("baseline: wrote {}", path.display());
        }
        Mode::Compare => {
            let baseline = baseline.expect("read above");
            println!(
                "baseline: {} · load average then {:.2} {:.2} {:.2}",
                path.display(),
                baseline.load_before[0],
                baseline.load_before[1],
                baseline.load_before[2]
            );
            let judgements = relay::compare(&curve, &baseline)?;
            relay::print_judgements(&judgements);
            if judgements.iter().any(|judgement| !judgement.passed) {
                bail!("the relay curve fell outside its noise band against the baseline");
            }
            println!("verdict: PASS, within noise of the baseline");
        }
    }
    Ok(())
}

/// Takes `name` and the value after it out of `arguments`.
fn taken<'a>(arguments: &mut Vec<&'a str>, name: &str) -> Result<Option<&'a str>> {
    let Some(at) = arguments.iter().position(|argument| *argument == name) else {
        return Ok(None);
    };
    if at + 1 >= arguments.len() {
        bail!("{name} takes a value");
    }
    arguments.remove(at);
    Ok(Some(arguments.remove(at)))
}

/// A thousand hosts and the relay's side of each hold two thousand
/// sockets; a shell's default allowance is a few hundred.
fn raise_open_files() -> Result<()> {
    const WANTED: u64 = 8_192;
    if let Some(allowed) = qualification::platform::raise_open_files(WANTED)?
        && allowed < WANTED
    {
        bail!("the relay curve needs {WANTED} open files and this shell allows {allowed}");
    }
    Ok(())
}
