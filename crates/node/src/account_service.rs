//! The account service: the cloud an account lives in, which says who a
//! login is, signs devices in and out, and vouches for one device to
//! another.
//!
//! What a sign-in does with its answers is elsewhere ([`crate::sign_in`],
//! [`crate::SignInOffers`]) and asks for them through [`AccountService`], so
//! that a test can answer in the service's place: approve a code as somebody,
//! refuse it, answer late or not at all. [`OverHttps`] is the real one.

use std::future::Future;
use std::time::{Duration, UNIX_EPOCH};

use link_layer::auth::session::{self, DeviceSignIn, SessionError};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{HostId, ProfileId};

/// How long the service has to say who a login is.
const WHO_IS_WITHIN: Duration = Duration::from_secs(15);

/// How long the service has to make a ticket or a link.
const MADE_WITHIN: Duration = Duration::from_secs(20);

/// Why the account service did not do what was asked of it.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AccountError {
    /// It answered, and its answer was no.
    #[error("{0}")]
    Refused(String),
    /// It could not be asked, or its answer could not be read.
    #[error("{0}")]
    Unreachable(String),
}

/// What this device asks of an account service. `at` is the service's
/// address, since each profile's account may live in another cloud, and a
/// session token the opaque bearer a sign-in ended with.
///
/// Its futures are not promised to be `Send`, since a test may answer from
/// one thread alone; those of [`OverHttps`] are.
pub trait AccountService {
    /// A sign-in begun here and not yet approved.
    type Waiting;

    /// Asks for a code that signs this device, called `device_name` and for
    /// `profile` where it is known, in once a person approves it.
    fn start_sign_in(
        &self,
        at: &str,
        device_name: &str,
        profile: Option<ProfileId>,
    ) -> impl Future<Output = Result<(wire::SignInCode, Self::Waiting), AccountError>>;

    /// Waits for the code to be approved, and answers the session token it
    /// was exchanged for.
    fn approved(
        &self,
        waiting: Self::Waiting,
    ) -> impl Future<Output = Result<String, AccountError>>;

    /// Who a session token belongs to; refused once it no longer signs
    /// anybody in.
    fn who_is(
        &self,
        at: &str,
        session_token: &str,
    ) -> impl Future<Output = Result<UserInfo, AccountError>>;

    /// Ends a session token.
    fn revoke(
        &self,
        at: &str,
        session_token: &str,
    ) -> impl Future<Output = Result<(), AccountError>>;

    /// A ticket that signs `peer` in to the token's account: honoured once,
    /// soon, and from that host alone.
    fn mint_ticket(
        &self,
        at: &str,
        session_token: &str,
        peer: HostId,
    ) -> impl Future<Output = Result<String, AccountError>>;

    /// Spends a ticket minted for `host`, as `client`, the kind of client
    /// this device signs in as, for a session token of its own.
    fn redeem_ticket(
        &self,
        at: &str,
        ticket: &str,
        host: HostId,
        client: &str,
        device_name: &str,
    ) -> impl Future<Output = Result<String, AccountError>>;

    /// A link, good once and for minutes, that signs a browser in to the
    /// token's account and opens the service's page `path`.
    fn web_link(
        &self,
        at: &str,
        session_token: &str,
        path: &str,
    ) -> impl Future<Output = Result<String, AccountError>>;
}

/// The account service over the network.
#[derive(Clone, Copy, Debug)]
pub struct OverHttps;

impl From<SessionError> for AccountError {
    fn from(error: SessionError) -> Self {
        match error {
            SessionError::Refused(_) => Self::Refused(error.to_string()),
            _ => Self::Unreachable(error.to_string()),
        }
    }
}

fn unreachable(error: impl std::fmt::Display) -> AccountError {
    AccountError::Unreachable(error.to_string())
}

impl AccountService for OverHttps {
    type Waiting = DeviceSignIn;

    async fn start_sign_in(
        &self,
        at: &str,
        device_name: &str,
        profile: Option<ProfileId>,
    ) -> Result<(wire::SignInCode, DeviceSignIn), AccountError> {
        let host = profile.map(|id| id.simple().to_string());
        let device = DeviceSignIn::start(at, device_name, host.as_deref()).await?;
        let code = wire::SignInCode {
            verification_uri_complete: device
                .verification_uri_complete
                .clone()
                .unwrap_or_else(|| device.verification_uri.clone()),
            verification_uri: device.verification_uri.clone(),
            user_code: device.user_code.clone(),
            expires_at_ms: device
                .expires_at
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| {
                    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
                }),
        };
        Ok((code, device))
    }

    async fn approved(&self, waiting: DeviceSignIn) -> Result<String, AccountError> {
        Ok(waiting.finish().await?)
    }

    async fn who_is(&self, at: &str, session_token: &str) -> Result<UserInfo, AccountError> {
        let response = tls::https()
            .build()
            .map_err(unreachable)?
            .get(format!("{}/api/me", at.trim_end_matches('/')))
            .timeout(WHO_IS_WITHIN)
            .bearer_auth(session_token)
            .send()
            .await
            .map_err(request_failed)?;
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(AccountError::Refused(
                "the account service rejected this session token".to_owned(),
            ));
        }
        let info: UserInfo = response
            .error_for_status()
            .map_err(request_failed)?
            .json()
            .await
            .map_err(request_failed)?;
        if info.sub.trim().is_empty() {
            return Err(unreachable("userinfo did not provide a subject"));
        }
        Ok(info)
    }

    async fn revoke(&self, at: &str, session_token: &str) -> Result<(), AccountError> {
        Ok(session::revoke_session(at, session_token).await?)
    }

    async fn mint_ticket(
        &self,
        at: &str,
        session_token: &str,
        peer: HostId,
    ) -> Result<String, AccountError> {
        #[derive(Deserialize)]
        struct Minted {
            ticket: String,
        }
        let minted: Minted = make(
            at,
            "tickets",
            session_token,
            serde_json::json!({ "host_id": peer.simple().to_string() }),
            "sign-in ticket",
        )
        .await?;
        Ok(minted.ticket)
    }

    async fn redeem_ticket(
        &self,
        at: &str,
        ticket: &str,
        host: HostId,
        client: &str,
        device_name: &str,
    ) -> Result<String, AccountError> {
        let host = host.simple().to_string();
        Ok(session::redeem_sign_in_ticket(at, client, ticket, &host, Some(device_name)).await?)
    }

    async fn web_link(
        &self,
        at: &str,
        session_token: &str,
        path: &str,
    ) -> Result<String, AccountError> {
        #[derive(Deserialize)]
        struct Link {
            url: String,
        }
        let link: Link = make(
            at,
            "web-links",
            session_token,
            serde_json::json!({ "path": path }),
            "sign-in link",
        )
        .await?;
        Ok(link.url)
    }
}

/// Why the account service did not make or end a sandbox's token: one for
/// each thing there is to do about it.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SandboxTokenError {
    #[error("sandboxes there need amux Pro")]
    NeedsPro,
    #[error("this profile is signed out")]
    SignedOut,
    /// Try again: it could not be asked, or its answer could not be read.
    #[error("{0}")]
    Unreachable(String),
}

/// A token for the sandbox whose host id is `sandbox`, on the account of
/// `session_token`. Asking again answers another and ends none, so an
/// answer that never came is simply asked for again.
pub(crate) async fn make_sandbox_token(
    at: &str,
    session_token: &str,
    sandbox: HostId,
) -> Result<String, SandboxTokenError> {
    #[derive(Deserialize)]
    struct Made {
        token: String,
    }
    let asked = to_sandboxes(reqwest::Method::POST, at, "")?
        .bearer_auth(session_token)
        .json(&serde_json::json!({ "host_id": sandbox }));
    let made: Made = sandboxes_answered(asked)
        .await?
        .json()
        .await
        .map_err(|error| SandboxTokenError::Unreachable(error.to_string()))?;
    Ok(made.token)
}

/// Ends every token the sandbox `sandbox` has.
pub(crate) async fn end_sandbox_tokens(
    at: &str,
    session_token: &str,
    sandbox: HostId,
) -> Result<(), SandboxTokenError> {
    let asked = to_sandboxes(reqwest::Method::DELETE, at, &format!("/{sandbox}"))?
        .bearer_auth(session_token);
    sandboxes_answered(asked).await.map(drop)
}

/// Redirects are refused, since following one would hand the session token
/// to whatever host it names.
fn to_sandboxes(
    method: reqwest::Method,
    at: &str,
    path: &str,
) -> Result<reqwest::RequestBuilder, SandboxTokenError> {
    let client = tls::https()
        .timeout(MADE_WITHIN)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| SandboxTokenError::Unreachable(error.to_string()))?;
    let url = format!("{}/api/sandboxes{path}", at.trim_end_matches('/'));
    Ok(client.request(method, url))
}

async fn sandboxes_answered(
    asked: reqwest::RequestBuilder,
) -> Result<reqwest::Response, SandboxTokenError> {
    let answer = asked
        .send()
        .await
        .map_err(|error| SandboxTokenError::Unreachable(error.to_string()))?;
    match answer.status() {
        status if status.is_success() => Ok(answer),
        reqwest::StatusCode::UNAUTHORIZED => Err(SandboxTokenError::SignedOut),
        reqwest::StatusCode::FORBIDDEN => Err(SandboxTokenError::NeedsPro),
        status => Err(SandboxTokenError::Unreachable(format!(
            "the account service answered {status} about a sandbox"
        ))),
    }
}

fn request_failed(error: reqwest::Error) -> AccountError {
    AccountError::Unreachable(format!("userinfo request failed: {error}"))
}

/// Has the service make something for the token's account: `what`, as an
/// error names it. Redirects are refused, since following one would hand the
/// token to whatever host it names.
async fn make<T: DeserializeOwned>(
    at: &str,
    endpoint: &str,
    session_token: &str,
    body: serde_json::Value,
    what: &str,
) -> Result<T, AccountError> {
    let answer = tls::https()
        .timeout(MADE_WITHIN)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(unreachable)?
        .post(format!("{}/api/auth/{endpoint}", at.trim_end_matches('/')))
        .bearer_auth(session_token)
        .json(&body)
        .send()
        .await
        .map_err(unreachable)?;
    let status = answer.status();
    if !status.is_success() {
        let said = format!("the account service answered {status} for a {what}");
        return Err(match status.is_client_error() {
            true => AccountError::Refused(said),
            false => AccountError::Unreachable(said),
        });
    }
    answer
        .json()
        .await
        .map_err(|error| unreachable(format!("an unreadable {what}: {error}")))
}

/// An account service's address, written one way: two spellings of one
/// service are the same service.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CloudServiceId(String);

#[derive(Clone, Debug, thiserror::Error)]
#[error("cloud URL must be an HTTP(S) origin without credentials, path, query or fragment")]
pub struct CanonicalizeError;

impl CloudServiceId {
    pub fn canonicalize(value: &str) -> Result<Self, CanonicalizeError> {
        let url = reqwest::Url::parse(value).map_err(|_| CanonicalizeError)?;
        // Check the original path too: URL parsing normalizes /a/.. to /.
        let authority = value.split_once("://").ok_or(CanonicalizeError)?.1;
        let suffix = authority
            .find(['/', '?', '#'])
            .map(|i| &authority[i..])
            .unwrap_or("");
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || url.path() != "/"
            || value.contains('\\')
            || value.chars().any(char::is_whitespace)
            || !url.username().is_empty()
            || url.password().is_some()
            || authority
                .split(['/', '?', '#'])
                .next()
                .unwrap_or("")
                .contains('@')
            || !matches!(suffix, "" | "/")
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(CanonicalizeError);
        }
        Ok(Self(url.origin().ascii_serialization()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl TryFrom<String> for CloudServiceId {
    type Error = CanonicalizeError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::canonicalize(&value)
    }
}
impl From<CloudServiceId> for String {
    fn from(value: CloudServiceId) -> Self {
        value.0
    }
}
impl std::fmt::Display for CloudServiceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Who an account is, as its service says.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct UserInfo {
    /// The account's subject: what makes two logins the same account.
    #[serde(default)]
    pub sub: String,
    pub name: Option<String>,
    pub email: Option<String>,
    /// The profile picture's URL, where the account has one.
    pub picture: Option<String>,
    /// The free trial of Pro the account can start; none once it has had
    /// Pro.
    pub trial_days: Option<u32>,
}
