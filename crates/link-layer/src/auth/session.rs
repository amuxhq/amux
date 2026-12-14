//! First-party session exchanges amux makes with the cloud: signing in a
//! device (`POST /api/auth/device` + `POST /api/auth/device/poll`), redeeming
//! a paired-device sign-in ticket (`POST /api/auth/tickets/redeem`), and
//! signing out (`POST /api/auth/logout`).

use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("auth configuration error: {0}")]
    Config(String),
    #[error("auth request error: {0}")]
    Request(String),
    /// The cloud answered, and its answer was no.
    #[error("auth request error: {0}")]
    Refused(String),
    #[error("no session token returned")]
    NoSessionToken,
}

/// The client kind the CLI and daemon sign in as.
pub const CLI_CLIENT_ID: &str = "cli";

/// RFC 8628's poll interval when the cloud names none, and what each
/// `slow_down` adds to it.
const DEFAULT_INTERVAL: Duration = Duration::from_secs(5);

/// The HTTP client for auth exchanges. Redirects are refused: following one
/// would forward credentials to whatever host the redirect names.
fn http_client() -> Result<reqwest::Client, SessionError> {
    tls::https()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| SessionError::Config(e.to_string()))
}

#[derive(Serialize)]
struct DeviceStartRequest<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    device_name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    host_id: Option<&'a str>,
}

#[derive(Deserialize)]
struct DeviceAuthorization {
    device_code: String,
    user_code: String,
    verification_uri: String,
    verification_uri_complete: Option<String>,
    expires_in: u64,
    interval: Option<u64>,
}

#[derive(Serialize)]
struct DevicePollRequest<'a> {
    device_code: &'a str,
}

#[derive(Serialize)]
struct TicketRedeemRequest<'a> {
    ticket: &'a str,
    host_id: &'a str,
    client: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_name: Option<&'a str>,
}

/// Common session response returned by `/api/auth/device/poll` and
/// `/api/auth/tickets/redeem`.
#[derive(Clone, Debug, Deserialize)]
pub struct SessionResponse {
    pub token: String,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub user: Option<SessionUser>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct SessionUser {
    pub id: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub picture: Option<String>,
}

#[derive(Deserialize)]
struct ErrorResponse {
    error: String,
    error_description: Option<String>,
}

/// How the auth service answered one post.
enum Answer<T> {
    Ok(T),
    /// An auth error response: its code and description.
    Refused(ErrorResponse),
}

/// Posts JSON `payload` to `url` and reads the answer: the success shape on a
/// 2xx, the error shape otherwise.
async fn post_json<B: Serialize, T: serde::de::DeserializeOwned>(
    http: &reqwest::Client,
    url: &str,
    payload: &B,
) -> Result<Answer<T>, SessionError> {
    let response = http
        .post(url)
        .header(reqwest::header::ACCEPT, "application/json")
        .json(payload)
        .send()
        .await
        .map_err(|e| SessionError::Request(e.to_string()))?;
    let status = response.status();
    let body = response
        .bytes()
        .await
        .map_err(|e| SessionError::Request(e.to_string()))?;
    if status.is_success() {
        return serde_json::from_slice(&body)
            .map(Answer::Ok)
            .map_err(|e| SessionError::Request(format!("unreadable answer from {url}: {e}")));
    }
    match serde_json::from_slice::<ErrorResponse>(&body) {
        Ok(error) => Ok(Answer::Refused(error)),
        Err(_) => Err(SessionError::Request(format!("{url} answered {status}"))),
    }
}

fn refused(error: &ErrorResponse) -> SessionError {
    let description = error
        .error_description
        .as_deref()
        .map(|description| format!(": {description}"))
        .unwrap_or_default();
    SessionError::Refused(format!("{}{description}", error.error))
}

/// A device sign-in under way (RFC 8628 response shape): the code the person
/// enters, and the page to enter it on, until [`DeviceSignIn::finish`] receives
/// the opaque session token.
pub struct DeviceSignIn {
    pub user_code: String,
    pub verification_uri: String,
    /// The page with the code filled in, when the service offers one.
    pub verification_uri_complete: Option<String>,
    /// When the code stops working.
    pub expires_at: SystemTime,
    device_code: String,
    interval: Duration,
    deadline: Instant,
    poll_url: String,
    http: reqwest::Client,
}

impl DeviceSignIn {
    /// Asks the cloud for a device code, naming this machine as `device_name`
    /// and optionally associating the profile's `host_id` (lowercase 32-hex).
    pub async fn start(
        cloud_url: &str,
        device_name: &str,
        host_id: Option<&str>,
    ) -> Result<Self, SessionError> {
        let http = http_client()?;
        let base = cloud_url.trim_end_matches('/');
        let request = DeviceStartRequest {
            device_name: (!device_name.trim().is_empty()).then_some(device_name),
            host_id: host_id.filter(|id| !id.trim().is_empty()),
        };
        let details: DeviceAuthorization =
            match post_json(&http, &format!("{base}/api/auth/device"), &request).await? {
                Answer::Ok(details) => details,
                Answer::Refused(error) => return Err(refused(&error)),
            };
        let lifetime = Duration::from_secs(details.expires_in);
        Ok(Self {
            user_code: details.user_code,
            verification_uri: details.verification_uri,
            verification_uri_complete: details.verification_uri_complete,
            expires_at: SystemTime::now() + lifetime,
            device_code: details.device_code,
            interval: details
                .interval
                .map_or(DEFAULT_INTERVAL, Duration::from_secs),
            deadline: Instant::now() + lifetime,
            poll_url: format!("{base}/api/auth/device/poll"),
            http,
        })
    }

    /// Polls until the person approves the code, and returns the opaque
    /// session token it was exchanged for.
    pub async fn finish(mut self) -> Result<String, SessionError> {
        loop {
            tokio::time::sleep(self.interval).await;
            let answer = post_json::<_, SessionResponse>(
                &self.http,
                &self.poll_url,
                &DevicePollRequest {
                    device_code: &self.device_code,
                },
            )
            .await?;
            match answer {
                Answer::Ok(session) => {
                    if session.token.trim().is_empty() {
                        return Err(SessionError::NoSessionToken);
                    }
                    return Ok(session.token);
                }
                Answer::Refused(error) => match error.error.as_str() {
                    "authorization_pending" => {}
                    "slow_down" => self.interval += DEFAULT_INTERVAL,
                    _ => return Err(refused(&error)),
                },
            }
            if Instant::now() >= self.deadline {
                return Err(SessionError::Refused(
                    "the sign-in code expired before it was approved".into(),
                ));
            }
        }
    }
}

/// Redeems a sign-in ticket minted for `host_id` (lowercase hex) as `client`
/// (`"cli"` or `"mobile"`), optionally naming `device_name`, for the opaque
/// session token that signs this host in. The service refuses a used, expired
/// or other host's ticket with `invalid_grant`.
pub async fn redeem_sign_in_ticket(
    cloud_url: &str,
    client: &str,
    ticket: &str,
    host_id: &str,
    device_name: Option<&str>,
) -> Result<String, SessionError> {
    let http = http_client()?;
    let request = TicketRedeemRequest {
        ticket,
        host_id,
        client,
        device_name: device_name.filter(|name| !name.trim().is_empty()),
    };
    let session: SessionResponse = match post_json(
        &http,
        &format!(
            "{}/api/auth/tickets/redeem",
            cloud_url.trim_end_matches('/')
        ),
        &request,
    )
    .await?
    {
        Answer::Ok(session) => session,
        Answer::Refused(error) => return Err(refused(&error)),
    };
    if session.token.trim().is_empty() {
        return Err(SessionError::NoSessionToken);
    }
    Ok(session.token)
}

/// Revokes the current opaque session at the cloud (`POST /api/auth/logout`),
/// immediately invalidating it for `/api/connect`, `/api/me`, and all other
/// cloud endpoints.
pub async fn revoke_session(cloud_url: &str, session_token: &str) -> Result<(), SessionError> {
    let url = format!("{}/api/auth/logout", cloud_url.trim_end_matches('/'));
    let response = tls::https()
        .redirect(reqwest::redirect::Policy::none())
        // A sign-out waits on this, and goes ahead without it.
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| SessionError::Config(e.to_string()))?
        .post(&url)
        .bearer_auth(session_token)
        .send()
        .await
        .map_err(|e| SessionError::Request(e.to_string()))?;
    let status = response.status();
    if status.is_success() {
        return Ok(());
    }
    let body = response.bytes().await.unwrap_or_default();
    Err(match serde_json::from_slice::<ErrorResponse>(&body) {
        Ok(error) => refused(&error),
        Err(_) => SessionError::Request(format!("{url} answered {status}")),
    })
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::*;

    struct RecordedRequest {
        path: String,
        authorization: Option<String>,
        body: String,
    }

    /// An auth service that answers each post with the next scripted
    /// `(status, body)` and records every request it received.
    struct Service {
        url: String,
        requests: Arc<Mutex<Vec<RecordedRequest>>>,
    }

    async fn serve(answers: Vec<(u16, Option<serde_json::Value>)>) -> Service {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        let mut answers = VecDeque::from(answers);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = Vec::new();
                let mut chunk = [0; 4096];
                let (head, body) = loop {
                    let read = stream.read(&mut chunk).await.unwrap();
                    request.extend_from_slice(&chunk[..read]);
                    let text = String::from_utf8_lossy(&request).into_owned();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let length = head
                            .lines()
                            .find_map(|line| {
                                line.to_ascii_lowercase()
                                    .strip_prefix("content-length: ")
                                    .map(str::to_owned)
                            })
                            .and_then(|length| length.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        if body.len() >= length {
                            break (head.to_owned(), body.to_owned());
                        }
                    }
                };
                let path = head
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned();
                let authorization = head.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("authorization")
                        .then(|| value.trim().to_owned())
                });
                seen.lock().unwrap().push(RecordedRequest {
                    path,
                    authorization,
                    body,
                });
                let (status, answer) = answers.pop_front().expect("a scripted answer");
                let response = match answer {
                    Some(answer) => {
                        let answer = answer.to_string();
                        format!(
                            "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                            answer.len()
                        )
                    }
                    None => format!(
                        "HTTP/1.1 {status} X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                    ),
                };
                stream.write_all(response.as_bytes()).await.unwrap();
            }
        });
        Service { url, requests }
    }

    fn device_authorization() -> (u16, Option<serde_json::Value>) {
        (
            200,
            Some(serde_json::json!({
                "device_code": "device-1",
                "user_code": "BCDF-GHJK",
                "verification_uri": "https://cloud.test/device",
                "verification_uri_complete": "https://cloud.test/device?userCode=BCDF-GHJK",
                "expires_in": 600,
                "interval": 0,
            })),
        )
    }

    fn session_answer(token: &str) -> (u16, Option<serde_json::Value>) {
        (
            200,
            Some(serde_json::json!({
                "token": token,
                "expires_at": "2027-03-01T22:00:00Z",
                "session_id": "0194-session",
                "user": {
                    "id": "0194-user",
                    "email": "ada@example.com",
                    "name": "Ada",
                    "picture": null
                }
            })),
        )
    }

    #[tokio::test]
    async fn device_sign_in_polls_until_approved_and_returns_session_token() {
        let pending = (
            400,
            Some(serde_json::json!({
                "error": "authorization_pending",
                "error_description": "Waiting for approval."
            })),
        );
        let service = serve(vec![
            device_authorization(),
            pending.clone(),
            pending,
            session_answer("amux_session_1"),
        ])
        .await;

        let started = DeviceSignIn::start(
            &service.url,
            "Jordan's Mac",
            Some("0192f0c87a517c3e9d2f3b1c5e6a7d80"),
        )
        .await
        .unwrap();
        assert_eq!(started.verification_uri, "https://cloud.test/device");
        assert_eq!(
            started.verification_uri_complete.as_deref(),
            Some("https://cloud.test/device?userCode=BCDF-GHJK")
        );
        assert_eq!(started.finish().await.unwrap(), "amux_session_1");

        let requests = service.requests.lock().unwrap();
        assert_eq!(requests.len(), 4);
        assert_eq!(requests[0].path, "/api/auth/device");
        let start_body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
        assert_eq!(
            start_body,
            serde_json::json!({
                "device_name": "Jordan's Mac",
                "host_id": "0192f0c87a517c3e9d2f3b1c5e6a7d80"
            })
        );
        for req in &requests[1..] {
            assert_eq!(req.path, "/api/auth/device/poll");
            let poll_body: serde_json::Value = serde_json::from_str(&req.body).unwrap();
            assert_eq!(poll_body, serde_json::json!({ "device_code": "device-1" }));
        }
    }

    #[tokio::test]
    async fn device_sign_in_stops_when_refused() {
        let service = serve(vec![
            device_authorization(),
            (
                400,
                Some(serde_json::json!({
                    "error": "access_denied",
                    "error_description": "the person declined"
                })),
            ),
        ])
        .await;

        let error = DeviceSignIn::start(&service.url, "desk", None)
            .await
            .unwrap()
            .finish()
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "auth request error: access_denied: the person declined"
        );
        let start_body: serde_json::Value =
            serde_json::from_str(&service.requests.lock().unwrap()[0].body).unwrap();
        assert_eq!(start_body, serde_json::json!({ "device_name": "desk" }));
    }

    #[tokio::test]
    async fn redeem_sign_in_ticket_posts_json_and_returns_session_token() {
        let service = serve(vec![
            session_answer("amux_ticket_session"),
            (
                400,
                Some(serde_json::json!({
                    "error": "invalid_grant",
                    "error_description": "The sign-in ticket is invalid or has expired."
                })),
            ),
        ])
        .await;

        let token = redeem_sign_in_ticket(
            &service.url,
            "mobile",
            "ticket-1",
            "0192f0c87a517c3e9d2f3b1c5e6a7d80",
            Some("Jordan's iPhone"),
        )
        .await
        .unwrap();
        assert_eq!(token, "amux_ticket_session");

        let error = redeem_sign_in_ticket(
            &service.url,
            "mobile",
            "ticket-1",
            "0192f0c87a517c3e9d2f3b1c5e6a7d80",
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "auth request error: invalid_grant: The sign-in ticket is invalid or has expired."
        );

        let requests = service.requests.lock().unwrap();
        assert_eq!(requests[0].path, "/api/auth/tickets/redeem");
        let redeem_body: serde_json::Value = serde_json::from_str(&requests[0].body).unwrap();
        assert_eq!(
            redeem_body,
            serde_json::json!({
                "ticket": "ticket-1",
                "host_id": "0192f0c87a517c3e9d2f3b1c5e6a7d80",
                "client": "mobile",
                "device_name": "Jordan's iPhone"
            })
        );
    }

    #[tokio::test]
    async fn revoke_session_posts_bearer_to_logout() {
        let service = serve(vec![
            (204, None),
            (
                401,
                Some(serde_json::json!({
                    "error": "invalid_token",
                    "error_description": "Session is invalid."
                })),
            ),
        ])
        .await;

        revoke_session(&service.url, "amux_session_1")
            .await
            .unwrap();
        let error = revoke_session(&service.url, "amux_session_1")
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "auth request error: invalid_token: Session is invalid."
        );

        let requests = service.requests.lock().unwrap();
        assert_eq!(requests[0].path, "/api/auth/logout");
        assert_eq!(
            requests[0].authorization.as_deref(),
            Some("Bearer amux_session_1")
        );
    }
}
