//! `forge` CLI entrypoint.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use clap::{Args, Parser, Subcommand};
use forge::ac::LocalAc;
use forge::cas::LocalCas;
use forge::push::{PushFilter, push_to_s3};
use forge::s3::{S3Config, S3Store};
use forge::service::{ReBackend, RemoteBacking};
use forge::upstream::UpstreamClient;
use forge::worker::{LocalWorker, WorkerConfig};
use forge::{default_memory_kb, host_cpu, host_os_family, serve_with_shutdown};
use tokio::net::TcpListener;

const GIB: u64 = 1024 * 1024 * 1024;

#[derive(Parser, Debug)]
#[command(name = "forge", about = "Lightweight REAPI v2 daemon for Buck2")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Standalone REAPI v2 server + local worker (for `nova`).
    Server {
        #[command(flatten)]
        common: DaemonArgs,
    },
    /// Dev workstation proxy: local host worker + outbound gRPC forwarding to `nova`.
    Proxy {
        #[command(flatten)]
        common: DaemonArgs,
        /// Upstream REAPI v2 gRPC URI (e.g. `http://nova:50051`).
        #[arg(long)]
        upstream: Option<String>,
        /// REAPI instance name on the upstream server.
        #[arg(long, default_value = "main")]
        upstream_instance: String,
        /// OSFamily forwarded to upstream (`linux`).
        #[arg(long, default_value = "linux")]
        upstream_os: String,
        /// Maximum concurrent upstream gRPC calls.
        #[arg(long, default_value_t = 64)]
        upstream_concurrency: usize,
    },
    /// CI runner daemon: ephemeral local disk cache + host worker backed by S3.
    Ci {
        #[command(flatten)]
        common: DaemonArgs,
        #[command(flatten)]
        s3: S3Args,
    },
    /// One-way push of AC entries and their CAS closure from a local store to S3.
    PushS3 {
        /// Path to the `forge server` data directory.
        #[arg(long)]
        data_dir: PathBuf,
        /// Push AC entries modified/hit at or after this Unix epoch timestamp (seconds).
        #[arg(long, conflicts_with_all = ["all", "ac_digest"])]
        since: Option<u64>,
        /// Push specific AC digest(s) (`<hash>` or `<hash>/<size>`).
        #[arg(long, conflicts_with_all = ["all", "since"])]
        ac_digest: Vec<String>,
        /// Push every complete AC entry in the store.
        #[arg(long)]
        all: bool,
        #[command(flatten)]
        s3: S3Args,
    },
}

#[derive(Args, Debug)]
struct DaemonArgs {
    /// Listen address (`127.0.0.1:50051` or `127.0.0.1:0` for ephemeral port).
    #[arg(long, default_value = "127.0.0.1:50051")]
    listen: SocketAddr,
    /// Optional file where the bound listen port is written once ready.
    #[arg(long)]
    port_file: Option<PathBuf>,
    /// Directory for `cas/`, `ac/`, and `work/`.
    #[arg(long)]
    data_dir: PathBuf,
    /// Maximum CAS size in GiB before LRU eviction (0 = unlimited).
    #[arg(long, default_value_t = 80)]
    cas_gib: u64,
    /// Maximum AC size in GiB before LRU eviction (0 = unlimited).
    #[arg(long, default_value_t = 4)]
    ac_gib: u64,
    /// Number of CPU slots advertised by the local worker.
    #[arg(long)]
    cores: Option<u32>,
    /// Memory budget in KiB advertised by the local worker.
    #[arg(long)]
    memory_kb: Option<u64>,
    /// Override OSFamily advertised by the local worker.
    #[arg(long)]
    os_family: Option<String>,
    /// Override cpu property advertised by the local worker.
    #[arg(long)]
    cpu: Option<String>,
    /// Maximum single-action timeout in seconds.
    #[arg(long, default_value_t = 3600)]
    max_timeout_secs: u64,
    /// Optional wrapper program prepended to every executed action (e.g. `taskpolicy -b`).
    #[arg(long)]
    entrypoint: Option<PathBuf>,
    /// Static `KEY=VALUE` environment variable injected into actions.
    #[arg(long = "env")]
    envs: Vec<String>,
    /// Environment variable name copied from `forge`'s own startup environment.
    #[arg(long = "pass-env")]
    pass_envs: Vec<String>,
    /// Dynamic runtime env file (`KEY=VALUE` lines or JSON object) re-read per action.
    #[arg(long)]
    env_file: Option<PathBuf>,
}

#[derive(Args, Debug)]
struct S3Args {
    /// S3-compatible endpoint URL (e.g. `https://fsn1.your-objectstorage.com`).
    #[arg(long, env = "FORGE_S3_ENDPOINT")]
    s3_endpoint: String,
    /// S3 bucket name.
    #[arg(long, env = "FORGE_S3_BUCKET")]
    s3_bucket: String,
    /// S3 region (`fsn1`, `nbg1`, `us-east-1`, ...).
    #[arg(long, env = "FORGE_S3_REGION", default_value = "fsn1")]
    s3_region: String,
    /// S3 access key ID.
    #[arg(long, env = "FORGE_S3_ACCESS_KEY")]
    s3_access_key: String,
    /// S3 secret access key.
    #[arg(long, env = "FORGE_S3_SECRET_KEY")]
    s3_secret_key: String,
    /// Optional object key prefix.
    #[arg(long, env = "FORGE_S3_PREFIX", default_value = "")]
    s3_prefix: String,
    /// Per-request HTTP timeout in seconds.
    #[arg(long, env = "FORGE_S3_TIMEOUT_SECS", default_value_t = 300)]
    s3_timeout_secs: u64,
    /// Maximum concurrent S3 HTTP requests.
    #[arg(long, env = "FORGE_S3_CONCURRENCY", default_value_t = 16)]
    s3_concurrency: usize,
}

impl S3Args {
    fn into_config(self) -> S3Config {
        S3Config {
            endpoint: self.s3_endpoint,
            bucket: self.s3_bucket,
            region: self.s3_region,
            access_key: self.s3_access_key,
            secret_key: self.s3_secret_key,
            prefix: self.s3_prefix,
            timeout: Duration::from_secs(self.s3_timeout_secs),
            max_concurrency: self.s3_concurrency,
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    os::process::harden_start();
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_target(false)
        .compact()
        .init();

    // macOS launchd defaults to 256 open files; raise early so concurrent gRPC
    // streams, CAS I/O, and parallel build workers never hit EMFILE.
    match os::system::raise_open_files(65_536) {
        Ok(Some(limit)) => tracing::debug!("RLIMIT_NOFILE soft limit: {limit}"),
        Ok(None) => {}
        Err(err) => tracing::warn!("could not raise open-file limit: {err}"),
    }

    let cli = Cli::parse();
    match cli.command {
        Command::Server { common } => run_daemon(common, RemoteBacking::None).await,
        Command::Proxy {
            common,
            upstream,
            upstream_instance,
            upstream_os,
            upstream_concurrency,
        } => {
            let remote = match upstream {
                Some(uri) if !uri.is_empty() => {
                    let normalized = normalize_grpc_uri(&uri);
                    let client = UpstreamClient::connect_lazy(
                        &normalized,
                        upstream_instance,
                        upstream_os,
                        upstream_concurrency,
                    )?;
                    RemoteBacking::Upstream(client)
                }
                _ => RemoteBacking::None,
            };
            run_daemon(common, remote).await
        }
        Command::Ci { common, s3 } => {
            let store = S3Store::new(s3.into_config())?;
            run_daemon(common, RemoteBacking::S3(store)).await
        }
        Command::PushS3 {
            data_dir,
            since,
            ac_digest,
            all,
            s3,
        } => {
            let filter = if all {
                PushFilter::All
            } else if let Some(ts) = since {
                PushFilter::SinceEpoch(ts)
            } else if !ac_digest.is_empty() {
                PushFilter::Digests(ac_digest)
            } else {
                bail!("push-s3 requires one of --since, --ac-digest, or --all");
            };
            let store = S3Store::new(s3.into_config())?;
            let stats = push_to_s3(data_dir, filter, store).await?;
            println!(
                "push-s3: AC {}/{} uploaded ({} already in S3, {} incomplete), CAS {}/{} uploaded ({} already in S3), {:.2} MiB compressed",
                stats.ac_uploaded,
                stats.ac_considered,
                stats.ac_already_in_s3,
                stats.ac_skipped_incomplete,
                stats.cas_uploaded,
                stats.cas_total_referenced,
                stats.cas_already_in_s3,
                stats.compressed_bytes_uploaded as f64 / (1024.0 * 1024.0),
            );
            Ok(())
        }
    }
}

async fn run_daemon(args: DaemonArgs, remote: RemoteBacking) -> Result<()> {
    let cas = LocalCas::open(args.data_dir.clone(), args.cas_gib.saturating_mul(GIB))
        .context("open CAS")?;
    let ac = Arc::new(
        LocalAc::open(args.data_dir.clone(), args.ac_gib.saturating_mul(GIB)).context("open AC")?,
    );

    let os_family = args
        .os_family
        .unwrap_or_else(|| host_os_family().to_owned());
    let cpu = args.cpu.unwrap_or_else(|| host_cpu().to_owned());
    let cores = args.cores.unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map(|n| n.get() as u32)
            .unwrap_or(4)
    });
    let memory_kb = args.memory_kb.unwrap_or_else(default_memory_kb);

    let mut base_env = BTreeMap::new();
    for key in &args.pass_envs {
        if let Ok(val) = std::env::var(key) {
            base_env.insert(key.clone(), val);
        }
    }
    for pair in &args.envs {
        let (k, v) = pair
            .split_once('=')
            .with_context(|| format!("--env expects KEY=VALUE, got {pair:?}"))?;
        base_env.insert(k.to_owned(), v.to_owned());
    }

    let worker = LocalWorker::new(
        WorkerConfig {
            worker_name: format!("forge-{os_family}-{cpu}"),
            os_family: os_family.clone(),
            cpu: cpu.clone(),
            cores,
            memory_kb,
            work_dir: args.data_dir.join("work"),
            max_timeout: Duration::from_secs(args.max_timeout_secs),
            entrypoint: args.entrypoint,
            base_env,
            env_file: args.env_file,
        },
        Arc::clone(&cas),
    )
    .context("initialize local worker")?;

    let backend = ReBackend::new(cas, ac, worker, remote);
    let listener = TcpListener::bind(args.listen)
        .await
        .with_context(|| format!("bind {}", args.listen))?;
    let local_addr = listener.local_addr()?;
    if let Some(port_file) = args.port_file {
        if let Some(parent) = port_file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        os::fs::replace_atomically(&port_file, format!("{}\n", local_addr.port()).as_bytes())?;
    }
    tracing::info!(
        "forge listening on {local_addr} (OSFamily={os_family}, cpu={cpu}, cores={cores})"
    );

    let _ = os::signal::listen();
    serve_with_shutdown(listener, backend, shutdown_signal()).await?;
    os::signal::finished();
    Ok(())
}

fn normalize_grpc_uri(uri: &str) -> String {
    if let Some(rest) = uri.strip_prefix("grpc://") {
        format!("http://{rest}")
    } else if let Some(rest) = uri.strip_prefix("grpcs://") {
        format!("https://{rest}")
    } else {
        uri.to_owned()
    }
}

async fn shutdown_signal() {
    match os::signal::terminated().await {
        Ok(stop) => tracing::info!("forge shutting down ({stop:?})"),
        Err(err) => {
            tracing::warn!("signal handler unavailable ({err}); falling back to ctrl_c");
            let _ = tokio::signal::ctrl_c().await;
            tracing::info!("forge shutting down");
        }
    }
}
