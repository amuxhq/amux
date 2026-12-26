//! Cloud API client for amux.
//!
//! Fetches cloud routing connection details from the cloud API.

use jiff::Timestamp;
use serde::Deserialize;
use thiserror::Error;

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
pub async fn fetch_routing_connection_details(
    cloud_url: &str,
    token: &str,
) -> std::result::Result<CloudRoutingConnectionDetails, CloudError> {
    let response = tls::https()
        .build()
        .map_err(|error| CloudError::Connection(error.to_string()))?
        .get(format!("{}/api/connect", cloud_url.trim_end_matches('/')))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|error| CloudError::Connection(error.to_string()))?;

    let status = response.status();
    if status.is_success() {
        return response
            .json::<ApiConnectResult>()
            .await
            .map(Into::into)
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
