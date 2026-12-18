//! `forge`: lightweight REAPI v2 daemon for Buck2.
//!
//! Three runtime modes:
//! - `server` (`nova`): local disk CAS + AC with coherent LRU eviction and a
//!   Linux worker pool.
//! - `proxy` (dev Mac / Windows): local CAS + AC + host worker, forwarding
//!   `OSFamily == linux` actions outbound to `nova:50051` after syncing
//!   missing local inputs, with graceful offline behavior.
//! - `ci` (Blacksmith macOS / `windows-latest`): local ephemeral CAS + AC +
//!   host worker backed by S3-compatible object storage (Hetzner Object
//!   Storage) with zstd compression and runtime env passthrough.
//!
//! Plus `push-s3` for one-way `nova -> Hetzner S3` cache warming.

pub mod ac;
pub mod cas;
pub mod digest;
pub mod push;
pub mod s3;
pub mod service;
pub mod upstream;
pub mod worker;

pub mod proto {
    pub mod build {
        pub mod bazel {
            pub mod semver {
                #![allow(dead_code, clippy::all)]
                include!("proto/build.bazel.semver.rs");
            }
            pub mod remote {
                pub mod execution {
                    pub mod v2 {
                        #![allow(dead_code, clippy::all)]
                        include!("proto/build.bazel.remote.execution.v2.rs");
                    }
                }
            }
        }
    }
    pub mod google {
        pub mod rpc {
            #![allow(dead_code, clippy::all)]
            include!("proto/google.rpc.rs");
        }
        pub mod longrunning {
            #![allow(dead_code, clippy::all)]
            include!("proto/google.longrunning.rs");
        }
        pub mod bytestream {
            #![allow(dead_code, clippy::all)]
            include!("proto/google.bytestream.rs");
        }
    }

    pub use build::bazel::remote::execution::v2 as re;
    pub use build::bazel::semver;
    pub use google::{bytestream, longrunning, rpc};
}

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::{TcpListener, TcpStream};
use tonic::transport::Server;

use crate::service::{ReBackend, ReService};

/// Maps `std::env::consts::OS` to Buck2's `OSFamily` platform property.
pub fn host_os_family() -> &'static str {
    std::env::consts::OS
}

/// Maps `std::env::consts::ARCH` to Buck2's `cpu` platform property.
pub fn host_cpu() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        other => other,
    }
}

/// Default worker memory budget in KiB (75% of physical RAM, falling back to 12 GiB).
pub fn default_memory_kb() -> u64 {
    os::system::total_memory_bytes()
        .map(|b| (b.saturating_mul(3) / 4) / 1024)
        .unwrap_or(12 * 1024 * 1024)
}

/// Serves all 5 REAPI v2 gRPC services on an already-bound `TcpListener` until
/// `shutdown` completes.
pub async fn serve_with_shutdown(
    listener: TcpListener,
    backend: Arc<ReBackend>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), tonic::transport::Error> {
    let svc = ReService::new(backend);
    let incoming = incoming_from_listener(listener);
    Server::builder()
        .tcp_nodelay(true)
        .http2_keepalive_interval(Some(Duration::from_secs(30)))
        .http2_keepalive_timeout(Some(Duration::from_secs(10)))
        .max_concurrent_streams(1024)
        .initial_connection_window_size(16 * 1024 * 1024)
        .initial_stream_window_size(4 * 1024 * 1024)
        .add_service(svc.capabilities_server())
        .add_service(svc.cas_server())
        .add_service(svc.ac_server())
        .add_service(svc.execution_server())
        .add_service(svc.bytestream_server())
        .serve_with_incoming_shutdown(incoming, shutdown)
        .await
}

fn incoming_from_listener(
    listener: TcpListener,
) -> impl futures_util::Stream<Item = std::io::Result<TcpStream>> {
    futures_util::stream::unfold(listener, |listener| async move {
        match listener.accept().await {
            Ok((stream, _)) => {
                let _ = stream.set_nodelay(true);
                Some((Ok(stream), listener))
            }
            Err(err) => Some((Err(err), listener)),
        }
    })
}
