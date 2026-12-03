//! The account service as the apps call it (`StatelessRequest::Account`):
//! a sign-in in the browser, what an account may do, a purchase, where its
//! notifications go, and deleting it.
//!
//! The iPhone and Android apps both ask here, so the requests, the answers'
//! shapes, how a refusal reads and the decisions in between (which page
//! stops a subscription that blocks a deletion, which store bought a
//! subscription, that an empty typed address confirms nothing) are made once
//! and cannot differ between them. What stays in each app is what only the
//! platform can do: the web sign-in sheet, the store's purchase flow,
//! opening a page, and keeping the session token, which every call takes as
//! an argument.
//!
//! A profile's runtime makes its own calls on the same service (the relay
//! credential, reports, notifications it sends) through `link-layer`; these
//! are the ones an app makes for the person in front of it.

use std::time::Duration;

use app_runtime::values::{
    AccountAccess, AccountFailure, AccountGrant, AccountReply, AccountRequest, DeletionAnswer,
    IssuedSession, PurchaseSource, PushEnvironment, PushRegistration, PushTransport, SignInPage,
    StorePurchase,
};
use base64::Engine as _;
use reqwest::header::ACCEPT;
use reqwest::{Method, StatusCode, Url};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// How long a call waits for the service before it reads as timed out.
const TIMEOUT: Duration = Duration::from_secs(30);

/// A sign-out is a courtesy to the service, so it waits less.
const SIGN_OUT_TIMEOUT: Duration = Duration::from_secs(10);

/// The scheme the service sends a sign-in back on. It derives the callback
/// from the client kind, `mobile`, rather than taking one per request.
const CALLBACK_SCHEME: &str = "amux";

/// Where an App Store subscription is managed: the system's own page.
const APP_STORE_SUBSCRIPTIONS: &str = "https://apps.apple.com/account/subscriptions";

/// Where a subscription bought on an Android phone is managed: Google's own
/// page, which opens in a browser anywhere.
const PLAY_STORE_SUBSCRIPTIONS: &str =
    "https://play.google.com/store/account/subscriptions?package=sh.amux.android";

/// The access read. Only the purchase's own fields are asked for: what a
/// grant says about itself is a reason (complimentary, employee, beta) that
/// no screen words differently, and `__typename` says which member came, so
/// a member added later reads as a grant.
const ACCESS_QUERY: &str = "{ me { access { pro until grant { __typename \
                            ... on Purchased { provider willRenew entitledUntil } } } } }";

/// Answers one call, blocking until the service does.
pub(crate) fn answer(request: AccountRequest) -> AccountReply {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            return AccountReply::Failed(AccountFailure::Network {
                message: error.to_string(),
            });
        }
    };
    runtime.block_on(reply(request))
}

async fn reply(request: AccountRequest) -> AccountReply {
    let outcome = match request {
        AccountRequest::StartSignIn { cloud, login_hint } => {
            start_sign_in(&cloud, login_hint.as_deref()).map(AccountReply::SignInPage)
        }
        AccountRequest::FinishSignIn {
            cloud,
            page,
            callback,
        } => finish_sign_in(&cloud, &page, &callback)
            .await
            .map(AccountReply::SignedIn),
        AccountRequest::SignOut { cloud, token } => {
            sign_out(&cloud, &token).await;
            Ok(AccountReply::Done)
        }
        AccountRequest::Access {
            cloud,
            token,
            store,
        } => access(&Service::new(&cloud, &token), store)
            .await
            .map(AccountReply::Access),
        AccountRequest::RecordPurchase {
            cloud,
            token,
            purchase,
        } => Service::new(&cloud, &token)
            .done(
                Method::POST,
                &["api", "purchases"],
                Some(purchase_body(&purchase)),
            )
            .await
            .map(|()| AccountReply::Done),
        AccountRequest::RegisterDevice {
            cloud,
            token,
            host,
            device,
        } => Service::new(&cloud, &token)
            .done(
                Method::PUT,
                &["api", "devices", &host],
                Some(device_body(&device)),
            )
            .await
            .map(|()| AccountReply::Done),
        AccountRequest::RemoveDevice { cloud, token, host } => Service::new(&cloud, &token)
            .done(Method::DELETE, &["api", "devices", &host], None)
            .await
            .map(|()| AccountReply::Done),
        AccountRequest::DeleteAccount {
            cloud,
            token,
            typed_address,
            store,
        } => delete_account(&Service::new(&cloud, &token), &typed_address, store)
            .await
            .map(AccountReply::Deletion),
    };
    outcome.unwrap_or_else(AccountReply::Failed)
}

// --- signing in ------------------------------------------------------------

/// The page a sign-in opens, with a fresh verifier and state.
fn start_sign_in(cloud: &str, login_hint: Option<&str>) -> Result<SignInPage, AccountFailure> {
    let verifier = secret()?;
    let state = secret()?;
    let url = authorize_url(cloud, &challenge(&verifier), &state, login_hint)?;
    Ok(SignInPage {
        url: url.into(),
        callback_scheme: CALLBACK_SCHEME.to_owned(),
        verifier,
        state,
    })
}

/// The URL the browser opens. Every sign-in asks for the service's account
/// chooser, which lists the accounts that browser has used and offers
/// another: without it the service carries on as whoever the browser is
/// signed in as, whichever account was meant. Signing back into an account
/// names it by its address, so the form has it filled in. The query is
/// form-encoded, so a `+` in an address arrives as a `+` rather than as a
/// space that would name somebody else's.
fn authorize_url(
    cloud: &str,
    challenge: &str,
    state: &str,
    login_hint: Option<&str>,
) -> Result<Url, AccountFailure> {
    let mut url = endpoint(cloud, &["sign-in", "app"])?;
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("client", "mobile")
            .append_pair("challenge", challenge)
            .append_pair("state", state)
            .append_pair("prompt", "select_account");
        if let Some(hint) = login_hint {
            query.append_pair("login_hint", hint);
        }
    }
    Ok(url)
}

/// Reads the callback. One that names an error, carries no code, or
/// answers a page this device did not open is refused here rather than
/// redeemed.
fn callback_code(callback: &str, state: &str) -> Result<String, AccountFailure> {
    let url = Url::parse(callback).map_err(|_| AccountFailure::NoSignIn)?;
    let value = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    if let Some(error) = value("error") {
        return Err(AccountFailure::Refused {
            reason: Some(value("error_description").unwrap_or(error)),
        });
    }
    if value("state").as_deref() != Some(state) {
        return Err(AccountFailure::OtherSignIn);
    }
    value("code")
        .filter(|code| !code.is_empty())
        .ok_or(AccountFailure::NoSignIn)
}

/// Redeems the callback's code with the page's verifier.
async fn finish_sign_in(
    cloud: &str,
    page: &SignInPage,
    callback: &str,
) -> Result<IssuedSession, AccountFailure> {
    #[derive(Deserialize)]
    struct Issued {
        token: String,
        user: User,
    }
    #[derive(Deserialize)]
    struct User {
        id: String,
        email: Option<String>,
        name: Option<String>,
        picture: Option<String>,
    }

    let code = callback_code(callback, &page.state)?;
    let issued: Issued = Service::anonymous(cloud)
        .ask(
            Method::POST,
            &["api", "auth", "exchange"],
            Some(json!({ "code": code, "code_verifier": page.verifier })),
        )
        .await?;
    // A session nobody can be named by is no session.
    if issued.token.trim().is_empty() || issued.user.id.trim().is_empty() {
        return Err(AccountFailure::Unreadable);
    }
    Ok(IssuedSession {
        token: issued.token,
        account: issued.user.id,
        email: issued.user.email.unwrap_or_default(),
        name: issued.user.name,
        picture: issued
            .user
            .picture
            .filter(|picture| !picture.trim().is_empty()),
    })
}

/// Revokes a session token nothing keeps. Whatever the service answers, the
/// app has let go of it.
async fn sign_out(cloud: &str, token: &str) {
    let mut service = Service::new(cloud, token);
    service.timeout = SIGN_OUT_TIMEOUT;
    let _ = service
        .send(Method::POST, &["api", "auth", "logout"], None)
        .await;
}

/// A secret made for one sign-in, in the alphabet a URL carries unescaped.
fn secret() -> Result<String, AccountFailure> {
    let mut bytes = [0u8; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).map_err(|_| {
        AccountFailure::Network {
            message: "this device made no secret to sign in with".to_owned(),
        }
    })?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

/// The PKCE challenge for a verifier: its SHA-256, base64url.
fn challenge(verifier: &str) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest.as_ref())
}

// --- what the account may do -------------------------------------------------

#[derive(Deserialize)]
struct AccessAnswer {
    data: Option<AccessData>,
}

#[derive(Deserialize)]
struct AccessData {
    me: Option<AccessMe>,
}

#[derive(Deserialize)]
struct AccessMe {
    access: Option<AccessNode>,
}

#[derive(Deserialize)]
struct AccessNode {
    pro: bool,
    until: Option<String>,
    grant: Option<GrantNode>,
}

#[derive(Deserialize)]
struct GrantNode {
    #[serde(rename = "__typename")]
    type_name: String,
    provider: Option<String>,
    #[serde(rename = "willRenew")]
    will_renew: Option<bool>,
    #[serde(rename = "entitledUntil")]
    entitled_until: Option<String>,
}

/// One read, and `pro` is the whole gate: not the tier a relay credential
/// carries, which goes stale between issues, and above all not the presence
/// of a billing record, since an account can be entitled without having
/// bought anything.
async fn access(
    service: &Service<'_>,
    store: PurchaseSource,
) -> Result<AccountAccess, AccountFailure> {
    let answer: AccessAnswer = service
        .ask(
            Method::POST,
            &["api", "graphql"],
            Some(json!({ "query": ACCESS_QUERY })),
        )
        .await?;
    Ok(answer
        .data
        .and_then(|data| data.me)
        .and_then(|me| me.access)
        .map_or(AccountAccess::NotEntitled, |node| access_of(&node, store)))
}

/// What the service's answer says the account may do.
fn access_of(node: &AccessNode, store: PurchaseSource) -> AccountAccess {
    let grant = node.grant.as_ref().map(|grant| grant_of(grant, store));
    // A date that does not read is no date: it never costs the account the
    // access `pro` gives it.
    let until = node.until.as_deref().and_then(millis);
    if node.pro {
        // Charged again only where something renews: a grant is billed on
        // no date, and a subscription cancelled but not yet run out renews
        // on none either, since the person paid for the period they are in.
        let renews_at_ms = node
            .grant
            .as_ref()
            .filter(|grant| grant.will_renew == Some(true))
            .and_then(|grant| grant.entitled_until.as_deref().and_then(millis).or(until));
        // Access with no explanation beside it is still access: demanding
        // one before believing `pro` would gate on the explanation.
        return AccountAccess::Active {
            grant: grant.unwrap_or(AccountGrant::Granted),
            renews_at_ms,
        };
    }
    // A lapse nobody can date reads as having nothing, not as having ended
    // on no day.
    match (grant, until) {
        (Some(grant), Some(ended_at_ms)) => AccountAccess::Lapsed { grant, ended_at_ms },
        _ => AccountAccess::NotEntitled,
    }
}

fn grant_of(grant: &GrantNode, store: PurchaseSource) -> AccountGrant {
    match grant.provider.as_deref() {
        Some(provider) if grant.type_name == "Purchased" => {
            AccountGrant::Purchased(purchased_in(provider, store))
        }
        _ => AccountGrant::Granted,
    }
}

/// Where the access read's `provider` says a subscription was bought.
/// `REVENUE_CAT` is what the service said before it named the store, and
/// that provider only ever billed through the store of the platform the app
/// ran on, so it is this app's own store.
fn purchased_in(provider: &str, store: PurchaseSource) -> PurchaseSource {
    match provider {
        "APP_STORE" => PurchaseSource::AppStore,
        "GOOGLE_PLAY" => PurchaseSource::PlayStore,
        "REVENUE_CAT" => store,
        _ => PurchaseSource::Web,
    }
}

/// An RFC 3339 time as milliseconds since the epoch.
fn millis(text: &str) -> Option<i64> {
    text.parse::<jiff::Timestamp>()
        .ok()
        .map(|time| time.as_millisecond())
}

// --- purchases and devices ---------------------------------------------------

fn purchase_body(purchase: &StorePurchase) -> Value {
    match purchase {
        StorePurchase::AppStore { signed_transaction } => {
            json!({ "signed_transaction": signed_transaction })
        }
        StorePurchase::PlayStore {
            purchase_token,
            product_id,
        } => json!({ "purchase_token": purchase_token, "product_id": product_id }),
    }
}

fn device_body(device: &PushRegistration) -> Value {
    let transport = match device.transport {
        PushTransport::Apns => "apns",
        PushTransport::Fcm => "fcm",
    };
    let environment = match device.environment {
        PushEnvironment::Sandbox => "sandbox",
        PushEnvironment::Production => "production",
    };
    json!({ "transport": transport, "environment": environment, "token": device.token })
}

// --- deleting the account ----------------------------------------------------

/// Deletes the account once the typed address is the one the service holds.
///
/// The address is checked here, against what the service says the account
/// is, because deleting takes no address: it is authenticated by the token
/// alone. Typing it is somebody proving they know which account they are
/// about to lose, and checked anywhere but against the service's own answer
/// it would be checked against whatever the device happened to remember.
async fn delete_account(
    service: &Service<'_>,
    typed: &str,
    store: PurchaseSource,
) -> Result<DeletionAnswer, AccountFailure> {
    #[derive(Deserialize)]
    struct Who {
        email: Option<String>,
    }
    #[derive(Deserialize)]
    struct Blocked {
        provider: Option<String>,
    }

    // Nothing typed confirms nothing, even for an account the service knows
    // no address for, so it never leaves the device.
    let typed = typed.trim();
    if typed.is_empty() {
        return Err(AccountFailure::NotThisAccount);
    }
    let who: Who = service.ask(Method::GET, &["api", "me"], None).await?;
    if !same_address(typed, who.email.as_deref().unwrap_or_default()) {
        return Err(AccountFailure::NotThisAccount);
    }
    let (status, body) = service
        .send(Method::DELETE, &["api", "account"], None)
        .await?;
    if status.is_success() {
        return Ok(DeletionAnswer::Deleted);
    }
    if status != StatusCode::CONFLICT {
        return Err(refusal(status, &body));
    }
    // Money is still moving, and the service names who is billing: the
    // person is sent to the one place that can stop it.
    let blocked: Blocked = serde_json::from_str(&body).map_err(|_| AccountFailure::Unreadable)?;
    Ok(match blocked_by(blocked.provider.as_deref(), store) {
        Some((source, page)) => DeletionAnswer::Blocked {
            source,
            manage_url: page.to_owned(),
        },
        None => DeletionAnswer::Blocked {
            source: PurchaseSource::Web,
            manage_url: billing_portal(service).await,
        },
    })
}

/// The store whose own page stops the subscription a blocked deletion's
/// `provider` names, or none for one bought on the web, which only the
/// billing provider's portal stops. `revenuecat` is what the service said
/// before it named the store; it only ever billed through the store of the
/// platform the app ran on.
fn blocked_by(
    provider: Option<&str>,
    store: PurchaseSource,
) -> Option<(PurchaseSource, &'static str)> {
    let source = match provider {
        Some("app_store") => PurchaseSource::AppStore,
        Some("google_play") => PurchaseSource::PlayStore,
        Some("revenuecat") => store,
        _ => PurchaseSource::Web,
    };
    subscriptions_page(source).map(|page| (source, page))
}

/// The store's own page that stops a subscription bought through it, or
/// none for one bought on the web.
pub(crate) fn subscriptions_page(source: PurchaseSource) -> Option<&'static str> {
    match source {
        PurchaseSource::AppStore => Some(APP_STORE_SUBSCRIPTIONS),
        PurchaseSource::PlayStore => Some(PLAY_STORE_SUBSCRIPTIONS),
        PurchaseSource::Web => None,
    }
}

/// Where a web subscription is stopped: a one-time link into the billing
/// provider's portal, asked for only when a deletion is blocked, because the
/// link is minted per press and expires. The portal is a convenience on top
/// of the refusal, so without a link the person goes to their account page,
/// which is always there.
async fn billing_portal(service: &Service<'_>) -> String {
    #[derive(Deserialize)]
    struct Portal {
        url: String,
    }
    let portal: Result<Portal, _> = service
        .ask(
            Method::POST,
            &["api", "billing", "stripe", "portal"],
            Some(json!({})),
        )
        .await;
    match portal {
        Ok(portal) if !portal.url.trim().is_empty() => portal.url,
        _ => endpoint(service.base, &["account"])
            .map(String::from)
            .unwrap_or_default(),
    }
}

/// Whether a typed address names the account, as a person reads an
/// address: letter case is not a different account.
fn same_address(typed: &str, account: &str) -> bool {
    typed.to_lowercase() == account.to_lowercase()
}

// --- talking -----------------------------------------------------------------

/// The service at a base URL, as one account.
struct Service<'a> {
    base: &'a str,
    token: Option<&'a str>,
    timeout: Duration,
}

impl<'a> Service<'a> {
    fn new(base: &'a str, token: &'a str) -> Self {
        Self {
            base,
            token: Some(token),
            timeout: TIMEOUT,
        }
    }

    /// The service before anybody has signed in: the code exchange.
    fn anonymous(base: &'a str) -> Self {
        Self {
            base,
            token: None,
            timeout: TIMEOUT,
        }
    }

    /// Sends a call and reads what came back, whatever its status.
    async fn send(
        &self,
        method: Method,
        path: &[&str],
        body: Option<Value>,
    ) -> Result<(StatusCode, String), AccountFailure> {
        let mut request = reqwest::Client::new()
            .request(method, endpoint(self.base, path)?)
            .header(ACCEPT, "application/json")
            .timeout(self.timeout);
        if let Some(token) = self.token {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(unreached)?;
        let status = response.status();
        let text = response.text().await.map_err(unreached)?;
        Ok((status, text))
    }

    /// A call that answers nothing worth reading: any success will do.
    async fn done(
        &self,
        method: Method,
        path: &[&str],
        body: Option<Value>,
    ) -> Result<(), AccountFailure> {
        let (status, text) = self.send(method, path, body).await?;
        if status.is_success() {
            Ok(())
        } else {
            Err(refusal(status, &text))
        }
    }

    /// A call whose successful answer is read as `T`.
    async fn ask<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &[&str],
        body: Option<Value>,
    ) -> Result<T, AccountFailure> {
        let (status, text) = self.send(method, path, body).await?;
        if !status.is_success() {
            return Err(refusal(status, &text));
        }
        serde_json::from_str(&text).map_err(|_| AccountFailure::Unreadable)
    }
}

/// A path under the service's base URL, each segment escaped as a path's.
fn endpoint(base: &str, path: &[&str]) -> Result<Url, AccountFailure> {
    let mut url = Url::parse(base).map_err(|error| AccountFailure::Network {
        message: format!("{base}: {error}"),
    })?;
    url.path_segments_mut()
        .map_err(|()| AccountFailure::Network {
            message: format!("{base} cannot name a page"),
        })?
        .pop_if_empty()
        .extend(path);
    Ok(url)
}

/// A call that never got an answer. Whatever the network did, to somebody
/// holding the device it is one thing: it did not get there, unless it ran
/// out of time.
fn unreached(error: reqwest::Error) -> AccountFailure {
    if error.is_timeout() {
        return AccountFailure::Timeout;
    }
    let error = error.without_url();
    let mut message = error.to_string();
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    AccountFailure::Network { message }
}

/// What a refusal means. `payment_required` is not a failure to report but
/// the gate the app already draws when nothing is bought, so it is its own
/// case; anything else keeps the service's words, where it gave any.
fn refusal(status: StatusCode, body: &str) -> AccountFailure {
    #[derive(Deserialize)]
    struct Said {
        error: Option<String>,
        error_description: Option<String>,
    }
    if status == StatusCode::UNAUTHORIZED {
        return AccountFailure::Unauthenticated;
    }
    let said = serde_json::from_str::<Said>(body).ok();
    let error = said.as_ref().and_then(|said| said.error.clone());
    if status == StatusCode::FORBIDDEN && error.as_deref() == Some("payment_required") {
        return AccountFailure::NoSubscription;
    }
    let reason = said
        .and_then(|said| said.error_description)
        .or(error)
        .or_else(|| (!body.trim().is_empty()).then(|| body.to_owned()));
    AccountFailure::Refused { reason }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use super::*;

    /// One request the stand-in service received.
    #[derive(Clone, Debug)]
    struct Seen {
        method: String,
        path: String,
        headers: HashMap<String, String>,
        body: String,
    }

    impl Seen {
        fn json(&self) -> Value {
            serde_json::from_str(&self.body).unwrap_or(Value::Null)
        }

        fn bearer(&self) -> Option<&str> {
            self.headers
                .get("authorization")
                .and_then(|value| value.strip_prefix("Bearer "))
        }
    }

    /// A stand-in account service on loopback: each `METHOD /path` answers
    /// the status and body it was given (404 for any other), and every
    /// request is kept to be read.
    struct Stand {
        base: String,
        seen: Arc<Mutex<Vec<Seen>>>,
    }

    impl Stand {
        fn new(answers: &[(&str, u16, &str)]) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let answers: HashMap<String, (u16, String)> = answers
                .iter()
                .map(|(route, status, body)| ((*route).to_owned(), (*status, (*body).to_owned())))
                .collect();
            let seen = Arc::new(Mutex::new(Vec::new()));
            let kept = seen.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { return };
                    let Some(request) = read_request(&mut stream) else {
                        continue;
                    };
                    let route = format!("{} {}", request.method, request.path);
                    let (status, body) =
                        answers.get(&route).cloned().unwrap_or((404, String::new()));
                    kept.lock().unwrap().push(request);
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status} Answer\r\ncontent-type: application/json\r\n\
                         content-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
            });
            Self { base, seen }
        }

        fn seen(&self) -> Vec<Seen> {
            self.seen.lock().unwrap().clone()
        }

        fn routes(&self) -> Vec<String> {
            self.seen()
                .iter()
                .map(|seen| format!("{} {}", seen.method, seen.path))
                .collect()
        }
    }

    fn read_request(stream: &mut std::net::TcpStream) -> Option<Seen> {
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let mut parts = line.split_whitespace();
        let method = parts.next()?.to_owned();
        let path = parts.next()?.to_owned();
        let mut headers = HashMap::new();
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).ok()?;
            let header = header.trim_end();
            if header.is_empty() {
                break;
            }
            let (name, value) = header.split_once(':')?;
            headers.insert(name.trim().to_lowercase(), value.trim().to_owned());
        }
        let length = headers
            .get("content-length")
            .and_then(|length| length.parse().ok())
            .unwrap_or(0);
        let mut body = vec![0; length];
        reader.read_exact(&mut body).ok()?;
        Some(Seen {
            method,
            path,
            headers,
            body: String::from_utf8(body).ok()?,
        })
    }

    /// A base URL nothing answers on.
    fn nowhere() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        base
    }

    fn page(cloud: &str) -> SignInPage {
        match answer(AccountRequest::StartSignIn {
            cloud: cloud.to_owned(),
            login_hint: None,
        }) {
            AccountReply::SignInPage(page) => page,
            other => panic!("no page: {other:?}"),
        }
    }

    fn query(url: &str) -> HashMap<String, String> {
        Url::parse(url)
            .unwrap()
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect()
    }

    #[test]
    fn a_blocked_deletion_sends_the_person_where_the_subscription_was_bought() {
        for store in [PurchaseSource::AppStore, PurchaseSource::PlayStore] {
            assert_eq!(
                blocked_by(Some("app_store"), store),
                Some((PurchaseSource::AppStore, APP_STORE_SUBSCRIPTIONS))
            );
            assert_eq!(
                blocked_by(Some("google_play"), store),
                Some((PurchaseSource::PlayStore, PLAY_STORE_SUBSCRIPTIONS))
            );
            for web in [Some("stripe"), Some("paddle"), Some(""), None] {
                assert_eq!(blocked_by(web, store), None, "{web:?} goes to the portal");
            }
        }
        // The older provider billed only through the store the app ran on.
        assert_eq!(
            blocked_by(Some("revenuecat"), PurchaseSource::AppStore),
            Some((PurchaseSource::AppStore, APP_STORE_SUBSCRIPTIONS))
        );
        assert_eq!(
            blocked_by(Some("revenuecat"), PurchaseSource::PlayStore),
            Some((PurchaseSource::PlayStore, PLAY_STORE_SUBSCRIPTIONS))
        );
    }

    #[test]
    fn the_access_read_names_the_store_a_subscription_was_bought_in() {
        for store in [PurchaseSource::AppStore, PurchaseSource::PlayStore] {
            assert_eq!(purchased_in("APP_STORE", store), PurchaseSource::AppStore);
            assert_eq!(
                purchased_in("GOOGLE_PLAY", store),
                PurchaseSource::PlayStore
            );
            assert_eq!(purchased_in("STRIPE", store), PurchaseSource::Web);
            assert_eq!(purchased_in("SOMETHING_NEW", store), PurchaseSource::Web);
            assert_eq!(purchased_in("REVENUE_CAT", store), store);
        }
    }

    #[test]
    fn an_empty_typed_address_is_refused_before_anything_is_sent() {
        let stand = Stand::new(&[("GET /api/me", 200, r#"{"sub":"a"}"#)]);
        for typed in ["", "   ", "\n\t"] {
            let reply = answer(AccountRequest::DeleteAccount {
                cloud: stand.base.clone(),
                token: "session".into(),
                typed_address: typed.into(),
                store: PurchaseSource::AppStore,
            });
            assert_eq!(reply, AccountReply::Failed(AccountFailure::NotThisAccount));
        }
        assert!(stand.seen().is_empty(), "{:?}", stand.routes());
    }

    #[test]
    fn a_deletion_is_refused_when_the_typed_address_is_not_the_accounts() {
        let stand = Stand::new(&[
            (
                "GET /api/me",
                200,
                r#"{"sub":"a","email":"ada@example.com"}"#,
            ),
            ("DELETE /api/account", 204, ""),
        ]);
        let reply = answer(AccountRequest::DeleteAccount {
            cloud: stand.base.clone(),
            token: "session".into(),
            typed_address: "grace@example.com".into(),
            store: PurchaseSource::AppStore,
        });
        assert_eq!(reply, AccountReply::Failed(AccountFailure::NotThisAccount));
        assert_eq!(stand.routes(), ["GET /api/me"], "nothing is deleted");
        assert_eq!(stand.seen()[0].bearer(), Some("session"));
    }

    #[test]
    fn a_deletion_goes_through_when_the_address_matches_in_any_case() {
        let stand = Stand::new(&[
            (
                "GET /api/me",
                200,
                r#"{"sub":"a","email":"Ada@Example.com"}"#,
            ),
            ("DELETE /api/account", 204, ""),
        ]);
        let reply = answer(AccountRequest::DeleteAccount {
            cloud: stand.base.clone(),
            token: "session".into(),
            typed_address: "  ada@example.COM ".into(),
            store: PurchaseSource::AppStore,
        });
        assert_eq!(reply, AccountReply::Deletion(DeletionAnswer::Deleted));
        assert_eq!(stand.routes(), ["GET /api/me", "DELETE /api/account"]);
        assert!(
            stand
                .seen()
                .iter()
                .all(|seen| seen.bearer() == Some("session"))
        );
    }

    #[test]
    fn a_deletion_blocked_by_a_store_subscription_sends_you_to_that_stores_page() {
        for (provider, store, source, page) in [
            (
                "app_store",
                PurchaseSource::PlayStore,
                PurchaseSource::AppStore,
                APP_STORE_SUBSCRIPTIONS,
            ),
            (
                "google_play",
                PurchaseSource::AppStore,
                PurchaseSource::PlayStore,
                PLAY_STORE_SUBSCRIPTIONS,
            ),
            (
                "revenuecat",
                PurchaseSource::AppStore,
                PurchaseSource::AppStore,
                APP_STORE_SUBSCRIPTIONS,
            ),
            (
                "revenuecat",
                PurchaseSource::PlayStore,
                PurchaseSource::PlayStore,
                PLAY_STORE_SUBSCRIPTIONS,
            ),
        ] {
            let blocked = format!(r#"{{"error":"subscription_active","provider":"{provider}"}}"#);
            let stand = Stand::new(&[
                (
                    "GET /api/me",
                    200,
                    r#"{"sub":"a","email":"ada@example.com"}"#,
                ),
                ("DELETE /api/account", 409, blocked.as_str()),
            ]);
            let reply = answer(AccountRequest::DeleteAccount {
                cloud: stand.base.clone(),
                token: "session".into(),
                typed_address: "ada@example.com".into(),
                store,
            });
            assert_eq!(
                reply,
                AccountReply::Deletion(DeletionAnswer::Blocked {
                    source,
                    manage_url: page.into()
                }),
                "{provider} from {store:?}"
            );
            assert_eq!(stand.routes(), ["GET /api/me", "DELETE /api/account"]);
        }
    }

    #[test]
    fn a_deletion_blocked_by_a_web_subscription_sends_you_to_the_billing_portal() {
        let stand = Stand::new(&[
            (
                "GET /api/me",
                200,
                r#"{"sub":"a","email":"ada@example.com"}"#,
            ),
            ("DELETE /api/account", 409, r#"{"provider":"stripe"}"#),
            (
                "POST /api/billing/stripe/portal",
                200,
                r#"{"url":"https://billing.example/session/1"}"#,
            ),
        ]);
        let reply = answer(AccountRequest::DeleteAccount {
            cloud: stand.base.clone(),
            token: "session".into(),
            typed_address: "ada@example.com".into(),
            store: PurchaseSource::AppStore,
        });
        assert_eq!(
            reply,
            AccountReply::Deletion(DeletionAnswer::Blocked {
                source: PurchaseSource::Web,
                manage_url: "https://billing.example/session/1".into()
            })
        );
        let portal = &stand.seen()[2];
        assert_eq!(portal.path, "/api/billing/stripe/portal");
        assert_eq!(portal.json(), json!({}));
        assert_eq!(portal.bearer(), Some("session"));
    }

    #[test]
    fn a_web_subscription_with_no_portal_link_sends_you_to_the_account_page() {
        for provider in [r#"{"provider":"something_new"}"#, "{}"] {
            let stand = Stand::new(&[
                (
                    "GET /api/me",
                    200,
                    r#"{"sub":"a","email":"ada@example.com"}"#,
                ),
                ("DELETE /api/account", 409, provider),
                ("POST /api/billing/stripe/portal", 502, "upstream"),
            ]);
            let reply = answer(AccountRequest::DeleteAccount {
                cloud: stand.base.clone(),
                token: "session".into(),
                typed_address: "ada@example.com".into(),
                store: PurchaseSource::PlayStore,
            });
            assert_eq!(
                reply,
                AccountReply::Deletion(DeletionAnswer::Blocked {
                    source: PurchaseSource::Web,
                    manage_url: format!("{}/account", stand.base)
                }),
                "{provider}"
            );
        }
    }

    #[test]
    fn a_sign_in_page_asks_for_the_account_chooser_with_a_fresh_challenge() {
        let first = page("https://amux.example");
        let second = page("https://amux.example");
        assert_ne!(first.verifier, second.verifier);
        assert_ne!(first.state, second.state);
        assert_eq!(first.callback_scheme, "amux");
        assert!(
            first.url.starts_with("https://amux.example/sign-in/app?"),
            "{}",
            first.url
        );
        let items = query(&first.url);
        assert_eq!(items["client"], "mobile");
        assert_eq!(items["prompt"], "select_account");
        assert_eq!(items["state"], first.state);
        assert_eq!(items["challenge"], challenge(&first.verifier));
        // Nothing else: the service derives the client's redirect and scopes
        // from its kind.
        let mut names: Vec<_> = items.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["challenge", "client", "prompt", "state"]);
        // The verifier is 32 random bytes, base64url without padding.
        assert_eq!(first.verifier.len(), 43);
        // RFC 7636's own example.
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn signing_back_in_names_the_account_with_its_plus_kept() {
        let AccountReply::SignInPage(page) = answer(AccountRequest::StartSignIn {
            cloud: "https://amux.example/".into(),
            login_hint: Some("ada+amux@example.com".into()),
        }) else {
            panic!("no page")
        };
        assert!(
            page.url.contains("login_hint=ada%2Bamux%40example.com"),
            "{}",
            page.url
        );
        assert_eq!(query(&page.url)["login_hint"], "ada+amux@example.com");
    }

    #[test]
    fn a_callback_is_read_only_when_it_answers_this_page_with_a_code() {
        assert_eq!(
            callback_code("amux://callback?code=abc&state=s1", "s1"),
            Ok("abc".into())
        );
        assert_eq!(
            callback_code("amux://callback?code=abc&state=other", "s1"),
            Err(AccountFailure::OtherSignIn)
        );
        assert_eq!(
            callback_code("amux://callback?state=s1", "s1"),
            Err(AccountFailure::NoSignIn)
        );
        assert_eq!(
            callback_code("amux://callback?code=&state=s1", "s1"),
            Err(AccountFailure::NoSignIn)
        );
        assert_eq!(
            callback_code(
                "amux://callback?error=access_denied&error_description=You%20said%20no&state=s1",
                "s1"
            ),
            Err(AccountFailure::Refused {
                reason: Some("You said no".into())
            })
        );
        assert_eq!(
            callback_code("amux://callback?error=access_denied", "s1"),
            Err(AccountFailure::Refused {
                reason: Some("access_denied".into())
            })
        );
    }

    #[test]
    fn finishing_a_sign_in_redeems_the_code_with_the_pages_verifier() {
        let stand = Stand::new(&[(
            "POST /api/auth/exchange",
            200,
            r#"{"token":"opaque","expires_at":"2026-12-31T00:00:00Z","session_id":"s",
                "user":{"id":"acct-1","email":"ada@example.com","name":"Ada","picture":""}}"#,
        )]);
        let page = page(&stand.base);
        let callback = format!("amux://callback?code=the-code&state={}", page.state);
        let reply = answer(AccountRequest::FinishSignIn {
            cloud: stand.base.clone(),
            page: page.clone(),
            callback,
        });
        assert_eq!(
            reply,
            AccountReply::SignedIn(IssuedSession {
                token: "opaque".into(),
                account: "acct-1".into(),
                email: "ada@example.com".into(),
                name: Some("Ada".into()),
                picture: None,
            })
        );
        let seen = stand.seen();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].path, "/api/auth/exchange");
        assert_eq!(
            seen[0].json(),
            json!({ "code": "the-code", "code_verifier": page.verifier })
        );
        assert_eq!(seen[0].bearer(), None, "nobody is signed in yet");
        assert!(seen[0].headers["content-type"].starts_with("application/json"));
    }

    #[test]
    fn a_sign_in_that_answers_another_page_or_names_nobody_is_not_taken() {
        let stand = Stand::new(&[(
            "POST /api/auth/exchange",
            200,
            r#"{"token":"opaque","user":{"id":" "}}"#,
        )]);
        let page = page(&stand.base);
        let reply = answer(AccountRequest::FinishSignIn {
            cloud: stand.base.clone(),
            page: page.clone(),
            callback: "amux://callback?code=c&state=forged".into(),
        });
        assert_eq!(reply, AccountReply::Failed(AccountFailure::OtherSignIn));
        assert!(stand.seen().is_empty(), "nothing is redeemed");

        let reply = answer(AccountRequest::FinishSignIn {
            cloud: stand.base.clone(),
            callback: format!("amux://callback?code=c&state={}", page.state),
            page,
        });
        assert_eq!(reply, AccountReply::Failed(AccountFailure::Unreadable));
    }

    #[test]
    fn a_refused_exchange_keeps_the_services_words() {
        let stand = Stand::new(&[(
            "POST /api/auth/exchange",
            400,
            r#"{"error":"invalid_grant","error_description":"That sign-in has expired."}"#,
        )]);
        let page = page(&stand.base);
        let reply = answer(AccountRequest::FinishSignIn {
            cloud: stand.base.clone(),
            callback: format!("amux://callback?code=c&state={}", page.state),
            page,
        });
        assert_eq!(
            reply,
            AccountReply::Failed(AccountFailure::Refused {
                reason: Some("That sign-in has expired.".into())
            })
        );
    }

    #[test]
    fn signing_out_revokes_the_token_and_is_done_whatever_the_answer() {
        let stand = Stand::new(&[("POST /api/auth/logout", 500, "")]);
        let reply = answer(AccountRequest::SignOut {
            cloud: stand.base.clone(),
            token: "unkept".into(),
        });
        assert_eq!(reply, AccountReply::Done);
        assert_eq!(stand.routes(), ["POST /api/auth/logout"]);
        assert_eq!(stand.seen()[0].bearer(), Some("unkept"));
        let reply = answer(AccountRequest::SignOut {
            cloud: nowhere(),
            token: "unkept".into(),
        });
        assert_eq!(reply, AccountReply::Done);
    }

    fn read_access(answer_body: &str, store: PurchaseSource) -> (AccountReply, Vec<Seen>) {
        let stand = Stand::new(&[("POST /api/graphql", 200, answer_body)]);
        let reply = answer(AccountRequest::Access {
            cloud: stand.base.clone(),
            token: "session".into(),
            store,
        });
        (reply, stand.seen())
    }

    fn ms(text: &str) -> i64 {
        millis(text).unwrap()
    }

    #[test]
    fn the_access_read_asks_one_query_as_the_account() {
        let (reply, seen) = read_access(
            r#"{"data":{"me":{"access":{"pro":true,"until":"2026-11-30T00:00:00Z",
                "grant":{"__typename":"Purchased","provider":"APP_STORE","willRenew":true,
                "entitledUntil":"2026-11-30T00:00:00.250Z"}}}}}"#,
            PurchaseSource::AppStore,
        );
        assert_eq!(
            reply,
            AccountReply::Access(AccountAccess::Active {
                grant: AccountGrant::Purchased(PurchaseSource::AppStore),
                renews_at_ms: Some(ms("2026-11-30T00:00:00.250Z")),
            })
        );
        assert_eq!(seen.len(), 1);
        assert_eq!(
            (seen[0].method.as_str(), seen[0].path.as_str()),
            ("POST", "/api/graphql")
        );
        assert_eq!(seen[0].json(), json!({ "query": ACCESS_QUERY }));
        assert_eq!(seen[0].bearer(), Some("session"));
    }

    #[test]
    fn what_the_access_read_says_is_what_the_account_may_do() {
        let cases = [
            // Cancelled but not yet run out: active, renewing on no date.
            (
                r#"{"pro":true,"until":"2026-11-30T00:00:00Z","grant":{"__typename":"Purchased",
                    "provider":"STRIPE","willRenew":false,"entitledUntil":"2026-11-30T00:00:00Z"}}"#,
                AccountAccess::Active {
                    grant: AccountGrant::Purchased(PurchaseSource::Web),
                    renews_at_ms: None,
                },
            ),
            // Renewing with no date of its own renews when access runs out.
            (
                r#"{"pro":true,"until":"2026-11-30T00:00:00Z","grant":{"__typename":"Purchased",
                    "provider":"GOOGLE_PLAY","willRenew":true}}"#,
                AccountAccess::Active {
                    grant: AccountGrant::Purchased(PurchaseSource::PlayStore),
                    renews_at_ms: Some(ms("2026-11-30T00:00:00Z")),
                },
            ),
            // Given rather than bought.
            (
                r#"{"pro":true,"until":null,"grant":{"__typename":"Granted"}}"#,
                AccountAccess::Active {
                    grant: AccountGrant::Granted,
                    renews_at_ms: None,
                },
            ),
            // Access with nothing beside it is still access.
            (
                r#"{"pro":true}"#,
                AccountAccess::Active {
                    grant: AccountGrant::Granted,
                    renews_at_ms: None,
                },
            ),
            // A date that does not read never costs the access.
            (
                r#"{"pro":true,"until":"soon","grant":{"__typename":"Purchased",
                    "provider":"APP_STORE","willRenew":true,"entitledUntil":"later"}}"#,
                AccountAccess::Active {
                    grant: AccountGrant::Purchased(PurchaseSource::AppStore),
                    renews_at_ms: None,
                },
            ),
            // Lapsed when the service says so, whatever the billing says.
            (
                r#"{"pro":false,"until":"2026-01-01T00:00:00Z","grant":{"__typename":"Purchased",
                    "provider":"APP_STORE","willRenew":true}}"#,
                AccountAccess::Lapsed {
                    grant: AccountGrant::Purchased(PurchaseSource::AppStore),
                    ended_at_ms: ms("2026-01-01T00:00:00Z"),
                },
            ),
            // A lapse nobody can date, and nothing bought.
            (
                r#"{"pro":false,"grant":{"__typename":"Purchased","provider":"APP_STORE"}}"#,
                AccountAccess::NotEntitled,
            ),
            (
                r#"{"pro":false,"until":null,"grant":null}"#,
                AccountAccess::NotEntitled,
            ),
        ];
        for (access, expected) in cases {
            let body = format!(r#"{{"data":{{"me":{{"access":{access}}}}}}}"#);
            let (reply, _) = read_access(&body, PurchaseSource::AppStore);
            assert_eq!(reply, AccountReply::Access(expected), "{access}");
        }
        // The older provider reads as this app's own store.
        let legacy = r#"{"data":{"me":{"access":{"pro":true,"grant":{"__typename":"Purchased",
            "provider":"REVENUE_CAT"}}}}}"#;
        for store in [PurchaseSource::AppStore, PurchaseSource::PlayStore] {
            let (reply, _) = read_access(legacy, store);
            assert_eq!(
                reply,
                AccountReply::Access(AccountAccess::Active {
                    grant: AccountGrant::Purchased(store),
                    renews_at_ms: None,
                })
            );
        }
        let (reply, _) = read_access(r#"{"data":{"me":null}}"#, PurchaseSource::AppStore);
        assert_eq!(reply, AccountReply::Access(AccountAccess::NotEntitled));
        let (reply, _) = read_access(r#"{"data":{"me":{"access":{}}}}"#, PurchaseSource::AppStore);
        assert_eq!(reply, AccountReply::Failed(AccountFailure::Unreadable));
    }

    #[test]
    fn each_store_hands_over_its_purchase_in_its_own_shape() {
        let stand = Stand::new(&[("POST /api/purchases", 202, "")]);
        for (purchase, body) in [
            (
                StorePurchase::AppStore {
                    signed_transaction: "jws".into(),
                },
                json!({ "signed_transaction": "jws" }),
            ),
            (
                StorePurchase::PlayStore {
                    purchase_token: "token".into(),
                    product_id: "amux_pro_monthly".into(),
                },
                json!({ "purchase_token": "token", "product_id": "amux_pro_monthly" }),
            ),
        ] {
            let reply = answer(AccountRequest::RecordPurchase {
                cloud: stand.base.clone(),
                token: "session".into(),
                purchase,
            });
            assert_eq!(reply, AccountReply::Done);
            let seen = stand.seen().pop().unwrap();
            assert_eq!(seen.json(), body);
            assert_eq!(seen.bearer(), Some("session"));
        }
    }

    #[test]
    fn a_refusal_reads_as_the_service_meant_it() {
        assert_eq!(
            refusal(StatusCode::UNAUTHORIZED, r#"{"error":"payment_required"}"#),
            AccountFailure::Unauthenticated
        );
        assert_eq!(
            refusal(StatusCode::FORBIDDEN, r#"{"error":"payment_required"}"#),
            AccountFailure::NoSubscription
        );
        assert_eq!(
            refusal(
                StatusCode::FORBIDDEN,
                r#"{"error":"forbidden","error_description":"Not for you."}"#
            ),
            AccountFailure::Refused {
                reason: Some("Not for you.".into())
            }
        );
        assert_eq!(
            refusal(
                StatusCode::UNPROCESSABLE_ENTITY,
                r#"{"error":"bad_transaction"}"#
            ),
            AccountFailure::Refused {
                reason: Some("bad_transaction".into())
            }
        );
        assert_eq!(
            refusal(StatusCode::BAD_GATEWAY, "upstream down"),
            AccountFailure::Refused {
                reason: Some("upstream down".into())
            }
        );
        assert_eq!(
            refusal(StatusCode::BAD_GATEWAY, ""),
            AccountFailure::Refused { reason: None }
        );
    }

    #[test]
    fn a_purchase_refused_for_want_of_a_subscription_or_a_session_says_so() {
        let stand = Stand::new(&[(
            "POST /api/purchases",
            403,
            r#"{"error":"payment_required"}"#,
        )]);
        let purchase = StorePurchase::AppStore {
            signed_transaction: "jws".into(),
        };
        let reply = answer(AccountRequest::RecordPurchase {
            cloud: stand.base.clone(),
            token: "session".into(),
            purchase: purchase.clone(),
        });
        assert_eq!(reply, AccountReply::Failed(AccountFailure::NoSubscription));
        let stand = Stand::new(&[("POST /api/purchases", 401, "")]);
        let reply = answer(AccountRequest::RecordPurchase {
            cloud: stand.base.clone(),
            token: "stale".into(),
            purchase,
        });
        assert_eq!(reply, AccountReply::Failed(AccountFailure::Unauthenticated));
    }

    #[test]
    fn a_call_that_never_got_there_is_a_network_failure() {
        let reply = answer(AccountRequest::Access {
            cloud: nowhere(),
            token: "session".into(),
            store: PurchaseSource::AppStore,
        });
        assert!(
            matches!(reply, AccountReply::Failed(AccountFailure::Network { .. })),
            "{reply:?}"
        );
    }

    #[test]
    fn a_device_is_put_under_its_host_id_and_removed_from_it() {
        let host = "6f1c2a52-6d1f-4a39-9d0e-2b1d3c4e5f60";
        let route = format!("/api/devices/{host}");
        let stand = Stand::new(&[
            (format!("PUT {route}").as_str(), 204, ""),
            (format!("DELETE {route}").as_str(), 204, ""),
        ]);
        for (transport, environment, wire) in [
            (
                PushTransport::Apns,
                PushEnvironment::Sandbox,
                ("apns", "sandbox"),
            ),
            (
                PushTransport::Fcm,
                PushEnvironment::Production,
                ("fcm", "production"),
            ),
        ] {
            let reply = answer(AccountRequest::RegisterDevice {
                cloud: stand.base.clone(),
                token: "session".into(),
                host: host.into(),
                device: PushRegistration {
                    transport,
                    environment,
                    token: "a1b2".into(),
                },
            });
            assert_eq!(reply, AccountReply::Done);
            let seen = stand.seen().pop().unwrap();
            assert_eq!(
                (seen.method.as_str(), seen.path.as_str()),
                ("PUT", route.as_str())
            );
            assert_eq!(
                seen.json(),
                json!({ "transport": wire.0, "environment": wire.1, "token": "a1b2" })
            );
            assert_eq!(seen.bearer(), Some("session"));
        }
        let reply = answer(AccountRequest::RemoveDevice {
            cloud: stand.base.clone(),
            token: "session".into(),
            host: host.into(),
        });
        assert_eq!(reply, AccountReply::Done);
        assert_eq!(stand.routes().last().unwrap(), &format!("DELETE {route}"));

        let reply = answer(AccountRequest::RemoveDevice {
            cloud: stand.base.clone(),
            token: "session".into(),
            host: "unknown".into(),
        });
        assert_eq!(
            reply,
            AccountReply::Failed(AccountFailure::Refused { reason: None })
        );
    }
}
