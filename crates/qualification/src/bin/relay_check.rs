//! `relay-check HOST PORT`, with a relay token on standard input: links to the
//! relay as a host does, once over QUIC and once over TCP, and says how long
//! each took. It fails unless the relay admits the token on both.
//!
//! A relay can be up, listening and useless: its name or port may not be the
//! one tokens are signed for, or it may not reach the account service's keys.
//! Only a token it admits shows otherwise (docs/CLOUD.md, "Checking a relay").

use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use node::harness::{RelayHost, relay_quic_client_config_with_roots};

const PATIENCE: Duration = Duration::from_secs(10);
/// Past the end of the check: the link is dropped before it matters.
const TOKEN_LIFE: Duration = Duration::from_secs(300);

#[tokio::main]
async fn main() -> Result<ExitCode> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [host, port] = arguments.as_slice() else {
        eprintln!("usage: relay-check HOST PORT < TOKEN");
        return Ok(ExitCode::from(2));
    };
    let port: u16 = port.parse()?;
    let token = std::io::read_to_string(std::io::stdin())?.trim().to_owned();
    let address = tokio::net::lookup_host((host.as_str(), port))
        .await?
        .next()
        .with_context(|| format!("{host} has no address"))?;

    let mut code = ExitCode::SUCCESS;
    for carrier in ["QUIC", "TCP"] {
        let started = Instant::now();
        let link = async {
            match carrier {
                "QUIC" => over_quic(host, address, &token).await,
                _ => over_tcp(host, port, &token).await,
            }
        };
        let linked = tokio::time::timeout(PATIENCE, link)
            .await
            .unwrap_or_else(|_| Err(anyhow::anyhow!("no answer in {PATIENCE:?}")));
        match linked {
            Ok(()) => println!("{carrier}: admitted in {:.0?}", started.elapsed()),
            Err(error) => {
                println!("{carrier}: {error:#}");
                code = ExitCode::FAILURE;
            }
        }
    }
    Ok(code)
}

async fn over_quic(host: &str, address: SocketAddr, token: &str) -> Result<()> {
    let quic = relay_quic_client_config_with_roots(link_layer::transport::cloud_root_store()?)?;
    let expires_at = SystemTime::now() + TOKEN_LIFE;
    RelayHost::connect_udp(address, quic, host, token.to_owned(), expires_at).await?;
    Ok(())
}

async fn over_tcp(host: &str, port: u16, token: &str) -> Result<()> {
    let quic = relay_quic_client_config_with_roots(link_layer::transport::cloud_root_store()?)?;
    let stream = link_layer::transport::tls_connect_stream(host, port).await?;
    let expires_at = SystemTime::now() + TOKEN_LIFE;
    RelayHost::connect(stream, quic, host, token.to_owned(), expires_at).await?;
    Ok(())
}
