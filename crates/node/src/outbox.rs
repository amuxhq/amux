//! The two outboxes the daemon drains: deliveries, which tell a parent a
//! turn of its child's ended or the child's incarnation exited, and
//! notifications, which push what an agent wants to the person's devices.
//!
//! The daemon core drains both outboxes: it hands each deliveries row to
//! the parent and asks for each push as a job. What is here is where the
//! push job hands its push, and a way to wait for a deliveries pass.

use std::future::Future;
use std::pin::Pin;

pub use daemon_core::DrainReport;
pub use daemon_core::payload::{Push, PushRecipient, Pushed};
use uuid::Uuid;
use wire::Said;

use crate::runtime::ProfileRuntime;
use crate::seal;

#[derive(Debug, thiserror::Error)]
#[error("sending a push: {0}")]
pub struct PushError(pub String);

pub type PushFuture<'a> = Pin<Box<dyn Future<Output = Result<(), PushError>> + Send + 'a>>;

/// The account service a push goes to, and the bearer it is sent with: a
/// signed-in profile's session token, or a sandbox's own token.
#[derive(Clone)]
pub struct PushCloud {
    pub url: String,
    pub token: String,
}

/// Where pushes go. The daemon never talks to a push service or holds a
/// device token. `cloud` is None for a profile with no signed-in account:
/// there is nobody to push to, now or on a retry.
pub trait PushSender: Send + Sync + 'static {
    fn send<'a>(&'a self, push: &'a Push, cloud: Option<PushCloud>) -> PushFuture<'a>;
}

/// Sends nothing: what a host that runs no agents starts with, having
/// nothing to say.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopSender;

impl PushSender for NoopSender {
    fn send<'a>(&'a self, push: &'a Push, _cloud: Option<PushCloud>) -> PushFuture<'a> {
        tracing::debug!(revision = push.revision, "a push with nowhere to go");
        Box::pin(async { Ok(()) })
    }
}

/// How long a push may take. Past it the send fails and is tried again: the
/// row stays marked as being sent until a send ends, so one that hung on a
/// sleeping network would never be retried.
const SEND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Seals each push to every host that wants it and posts them to the
/// account's endpoint, which finds each host's device and calls its platform
/// push service. The endpoint sees only which host gets what ciphertext.
#[derive(Clone, Debug)]
pub struct HttpSender {
    client: reqwest::Client,
}

impl HttpSender {
    pub fn new() -> Self {
        Self {
            client: tls::https()
                .timeout(SEND_TIMEOUT)
                .build()
                .expect("an HTTPS client with these settings builds"),
        }
    }
}

impl Default for HttpSender {
    fn default() -> Self {
        Self::new()
    }
}

/// What a request needs beyond the sealed copies: an id that stays the same
/// across retries, so the push service replaces rather than repeats, and that
/// says nothing of the agent.
fn push_id(push: &Push) -> String {
    let mut named = push.agent_id.clone();
    named.extend_from_slice(&push.revision.to_be_bytes());
    if let Pushed::Sandbox {
        about,
        said: Said::SandboxStopped { why, .. },
    } = &push.what
    {
        named.clone_from(about);
        named.push(*why as u8);
    }
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &named);
    digest.as_ref()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn request_body(push: &Push) -> Result<serde_json::Value, PushError> {
    let recipients = push
        .recipients
        .iter()
        .map(|recipient| {
            let host_id = Uuid::from_slice(&recipient.host_id)
                .map_err(|error| PushError(error.to_string()))?;
            let sealed = seal::seal_push(push, &recipient.push_key)
                .map_err(|error| PushError(error.to_string()))?;
            Ok(serde_json::json!({ "host_id": host_id.to_string(), "sealed": sealed }))
        })
        .collect::<Result<Vec<_>, PushError>>()?;
    Ok(serde_json::json!({ "id": push_id(push), "recipients": recipients }))
}

impl PushSender for HttpSender {
    fn send<'a>(&'a self, push: &'a Push, cloud: Option<PushCloud>) -> PushFuture<'a> {
        Box::pin(async move {
            let Some(cloud) = cloud else {
                return Ok(());
            };
            let response = self
                .client
                .post(format!("{}/api/push", cloud.url.trim_end_matches('/')))
                .bearer_auth(&cloud.token)
                .json(&request_body(push)?)
                .send()
                .await
                .map_err(|error| PushError(error.to_string()))?;
            let status = response.status();
            // A refused token may be a sign-out under way: the retry asks
            // the profile for its token again.
            if status == reqwest::StatusCode::UNAUTHORIZED {
                return Err(PushError("the endpoint refused the token".to_owned()));
            }
            if status.is_server_error() {
                return Err(PushError(format!("the endpoint answered {status}")));
            }
            // Any other refusal, such as an account without Pro, says the
            // same on every retry.
            if !status.is_success() {
                tracing::info!(%status, "the endpoint declined a push");
            }
            Ok(())
        })
    }
}

impl ProfileRuntime {
    /// What a pass over the deliveries outbox delivered, dropped as stale
    /// and kept: the pass under way, else one begun now. The core runs one
    /// whenever a row may have become deliverable; tests call it too.
    pub async fn drain_deliveries(&self) -> DrainReport {
        self.driver().drain().await
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;
    use wire::SandboxStop;

    use super::*;

    /// Answers one request with `status` and hands back what it was sent.
    async fn serve_once(status: u16) -> (String, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let serving = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut read = Vec::new();
            let mut buffer = [0; 8192];
            loop {
                let count = stream.read(&mut buffer).await.unwrap();
                read.extend_from_slice(&buffer[..count]);
                let text = String::from_utf8_lossy(&read);
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let length = head
                    .lines()
                    .find_map(|line| {
                        line.to_lowercase()
                            .strip_prefix("content-length: ")?
                            .parse()
                            .ok()
                    })
                    .unwrap_or(0_usize);
                if body.len() >= length {
                    break;
                }
            }
            let answer = format!("HTTP/1.1 {status} X\r\ncontent-length: 0\r\n\r\n");
            stream.write_all(answer.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&read).into_owned()
        });
        (url, serving)
    }

    fn push() -> Push {
        Push {
            host_id: vec![1; 16],
            agent_id: vec![2; 16],
            revision: 3,
            name: "asker".to_owned(),
            what: Pushed::Said(Said::Failed {
                message: "stopped".to_owned(),
            }),
            recipients: vec![PushRecipient {
                host_id: vec![4; 16],
                push_key: push_key(),
            }],
        }
    }

    #[test]
    fn two_devices_name_a_stopped_sandbox_alike_whichever_agent_waited() {
        let stopped = |agent: u8, about: u8, why| {
            let runs_on = "boat".to_owned();
            push_id(&Push {
                agent_id: vec![agent; 16],
                what: Pushed::Sandbox {
                    about: vec![about; 16],
                    said: Said::SandboxStopped { runs_on, why },
                },
                ..push()
            })
        };
        let one = stopped(1, 9, SandboxStop::Key);
        assert_eq!(one, stopped(2, 9, SandboxStop::Key));
        assert_ne!(one, stopped(1, 8, SandboxStop::Key));
        assert_ne!(one, stopped(1, 9, SandboxStop::Plan));
    }

    fn push_key() -> Vec<u8> {
        use hpke::{Kem as _, Serializable as _};
        let (_, public) = hpke::kem::X25519HkdfSha256::gen_keypair();
        public.to_bytes().to_vec()
    }

    fn cloud(url: String) -> Option<PushCloud> {
        Some(PushCloud {
            url,
            token: "the-token".to_owned(),
        })
    }

    #[tokio::test]
    async fn a_push_posts_one_sealed_copy_per_recipient_with_the_accounts_token() {
        let (url, serving) = serve_once(202).await;
        let push = push();
        HttpSender::new().send(&push, cloud(url)).await.unwrap();
        let request = serving.await.unwrap();
        assert!(request.starts_with("POST /api/push "), "{request}");
        assert!(
            request
                .to_lowercase()
                .contains("authorization: bearer the-token")
        );
        let body: serde_json::Value =
            serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(body["id"], push_id(&push));
        assert_eq!(body["id"].as_str().unwrap().len(), 32);
        let recipients = body["recipients"].as_array().unwrap();
        assert_eq!(recipients.len(), 1);
        assert_eq!(
            recipients[0]["host_id"],
            "04040404-0404-0404-0404-040404040404"
        );
        assert!(!request.contains("stopped"), "the text is sealed");
    }

    #[tokio::test]
    async fn a_server_failure_is_retried_and_a_refusal_is_final() {
        let sender = HttpSender::new();
        let (url, serving) = serve_once(503).await;
        assert!(sender.send(&push(), cloud(url)).await.is_err());
        serving.await.unwrap();
        let (url, serving) = serve_once(403).await;
        assert!(sender.send(&push(), cloud(url)).await.is_ok());
        serving.await.unwrap();
    }

    #[tokio::test]
    async fn a_refused_token_fails_the_push_to_be_retried() {
        let (url, serving) = serve_once(401).await;
        assert!(HttpSender::new().send(&push(), cloud(url)).await.is_err());
        serving.await.unwrap();
    }

    #[tokio::test]
    async fn signed_out_there_is_nobody_to_push_to() {
        assert!(HttpSender::new().send(&push(), None).await.is_ok());
    }
}
