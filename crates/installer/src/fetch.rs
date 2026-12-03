//! Fetching a release: a channel's manifest, believed only once its
//! signature verifies, and a build it names, kept only once its size and
//! hash are the manifest's. A client installing amux, the Mac app updating
//! itself and the daemon's supervisor updating amux all fetch through here,
//! so a download is checked the same way whoever makes it.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest as _, Sha256};
use tokio::io::AsyncWriteExt as _;

/// The most a channel manifest may be: a few entries of a few hundred
/// bytes each, with room to spare. A server that answers with more is not
/// serving a manifest, whatever it says, and is not buffered.
pub const MANIFEST_LIMIT: u64 = 1 << 20;
/// The most a build may be, whatever its manifest says: amux is tens of
/// megabytes, the Mac app's zip more. The manifest's signed size bounds
/// what is downloaded; this bounds what a manifest may ask for, against a
/// mistake of our own.
pub const ARTIFACT_LIMIT: u64 = 512 << 20;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("reading {url}: {error}")]
    Fetch { url: String, error: reqwest::Error },
    #[error("{url} is not a release manifest: {error}")]
    Manifest {
        url: String,
        error: serde_json::Error,
    },
    #[error("{url} is larger than {limit} bytes")]
    TooLarge { url: String, limit: u64 },
    #[error("writing {}: {error}", path.display())]
    Write { path: PathBuf, error: io::Error },
    #[error(transparent)]
    Verify(#[from] release::VerifyError),
}

/// A client for one feed and the artifacts it names.
pub fn client(url: &str) -> Result<reqwest::Client, Error> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(15 * 60))
        .build()
        .map_err(fetch(url))
}

/// The channel's manifest at `url`, at most [`MANIFEST_LIMIT`] bytes,
/// believed only once it is for `channel` and its signature verifies
/// against one of `keys`.
pub async fn manifest(
    client: &reqwest::Client,
    url: &str,
    channel: &str,
    keys: &[[u8; 32]],
) -> Result<release::Manifest, Error> {
    let response = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(fetch(url))?;
    let body = read_bounded(response, MANIFEST_LIMIT, url).await?;
    let manifest: release::Manifest =
        serde_json::from_slice(&body).map_err(|error| Error::Manifest {
            url: url.to_owned(),
            error,
        })?;
    release::verify_manifest(&manifest, channel, keys)?;
    Ok(manifest)
}

/// Reads a body of at most `limit` bytes; one declared or streamed longer
/// is refused before it is held whole.
async fn read_bounded(
    mut response: reqwest::Response,
    limit: u64,
    url: &str,
) -> Result<Vec<u8>, Error> {
    let too_large = || Error::TooLarge {
        url: url.to_owned(),
        limit,
    };
    if response
        .content_length()
        .is_some_and(|length| length > limit)
    {
        return Err(too_large());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(fetch(url))? {
        if body.len() as u64 + chunk.len() as u64 > limit {
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Downloads `build` to `path`, writing no more than its signed size and
/// keeping it only once its size and hash are the manifest's: on any
/// failure nothing is left at `path`. `on_received` hears the bytes
/// received so far after each chunk.
pub async fn artifact(
    client: &reqwest::Client,
    build: &release::Release,
    path: &Path,
    mut on_received: impl FnMut(u64),
) -> Result<(), Error> {
    if build.size > ARTIFACT_LIMIT {
        return Err(Error::TooLarge {
            url: build.url.clone(),
            limit: ARTIFACT_LIMIT,
        });
    }
    let written = |error| Error::Write {
        path: path.to_owned(),
        error,
    };
    let fetched = async {
        let mut response = client
            .get(&build.url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(fetch(&build.url))?;
        let mut file = tokio::fs::File::create(path).await.map_err(written)?;
        let mut hash = Sha256::new();
        let mut received = 0u64;
        while let Some(chunk) = response.chunk().await.map_err(fetch(&build.url))? {
            received += chunk.len() as u64;
            // The signed size is the most that is written: a server sending
            // more is not sending the build.
            if received > build.size {
                return Err(release::VerifyError::Size {
                    expected: build.size,
                    actual: received,
                }
                .into());
            }
            hash.update(&chunk);
            file.write_all(&chunk).await.map_err(written)?;
            on_received(received);
        }
        file.sync_all().await.map_err(written)?;
        release::verify_artifact(build, &release::sha256_hex(&hash.finalize()), received)?;
        Ok(())
    }
    .await;
    if fetched.is_err() {
        let _ = std::fs::remove_file(path);
    }
    fetched
}

fn fetch(url: &str) -> impl FnOnce(reqwest::Error) -> Error {
    let url = url.to_owned();
    move |error| Error::Fetch { url, error }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Serves one response to one connection.
    async fn serve(head: &'static str, body: Vec<u8>) -> String {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            let _ = tokio::io::AsyncReadExt::read(&mut socket, &mut request).await;
            socket.write_all(head.as_bytes()).await.unwrap();
            socket.write_all(&body).await.unwrap();
            let _ = socket.shutdown().await;
        });
        url
    }

    async fn get(url: &str) -> reqwest::Response {
        reqwest::Client::new().get(url).send().await.unwrap()
    }

    #[tokio::test]
    async fn a_body_declared_over_the_limit_is_refused_unread() {
        let url = serve(
            "HTTP/1.1 200 OK\r\nContent-Length: 2048\r\n\r\n",
            vec![b'x'; 2048],
        )
        .await;
        let error = read_bounded(get(&url).await, 1024, &url).await.unwrap_err();
        assert!(
            matches!(error, Error::TooLarge { limit: 1024, .. }),
            "{error}"
        );
    }

    #[tokio::test]
    async fn a_body_streamed_past_the_limit_is_refused() {
        let chunk = |bytes: &[u8]| {
            let mut out = format!("{:x}\r\n", bytes.len()).into_bytes();
            out.extend_from_slice(bytes);
            out.extend_from_slice(b"\r\n");
            out
        };
        let mut body = chunk(&[b'x'; 700]);
        body.extend(chunk(&[b'x'; 700]));
        body.extend(b"0\r\n\r\n");
        let url = serve(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n",
            body,
        )
        .await;
        let error = read_bounded(get(&url).await, 1024, &url).await.unwrap_err();
        assert!(matches!(error, Error::TooLarge { .. }), "{error}");
    }
}
