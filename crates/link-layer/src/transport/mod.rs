//! Transport helpers for gRPC services.

mod compress;
mod io;
mod memory;
mod pairing;
mod relay_tls;
mod single_io;
mod ssh;
mod tcp;
mod tls;

pub use compress::Compressed;
pub use io::{
    BoxedGrpcAuth, BoxedGrpcConnectInfo, BoxedGrpcIo, LowerPriority, PreTrustPairingReachability,
    TUNNEL_PRIORITY,
};
pub(crate) use memory::ShutdownIo;
#[cfg(test)]
pub use pairing::pairing_quic_client_config;
pub use pairing::{PairingQuic, pairing_quic_channel, pairing_quic_channel_through};
pub use relay_tls::{
    create_tls_acceptor, relay_quic_server_config, relay_quic_server_config_from_der,
};
pub use single_io::channel_from_single_io;
pub use ssh::{Asking, SshChildIo, SshStderr, spawn_ssh_add, spawn_ssh_relay, with_said};
pub use tcp::tcp_incoming;
use thiserror::Error;
pub use tls::{
    cloud_root_store, relay_quic_client_config_keeping, relay_quic_client_config_with_roots,
    tls_connect_stream,
};

pub type Result<T> = std::result::Result<T, TransportError>;

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Transport config error: {0}")]
    Config(String),
    #[error("the device takes no asks to pair from this address")]
    AsksNotTakenHere,
    #[error("the amux there is too old to be asked to pair")]
    TooOldToAsk,
}
