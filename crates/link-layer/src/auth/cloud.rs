//! Cloud API client for amux.
//!
//! Fetches cloud routing connection details from the cloud API.

use std::time::Duration;

use futures_util::future::{join_all, select_ok};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::net::TcpStream;
use tokio::time::Instant;

/// How long the account service has to answer before the caller goes on
/// without it.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a relay has to answer to be timed: past this it is no choice for
/// a home.
const RELAY_TIMING_TIMEOUT: Duration = Duration::from_secs(2);
/// How many connections are made at once to time a relay, the first of them
/// counting. A home is settled once, and one lost packet adds a second to a
/// connection.
const RELAY_TIMINGS: usize = 3;

#[derive(Debug, Error)]
pub enum CloudError {
    #[error("Not signed in: `amux login` signs this profile in")]
    NotAuthenticated,
    #[error("Connection failed: {0}")]
    Connection(String),
    #[error("Authentication failed: {0}")]
    Auth(String),
}

/// Response from the cloud `/api/connect` endpoint.
#[derive(Debug, Deserialize)]
pub struct ApiConnectResult {
    host: String,
    port: u16,
    token: String,
    expires_at: Timestamp,
    tier: crate::Tier,
    /// The relays to time, while the account has no home relay.
    #[serde(default)]
    relays: Vec<RelayCandidate>,
}

#[derive(Debug, Deserialize)]
struct RelayCandidate {
    id: String,
    host: String,
    port: u16,
}

#[derive(Serialize)]
struct Measurements {
    relays: Vec<Measurement>,
}

#[derive(Serialize)]
struct Measurement {
    id: String,
    ms: f64,
}

#[derive(Debug, Clone)]
pub struct CloudRoutingConnectionDetails {
    pub host: String,
    pub port: u16,
    pub token: String,
    pub expires_at: Timestamp,
    pub tier: crate::Tier,
}

impl From<ApiConnectResult> for CloudRoutingConnectionDetails {
    fn from(result: ApiConnectResult) -> Self {
        Self {
            host: result.host,
            port: result.port,
            token: result.token,
            expires_at: result.expires_at,
            tier: result.tier,
        }
    }
}

/// Fetch connection details from the cloud API, presenting `token` as the
/// bearer: the profile's opaque session token, or a sandbox's own.
///
/// Shared by both initial connection and connection-JWT refresh. A 401
/// Unauthorized fails authentication at once: neither token is ever
/// refreshed, so only signing in again, or a new one, mends it.
///
/// An account with no home relay is answered with the relays there are. They
/// are timed, and what they took is sent back, which settles the home for
/// every device of the account. The first answer stands if that fails.
pub async fn fetch_routing_connection_details(
    cloud_url: &str,
    token: &str,
) -> std::result::Result<CloudRoutingConnectionDetails, CloudError> {
    let client = tls::https()
        .timeout(ANSWER_TIMEOUT)
        .build()
        .map_err(|error| CloudError::Connection(error.to_string()))?;
    let url = format!("{}/api/connect", cloud_url.trim_end_matches('/'));
    let answer = connect_result(client.get(&url).bearer_auth(token)).await?;
    if answer.relays.is_empty() {
        return Ok(answer.into());
    }

    let relays = time_relays(&answer.relays).await;
    if relays.is_empty() {
        return Ok(answer.into());
    }
    let settled = client
        .post(&url)
        .bearer_auth(token)
        .json(&Measurements { relays });
    match connect_result(settled).await {
        Ok(settled) => Ok(settled.into()),
        Err(error) => {
            tracing::warn!(%error, "the account's home relay was not settled; using the first answer");
            Ok(answer.into())
        }
    }
}

/// How long each relay takes to accept a connection, without those that did
/// not. TCP rather than QUIC: a network that drops UDP reaches the relay over
/// TCP, and both take the same path.
async fn time_relays(relays: &[RelayCandidate]) -> Vec<Measurement> {
    join_all(relays.iter().map(|relay| async move {
        // The name is looked up first, so a slow resolver is not counted
        // against the relay.
        let connect = async {
            let address = tokio::net::lookup_host((relay.host.as_str(), relay.port))
                .await?
                .next()
                .ok_or_else(|| std::io::Error::other("no address"))?;
            let started = Instant::now();
            select_ok((0..RELAY_TIMINGS).map(|_| Box::pin(TcpStream::connect(address)))).await?;
            Ok::<_, std::io::Error>(started.elapsed())
        };
        match tokio::time::timeout(RELAY_TIMING_TIMEOUT, connect).await {
            Ok(Ok(took)) => {
                tracing::info!(relay = %relay.id, ?took, "timed a relay");
                Some(Measurement {
                    id: relay.id.clone(),
                    ms: took.as_secs_f64() * 1000.0,
                })
            }
            Ok(Err(error)) => {
                tracing::info!(relay = %relay.id, %error, "a relay could not be timed");
                None
            }
            Err(_) => {
                tracing::info!(relay = %relay.id, "a relay did not answer in time");
                None
            }
        }
    }))
    .await
    .into_iter()
    .flatten()
    .collect()
}

async fn connect_result(
    request: reqwest::RequestBuilder,
) -> std::result::Result<ApiConnectResult, CloudError> {
    let response = request
        .send()
        .await
        .map_err(|error| CloudError::Connection(error.to_string()))?;

    let status = response.status();
    if status.is_success() {
        return response
            .json::<ApiConnectResult>()
            .await
            .map_err(|error| CloudError::Connection(error.to_string()));
    }

    let body = response.text().await.unwrap_or_default();
    Err(cloud_error_from_response(status, &body))
}

fn cloud_error_from_response(status: reqwest::StatusCode, body: &str) -> CloudError {
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return CloudError::Auth("invalid credentials".to_string());
    }

    // Only a 401 says the credentials are wrong. Anything else may be a
    // proxy, a firewall or a route that has moved, and it costs a retry at
    // the capped pace to find out; stopping would need a restart to undo.
    CloudError::Connection(format!("API returned {status}: {body}"))
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::task::JoinHandle;

    use super::*;

    #[test]
    fn connect_response_classification_distinguishes_terminal_failures() {
        assert!(matches!(
            cloud_error_from_response(reqwest::StatusCode::UNAUTHORIZED, ""),
            CloudError::Auth(_)
        ));
        assert!(matches!(
            cloud_error_from_response(reqwest::StatusCode::INTERNAL_SERVER_ERROR, "try again",),
            CloudError::Connection(_)
        ));

        for status in [
            reqwest::StatusCode::REQUEST_TIMEOUT,
            reqwest::StatusCode::TOO_MANY_REQUESTS,
        ] {
            assert!(matches!(
                cloud_error_from_response(status, "try again"),
                CloudError::Connection(_)
            ));
        }

        // Every other refusal retries too, and keeps its words for the log.
        for body in ["", "not json", r#"{"error":"forbidden"}"#] {
            let error = cloud_error_from_response(reqwest::StatusCode::FORBIDDEN, body);
            match error {
                CloudError::Connection(message) => {
                    assert!(message.contains("403 Forbidden"));
                    assert!(message.contains(body));
                }
                other => panic!("unexpected 403 classification for {body:?}: {other:?}"),
            }
        }
    }

    /// An account service that gives each request the next of `answers`, and
    /// hands back the requests it was sent.
    async fn scripted(answers: Vec<(u16, serde_json::Value)>) -> (String, JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let served = tokio::spawn(async move {
            let mut requests = Vec::new();
            for (status, body) in answers {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut length = 0;
                while request.len() < length || length == 0 {
                    stream.read_buf(&mut request).await.unwrap();
                    let text = String::from_utf8_lossy(&request);
                    if let Some(head) = text.find("\r\n\r\n") {
                        let body = text
                            .lines()
                            .find_map(|line| line.strip_prefix("content-length: "))
                            .map_or(0, |length| length.parse().unwrap());
                        length = head + 4 + body;
                    }
                }
                let body = body.to_string();
                let answer = format!(
                    "HTTP/1.1 {status} \r\ncontent-type: application/json\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(answer.as_bytes()).await.unwrap();
                requests.push(String::from_utf8(request).unwrap());
            }
            requests
        });
        (url, served)
    }

    fn answer(host: &str) -> serde_json::Value {
        serde_json::json!({
            "host": host,
            "port": 443,
            "token": format!("token-for-{host}"),
            "expires_at": "2099-01-01T00:00:00Z",
            "tier": "free",
        })
    }

    /// An answer for an account with no home relay: one relay that answers
    /// (`near`, held open by the listener) and one that does not.
    async fn homeless() -> (serde_json::Value, TcpListener) {
        let near = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let gone = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = |listener: &TcpListener| listener.local_addr().unwrap().port();
        let mut body = answer("fallback");
        body["relays"] = serde_json::json!([
            { "id": "near", "host": "127.0.0.1", "port": port(&near) },
            { "id": "gone", "host": "127.0.0.1", "port": port(&gone) },
        ]);
        (body, near)
    }

    #[tokio::test]
    async fn an_account_with_no_home_relay_is_settled_by_timing_them() {
        let (first, _near) = homeless().await;
        let (url, served) = scripted(vec![(200, first), (200, answer("near"))]).await;

        let details = fetch_routing_connection_details(&url, "session")
            .await
            .unwrap();

        assert_eq!(details.host, "near");
        assert_eq!(details.token, "token-for-near");
        let requests = served.await.unwrap();
        assert!(requests[0].starts_with("GET /api/connect"));
        assert!(requests[1].starts_with("POST /api/connect"));
        assert!(requests[1].contains("Bearer session") || requests[1].contains("bearer session"));
        let body = requests[1].split("\r\n\r\n").nth(1).unwrap();
        let sent: serde_json::Value = serde_json::from_str(body).unwrap();
        let relays = sent["relays"].as_array().unwrap();
        assert_eq!(
            relays.len(),
            1,
            "the relay that is gone is left out: {sent}"
        );
        assert_eq!(relays[0]["id"], "near");
        assert!(relays[0]["ms"].as_f64().unwrap() > 0.0);
    }

    #[tokio::test]
    async fn the_first_answer_stands_when_the_home_cannot_be_settled() {
        let (first, _near) = homeless().await;
        let (url, _served) = scripted(vec![(200, first), (500, serde_json::json!({}))]).await;

        let details = fetch_routing_connection_details(&url, "session")
            .await
            .unwrap();

        assert_eq!(details.host, "fallback");
    }

    #[tokio::test]
    async fn an_account_with_a_home_relay_is_asked_for_nothing_more() {
        let (url, served) = scripted(vec![(200, answer("home"))]).await;

        let details = fetch_routing_connection_details(&url, "session")
            .await
            .unwrap();

        assert_eq!(details.host, "home");
        assert_eq!(served.await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn network_failures_remain_retriable_connection_errors() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);

        let error = fetch_routing_connection_details(&format!("http://{address}"), "test")
            .await
            .unwrap_err();

        assert!(matches!(error, CloudError::Connection(_)));
    }
}
