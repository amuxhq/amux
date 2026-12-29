//! The relay a topology declares, and the cloud that hands out its
//! credentials.
//!
//! One [`Relay`] is a production [`CloudLinkServer`] serving its QUIC
//! carrier and its TCP fallback on loopback, beside a stand-in for the
//! cloud: the session endpoints a sign-in and sign-out call (device code,
//! ticket, logout, `/api/me`), the connect call that mints a relay
//! credential for the account's current tier, and the plan read a phone
//! makes (`/api/graphql`). Credentials expire on the net's policy clock. Each host dials the relay's QUIC
//! carrier through its own [`UdpGate`], so a test can take UDP away from
//! one host and give it back.

use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use agent_dir::Clock;
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use node::harness::{
    AuthenticatedLinkUser, LinkTokenAuthenticator, Tier, relay_quic_server_config_from_der,
};
use node::{CloudLinkServer, CloudOptions, RelayIdentity, RelayQuic};
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::gate::UdpGate;
use crate::topology::{RelayDecl, TierDecl};

/// The name the relay's certificate is issued to, and the host the cloud
/// names for it.
pub const RELAY_HOST: &str = "localhost";
/// How long a relay credential lives on the policy clock unless a story
/// sets another lifetime with [`Relay::set_credential_ttl`].
pub const CREDENTIAL_TTL: Duration = Duration::from_secs(600);

/// One account the cloud knows.
#[derive(Clone, Debug)]
struct Account {
    user: Uuid,
    tier: Tier,
    /// When it last went from Pro to Free, on the policy clock: the moment
    /// its access ended, as the plan read says.
    lapsed_ms: Option<i64>,
    /// Every call its session token makes is refused, as for a revoked
    /// session.
    revoked: bool,
}

/// A relay credential the cloud minted.
#[derive(Clone, Debug)]
struct Minted {
    user: Uuid,
    expires_ms: i64,
    tier: Tier,
    /// The one host the relay takes it from, on a sandbox's.
    only_host: Option<Uuid>,
}

#[derive(Default)]
struct CloudState {
    accounts: BTreeMap<String, Account>,
    minted: HashMap<String, Minted>,
    /// The tokens sandboxes hold, each with its account and its host.
    sandboxes: BTreeMap<String, (String, Uuid)>,
    /// Every connect call, by account, in order.
    connects: Vec<String>,
    /// Every credential the relay was shown, in order.
    presented: Vec<String>,
    /// Accounts whose session was revoked via `POST /api/auth/logout`, in order.
    logouts: Vec<String>,
    /// How far the relay's clock runs ahead of the hosts'.
    ahead: Duration,
    /// How long credentials minted from now on live, when not the default.
    ttl: Option<Duration>,
    /// Every report handed to the account service, in order, the refused
    /// ones too.
    reports: Vec<Received>,
    /// Why the account service turns reports down from now on, if it does.
    refusing: Option<String>,
    /// Each account's picture, where it has one.
    pictures: BTreeMap<String, String>,
    /// Device sign-ins started, in order: the code a person enters, and
    /// the account that approved it once one has.
    devices: Vec<(String, Option<String>)>,
    /// Sign-in tickets minted, in order.
    tickets: Vec<Ticket>,
    /// The client kind each ticket redemption named, and whether it was
    /// honoured, in order.
    redeemed: Vec<(String, bool)>,
    /// One-time web sign-in links handed out, in order: the account and
    /// the path each opens.
    web_links: Vec<(String, String)>,
    /// The hosts each notification was for, and who sent it: the sandbox,
    /// or none for a device of the account's.
    pushes: Vec<(Option<Uuid>, Vec<Uuid>)>,
    /// The host every ticket is minted for from now on, whatever the
    /// offerer named, when a story sets one.
    tickets_for: Option<String>,
    /// Whether ticket requests are turned down, as an account service that
    /// is having trouble answers them.
    refusing_tickets: bool,
    refusing_connects: bool,
    refused_connects: usize,
}

/// A one-time sign-in ticket: the account it signs in to, the host it was
/// minted for, and whether it was spent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub ticket: String,
    pub account: String,
    pub host_id: String,
    pub spent: bool,
}

/// A report handed to the account service: whose, each multipart section
/// by the file it carries, and why it was refused if it was.
#[derive(Clone, Debug)]
pub struct Received {
    /// None when the sender was signed in to nothing.
    pub account: Option<String>,
    pub files: Vec<(String, Vec<u8>)>,
    pub refused: Option<String>,
}

impl Received {
    /// The file `name` carried, if the report had one.
    pub fn file(&self, name: &str) -> Option<&[u8]> {
        self.files
            .iter()
            .find(|(carried, _)| carried == name)
            .map(|(_, bytes)| bytes.as_slice())
    }
}

struct Cloud {
    state: Mutex<CloudState>,
    clock: Arc<dyn Clock>,
    quic_port: u16,
    /// Where the hosts reach this service, for the pages it names.
    url: String,
}

pub struct Relay {
    server: CloudLinkServer,
    host_id: Uuid,
    url: String,
    /// The same service for a client outside the net.
    client_url: String,
    tcp: SocketAddr,
    quic: SocketAddr,
    quic_roots: rustls::RootCertStore,
    /// The relay's self-signed certificate, DER, for a client outside the
    /// net to trust its QUIC carrier by.
    quic_root: Vec<u8>,
    /// The same certificate as PEM, for a daemon process to trust.
    quic_root_pem: String,
    serving: node::RelayServing,
    cloud: Arc<Cloud>,
    tasks: Vec<JoinHandle<()>>,
}

impl Relay {
    /// Starts the relay and the cloud for `decl`'s accounts, their
    /// credentials timed by `clock`.
    /// The account service listens on loopback for the hosts and, when
    /// `client_ip` is named, there as well for a client outside this Mac: a
    /// Mac cannot reach its own address on a phone's USB link, whose
    /// packets go out to the phone rather than back to the Mac.
    pub async fn start(
        decl: &RelayDecl,
        clock: Arc<dyn Clock>,
        client_ip: Option<std::net::IpAddr>,
    ) -> std::io::Result<Self> {
        let (quic_server, quic_roots, quic_root, quic_root_pem) = quic_configs();
        let udp = std::net::UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0)))?;
        let quic = udp.local_addr()?;
        let mut state = CloudState::default();
        for account in &decl.accounts {
            state.accounts.insert(
                account.name.clone(),
                Account {
                    user: Uuid::new_v4(),
                    tier: account.tier.into(),
                    lapsed_ms: None,
                    revoked: false,
                },
            );
        }
        let http = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}", http.local_addr()?);
        let cloud = Arc::new(Cloud {
            state: Mutex::new(state),
            clock: clock.clone(),
            quic_port: quic.port(),
            url: url.clone(),
        });
        let host_id = Uuid::new_v4();
        let server = CloudLinkServer::new(
            RelayIdentity {
                host_id,
                name: "relay".to_owned(),
                authenticator: Arc::new(Presented(cloud.clone())),
                clock,
            },
            // No story reads a dump the relay's core asks for.
            None,
        );
        let tcp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let tcp = tcp_listener.local_addr()?;
        let serving = server.serve_tcp(udp, tcp_listener, quic_server)?;
        let mut tasks = vec![tokio::spawn(serve_cloud(http, cloud.clone()))];
        let client_url = match client_ip {
            Some(ip) => {
                let outside = tokio::net::TcpListener::bind(SocketAddr::new(ip, 0)).await?;
                let client_url = format!("http://{}", outside.local_addr()?);
                tasks.push(tokio::spawn(serve_cloud(outside, cloud.clone())));
                client_url
            }
            None => url.clone(),
        };
        Ok(Self {
            server,
            host_id,
            url,
            client_url,
            tcp,
            quic,
            quic_roots,
            quic_root,
            quic_root_pem,
            serving,
            cloud,
            tasks,
        })
    }

    /// The production relay server, for what it can say about its links.
    pub fn server(&self) -> &CloudLinkServer {
        &self.server
    }

    /// The relay's own host id: what a stream addressed to the relay names.
    pub fn host_id(&self) -> Uuid {
        self.host_id
    }

    /// The cloud a sign-in names.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The cloud as a client outside the net reaches it: the same service
    /// as [`Relay::url`], on the client address when the net has one.
    pub fn client_url(&self) -> &str {
        &self.client_url
    }

    /// The relay's plaintext TCP carrier, which a client outside the net
    /// dials instead of where the account service names it.
    pub fn tcp(&self) -> SocketAddr {
        self.tcp
    }

    /// The relay's QUIC carrier, which a client outside the net dials
    /// instead of where the account service names it, trusting
    /// [`Relay::quic_root`].
    pub fn quic(&self) -> SocketAddr {
        self.quic
    }

    /// The relay's self-signed certificate, DER.
    pub fn quic_root(&self) -> &[u8] {
        &self.quic_root
    }

    /// The relay's self-signed certificate, PEM: what a debug daemon process
    /// is told to trust (`AMUX_CLOUD_TLS_CA`) to reach the relay where the
    /// account service names it.
    pub fn quic_root_pem(&self) -> &str {
        &self.quic_root_pem
    }

    /// Every report handed to the account service, in order.
    pub fn reports(&self) -> Vec<Received> {
        self.cloud.state.lock().unwrap().reports.clone()
    }

    /// Turns reports down from now on with `reason`, as the real service
    /// does one it cannot take; `None` takes them again.
    pub fn refuse_reports(&self, reason: Option<String>) {
        self.cloud.state.lock().unwrap().refusing = reason;
    }

    /// Gives `account` a picture from its next userinfo read on.
    pub fn set_picture(&self, account: &str, url: &str) {
        self.cloud
            .state
            .lock()
            .unwrap()
            .pictures
            .insert(account.to_owned(), url.to_owned());
    }

    /// The codes of the device sign-ins started so far, in order.
    pub fn device_codes(&self) -> Vec<String> {
        let state = self.cloud.state.lock().unwrap();
        state.devices.iter().map(|(code, _)| code.clone()).collect()
    }

    /// Approves the device sign-in whose code is `user_code` as `account`,
    /// as a person who opened the page and signed in would.
    pub fn approve_device(&self, user_code: &str, account: &str) {
        let mut state = self.cloud.state.lock().unwrap();
        if let Some((_, approved)) = state.devices.iter_mut().find(|(code, _)| code == user_code) {
            *approved = Some(account.to_owned());
        }
    }

    /// The opaque session token a person signing in as `account` hands the daemon.
    pub fn login(account: &str) -> String {
        format!("amux_session-{account}")
    }

    /// What the relay knows `account` by.
    pub fn user(&self, account: &str) -> Option<Uuid> {
        self.cloud
            .state
            .lock()
            .unwrap()
            .accounts
            .get(account)
            .map(|known| known.user)
    }

    /// Adds an account the net did not declare.
    pub fn add_account(&self, account: &str, tier: Tier) -> Uuid {
        let user = Uuid::new_v4();
        self.cloud.state.lock().unwrap().accounts.insert(
            account.to_owned(),
            Account {
                user,
                tier,
                lapsed_ms: None,
                revoked: false,
            },
        );
        user
    }

    /// What `account` buys from its next credential and its next plan
    /// read on.
    pub fn set_tier(&self, account: &str, tier: Tier) {
        let now = self.cloud.clock.now_ms();
        if let Some(known) = self.cloud.state.lock().unwrap().accounts.get_mut(account) {
            known.lapsed_ms = match (known.tier, tier) {
                (Tier::Pro, Tier::Free) => Some(now),
                (_, Tier::Pro) => None,
                _ => known.lapsed_ms,
            };
            known.tier = tier;
        }
    }

    /// What `account` buys now.
    pub fn tier(&self, account: &str) -> Option<Tier> {
        self.cloud
            .state
            .lock()
            .unwrap()
            .accounts
            .get(account)
            .map(|known| known.tier)
    }

    /// Revokes `account`'s session: every call carrying its session token
    /// is refused, as for a person who signed out everywhere.
    pub fn revoke(&self, account: &str) {
        if let Some(known) = self.cloud.state.lock().unwrap().accounts.get_mut(account) {
            known.revoked = true;
        }
    }

    /// Runs the relay's clock `ahead` of the hosts': each credential minted
    /// from now on lapses at the relay that much sooner than the expiry its
    /// host is told, as for a host whose clock is behind.
    pub fn run_ahead(&self, ahead: Duration) {
        self.cloud.state.lock().unwrap().ahead = ahead;
    }

    /// Mints credentials that live `ttl` from now on, as an account service
    /// issuing week-long tokens does.
    pub fn set_credential_ttl(&self, ttl: Duration) {
        self.cloud.state.lock().unwrap().ttl = Some(ttl);
    }

    /// Every connect call so far, by account: each one is a credential the
    /// account service issued.
    pub fn connects(&self) -> Vec<String> {
        self.cloud.state.lock().unwrap().connects.clone()
    }

    /// Every account whose session was revoked via `POST /api/auth/logout`, in order.
    pub fn logouts(&self) -> Vec<String> {
        self.cloud.state.lock().unwrap().logouts.clone()
    }

    /// Every sign-in ticket minted so far, in order.
    pub fn tickets(&self) -> Vec<Ticket> {
        self.cloud.state.lock().unwrap().tickets.clone()
    }

    /// The client kind each ticket redemption named, and whether the
    /// ticket was honoured, in order.
    pub fn redeemed(&self) -> Vec<(String, bool)> {
        self.cloud.state.lock().unwrap().redeemed.clone()
    }

    /// The hosts each notification taken so far was for, and the sandbox that
    /// sent it, where one did. What it says is sealed to them.
    pub fn pushes(&self) -> Vec<(Option<Uuid>, Vec<Uuid>)> {
        self.cloud.state.lock().unwrap().pushes.clone()
    }

    /// Every one-time web sign-in link handed out: the account and path.
    pub fn web_links(&self) -> Vec<(String, String)> {
        self.cloud.state.lock().unwrap().web_links.clone()
    }

    /// Mints every ticket from now on for `host_id` (lowercase hex),
    /// whatever host the offerer names: as if an offerer handed on a ticket
    /// minted for another of its peers.
    pub fn mint_tickets_for(&self, host_id: Option<&str>) {
        self.cloud.state.lock().unwrap().tickets_for = host_id.map(str::to_owned);
    }

    /// Answers no request for a relay credential from now on, as an account
    /// service that is down; `false` mints them again.
    pub fn refuse_connects(&self, refusing: bool) {
        self.cloud.state.lock().unwrap().refusing_connects = refusing;
    }

    /// How many requests for a relay credential were refused.
    pub fn refused_connects(&self) -> usize {
        self.cloud.state.lock().unwrap().refused_connects
    }

    /// Turns every sign-in ticket request down from now on, as an account
    /// service having trouble does; `false` mints them again.
    pub fn refuse_tickets(&self, refusing: bool) {
        self.cloud.state.lock().unwrap().refusing_tickets = refusing;
    }

    /// Mints a ticket for `account` and `host_id` as the account service
    /// would for one of that account's devices: for a story that hands a
    /// host a ticket minted for another.
    pub fn mint_ticket(&self, account: &str, host_id: &str) -> String {
        self.cloud.mint_ticket(account, host_id)
    }

    /// Every credential the relay was shown so far, in Hello or Reauth.
    pub fn presented(&self) -> Vec<String> {
        self.cloud.state.lock().unwrap().presented.clone()
    }

    /// What the relay's forwarder has done with the packets hosts sent it
    /// to forward: forwarded, held from senders not yet admitted, and of
    /// those released or dropped.
    pub fn forward_counts(&self) -> node::forwarder::Counts {
        self.server.forward_counts().unwrap_or_default()
    }

    /// Which hosts `account` holds relay links from, and how many each.
    pub async fn links(&self, account: &str) -> Vec<(Uuid, usize)> {
        match self.user(account) {
            Some(user) => self.server.user_links(user).await,
            None => Vec::new(),
        }
    }

    /// The cloud options a host dials this relay with: TCP straight to the
    /// relay, QUIC through `gate`.
    pub fn cloud_options(&self, gate: &UdpGate) -> CloudOptions {
        CloudOptions {
            relay_tcp: Some(self.tcp),
            relay_quic: Some(RelayQuic {
                addr: gate.addr(),
                roots: self.quic_roots.clone(),
            }),
        }
    }

    /// A gate in front of the relay's QUIC carrier.
    pub async fn gate(&self) -> std::io::Result<UdpGate> {
        UdpGate::start(self.quic).await
    }

    /// A gate in front of the QUIC carrier whose front listens on `front`.
    pub fn gate_on(&self, front: std::net::IpAddr) -> std::io::Result<UdpGate> {
        UdpGate::bind_on(front, Some(self.quic))
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.serving.close();
        for task in &self.tasks {
            task.abort();
        }
    }
}

impl From<TierDecl> for Tier {
    fn from(tier: TierDecl) -> Self {
        match tier {
            TierDecl::Pro => Tier::Pro,
            TierDecl::Free => Tier::Free,
        }
    }
}

/// The relay's check of a credential: one the cloud minted, until its
/// expiry.
struct Presented(Arc<Cloud>);

#[tonic::async_trait]
impl LinkTokenAuthenticator for Presented {
    async fn authenticate_token(
        &self,
        token: &str,
    ) -> Result<AuthenticatedLinkUser, tonic::Status> {
        let mut state = self.0.state.lock().unwrap();
        state.presented.push(token.to_owned());
        let minted = state
            .minted
            .get(token)
            .cloned()
            .ok_or_else(|| tonic::Status::unauthenticated("unknown credential"))?;
        // The account service's tokens carry their expiry, which the relay
        // checks as it reads one: a lapsed credential is refused at Hello,
        // never admitted until a timer finds it out.
        if minted.expires_ms <= self.0.clock.now_ms() {
            return Err(tonic::Status::unauthenticated("expired credential"));
        }
        Ok(AuthenticatedLinkUser {
            user_id: minted.user,
            client_id: "cli".to_owned(),
            expires_at: SystemTime::UNIX_EPOCH + Duration::from_millis(minted.expires_ms as u64),
            tier: minted.tier,
            only_host: minted.only_host,
        })
    }
}

/// A `multipart/form-data` body's sections, by the name each carries.
fn sections(content_type: &str, body: &[u8]) -> Vec<(String, Vec<u8>)> {
    let Some(boundary) = content_type.split("boundary=").nth(1) else {
        return Vec::new();
    };
    let delimiter = format!("--{boundary}");
    let find = |from: usize, needle: &[u8]| {
        body[from..]
            .windows(needle.len())
            .position(|window| window == needle)
            .map(|at| from + at)
    };
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(start) = find(at, delimiter.as_bytes()) {
        let headers = start + delimiter.len() + 2;
        let Some(blank) = find(headers, b"\r\n\r\n") else {
            break;
        };
        let Some(end) = find(blank + 4, format!("\r\n{delimiter}").as_bytes()) else {
            break;
        };
        let head = String::from_utf8_lossy(&body[headers..blank]);
        let name = head
            .split("name=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or_default()
            .to_owned();
        out.push((name, body[blank + 4..end].to_vec()));
        at = end + 2;
    }
    out
}

async fn serve_cloud(listener: tokio::net::TcpListener, cloud: Arc<Cloud>) {
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        let cloud = cloud.clone();
        tokio::spawn(async move {
            let service = service_fn(move |request| {
                let cloud = cloud.clone();
                async move { Ok::<_, Infallible>(cloud.answer(request).await) }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}

impl Cloud {
    fn session_json(&self, account: &str) -> serde_json::Value {
        let state = self.state.lock().unwrap();
        let user_id = state
            .accounts
            .get(account)
            .map(|known| known.user.to_string())
            .unwrap_or_else(|| account.to_owned());
        let picture = state.pictures.get(account).cloned();
        serde_json::json!({
            "token": Relay::login(account),
            "expires_at": "2099-01-01T00:00:00Z",
            "session_id": Uuid::new_v4().to_string(),
            "user": {
                "id": user_id,
                "email": format!("{account}@example.com"),
                "name": account,
                "picture": picture,
            },
        })
    }

    async fn answer(&self, request: hyper::Request<Incoming>) -> hyper::Response<Full<Bytes>> {
        let path = request.uri().path().to_owned();
        let deleting = request.method() == hyper::Method::DELETE;
        let presented = request
            .headers()
            .get(hyper::header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .map(str::to_owned);
        let bearer = presented
            .as_deref()
            .and_then(|token| token.strip_prefix("amux_session-"))
            .map(str::to_owned);
        let content_type = request
            .headers()
            .get(hyper::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let body = request
            .into_body()
            .collect()
            .await
            .map(|body| body.to_bytes())
            .unwrap_or_default();
        let json_body = || serde_json::from_slice::<serde_json::Value>(&body).ok();
        match path.as_str() {
            "/api/auth/device" => {
                let mut state = self.state.lock().unwrap();
                let code = format!("CODE-{}", state.devices.len() + 1);
                state.devices.push((code.clone(), None));
                json(serde_json::json!({
                    "device_code": format!("device-{code}"),
                    "user_code": code,
                    "verification_uri": format!("{}/device", self.url),
                    "verification_uri_complete": format!("{}/device?userCode={code}", self.url),
                    "expires_in": 600,
                    "interval": 1,
                }))
            }
            "/api/auth/device/poll" => {
                let code = json_body()
                    .and_then(|v| v["device_code"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                let approved = self
                    .state
                    .lock()
                    .unwrap()
                    .devices
                    .iter()
                    .find(|(user_code, _)| format!("device-{user_code}") == code)
                    .and_then(|(_, approved)| approved.clone());
                match approved {
                    Some(account) => json(self.session_json(&account)),
                    None => status(
                        400,
                        serde_json::json!({
                            "error": "authorization_pending",
                            "error_description": "Waiting for approval.",
                        }),
                    ),
                }
            }
            // A sign-in ticket a paired device minted for this host: spent on
            // first presentation, and honoured only for the host it names.
            "/api/auth/tickets/redeem" => {
                let parsed = json_body();
                let ticket = parsed
                    .as_ref()
                    .and_then(|v| v["ticket"].as_str())
                    .unwrap_or_default()
                    .to_owned();
                let host = parsed
                    .as_ref()
                    .and_then(|v| v["host_id"].as_str())
                    .unwrap_or_default()
                    .to_owned();
                let client = parsed
                    .as_ref()
                    .and_then(|v| v["client"].as_str())
                    .unwrap_or_default()
                    .to_owned();
                let mut state = self.state.lock().unwrap();
                let honoured = state
                    .tickets
                    .iter_mut()
                    .find(|minted| minted.ticket == ticket && !minted.spent)
                    .and_then(|minted| {
                        minted.spent = true;
                        (minted.host_id == host).then(|| minted.account.clone())
                    });
                state.redeemed.push((client, honoured.is_some()));
                drop(state);
                match honoured {
                    Some(account) => json(self.session_json(&account)),
                    None => status(
                        400,
                        serde_json::json!({
                            "error": "invalid_grant",
                            "error_description": "The sign-in ticket is invalid or has expired.",
                        }),
                    ),
                }
            }
            "/api/auth/logout" => match bearer.filter(|account| self.signed_in(account)) {
                Some(account) => {
                    self.state.lock().unwrap().logouts.push(account);
                    hyper::Response::builder()
                        .status(204)
                        .body(Full::new(Bytes::new()))
                        .expect("a response")
                }
                None => status(401, serde_json::json!({})),
            },
            "/api/me" => match bearer.filter(|account| self.signed_in(account)) {
                Some(account) => {
                    let state = self.state.lock().unwrap();
                    let known = &state.accounts[&account];
                    let tier = match known.tier {
                        Tier::Pro => "pro",
                        Tier::Free => "free",
                    };
                    // Only an account that never had Pro can try it.
                    let trial_days =
                        (known.tier == Tier::Free && known.lapsed_ms.is_none()).then_some(7);
                    json(serde_json::json!({
                        "sub": account,
                        "name": account,
                        "email": format!("{account}@example.com"),
                        "picture": state.pictures.get(&account),
                        "tier": tier,
                        "trial_days": trial_days,
                    }))
                }
                None => status(401, serde_json::json!({})),
            },
            "/api/auth/tickets" => match bearer.filter(|account| self.signed_in(account)) {
                Some(_) if self.state.lock().unwrap().refusing_tickets => {
                    status(503, serde_json::json!({ "error": "unavailable" }))
                }
                Some(account) => {
                    let host =
                        json_body().and_then(|body| body["host_id"].as_str().map(str::to_owned));
                    match host {
                        Some(host) => json(serde_json::json!({
                            "ticket": self.mint_ticket(&account, &host),
                            "expires_in": 60,
                        })),
                        None => status(400, serde_json::json!({ "error": "host_id" })),
                    }
                }
                None => status(401, serde_json::json!({})),
            },
            "/api/auth/web-links" => match bearer.filter(|account| self.signed_in(account)) {
                Some(account) => {
                    let path = json_body()
                        .and_then(|body| body["path"].as_str().map(str::to_owned))
                        .filter(|path| path.starts_with('/') && !path.starts_with("//"));
                    match path {
                        Some(path) => {
                            let mut state = self.state.lock().unwrap();
                            state.web_links.push((account, path.clone()));
                            let n = state.web_links.len();
                            json(serde_json::json!({
                                "url": format!("{}/web-sign-in/{n}?next={path}", self.url),
                            }))
                        }
                        None => status(400, serde_json::json!({ "error": "path" })),
                    }
                }
                None => status(401, serde_json::json!({})),
            },
            "/api/connect" if self.refuses_connect() => status(503, serde_json::json!({})),
            "/api/connect" => {
                let sandbox = presented
                    .and_then(|token| self.state.lock().unwrap().sandboxes.get(&token).cloned());
                match (bearer.filter(|account| self.signed_in(account)), sandbox) {
                    (Some(account), _) => json(self.mint(&account, None)),
                    (None, Some((account, host))) => json(self.mint(&account, Some(host))),
                    (None, None) => status(401, serde_json::json!({})),
                }
            }
            "/api/sandboxes" => match bearer.filter(|account| self.signed_in(account)) {
                Some(account) => {
                    let host =
                        json_body().and_then(|body| body["host_id"].as_str()?.parse::<Uuid>().ok());
                    let mut state = self.state.lock().unwrap();
                    match host {
                        None => status(400, serde_json::json!({})),
                        Some(_) if state.accounts[&account].tier == Tier::Free => {
                            status(403, serde_json::json!({}))
                        }
                        Some(host) => {
                            let token = format!("amuxsbx_{}", Uuid::new_v4().simple());
                            state.sandboxes.insert(token.clone(), (account, host));
                            json(serde_json::json!({ "token": token }))
                        }
                    }
                }
                None => status(401, serde_json::json!({})),
            },
            path if deleting && path.starts_with("/api/sandboxes/") => {
                match bearer.filter(|account| self.signed_in(account)) {
                    Some(account) => {
                        let host = path["/api/sandboxes/".len()..].parse::<Uuid>().ok();
                        self.state
                            .lock()
                            .unwrap()
                            .sandboxes
                            .retain(|_, (whose, which)| *whose != account || Some(*which) != host);
                        status(204, serde_json::json!({}))
                    }
                    None => status(401, serde_json::json!({})),
                }
            }
            // The plan read a phone makes. Whatever the query asks, the
            // answer is the account's access: `pro`, when it ended, and why
            // it has it, the way the real account service words it.
            "/api/graphql" => match bearer.filter(|account| self.signed_in(account)) {
                Some(account) => json(serde_json::json!({
                    "data": {"me": {"access": self.access(&account)}},
                })),
                None => status(401, serde_json::json!({})),
            },
            "/api/push" => {
                let mut state = self.state.lock().unwrap();
                let sandbox = presented.and_then(|token| state.sandboxes.get(&token).cloned());
                let device = bearer.is_some_and(|account| {
                    let known = state.accounts.get(&account);
                    known.is_some_and(|known| !known.revoked)
                });
                if sandbox.is_none() && !device {
                    return status(401, serde_json::json!({}));
                }
                let asked = json_body().unwrap_or_default();
                let recipients = asked["recipients"].as_array().into_iter().flatten();
                let to = recipients.filter_map(|one| one["host_id"].as_str()?.parse().ok());
                let to = to.collect();
                state.pushes.push((sandbox.map(|(_, host)| host), to));
                status(202, serde_json::json!({}))
            }
            // A report bundle, kept as its sections; the receipt is the
            // real service's.
            "/api/reports" => match bearer {
                Some(account) if !self.signed_in(&account) => status(401, serde_json::json!({})),
                account => {
                    let mut state = self.state.lock().unwrap();
                    let refused = state.refusing.clone();
                    state.reports.push(Received {
                        account,
                        files: sections(&content_type, &body),
                        refused: refused.clone(),
                    });
                    let taken = state.reports.iter().filter(|r| r.refused.is_none()).count();
                    match refused {
                        Some(reason) => status(
                            422,
                            serde_json::json!({ "error": "invalid_report", "reason": reason }),
                        ),
                        None => status(
                            201,
                            serde_json::json!({
                                "id": format!("report-{taken}"),
                                "received_at": "2026-10-27T10:00:00Z",
                            }),
                        ),
                    }
                }
            },
            _ => status(404, serde_json::json!({})),
        }
    }

    fn mint_ticket(&self, account: &str, host_id: &str) -> String {
        let mut state = self.state.lock().unwrap();
        let ticket = format!("ticket-{}", state.tickets.len() + 1);
        let host_id = state
            .tickets_for
            .clone()
            .unwrap_or_else(|| host_id.to_owned());
        state.tickets.push(Ticket {
            ticket: ticket.clone(),
            account: account.to_owned(),
            host_id,
            spent: false,
        });
        ticket
    }

    fn refuses_connect(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        state.refused_connects += usize::from(state.refusing_connects);
        state.refusing_connects
    }

    fn signed_in(&self, account: &str) -> bool {
        self.state
            .lock()
            .unwrap()
            .accounts
            .get(account)
            .is_some_and(|known| !known.revoked)
    }

    /// An account's access as the plan read answers it. A Pro account was
    /// given its access (the net knows no purchases); one moved from Pro to
    /// Free had that access end when it moved; one that was always Free
    /// has none.
    fn access(&self, account: &str) -> serde_json::Value {
        let known = self.state.lock().unwrap().accounts[account].clone();
        let at = |ms: i64| {
            jiff::Timestamp::from_millisecond(ms)
                .expect("a time in range")
                .strftime("%Y-%m-%dT%H:%M:%SZ")
                .to_string()
        };
        match (known.tier, known.lapsed_ms) {
            (Tier::Pro, _) => serde_json::json!({
                "pro": true, "until": null, "grant": {"__typename": "Granted"},
            }),
            (Tier::Free, Some(lapsed)) => serde_json::json!({
                "pro": false, "until": at(lapsed), "grant": {"__typename": "Granted"},
            }),
            (Tier::Free, None) => serde_json::json!({"pro": false, "until": null, "grant": null}),
        }
    }

    fn mint(&self, account: &str, only_host: Option<Uuid>) -> serde_json::Value {
        let mut state = self.state.lock().unwrap();
        state.connects.push(account.to_owned());
        let known = state.accounts[account].clone();
        let token = format!("relay-{account}-{}", state.connects.len());
        let ttl = state.ttl.unwrap_or(CREDENTIAL_TTL);
        let expires_ms = self.clock.now_ms() + ttl.as_millis() as i64;
        let lapses_ms = expires_ms - state.ahead.as_millis() as i64;
        state.minted.insert(
            token.clone(),
            Minted {
                user: known.user,
                expires_ms: lapses_ms,
                tier: known.tier,
                only_host,
            },
        );
        let expires_at =
            jiff::Timestamp::from_millisecond(expires_ms).expect("a credential expiry in range");
        serde_json::json!({
            "host": RELAY_HOST,
            "port": self.quic_port,
            "token": token,
            "expires_at": expires_at.to_string(),
            "tier": match known.tier {
                Tier::Pro => "pro",
                Tier::Free => "free",
            },
        })
    }
}

fn json(body: serde_json::Value) -> hyper::Response<Full<Bytes>> {
    status(200, body)
}

fn status(code: u16, body: serde_json::Value) -> hyper::Response<Full<Bytes>> {
    hyper::Response::builder()
        .status(code)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(body.to_string())))
        .expect("a response")
}

/// A self-signed certificate for the relay's QUIC carrier, a client
/// configuration that trusts only it, and the certificate itself, as DER
/// and as PEM.
fn quic_configs() -> (quinn::ServerConfig, rustls::RootCertStore, Vec<u8>, String) {
    let rcgen::CertifiedKey { cert, signing_key } =
        rcgen::generate_simple_self_signed(vec![RELAY_HOST.to_owned()])
            .expect("a relay certificate");
    let der = rustls::pki_types::CertificateDer::from(cert.der().as_ref().to_vec());
    let server = relay_quic_server_config_from_der(
        vec![der.clone()],
        rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(
            signing_key.serialize_der(),
        )),
        &node::SessionTickets::in_memory(node::RELAY_TICKETS),
    )
    .expect("the relay's QUIC server configuration");
    let mut roots = rustls::RootCertStore::empty();
    roots.add(der).expect("the relay certificate as a root");
    (server, roots, cert.der().as_ref().to_vec(), cert.pem())
}
