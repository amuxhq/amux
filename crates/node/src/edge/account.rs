//! A profile's account: which cloud account the profile is bound to, and
//! the opaque first-party session token (`amux_...`) that signs it in.
//!
//! One private file, `profiles/<id>/account`, written whole on every change.
//! Its absence is an unbound profile; a binding without a session token is a
//! profile that signed out but stays tied to its account. Signing in or out
//! also forgets the relay token the profile keeps beside it.
//!
//! A sandbox's profile is never bound: its agent could read a session token
//! and act as the person. It is given a token of its own instead, which the
//! account service takes for the relay and for pushes alone, and which is
//! kept here in memory: whoever starts the sandbox's daemon has it on disk.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use link_layer::identity::atomic_replace_private;
use serde::{Deserialize, Serialize};

use crate::HostId;
use crate::account_service::{
    self, AccountError, AccountService, CloudServiceId, SandboxTokenError, UserInfo,
};
use crate::grpc::wire_error;

pub const ACCOUNT_FILE: &str = "account";

/// The account a profile is bound to, as its file keeps it. Unknown keys
/// are ignored: a later build may add one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountRecord {
    pub service: CloudServiceId,
    /// The account's subject at that service: what makes two logins the
    /// same account.
    pub subject: String,
    pub name: Option<String>,
    pub email: Option<String>,
    /// The profile picture's URL, as the service said at sign-in.
    pub picture: Option<String>,
    /// The free trial of Pro the account can start, as the service last
    /// said; none once it has had Pro.
    pub trial_days: Option<u32>,
    pub bound_at_ms: i64,
    /// The opaque session token (`amux_...`) sent directly as
    /// `Authorization: Bearer <token>` to the account service. Absent after a
    /// sign-out.
    pub session_token: Option<String>,
}

/// A login proven with its account service: the session token that presents
/// it, and who it is.
#[derive(Clone, Debug)]
pub struct Login {
    pub service: CloudServiceId,
    pub session_token: String,
    pub info: UserInfo,
}

/// Writes the account file of a profile that signed in at `service` as
/// `subject` and has signed out since, as this build writes one. For test
/// infrastructure that needs a profile tied to an account with no service
/// to sign in at; a signed-out profile dials nothing.
#[cfg(any(test, feature = "testing"))]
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
        trial_days: None,
        bound_at_ms: 1,
        session_token: None,
    };
    Account::open(profile_dir)?.write(record)
}

/// Where a profile stands with its account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    /// Never signed in.
    Unbound,
    SignedIn,
    /// Signed out, still tied to its account.
    SignedOut,
}

/// The account file and its opaque session token.
pub struct Account {
    path: PathBuf,
    record: Mutex<Option<AccountRecord>>,
    /// What a sandbox holds in place of a session.
    sandbox: Mutex<Option<(CloudServiceId, String)>>,
    /// Serializes writes to the account file (bind, sign-out, profile sync).
    changes: tokio::sync::Mutex<()>,
    /// Called after each change to the record: this host's own entry says
    /// whether it is signed in.
    changed: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// Counts every change to the record a client sees.
    revision: tokio::sync::watch::Sender<u64>,
}

impl Account {
    pub fn open(profile_dir: &Path) -> io::Result<Arc<Self>> {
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
            sandbox: Mutex::new(None),
            changes: tokio::sync::Mutex::new(()),
            changed: std::sync::OnceLock::new(),
            revision: tokio::sync::watch::Sender::new(0),
        }))
    }

    pub fn record(&self) -> Option<AccountRecord> {
        self.record.lock().unwrap().clone()
    }

    /// Rings on every change to the record a client sees.
    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<u64> {
        self.revision.subscribe()
    }

    fn moved(&self) {
        self.revision.send_modify(|revision| *revision += 1);
    }

    pub fn binding(&self) -> Binding {
        match &*self.record.lock().unwrap() {
            None => Binding::Unbound,
            Some(record) if record.session_token.is_some() => Binding::SignedIn,
            Some(_) => Binding::SignedOut,
        }
    }

    /// Whether the cloud link should run: bound and signed in, or a sandbox
    /// with its token.
    pub fn wants_cloud(&self) -> bool {
        self.bearer().is_some()
    }

    /// The account service that gives this profile relay credentials and
    /// takes its pushes, and what it presents there.
    pub fn bearer(&self) -> Option<(CloudServiceId, String)> {
        let sandbox = self.sandbox.lock().unwrap().clone();
        sandbox.or_else(|| self.login())
    }

    /// Takes the token this sandbox was given; whether it is another than
    /// the one it had.
    pub(crate) fn take_sandbox_token(&self, service: CloudServiceId, token: String) -> bool {
        let given = Some((service, token));
        let mut held = self.sandbox.lock().unwrap();
        if *held == given {
            return false;
        }
        *held = given;
        drop(held);
        if let Some(changed) = self.changed.get() {
            changed();
        }
        self.moved();
        true
    }

    /// A new token for the sandbox `sandbox`, made on this profile's
    /// account. Any it has already stay good.
    pub(crate) async fn make_sandbox_token(
        &self,
        sandbox: HostId,
    ) -> Result<wire::CloudToken, SandboxTokenError> {
        let (service, session) = self.login().ok_or(SandboxTokenError::SignedOut)?;
        let token =
            account_service::make_sandbox_token(service.as_str(), &session, sandbox).await?;
        Ok(wire::CloudToken {
            service: service.as_str().to_owned(),
            token,
        })
    }

    /// Ends every token the sandbox `sandbox` has.
    pub(crate) async fn end_sandbox_tokens(
        &self,
        sandbox: HostId,
    ) -> Result<(), SandboxTokenError> {
        let (service, session) = self.login().ok_or(SandboxTokenError::SignedOut)?;
        account_service::end_sandbox_tokens(service.as_str(), &session, sandbox).await
    }

    pub fn service(&self) -> Option<CloudServiceId> {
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

    /// Binds the profile to the account `login` is, or signs a bound profile
    /// in again, `now_ms` being the time in milliseconds since 1970.
    pub async fn sign_in(&self, login: Login, now_ms: i64) -> io::Result<()> {
        let Login {
            service,
            session_token,
            info,
        } = login;
        self.bind(AccountRecord {
            service,
            subject: info.sub,
            name: info.name,
            email: info.email,
            picture: info.picture,
            trial_days: info.trial_days,
            bound_at_ms: self.record().map_or(now_ms, |record| record.bound_at_ms),
            session_token: Some(session_token),
        })
        .await
    }

    async fn bind(&self, record: AccountRecord) -> io::Result<()> {
        let _change = self.changes.lock().await;
        self.forget_relay_token()?;
        self.write(record)?;
        Ok(())
    }

    /// Forgets the session token and keeps the binding. The session is revoked
    /// at its service (`POST /api/auth/logout`) first, so a copy taken earlier
    /// stops working immediately; a service that cannot be reached or refuses
    /// is warned of, and the sign-out goes ahead.
    pub async fn sign_out(&self, accounts: &impl AccountService) -> io::Result<()> {
        let _change = self.changes.lock().await;
        if let Some((service, session_token)) = self.login()
            && let Err(error) = accounts.revoke(service.as_str(), &session_token).await
        {
            tracing::warn!(
                %error,
                service = service.as_str(),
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

    /// Reads who the account is with `session_token` (`GET /api/me`), and
    /// keeps what changed: the name, email, picture and the trial it can
    /// start onto the record (only the binding the token belongs to). What
    /// the account has bought is not
    /// read here: the relay credential says what the relay carries, and a
    /// client that shows a subscription asks the account service itself.
    pub async fn read_account(
        &self,
        accounts: &impl AccountService,
        session_token: &str,
    ) -> Result<(), String> {
        let service = self.service().ok_or("the profile is not bound")?;
        let info = accounts
            .who_is(service.as_str(), session_token)
            .await
            .map_err(|error| error.to_string())?;
        let _change = self.changes.lock().await;
        if let Some(record) = self.record().filter(|record| {
            record.service == service
                && record.subject == info.sub
                && record.session_token.as_deref() == Some(session_token)
        }) && (
            &record.name,
            &record.email,
            &record.picture,
            record.trial_days,
        ) != (&info.name, &info.email, &info.picture, info.trial_days)
        {
            self.write(AccountRecord {
                name: info.name,
                email: info.email,
                picture: info.picture,
                trial_days: info.trial_days,
                ..record
            })
            .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// A relay token belongs to the login that fetched it: signing in or
    /// out forgets it before the record changes.
    pub(crate) fn forget_relay_token(&self) -> io::Result<()> {
        match self.path.parent() {
            Some(profile) => super::token::forget_token(profile),
            None => Ok(()),
        }
    }

    /// The stored opaque session token, which every call to the account
    /// service presents as its bearer; none once signed out. It is never
    /// refreshed: a 401 from the service leaves signing in again the only
    /// mend.
    pub fn session_token(&self) -> Option<String> {
        self.record()?.session_token
    }

    /// The service the profile is signed in at and the token that says so.
    fn login(&self) -> Option<(CloudServiceId, String)> {
        let record = self.record()?;
        Some((record.service, record.session_token?))
    }

    /// A one-time ticket from the account service that signs `peer` in to
    /// this profile's account.
    pub async fn mint_ticket(
        &self,
        accounts: &impl AccountService,
        peer: HostId,
    ) -> Result<String, wire::Error> {
        let (service, token) = self.login().ok_or_else(|| {
            wire_error(
                wire::ErrorCode::FailedPrecondition,
                "this profile is signed out",
            )
        })?;
        accounts
            .mint_ticket(service.as_str(), &token, peer)
            .await
            .map_err(unavailable)
    }

    /// A link, good once and for minutes, that signs the browser in to this
    /// account and opens `path` on its account service: how a computer
    /// signed in some other way (from a paired phone) shows its person the
    /// account's pages with no second sign-in in the browser. `path` is that
    /// service's own: relative, and never another site's.
    pub async fn web_link(
        &self,
        accounts: &impl AccountService,
        path: &str,
    ) -> Result<String, wire::Error> {
        if !path.starts_with('/') || path.starts_with("//") || path.contains('\\') {
            return Err(wire_error(
                wire::ErrorCode::InvalidArgument,
                "the path is a page of the account service, such as /offer",
            ));
        }
        let (service, token) = self.login().ok_or_else(|| {
            wire_error(
                wire::ErrorCode::FailedPrecondition,
                "the profile is not signed in",
            )
        })?;
        accounts
            .web_link(service.as_str(), &token, path)
            .await
            .map_err(unavailable)
    }
}

fn unavailable(error: AccountError) -> wire::Error {
    wire_error(wire::ErrorCode::Unavailable, error.to_string())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime};

    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;

    use super::*;
    use crate::account_service::OverHttps;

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
            trial_days: None,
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

    /// The relay and pushes get a sandbox's token. What asks for a session
    /// (reports, usage events, tickets for other devices) finds none, and
    /// the profile is bound to nobody.
    #[test]
    fn a_sandboxs_token_is_a_bearer_and_never_a_session() {
        let dir = tempfile::tempdir().unwrap();
        let account = Account::open(dir.path()).unwrap();
        assert!(!account.wants_cloud());
        let service = CloudServiceId::canonicalize("https://amux.sh").unwrap();

        assert!(account.take_sandbox_token(service.clone(), "amuxsbx_1".into()));
        assert!(!account.take_sandbox_token(service.clone(), "amuxsbx_1".into()));

        assert_eq!(account.bearer(), Some((service, "amuxsbx_1".to_owned())));
        assert!(account.wants_cloud());
        assert_eq!(account.session_token(), None);
        assert_eq!(account.binding(), Binding::Unbound);
        assert!(!dir.path().join(ACCOUNT_FILE).exists());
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
        account.sign_out(&OverHttps).await.unwrap();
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
}
