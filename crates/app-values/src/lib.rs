//! The values the phone bridge carries that are not views of one model:
//! what a host asks for and what an act came to.

uniffi::setup_scaffolding!("amux_values");
// What the phone apps' core shows is drawn with no core running too.
app_phone::uniffi_reexport_scaffolding!();

mod bridge;
use std::net::SocketAddr;
use std::path::PathBuf;

use app_core::{DeviceLine, DevicePlace, Reach};
pub use bridge::*;
use serde::{Deserialize, Serialize};
use wire::Platform;

/// What an embedded runtime starts from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct StartConfig {
    /// The installation's directory: identity, trust, the store and reports.
    pub data_dir: String,
    /// What this device calls itself to the machines it pairs with.
    pub device_name: String,
    /// The runtime's own log, which a dump includes.
    #[serde(default)]
    #[uniffi(default = None)]
    pub log_path: Option<String>,
    /// Discovery candidates are listed only when their scope equals this.
    #[serde(default)]
    #[uniffi(default = "")]
    pub discovery_scope: String,
    /// Listen for and dial direct links on the local network.
    #[serde(default = "yes")]
    #[uniffi(default = true)]
    pub lan: bool,
    /// Where direct links listen, instead of every interface. Only a
    /// driving build reads it, to keep a simulator run on loopback.
    #[serde(default)]
    #[uniffi(default = None)]
    pub lan_bind: Option<String>,
    /// Dial the relay's TCP carrier here in plaintext, instead of where the
    /// account service names it. Only a driving build reads it, to reach a
    /// served test relay.
    #[serde(default)]
    #[uniffi(default = None)]
    pub relay_tcp: Option<String>,
    /// Dial the relay's QUIC carrier here, instead of where the account
    /// service names it, trusting `relay_root`. Only a driving build reads
    /// it, to reach a served test relay the way a phone reaches the cloud.
    #[serde(default)]
    #[uniffi(default = None)]
    pub relay_quic: Option<String>,
    /// The served relay's self-signed certificate, DER as hex.
    #[serde(default)]
    #[uniffi(default = None)]
    pub relay_root: Option<String>,
    /// Whether a published build sends product analytics, as the person
    /// set it in the app's settings.
    #[serde(default = "yes")]
    #[uniffi(default = true)]
    pub telemetry: bool,
    /// Whether the dumps a check asks for are sent to the account the
    /// profile is signed in to, as the person set it in the app's settings.
    #[serde(default)]
    #[uniffi(default = false)]
    pub auto_reports: bool,
}

impl StartConfig {
    pub fn data_dir_path(&self) -> PathBuf {
        PathBuf::from(&self.data_dir)
    }

    pub fn log_path_buf(&self) -> Option<PathBuf> {
        self.log_path.as_deref().map(PathBuf::from)
    }

    pub fn lan_bind_addr(&self) -> Result<Option<SocketAddr>, String> {
        parse_opt_addr("lan_bind", self.lan_bind.as_deref())
    }

    pub fn relay_tcp_addr(&self) -> Result<Option<SocketAddr>, String> {
        parse_opt_addr("relay_tcp", self.relay_tcp.as_deref())
    }

    pub fn relay_quic_addr(&self) -> Result<Option<SocketAddr>, String> {
        parse_opt_addr("relay_quic", self.relay_quic.as_deref())
    }
}

fn parse_opt_addr(field: &str, value: Option<&str>) -> Result<Option<SocketAddr>, String> {
    match value {
        Some(raw) => raw
            .parse::<SocketAddr>()
            .map(Some)
            .map_err(|err| format!("invalid {field} socket address {raw:?}: {err}")),
        None => Ok(None),
    }
}

fn yes() -> bool {
    true
}

/// A host in the fleet as a screen lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HostView {
    pub host_id: wire::ByteKey,
    pub name: String,
    /// Where a device list puts it.
    pub place: DevicePlace,
    /// What its row says of how it stands with this device.
    pub line: DeviceLine,
    /// New on the list, and not looked at yet.
    pub fresh: bool,
    /// When this device paired with it; None when nobody kept it.
    pub paired_at_ms: Option<i64>,
    /// When the two were last connected, when they have been and the time
    /// was kept.
    pub last_seen_ms: Option<i64>,
    /// The paired device that introduced it, by name.
    pub introduced_by: Option<String>,
    /// The other paired devices that can be told to unpair it too, by name.
    pub unpair_others: Vec<String>,
    /// How this device reaches it now, and over which route.
    pub reach: Reach,
    /// How many links to it this device has read come up: one more each
    /// time it reads the host linked after reading it otherwise. Two
    /// listings that read it linked with the same count read the same
    /// link, however many listings went by unread in between.
    pub link: u64,
    /// The operating system it runs, when it said.
    pub platform: Option<Platform>,
    pub version: Option<String>,
    pub last_dial_error: Option<String>,
    /// Where discovery found it; what pairing dials.
    pub addrs: Vec<String>,
    /// Whether it is signed in to an account: for this device, the account
    /// its profile is bound to, None while it was never bound; for another
    /// host, as its link handshake said, None until it has said.
    pub signed_in: Option<bool>,
    /// This device's copy of the host's agents has caught up with the host
    /// on a live stream: what the fleet shows for it is what it lists now.
    /// Always true for this device.
    pub current: bool,
    /// The agent programs the host offers, in its order: Claude and Codex
    /// once it has said anything, then each other agent it has asked,
    /// a person's own among them.
    pub providers: Vec<HostProvider>,
}

/// An agent program a host offers, as a new-agent screen lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HostProvider {
    /// What it is named by: what a new agent and the host's catalogue ask
    /// for.
    pub provider: String,
    /// What people call it, as the host names it ("Claude", "OpenCode", the
    /// name a person gave their own); its id when the host gives none.
    pub name: String,
    /// What a person does to sign in to it, in its own words; empty when
    /// the host knows none.
    pub sign_in_hint: String,
    /// The program's version as the host last read it; empty where it gave
    /// none.
    pub version: String,
    /// Whether it is signed in on the host; None until the host has asked it.
    pub signed_in: Option<bool>,
    /// What an agent of it started there now can do.
    pub capabilities: Capabilities,
    /// Whether its program is on the host; an ACP agent always is.
    pub installed: bool,
    /// Where its makers say how to install it; empty when amux knows none.
    pub install_url: String,
    /// The command that signs in to it, to run on the host; empty when amux
    /// knows none.
    pub sign_in_command: String,
}

impl From<&wire::ProviderOnHost> for HostProvider {
    fn from(offer: &wire::ProviderOnHost) -> Self {
        let descriptor = offer.descriptor.clone().unwrap_or_default();
        HostProvider {
            provider: offer.provider.clone(),
            name: offer.name().to_owned(),
            sign_in_hint: descriptor.sign_in_hint,
            version: descriptor.version,
            signed_in: offer.signed_in,
            capabilities: offer.capabilities.unwrap_or_default().into(),
            installed: offer.installed,
            install_url: offer.install_url.clone(),
            sign_in_command: wire::agents::provider(&offer.provider)
                .map_or_else(String::new, |known| known.sign_in_command.to_owned()),
        }
    }
}

/// What an agent can do, which decides the controls a client offers it.
/// False is the safe reading of each: a control left out is all it costs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    /// One background job can be stopped on its own.
    pub stops_job: bool,
    /// Once it has exited, it can be resumed.
    pub resumable: bool,
    /// A queued prompt can be sent into its running turn.
    pub sends_now: bool,
    /// A prompt may carry images.
    pub images: bool,
    /// A slash command it does not list goes to it as typed.
    pub passes_unknown_commands: bool,
}

impl From<wire::AgentCapabilities> for Capabilities {
    fn from(can: wire::AgentCapabilities) -> Self {
        Capabilities {
            stops_job: can.stops_job,
            resumable: can.resumable,
            sends_now: can.sends_now,
            images: can.images,
            passes_unknown_commands: can.passes_unknown_commands,
        }
    }
}

/// What only the app sees, which the runtime records for product
/// analytics on a profile's behalf.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UsageEvent {
    /// The subscription page opened, from one of the app's tabs.
    PaywallViewed { from: PaywallFrom },
    /// A purchase began with the App Store.
    PurchaseStarted { interval: BillingInterval },
    /// A one-tap sign-in offer was put in front of the person: on the
    /// signed-out side the offer itself, on the signed-in side the choice
    /// to offer a paired device the account.
    SignInOfferShown { role: OfferRole },
}

/// Which side of a one-tap sign-in this device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfferRole {
    /// Signed in, offering a paired device its account.
    Offerer,
    /// Signed out, offered a paired device's account.
    Receiver,
}

/// The tab the subscription page was opened from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaywallFrom {
    Agents,
    Hosts,
    You,
}

/// How often a subscription bills.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillingInterval {
    Monthly,
    Yearly,
}

/// A machine the phone's own browser found on the local network.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct Found {
    pub host_id: wire::ByteKey,
    pub name: String,
    /// Resolved addresses as `ip:port`, IPv6 in brackets.
    pub addrs: Vec<String>,
    pub scope: String,
    /// The operating system its TXT record names as `os`.
    pub os: String,
}

/// One of this device's profiles, one per account it signed in to, and the
/// one nobody has signed in on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileView {
    pub id: String,
    pub label: String,
    /// The bound account's subject at its service, kept after a sign-out;
    /// empty for a profile nobody has signed in on.
    pub subject: String,
    pub account: AccountView,
}

impl From<&wire::Profile> for ProfileView {
    /// A profile as the installation describes it, over its socket or in
    /// process.
    fn from(profile: &wire::Profile) -> ProfileView {
        use wire::cloud_standing::Standing;
        use wire::relay_link::State;
        let standing = profile
            .cloud
            .as_ref()
            .and_then(|cloud| cloud.standing.as_ref());
        let link = match standing {
            Some(Standing::SignedIn(link)) => link.state.as_ref(),
            _ => None,
        };
        ProfileView {
            id: uuid_text(&profile.id),
            label: profile.label.clone(),
            subject: profile.account_subject.clone(),
            account: AccountView {
                binding: match standing {
                    Some(Standing::SignedIn(_)) => AccountBinding::SignedIn,
                    Some(Standing::SignedOut(_)) => AccountBinding::SignedOut,
                    Some(Standing::Unbound(_)) | None => AccountBinding::Unbound,
                },
                email: profile.email.clone(),
                name: profile.account_name.clone(),
                picture: profile.picture_url.clone(),
                pro: match link {
                    Some(State::Connected(connected)) => Some(connected.tier() == wire::Tier::Pro),
                    _ => None,
                },
                relay: match (standing, link) {
                    (Some(Standing::SignedIn(_)), Some(State::Connecting(_)) | None) => {
                        RelayLink::Connecting
                    }
                    (Some(Standing::SignedIn(_)), Some(State::Connected(_))) => {
                        RelayLink::Connected
                    }
                    (Some(Standing::SignedIn(_)), Some(State::Retrying(_))) => RelayLink::Retrying,
                    (Some(Standing::SignedIn(_)), Some(State::SignInAgain(_))) => {
                        RelayLink::SignInAgain
                    }
                    (Some(Standing::SignedIn(_)), Some(State::VersionMismatch(_))) => {
                        RelayLink::VersionMismatch
                    }
                    _ => RelayLink::Off,
                },
            },
        }
    }
}

/// A 16-byte id in its text form; anything else as hex, which no id
/// parses from.
fn uuid_text(id: &[u8]) -> String {
    match <[u8; 16]>::try_from(id) {
        Ok(bytes) => {
            let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            format!(
                "{}-{}-{}-{}-{}",
                &hex[0..8],
                &hex[8..12],
                &hex[12..16],
                &hex[16..20],
                &hex[20..32]
            )
        }
        Err(_) => id.iter().map(|byte| format!("{byte:02x}")).collect(),
    }
}

/// The account this device's profile is bound to, as the account screens
/// show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct AccountView {
    pub binding: AccountBinding,
    pub email: String,
    pub name: String,
    /// The account's profile picture URL; empty when it has none.
    pub picture: String,
    /// Whether the account buys the relay, as the relay link last heard.
    #[uniffi(default = None)]
    pub pro: Option<bool>,
    pub relay: RelayLink,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum AccountBinding {
    /// Never signed in: this device works on its own network.
    Unbound,
    SignedIn,
    SignedOut,
}

/// The relay link, as far as a person needs to know it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum RelayLink {
    Off,
    Connecting,
    Connected,
    Retrying,
    /// The account service wants the person to sign in again.
    SignInAgain,
    /// The account service refuses this build as too old.
    VersionMismatch,
}

/// A call an app makes on the account service (`StatelessRequest::Account`)
/// for an account it holds a session token of: a sign-in in the browser,
/// what the account may do, a purchase, where its notifications go, and
/// deleting it. `cloud` is the service's base URL and `token` the account's
/// opaque session token, which the app keeps and hands in with each call.
/// Each answers an `AccountReply`: the case it names, or `Failed`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum AccountRequest {
    /// The page a browser sign-in opens, with the secrets finishing it
    /// takes back: a `SignInPage`. Nothing leaves the device.
    /// `login_hint` is the address of an account somebody is signing back
    /// into, so the service's form has it filled in.
    StartSignIn {
        cloud: String,
        login_hint: Option<String>,
    },
    /// Reads the URL the browser came back to and redeems the code it
    /// carries: `SignedIn`. A callback that names an error, answers another
    /// page's state or carries no code is refused before anything is sent.
    FinishSignIn {
        cloud: String,
        page: SignInPage,
        callback: String,
    },
    /// Revokes a session token nothing keeps: `Done`, whatever the service
    /// answers.
    SignOut { cloud: String, token: String },
    /// What the account may do, and why: `Access`.
    Access { cloud: String, token: String },
    /// Hands a purchase a store signed to the service: `Done` once the
    /// service has taken it.
    RecordPurchase {
        cloud: String,
        token: String,
        purchase: StorePurchase,
    },
    /// Says where a profile's notifications go, under the host id a daemon
    /// addresses them to; a repeat replaces what was there: `Done`.
    RegisterDevice {
        cloud: String,
        token: String,
        host: String,
        device: PushRegistration,
    },
    /// Says a profile's notifications go nowhere any more: `Done`.
    RemoveDevice {
        cloud: String,
        token: String,
        host: String,
    },
    /// Deletes the account, once the address somebody typed is the one the
    /// service holds for it: `Deletion`.
    DeleteAccount {
        cloud: String,
        token: String,
        typed_address: String,
    },
}

/// What an `AccountRequest` came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum AccountReply {
    /// It went through, with nothing to read back.
    Done,
    SignInPage(SignInPage),
    SignedIn(IssuedSession),
    Access(AccountAccess),
    Deletion(DeletionAnswer),
    /// It did not go through, and why.
    Failed(AccountFailure),
}

/// Why an account call did not go through. The app words each one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum AccountFailure {
    /// The service did not take the session token.
    Unauthenticated,
    /// The service did not answer in time.
    Timeout,
    /// The call never reached the service, in the network's own words.
    Network { message: String },
    /// `payment_required`: the account has nothing bought. It is the gate
    /// the app already draws, so it is worded as that gate is.
    NoSubscription,
    /// The address typed to confirm a deletion is not the account's, or
    /// nothing was typed.
    NotThisAccount,
    /// The browser came back from a sign-in this device did not start.
    OtherSignIn,
    /// The browser came back with no sign-in.
    NoSignIn,
    /// The service answered in a shape this build does not read.
    Unreadable,
    /// The service refused, in its own words when it gave any.
    Refused { reason: Option<String> },
}

/// Where a browser sign-in starts, and what finishing it needs back.
///
/// The challenge in `url` is the SHA-256 of `verifier`, a secret made for
/// this one sign-in; `state` is a second secret, only ever compared with
/// what comes back. Together they stop another app on the device claiming
/// the callback and redeeming somebody else's code, so both stay in the
/// app's memory and nowhere else until `FinishSignIn` hands them back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SignInPage {
    /// The page the system's web sign-in sheet opens.
    pub url: String,
    /// The scheme the service sends the browser back on, which ends the
    /// sheet.
    pub callback_scheme: String,
    pub verifier: String,
    pub state: String,
}

/// Who signed in, and the opaque session token the service issued them.
/// Whoever signed in is not always the account that was asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct IssuedSession {
    pub token: String,
    /// The account's id, which everything else is keyed by.
    pub account: String,
    /// Empty when the service holds no address for the account.
    pub email: String,
    #[uniffi(default = None)]
    pub name: Option<String>,
    /// The account's picture, where it has one.
    #[uniffi(default = None)]
    pub picture: Option<String>,
}

/// What an account may do, as the service answers it.
///
/// It is never inferred from whether a billing record exists: an account can
/// be entitled without anybody having paid, and reading the absence of a
/// purchase as the absence of access is the mistake this shape prevents.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum AccountAccess {
    /// Nothing, or a lapse nobody can date.
    NotEntitled,
    /// It may act. `renews_at_ms` is when it is charged again, where
    /// anything is.
    Active {
        grant: AccountGrant,
        renews_at_ms: Option<i64>,
    },
    /// It had access, until then.
    Lapsed {
        grant: AccountGrant,
        ended_at_ms: i64,
    },
}

/// Why an account has what it has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum AccountGrant {
    /// Bought, in the place it was bought.
    Purchased(PurchaseSource),
    /// Given: complimentary, an employee, a beta. Nothing is billed and
    /// there is nothing to cancel.
    Granted,
}

/// Where a subscription is bought, and so where it is stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum PurchaseSource {
    AppStore,
    PlayStore,
    Web,
}

/// A purchase a store signed, carried whole and unread: what the service
/// reconciles it against is the service's business.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum StorePurchase {
    /// The App Store's signed transaction (its JWS).
    AppStore { signed_transaction: String },
    /// Google Play's purchase token and the product it bought.
    PlayStore {
        purchase_token: String,
        product_id: String,
    },
}

/// Where a device's notifications go: its token from the platform's push
/// service, as hex, and which of that service's environments issued it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct PushRegistration {
    pub transport: PushTransport,
    pub environment: PushEnvironment,
    pub token: String,
}

/// The platform's push service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum PushTransport {
    Apns,
    Fcm,
}

/// A development build's token means nothing to the production service,
/// and the other way about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum PushEnvironment {
    Sandbox,
    Production,
}

/// What asking to delete an account came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum DeletionAnswer {
    Deleted,
    /// A subscription is still set to renew, so the account stays. The
    /// page at `manage_url` is the one place that stops it: the store's own
    /// subscriptions page, or the billing provider's.
    Blocked {
        source: PurchaseSource,
        manage_url: String,
    },
}

/// A bearer for the account service, borrowed from the profile's stored opaque
/// session token. It carries no expiry: the service alone knows when a
/// session ends, and a `401` says it has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bearer {
    pub bearer: String,
}
