//! Serves a relay for a load test, or drives hosts against one another
//! process serves: `serve FILE [--bind ADDR]`, and `drive FILE --hosts N`
//! with `--idle`, `--bulk` or `--rate BYTES_PER_S [--message BYTES]`, and
//! `--heavy N` for N of them to send in bulk as well; `--within SECONDS` instead
//! dials them all in that time and drives nothing.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use qualification::perf::relay::Carrier;
use qualification::perf::relay_load::{Drive, Load, arrive, drive, serve};

fn main() -> Result<()> {
    if cfg!(debug_assertions) {
        bail!("a load test must run with the release profile");
    }
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();
    let mut arguments = std::env::args().skip(1).collect::<Vec<_>>();
    let mut flag = |name: &str| {
        let at = arguments.iter().position(|argument| argument == name);
        at.map(|at| arguments.remove(at)).is_some()
    };
    let (tcp, idle, bulk) = (flag("--tcp"), flag("--idle"), flag("--bulk"));
    let mut value = |name: &str| -> Result<Option<String>> {
        let Some(at) = arguments.iter().position(|argument| argument == name) else {
            return Ok(None);
        };
        if at + 1 >= arguments.len() {
            bail!("{name} takes a value");
        }
        arguments.remove(at);
        Ok(Some(arguments.remove(at)))
    };
    let bind = value("--bind")?.unwrap_or_else(|| "127.0.0.1:0".to_owned());
    let number = |text: Option<String>, otherwise: u64| -> Result<u64> {
        text.map_or(Ok(otherwise), |text| {
            text.parse().with_context(|| format!("{text} is no number"))
        })
    };
    let hosts = number(value("--hosts")?, 100)? as usize;
    let sending = number(value("--sending")?, hosts as u64)? as usize;
    let heavy = number(value("--heavy")?, 0)? as usize;
    let within = value("--within")?
        .map(|text| text.parse::<f64>().map(Duration::from_secs_f64))
        .transpose()?;
    let rate = number(value("--rate")?, 20_000)?;
    let message = number(value("--message")?, 1_000)? as usize;
    let warm_up = Duration::from_secs(number(value("--warm-up")?, 2)?);
    let window = Duration::from_secs(number(value("--window")?, 5)?);
    qualification::platform::raise_open_files(65_536)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    match arguments
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["serve", file] => runtime.block_on(serve(bind.parse()?, Path::new(file))),
        ["drive", file] => {
            if message < 8 {
                bail!("a message holds its eight-byte stamp");
            }
            let carrier = if tcp {
                Carrier::TlsOverTcp
            } else {
                Carrier::QuicOverUdp
            };
            if let Some(within) = within {
                let arrived = runtime.block_on(arrive(Path::new(file), carrier, hosts, within))?;
                println!("arrived {}", serde_json::to_string(&arrived)?);
                std::process::exit(0)
            }
            let load = Load {
                carrier,
                hosts,
                sending,
                heavy,
                drive: match (idle, bulk) {
                    (true, _) => Drive::Idle,
                    (_, true) => Drive::Bulk,
                    _ => Drive::Paced { rate, message },
                },
                warm_up,
                window,
            };
            let seen = runtime.block_on(drive(Path::new(file), &load))?;
            println!("seen {}", serde_json::to_string(&seen)?);
            // The hosts go with the process: closing thousands of links one
            // by one measures nothing.
            std::process::exit(0)
        }
        other => bail!("relay-load serves or drives, and was given {other:?}"),
    }
}
