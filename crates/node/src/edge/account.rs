//! A profile's account: which cloud account the profile is bound to, and
//! the opaque first-party session token (`amux_...`) that signs it in.
//!
//! One private file, `profiles/<id>/account`, written whole on every change.
//! Its absence is an unbound profile; a binding without a session token is a
//! profile that signed out but stays tied to its account. Signing in or out
//! also forgets the relay token the profile keeps beside it.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use link_layer::auth::{AccessToken, AuthError, CredentialProvider, oauth};
use link_layer::identity::atomic_replace_private;
use serde::{Deserialize, Serialize};

use super::binding::{CloudServiceId, UserinfoError};
use crate::registry::{ProfileRefusal, SignIn};

pub const ACCOUNT_FILE: &str = "account";

// Unknown keys are ignored: a later build may add one, and a pre-cutover
// OAuth account file (carrying `refresh_token` / `client_id` with no
// `session_token`) still opens cleanly as `Binding::SignedOut`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AccountRecord {
    pub(crate) service: CloudServiceId,
    /// The account's subject at that service: what makes two logins the
    /// same account.
    pub(crate) subject: String,
    pub(crate) name: Option<String>,
    pub(crate) email: Option<String>,
    /// The profile picture's URL, as the service said at sign-in.
    pub(crate) picture: Option<String>,
    pub(crate) bound_at_ms: i64,
    /// The opaque session token (`amux_...`) sent directly as
    /// `Authorization: Bearer <token>` to the account service. Absent after a
    /// sign-out.
    #[serde(default)]
    pub(crate) session_token: Option<String>,
}

/// Writes the account file of a profile that signed in at `service` as
/// `subject` and has signed out since, as this build writes one. For test
/// infrastructure that needs a profile tied to an account with no service
/// to sign in at; a signed-out profile dials nothing.
pub(crate) fn write_signed_out(
    profile_dir: &Path,
    service: &str,
    subject: &str,
    email: &str,
) -> io::Result<()> {
    let record = AccountRecord {
        service: CloudServiceId::canonicalize(service).map_err(io::Error::other)?,
        subject: subject.to_owned(),
        name: None,
        email: Some(email.to_owned()),
        picture: None,
        bound_at_ms: 1,
        session_token: None,
    };
    Account::open(profile_dir)?.write(record)
}

/// Where a profile stands with its account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Binding {
    /// Never signed in.
    Unbound,
    SignedIn,
    /// Signed out, still tied to its account.
    SignedOut,
}

/// The account file and its opaque session token.
pub(crate) struct Account {
    path: PathBuf,
    record: Mutex<Option<AccountRecord>>,
    /// Serializes writes to the account file (bind, sign-out, profile sync).
    changes: tokio::sync::Mutex<()>,
    /// Called after each change to the record: this host's own entry says
    /// whether it is signed in.
    changed: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// Counts every change to the record a client sees.
    revision: tokio::sync::watch::Sender<u64>,
}

impl Account {
    pub(crate) fn open(profile_dir: &Path) -> io::Result<Arc<Self>> {
        let path = profile_dir.join(ACCOUNT_FILE);
        let record = match std::fs::read(&path) {
            Ok(bytes) => Some(
                serde_json::from_slice(&bytes)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
            ),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        Ok(Arc::new(Self {
            path,
            record: Mutex::new(record),
            changes: tokio::sync::Mutex::new(()),
            changed: std::sync::OnceLock::new(),
            revision: tokio::sync::watch::Sender::new(0),
        }))
    }

    pub(crate) fn record(&self) -> Option<AccountRecord> {
        self.record.lock().unwrap().clone()
    }

    /// Rings on every change to the record a client sees.
    pub(crate) fn subscribe(&self) -> tokio::sync::watch::Receiver<u64> {
        self.revision.subscribe()
    }

    fn moved(&self) {
        self.revision.send_modify(|revision| *revision += 1);
    }

    pub(crate) fn binding(&self) -> Binding {
        match &*self.record.lock().unwrap() {
            None => Binding::Unbound,
            Some(record) if record.session_token.is_some() => Binding::SignedIn,
            Some(_) => Binding::SignedOut,
        }
    }

    /// Whether the cloud link should run: bound and signed in.
    pub(crate) fn wants_cloud(&self) -> bool {
        self.binding() == Binding::SignedIn
    }

    pub(crate) fn service(&self) -> Option<CloudServiceId> {
        self.record
            .lock()
            .unwrap()
            .as_ref()
            .map(|record| record.service.clone())
    }

    fn write(&self, record: AccountRecord) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(&record).map_err(io::Error::other)?;
        atomic_replace_private(&self.path, &bytes).map_err(io::Error::other)?;
        *self.record.lock().unwrap() = Some(record);
        if let Some(changed) = self.changed.get() {
            changed();
        }
        self.moved();
        Ok(())
    }

    /// Calls `changed` after each change to the record from now on.
    pub(crate) fn on_change(&self, changed: Box<dyn Fn() + Send + Sync>) {
        let _ = self.changed.set(changed);
    }

    /// Binds the profile to an account, or signs a bound profile in again.
    pub(crate) async fn bind(&self, record: AccountRecord) -> io::Result<()> {
        let _change = self.changes.lock().await;
        self.forget_relay_token()?;
        self.write(record)?;
        Ok(())
    }

    /// Forgets the session token and keeps the binding. The session is revoked
    /// at its service (`POST /api/auth/logout`) first, so a copy taken earlier
    /// stops working immediately; a service that cannot be reached or refuses
    /// is warned of, and the sign-out goes ahead.
    pub(crate) async fn sign_out(&self) -> io::Result<()> {
        let _change = self.changes.lock().await;
        if let Some(record) = self.record()
            && let Some(session_token) = &record.session_token
            && let Err(error) = oauth::revoke_session(record.service.as_str(), session_token).await
        {
            tracing::warn!(
                %error,
                service = record.service.as_str(),
                "could not revoke the session; signing out here anyway"
            );
        }
        self.forget_relay_token()?;
        if let Some(record) = self.record() {
            self.write(AccountRecord {
                session_token: None,
                ..record
            })?;
        }
        self.moved();
        Ok(())
    }

    /// Reads who the account is with `token` (`GET /api/me`), and keeps what
    /// changed: the name, email and picture onto the record (only the binding
    /// the token belongs to). What the account has bought is not read here:
    /// the relay credential says what the relay carries, and a client that
    /// shows a subscription asks the account service itself.
    pub(crate) async fn read_account(&self, token: &AccessToken) -> Result<(), String> {
        let service = self.service().ok_or("the profile is not bound")?;
        let http = reqwest::Client::new();
        let info = super::binding::fetch_userinfo(&http, service.as_str(), token)
            .await
            .map_err(|error| error.to_string())?;
        let _change = self.changes.lock().await;
        if let Some(record) = self.record().filter(|record| {
            record.service == service
                && record.subject == info.sub
                && record.session_token.as_deref() == Some(token.bearer.as_str())
        }) && (&record.name, &record.email, &record.picture)
            != (&info.name, &info.email, &info.picture)
        {
            self.write(AccountRecord {
                name: info.name,
                email: info.email,
                picture: info.picture,
                ..record
            })
            .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// A relay token belongs to the login that fetched it: signing in or
    /// out forgets it before the record changes.
    fn forget_relay_token(&self) -> io::Result<()> {
        match self.path.parent() {
            Some(profile) => super::token::forget_token(profile),
            None => Ok(()),
        }
    }

    /// The stored opaque session token as a bearer token, without any network
    /// call or refresh exchange.
    fn session_bearer(&self) -> Result<AccessToken, AuthError> {
        let record = self.record().ok_or(AuthError::Unauthenticated)?;
        let session_token = record.session_token.ok_or(AuthError::Unauthenticated)?;
        Ok(AccessToken {
            bearer: session_token,
            expires_at: None,
            tier: None,
        })
    }
}

/// The credential the cloud link and lent-bearer callers present: the
/// profile's stored opaque session token (`amux_...`).
#[derive(Clone)]
pub(crate) struct AccountCredentials(pub(crate) Arc<Account>);

#[async_trait::async_trait]
impl CredentialProvider for AccountCredentials {
    async fn access_token(&self) -> Result<AccessToken, AuthError> {
        self.0.session_bearer()
    }

    fn invalidate(&self, _token: &AccessToken) {
        // Opaque session tokens have no client-side refresh loop; a 401 from
        // the account service transitions the profile to `SignInAgain`.
    }
}

/// Binds a profile to the account a sign-in names: the profile the request
/// names, or the one already bound to that account, or the one profile that
/// holds nothing yet, or a new one. A profile that already holds agents or
/// paired hosts is adopted only when the request says so.
pub(crate) async fn bind(
    installation: &Arc<crate::daemon::Installation>,
    sign_in: SignIn,
) -> Result<crate::ProfileId, ProfileRefusal> {
    // A login refused only because its profile holds data is kept a while,
    // so binding again with the same token and `adopt` takes it up without a
    // second `/api/me` round-trip.
    let staged = installation.take_staged_login(&sign_in.session_token);
    let login = match staged {
        Some(login) => login,
        None => authenticate(&sign_in).await?,
    };
    match place(installation, &sign_in, &login).await {
        Err(ProfileRefusal::HoldsData) => {
            installation.stage_login(sign_in.session_token, login);
            Err(ProfileRefusal::HoldsData)
        }
        placed => placed,
    }
}

/// A login proven with the account service: its opaque session token and who
/// it is.
#[derive(Clone)]
pub(crate) struct Login {
    service: CloudServiceId,
    session_token: String,
    info: super::binding::UserInfo,
}

async fn authenticate(sign_in: &SignIn) -> Result<Login, ProfileRefusal> {
    let service = CloudServiceId::canonicalize(&sign_in.cloud_url)
        .map_err(|error| ProfileRefusal::BadService(error.to_string()))?;
    if sign_in.session_token.trim().is_empty() {
        return Err(ProfileRefusal::NoSessionToken);
    }
    let token = AccessToken {
        bearer: sign_in.session_token.clone(),
        expires_at: None,
        tier: None,
    };
    let info = super::binding::fetch_userinfo(&reqwest::Client::new(), service.as_str(), &token)
        .await
        .map_err(|error| match error {
            UserinfoError::Unauthorized => ProfileRefusal::Rejected(error.to_string()),
            other => ProfileRefusal::Unreachable(other.to_string()),
        })?;
    Ok(Login {
        service,
        session_token: sign_in.session_token.clone(),
        info,
    })
}

async fn place(
    installation: &Arc<crate::daemon::Installation>,
    sign_in: &SignIn,
    login: &Login,
) -> Result<crate::ProfileId, ProfileRefusal> {
    let Login {
        service,
        session_token,
        info,
    } = login.clone();
    let same_account =
        |record: &AccountRecord| record.service == service && record.subject == info.sub;

    let _change = installation.profile_changes.lock().await;
    let hosted = installation
        .hosted
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(id, hosted)| {
            hosted.runtime.edge().map(|edge| {
                (
                    *id,
                    (hosted.entry.created_ms, hosted.entry.id),
                    hosted.runtime.clone(),
                    edge,
                )
            })
        })
        .collect::<Vec<_>>();
    let bound = hosted
        .iter()
        .find(|(_, _, _, edge)| {
            edge.account()
                .record()
                .is_some_and(|record| same_account(&record))
        })
        .map(|(id, ..)| *id);
    // The installation's only profile, unbound, is the one a person signing
    // in means: what it holds already is theirs, so nothing is asked.
    let only_unbound = match hosted.as_slice() {
        [(id, _, _, edge)] if edge.account().record().is_none() => Some(*id),
        _ => None,
    };
    let mut adopt = sign_in.adopt;
    let id = match sign_in.profile {
        Some(id) => {
            if bound.is_some_and(|bound| bound != id) {
                return Err(ProfileRefusal::AccountElsewhere);
            }
            id
        }
        None => match bound.or(only_unbound) {
            Some(id) => {
                adopt |= Some(id) == only_unbound;
                id
            }
            None => {
                let mut unbound = Vec::new();
                for (id, position, runtime, edge) in &hosted {
                    if edge.account().record().is_none()
                        && pristine(runtime, edge)
                            .await
                            .map_err(|error| ProfileRefusal::Failed(error.to_string()))?
                    {
                        unbound.push((*position, *id));
                    }
                }
                unbound.sort();
                match unbound.first() {
                    Some((_, id)) => *id,
                    None => {
                        let label = info.name.clone().unwrap_or_else(|| "account".to_owned());
                        installation
                            .create(&label)
                            .await
                            .map_err(|error| ProfileRefusal::Failed(error.to_string()))?
                    }
                }
            }
        },
    };
    let (runtime, edge) = {
        let hosted = installation.hosted.lock().unwrap();
        let hosted = hosted.get(&id).ok_or(ProfileRefusal::NoProfile(id))?;
        let edge = hosted.runtime.edge().ok_or(ProfileRefusal::NotInService)?;
        (hosted.runtime.clone(), edge)
    };
    let existing = edge.account().record();
    match &existing {
        Some(record) if !same_account(record) => {
            return Err(ProfileRefusal::OtherAccount);
        }
        None if !adopt
            && !pristine(&runtime, &edge)
                .await
                .map_err(|error| ProfileRefusal::Failed(error.to_string()))? =>
        {
            return Err(ProfileRefusal::HoldsData);
        }
        _ => {}
    }
    let record = AccountRecord {
        service,
        subject: info.sub,
        name: info.name,
        email: info.email,
        picture: info.picture,
        bound_at_ms: existing.as_ref().map_or_else(
            || link_layer::link::run::system_time_ms(SystemTime::now()),
            |record| record.bound_at_ms,
        ),
        session_token: Some(session_token),
    };
    edge.bind_account(record)
        .await
        .map_err(|error| ProfileRefusal::Failed(error.to_string()))?;
    Ok(id)
}

/// Whether a profile holds nothing an account would adopt: no agents and
/// no paired hosts.
async fn pristine(
    runtime: &crate::runtime::ProfileRuntime,
    edge: &super::Edge,
) -> Result<bool, store::StoreError> {
    Ok(edge.has_no_peers() && runtime.read_rows(|store| store.agents()).await?.is_empty())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime};

    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;

    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    struct RecordedLogout {
        path: String,
        authorization: Option<String>,
    }

    /// A stand-in logout endpoint recording every `Authorization` header sent
    /// to `POST /api/auth/logout`.
    struct LogoutEndpoint {
        url: String,
        requests: Arc<Mutex<Vec<RecordedLogout>>>,
    }

    impl LogoutEndpoint {
        async fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let requests = Arc::new(Mutex::new(Vec::new()));
            let recorded = requests.clone();
            tokio::spawn(async move {
                while let Ok((mut socket, _)) = listener.accept().await {
                    let head = read_request_head(&mut socket).await;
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
                    recorded.lock().unwrap().push(RecordedLogout {
                        path,
                        authorization,
                    });
                    let response =
                        "HTTP/1.1 204 No Content\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
                    socket.write_all(response.as_bytes()).await.unwrap();
                }
            });
            Self { url, requests }
        }
    }

    async fn read_request_head(socket: &mut tokio::net::TcpStream) -> String {
        let mut request = Vec::new();
        let mut buffer = [0; 4096];
        loop {
            let read = socket.read(&mut buffer).await.unwrap();
            request.extend_from_slice(&buffer[..read]);
            let text = String::from_utf8_lossy(&request);
            if let Some(end) = text.find("\r\n\r\n") {
                return text[..end].to_owned();
            }
        }
    }

    async fn signed_in(dir: &Path, service_url: &str) -> Arc<Account> {
        let account = Account::open(dir).unwrap();
        let record = AccountRecord {
            service: CloudServiceId::canonicalize(service_url).unwrap(),
            subject: "subject".into(),
            name: None,
            email: None,
            picture: None,
            bound_at_ms: 1,
            session_token: Some("amux_session_1".into()),
        };
        account.bind(record).await.unwrap();
        account
    }

    /// A file a later build wrote still opens, as 0.8.4 did not with one
    /// holding a key it had dropped.
    #[tokio::test]
    async fn an_account_file_with_a_key_this_build_does_not_know_still_opens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(ACCOUNT_FILE);
        signed_in(dir.path(), "https://account.example").await;
        let mut file: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        file["added_later"] = serde_json::Value::Bool(true);
        std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        let opened = Account::open(dir.path()).unwrap();
        assert_eq!(opened.record().unwrap().subject, "subject");
        assert_eq!(opened.binding(), Binding::SignedIn);
    }

    /// A legacy OAuth account file carrying `refresh_token` and `client_id`
    /// without `session_token` opens cleanly as `SignedOut`.
    #[test]
    fn a_legacy_oauth_account_file_opens_as_signed_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(ACCOUNT_FILE);
        let legacy = serde_json::json!({
            "service": "https://account.example",
            "subject": "subject",
            "name": "Ada",
            "email": "ada@example.com",
            "picture": null,
            "bound_at_ms": 1,
            "refresh_token": "old-oauth-refresh",
            "client_id": "cli"
        });
        std::fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        let opened = Account::open(dir.path()).unwrap();
        assert_eq!(opened.binding(), Binding::SignedOut);
        assert_eq!(opened.record().unwrap().subject, "subject");
    }

    #[tokio::test]
    async fn signing_in_or_out_forgets_the_kept_relay_token() {
        use crate::edge::token::{StoredToken, load_token, store_token};
        let dir = tempfile::tempdir().unwrap();
        let endpoint = LogoutEndpoint::start().await;
        // Whole seconds: the file keeps milliseconds.
        let fetched_at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let kept = StoredToken {
            token: "relay-1".into(),
            expires_at: fetched_at + Duration::from_secs(3600),
            fetched_at,
            tier: crate::Tier::Pro,
            host: "relay.example".into(),
            port: 4433,
        };
        store_token(dir.path(), &kept).unwrap();
        let account = signed_in(dir.path(), &endpoint.url).await;
        assert_eq!(load_token(dir.path()).unwrap(), None, "signing in");

        store_token(dir.path(), &kept).unwrap();
        account.sign_out().await.unwrap();
        assert_eq!(load_token(dir.path()).unwrap(), None, "signing out");
        assert_eq!(
            *endpoint.requests.lock().unwrap(),
            vec![RecordedLogout {
                path: "/api/auth/logout".to_owned(),
                authorization: Some("Bearer amux_session_1".to_owned()),
            }]
        );
        let reopened = Account::open(dir.path()).unwrap().record().unwrap();
        assert_eq!(reopened.session_token, None, "still signed out");
    }

    #[tokio::test]
    async fn access_token_returns_the_stored_session_token_without_network() {
        let dir = tempfile::tempdir().unwrap();
        // Unreachable URL: proving access_token() never makes a network call.
        let account = signed_in(dir.path(), "http://127.0.0.1:1").await;
        let credentials = AccountCredentials(account.clone());
        let token = credentials.access_token().await.unwrap();
        assert_eq!(token.bearer, "amux_session_1");
        assert_eq!(token.expires_at, None);
    }
}
