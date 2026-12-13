//! What the two ends of an SSH session say to each other while one adds the
//! other, and the stdio relay `amux internal ssh-link` runs.
//!
//! SSH authenticated both machines, so there is no number to compare: the
//! ends trade identities and what else the pairing needs (`SshReady`,
//! `SshAdopt`, `SshStep`), each message behind its length.

use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

const FRAME_MAX_BYTES: usize = 16 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum SshError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("protobuf decode error: {0}")]
    Decode(#[from] prost::DecodeError),
    #[error("a message of {actual} bytes is longer than the {FRAME_MAX_BYTES} allowed")]
    TooLong { actual: usize },
}

/// This process's stdin and stdout as one stream: what SSH gives the
/// command it runs.
pub fn ssh_stdio() -> impl AsyncRead + AsyncWrite + Unpin {
    tokio::io::join(tokio::io::stdin(), tokio::io::stdout())
}

pub async fn write_message(
    io: &mut (impl AsyncWrite + Unpin),
    message: &impl prost::Message,
) -> Result<(), SshError> {
    let frame = message.encode_to_vec();
    if frame.len() > FRAME_MAX_BYTES {
        return Err(SshError::TooLong {
            actual: frame.len(),
        });
    }
    io.write_all(&(frame.len() as u32).to_be_bytes()).await?;
    io.write_all(&frame).await?;
    io.flush().await?;
    Ok(())
}

pub async fn read_message<M: prost::Message + Default>(
    io: &mut (impl AsyncRead + Unpin),
) -> Result<M, SshError> {
    let len = io.read_u32().await? as usize;
    if len > FRAME_MAX_BYTES {
        return Err(SshError::TooLong { actual: len });
    }
    let mut frame = vec![0_u8; len];
    io.read_exact(&mut frame).await?;
    Ok(M::decode(frame.as_slice())?)
}

/// Joins stdin and stdout to the link socket at `socket_path`, carrying a
/// peer's link: the far end's half of an SSH link, which a Windows host
/// never is (it binds no link socket, and its far end would need `sh`).
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows far end
pub async fn relay_stdio_to_unix_socket<P>(socket_path: P) -> Result<(), SshError>
where
    P: AsRef<std::path::Path>,
{
    let mut stdio = ssh_stdio();
    // Through the short link a long path is bound under, as the listener
    // bound it.
    let mut socket = agent_dir::local_socket::connect(socket_path.as_ref()).await?;
    tokio::io::copy_bidirectional(&mut stdio, &mut socket).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_message_crosses_behind_its_length() {
        let (mut near, mut far) = tokio::io::duplex(64 * 1024);
        let identity = wire::PairingIdentity {
            host_id: vec![7; 16],
            pubkey: vec![1; 1952],
            name: "laptop".into(),
            platform: 0,
        };
        write_message(&mut near, &identity).await.unwrap();
        assert_eq!(
            read_message::<wire::PairingIdentity>(&mut far)
                .await
                .unwrap(),
            identity
        );
    }

    #[tokio::test]
    async fn an_oversized_message_is_refused_before_it_is_buffered() {
        let (mut writer, mut reader) = tokio::io::duplex(64);
        writer.write_u32(FRAME_MAX_BYTES as u32 + 1).await.unwrap();
        assert!(matches!(
            read_message::<wire::PairingIdentity>(&mut reader).await,
            Err(SshError::TooLong { .. })
        ));
    }
}
