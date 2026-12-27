//! The secrets a person saved for their agents: any of their devices can save
//! one, only a device that was let in opens one, letting one in never costs
//! the copy it had, and no daemon writes down a key or what opens it.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use client::Client;
use client::secrets::{Guard, GuardFailed, Guarding, Key, NotDone, Said, Vault, VaultName};
use net_harness::{ClockMode, Net, NetOptions, Topology, until};
use prost::Message as _;
use wire::host_service_client::HostServiceClient;
use wire::secret_service_client::SecretServiceClient;
use wire::shared_secret::About;
use wire::take_vaults_response::Event as Taking;
use wire::{
    DumpRequest, SavedSecret, SharedSecret, SubscribeSecretsResponse, TakeVaultsRequest,
    UnpairRequest,
};

use crate::spec_shared::files_under;
use crate::support::*;

const PLANTED: &str = "sk_PLANTED_secret";
/// What the person is asked to allow.
const WHY: &str = "use your secrets";

/// What the person, or the device, does when a guard is used.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Goes {
    Well,
    /// The person says no, or their finger isn't known.
    Refused,
    /// It opens, and keeps nothing.
    CannotKeep,
    /// What it keeps can't be read for now.
    CannotTell,
}

/// An app's guard, which keeps its vaults in memory.
pub(crate) struct Pretend {
    held: Mutex<Vec<(VaultName, [u8; 32])>>,
    goes: Mutex<Goes>,
    asked: AtomicU32,
}

impl Pretend {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            held: Mutex::default(),
            goes: Mutex::new(Goes::Well),
            asked: AtomicU32::new(0),
        })
    }

    fn goes(&self, how: Goes) {
        *self.goes.lock().unwrap() = how;
    }
}

impl Guard for Pretend {
    fn vaults(&self) -> Result<Vec<VaultName>, GuardFailed> {
        if *self.goes.lock().unwrap() == Goes::CannotTell {
            return Err(GuardFailed::Failed("it can't be read".to_owned()));
        }
        let held = self.held.lock().unwrap();
        Ok(held.iter().map(|(name, _)| *name).collect())
    }

    async fn open(&self, vaults: &[VaultName], _: &str) -> Result<Vec<Vault>, GuardFailed> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if *self.goes.lock().unwrap() == Goes::Refused {
            return Err(GuardFailed::SaidNo);
        }
        let held = self.held.lock().unwrap();
        let held = held.iter().filter(|(name, _)| vaults.contains(name));
        let opened = held.map(|(name, half)| Vault::from_private(*name, (*half).into()));
        let opened: Result<_, _> = opened.collect();
        opened.map_err(|e| GuardFailed::Failed(e.to_string()))
    }

    async fn keep(&self, vaults: Vec<Vault>) -> Result<(), GuardFailed> {
        if *self.goes.lock().unwrap() == Goes::CannotKeep {
            return Err(GuardFailed::Failed("there is no passcode".to_owned()));
        }
        let mut held = self.held.lock().unwrap();
        for vault in vaults {
            held.retain(|(name, _)| *name != vault.name());
            held.push((vault.name(), *vault.private()));
        }
        Ok(())
    }
}

type Says = tokio::sync::mpsc::UnboundedSender<TakeVaultsRequest>;

/// An app open on a device that can guard a vault.
pub(crate) struct App {
    pub(crate) client: Client,
    host: [u8; 16],
    guard: Arc<Pretend>,
    guarding: Option<Guarding<Pretend>>,
}

impl App {
    pub(crate) async fn open(net: &Net, host: &str, guard: &Arc<Pretend>) -> Self {
        let client = net.person(host).await.unwrap();
        let own = host_id(net, host).into_bytes();
        let guarding = client.secrets().guard(own, guard.clone()).await.unwrap();
        Self {
            client,
            host: own,
            guard: guard.clone(),
            guarding: Some(guarding),
        }
    }

    pub(crate) async fn now(&self) -> SubscribeSecretsResponse {
        self.client.secrets().now().await.unwrap()
    }

    /// Saves `key` as the app does: to the vault it saves to, made first
    /// where there is none.
    pub(crate) async fn save(&self, name: &str, key: &str) -> VaultName {
        let guarding = self.guarding.as_ref().unwrap();
        let vault = guarding.vault_to_save_to().await.unwrap();
        let secrets = self.client.secrets();
        let key = Key::new(key.to_owned());
        secrets.save(vault, said(name), key).await.unwrap();
        vault
    }

    async fn lets_in(&self, other: &App) -> Result<(), NotDone> {
        let (own, to) = (self.host, other.host);
        self.client.let_in(own, to, &*self.guard, WHY).await
    }

    /// Asks `other` what to seal for. What to say next is for whoever asked.
    async fn asks(&self, other: &App) -> (Says, tonic::Streaming<wire::TakeVaultsResponse>) {
        let to = self.client.carried_to(&other.host).unwrap();
        let origin = to.origin();
        let mut host = HostServiceClient::with_origin(to, origin);
        let (says, mut said) = tokio::sync::mpsc::unbounded_channel();
        let said = futures_util::stream::poll_fn(move |cx| said.poll_recv(cx));
        says.send(TakeVaultsRequest::default()).unwrap();
        let answers = host.take_vaults(said).await.unwrap();
        (says, answers.into_inner())
    }

    /// The key of the secret called `name`, if this device opens it.
    pub(crate) async fn opens(&self, name: &str) -> Option<String> {
        let saved = named(&self.now().await, name)?;
        self.opened(&saved).await
    }

    async fn opened(&self, saved: &SavedSecret) -> Option<String> {
        let secret = saved.secret.as_ref()?;
        let vault = VaultName::read(&secret.vault).ok()?;
        let vault = self.guard.open(&[vault], WHY).await.ok()?.pop()?;
        let id = saved.id[..].try_into().ok()?;
        let key = vault.open(&id, &secret.about, &secret.locked).ok()?;
        Some(String::from_utf8(key.as_bytes().to_vec()).unwrap())
    }

    async fn until(&self, what: &str, is: impl Fn(&SubscribeSecretsResponse) -> bool) {
        let seen = until(what, || async {
            let now = self.now().await;
            is(&now).then_some(()).ok_or_else(|| format!("{now:?}"))
        });
        seen.await.unwrap();
    }

    async fn until_has(&self, name: &str) {
        let what = format!("{name} to be there");
        self.until(&what, |now| named(now, name).is_some()).await;
    }

    /// Until this device reads that `other` opens exactly `vaults`, and
    /// whether amux is open there.
    async fn until_reads(&self, other: &App, vaults: &[VaultName], is_open: bool) {
        self.until("what the other device opens", |now| {
            let other = now.devices.iter().find(|one| one.host_id == other.host);
            other.is_some_and(|other| {
                let opens =
                    |vault: &VaultName| other.opens_vaults.contains(&vault.as_bytes()[..].to_vec());
                other.can_be_let_in == is_open
                    && other.opens_vaults.len() == vaults.len()
                    && vaults.iter().all(opens)
            })
        })
        .await;
    }
}

fn said(name: &str) -> Said {
    Said {
        name: name.to_owned(),
        description: "restricted".to_owned(),
        websites: vec!["api.stripe.com".to_owned()],
    }
}

fn about(secret: &SavedSecret) -> About {
    About::decode(&*secret.secret.as_ref().unwrap().about).unwrap()
}

fn named(now: &SubscribeSecretsResponse, name: &str) -> Option<SavedSecret> {
    let mut secrets = now.secrets.iter();
    secrets.find(|one| about(one).name == name).cloned()
}

pub(crate) fn yours(net: &Net, one: &str, other: &str) {
    for (of, other) in [(one, other), (other, one)] {
        let runtime = net.runtime(of).unwrap();
        runtime.say_yours(host_id(net, other), true).unwrap();
    }
}

async fn start(hosts: &[&str]) -> Net {
    let mut topology = Topology::new();
    for host in hosts {
        topology = topology.host(host);
    }
    for (at, host) in hosts.iter().enumerate() {
        for other in &hosts[at + 1..] {
            topology = topology.link(host, other);
        }
    }
    // An app says when a key was typed in by the real time.
    let options = NetOptions {
        clock: ClockMode::Wall,
        ..NetOptions::default()
    };
    Net::start_with(topology, options).await.unwrap()
}

/// A Mac's secrets are on the phone and closed to it until the Mac lets it in,
/// which covers what is saved later too, on either. The Mac asks its person
/// once. Nothing on either disk, and no report, holds a key or what opens one.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_is_let_in_opens_every_secret() {
    let net = start(&["mac", "phone"]).await;
    yours(&net, "mac", "phone");
    let mac = App::open(&net, "mac", &Pretend::new()).await;
    assert_eq!(mac.now().await.save_to, None);
    let vault = mac.save("Stripe", PLANTED).await;
    assert_eq!(mac.opens("Stripe").await.as_deref(), Some(PLANTED));

    let guard = Pretend::new();
    let mut phone = App::open(&net, "phone", &guard).await;
    phone.until_has("Stripe").await;
    assert_eq!(phone.opens("Stripe").await, None);
    mac.until_reads(&phone, &[], true).await;

    // Off, or with amux closed, it is let in when it is next open.
    phone.guarding = None;
    mac.until_reads(&phone, &[], false).await;
    mac.lets_in(&phone).await.unwrap_err();
    let phone = App::open(&net, "phone", &guard).await;
    mac.until_reads(&phone, &[], true).await;
    let asked = mac.guard.asked.load(Ordering::SeqCst);
    mac.lets_in(&phone).await.unwrap();
    assert_eq!(mac.guard.asked.load(Ordering::SeqCst), asked + 1);
    mac.until_reads(&phone, &[vault], true).await;
    assert_eq!(phone.opens("Stripe").await.as_deref(), Some(PLANTED));

    assert_eq!(phone.save("Resend", "re_PLANTED_later").await, vault);
    mac.until_has("Resend").await;
    let later = Some("re_PLANTED_later");
    assert_eq!(mac.opens("Resend").await.as_deref(), later);

    // Somebody's hand on the list can't change what a key is said to be for.
    let mut edited = named(&mac.now().await, "Stripe").unwrap();
    let mut says = about(&edited);
    says.websites = vec!["evil.example".to_owned()];
    edited.secret.as_mut().unwrap().about = says.encode_to_vec();
    assert_eq!(mac.opened(&edited).await, None);

    let halves = guard.held.lock().unwrap().clone();
    for host in ["mac", "phone"] {
        let runtime = net.runtime(host).unwrap();
        let reason = "a person's".to_owned();
        let dump = DumpRequest {
            reason,
            ..DumpRequest::default()
        };
        runtime.dump(dump).await.unwrap();
    }
    let mut files = Vec::new();
    files_under(net.root(), &mut files);
    assert!(files.len() > 20, "{files:?}");
    for path in files {
        let bytes = std::fs::read(&path).unwrap();
        let bytes = zstd::stream::decode_all(&*bytes).unwrap_or(bytes);
        let has = |wanted: &[u8]| bytes.windows(wanted.len()).any(|part| part == wanted);
        assert!(!has(b"PLANTED"), "a key is in {path:?}");
        for (_, half) in &halves {
            assert!(!has(half), "what opens them is in {path:?}");
        }
    }
    net.shutdown().await.unwrap();
}

/// However far a hand-over got before it failed, the copy the phone had opens
/// what it did, and the next try works.
#[tokio::test(flavor = "multi_thread")]
async fn a_hand_over_that_fails_costs_no_device_its_copy() {
    let mut net = start(&["mac", "phone"]).await;
    yours(&net, "mac", "phone");
    let mac = App::open(&net, "mac", &Pretend::new()).await;
    let vault = mac.save("Stripe", PLANTED).await;
    let guard = Pretend::new();
    let mut phone = App::open(&net, "phone", &guard).await;
    mac.until_reads(&phone, &[], true).await;
    mac.lets_in(&phone).await.unwrap();
    phone.until_has("Stripe").await;
    let still_opens = async |phone: &App| {
        phone.guard.goes(Goes::Well);
        assert_eq!(phone.opens("Stripe").await.as_deref(), Some(PLANTED));
    };

    mac.guard.goes(Goes::Refused);
    let refused = mac.lets_in(&phone).await.unwrap_err();
    assert!(matches!(refused, NotDone::Guard(_)), "{refused:?}");
    mac.guard.goes(Goes::Well);
    still_opens(&phone).await;

    guard.goes(Goes::CannotKeep);
    mac.lets_in(&phone).await.unwrap_err();
    still_opens(&phone).await;

    // Its app is closed, and then its amux is, after it said what to seal for.
    for stops in [false, true] {
        let (says, mut asking) = mac.asks(&phone).await;
        let said = asking.message().await.unwrap().unwrap();
        assert!(matches!(said.event, Some(Taking::Opener(_))), "{said:?}");
        match stops {
            false => phone.guarding = None,
            true => drop(net.stop_daemon("phone").await.unwrap()),
        }
        let sealed = wire::SealedVault {
            vault: vault.as_bytes().to_vec(),
            sealed: vec![1; 80],
        };
        let vaults = vec![sealed];
        let _ = says.send(TakeVaultsRequest { vaults });
        let ended = tokio::time::timeout(Duration::from_secs(20), asking.message());
        ended.await.unwrap().unwrap_err();
        if stops {
            net.restart_daemon("phone").await.unwrap();
        }
        phone = App::open(&net, "phone", &guard).await;
        phone.until_has("Stripe").await;
        still_opens(&phone).await;
        mac.until_reads(&phone, &[vault], true).await;
    }
    mac.lets_in(&phone).await.unwrap();
    still_opens(&phone).await;
    net.shutdown().await.unwrap();
}

/// The phone guards what it was handed, and its amux can't write that down:
/// the Mac hears that it failed and waits for nothing. The phone's app begins
/// again, and says what it guards then.
#[tokio::test(flavor = "multi_thread")]
async fn a_hand_over_that_cannot_be_written_down_ends() {
    let net = start(&["mac", "phone"]).await;
    yours(&net, "mac", "phone");
    let mac = App::open(&net, "mac", &Pretend::new()).await;
    let vault = mac.save("Stripe", PLANTED).await;
    let guard = Pretend::new();
    let phone = App::open(&net, "phone", &guard).await;
    mac.until_reads(&phone, &[], true).await;

    // Nothing can be put where a folder is.
    let known = net.host("phone").unwrap();
    let known = node::profile_dir(&known.data_dir, known.profile).join("vaults.json");
    std::fs::remove_file(&known).unwrap();
    std::fs::create_dir(&known).unwrap();
    let within = Duration::from_secs(20);
    let handed = tokio::time::timeout(within, mac.lets_in(&phone)).await;
    handed.expect("the Mac to hear of it").unwrap_err();
    let guarding = phone.guarding.as_ref().unwrap();
    let ended = tokio::time::timeout(within, guarding.ended()).await;
    ended.expect("the phone's app to hear of it");

    std::fs::remove_dir(&known).unwrap();
    let phone = App::open(&net, "phone", &guard).await;
    mac.until_reads(&phone, &[vault], true).await;
    phone.until_has("Stripe").await;
    assert_eq!(phone.opens("Stripe").await.as_deref(), Some(PLANTED));
    mac.lets_in(&phone).await.unwrap();
    net.shutdown().await.unwrap();
}

/// The same as a phone makes its first vault: whoever saves the key hears that
/// it failed, though amux goes on saying everything else about the secrets.
#[tokio::test(flavor = "multi_thread")]
async fn a_first_vault_that_cannot_be_written_down_is_not_waited_for() {
    let net = start(&["phone"]).await;
    let phone = App::open(&net, "phone", &Pretend::new()).await;
    let known = net.host("phone").unwrap();
    let known = node::profile_dir(&known.data_dir, known.profile).join("vaults.json");
    std::fs::remove_file(&known).unwrap();
    std::fs::create_dir(&known).unwrap();
    let guarding = phone.guarding.as_ref().unwrap();
    let vault = tokio::time::timeout(Duration::from_secs(20), guarding.vault_to_save_to());
    vault.await.expect("the app to hear of it").unwrap_err();
    assert!(guarding.has_ended());
    net.shutdown().await.unwrap();
}

/// A phone that saved one before it met the Mac has a vault of its own. Each
/// opens the other's once let in, and goes on saving to its own; a third
/// device let in by one of them opens both.
#[tokio::test(flavor = "multi_thread")]
async fn two_vaults_made_apart_both_go_on() {
    let net = start(&["mac", "phone", "tablet"]).await;
    let mac = App::open(&net, "mac", &Pretend::new()).await;
    let phone = App::open(&net, "phone", &Pretend::new()).await;
    let first = mac.save("Stripe", "one").await;
    let second = phone.save("Resend", "two").await;
    assert_ne!(first, second);

    yours(&net, "mac", "phone");
    mac.until_reads(&phone, &[second], true).await;
    phone.until_reads(&mac, &[first], true).await;
    mac.lets_in(&phone).await.unwrap();
    phone.lets_in(&mac).await.unwrap();
    mac.until_has("Resend").await;
    phone.until_has("Stripe").await;
    assert_eq!(mac.opens("Resend").await.as_deref(), Some("two"));
    assert_eq!(phone.opens("Stripe").await.as_deref(), Some("one"));
    assert_eq!(mac.save("Linear", "three").await, first);
    assert_eq!(phone.save("Notion", "four").await, second);

    yours(&net, "mac", "tablet");
    let tablet = App::open(&net, "tablet", &Pretend::new()).await;
    mac.until_reads(&tablet, &[], true).await;
    mac.lets_in(&tablet).await.unwrap();
    for (name, key) in [("Stripe", "one"), ("Resend", "two"), ("Notion", "four")] {
        tablet.until_has(name).await;
        assert_eq!(tablet.opens(name).await.as_deref(), Some(key));
    }
    net.shutdown().await.unwrap();
}

/// A server can guard nothing. It saves to a vault a device of the person's
/// told it of on a link, and never to one it only read of in the list, where
/// any device can write.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_cannot_guard_saves_where_it_was_told_to() {
    let net = start(&["mac", "nova"]).await;
    let nova = net.person("nova").await.unwrap().secrets();
    let planted = Vault::new().name();
    let runtime = net.runtime("nova").unwrap();
    let stranger = wire::SharedDevice {
        name: "stranger".to_owned(),
        opens_vaults: vec![planted.as_bytes().to_vec()],
        ..Default::default()
    };
    let name = format!("device/{}", uuid::Uuid::from_u128(9));
    let list = runtime.shared();
    list.set(&name, stranger.encode_to_vec()).unwrap();
    drop(runtime);
    assert_eq!(nova.now().await.unwrap().save_to, None);
    let key = || Key::new("re_1".to_owned());
    nova.save(planted, said("Resend"), key()).await.unwrap_err();

    yours(&net, "mac", "nova");
    let mac = App::open(&net, "mac", &Pretend::new()).await;
    let vault = mac.save("Stripe", "sk_1").await;
    let told = until("nova to be told where to save", || async {
        nova.now().await.unwrap().save_to.ok_or("nowhere yet")
    });
    assert_eq!(told.await.unwrap(), vault.as_bytes());
    nova.save(planted, said("Resend"), key()).await.unwrap_err();
    nova.save(vault, said("Resend"), key()).await.unwrap();
    mac.until_has("Resend").await;
    assert_eq!(mac.opens("Resend").await.as_deref(), Some("re_1"));
    net.shutdown().await.unwrap();
}

/// A paired device that isn't the person's hears of no vault, and can't hand
/// one over.
#[tokio::test(flavor = "multi_thread")]
async fn a_paired_device_that_is_not_theirs_is_told_nothing() {
    let net = start(&["mac", "colleague"]).await;
    let mac = App::open(&net, "mac", &Pretend::new()).await;
    mac.save("Stripe", PLANTED).await;
    let theirs = App::open(&net, "colleague", &Pretend::new()).await;
    theirs.save("Theirs", "theirs").await;
    until_via(&net, "colleague", "mac", node::harness::LiveRoute::Direct).await;

    let to = host_id(&net, "mac");
    let mut link = edge(&net, "colleague").peer(to).await.unwrap();
    let said = link.peer.follow_vaults(wire::FollowVaultsRequest {});
    let mut said = said.await.unwrap().into_inner();
    let heard = tokio::time::timeout(Duration::from_millis(300), said.message()).await;
    assert!(heard.is_err(), "{heard:?}");

    let refused = theirs.lets_in(&mac).await.unwrap_err();
    let NotDone::Rpc(refused) = refused else {
        panic!("{refused:?}")
    };
    let denied = Some(wire::ErrorCode::PermissionDenied);
    assert_eq!(refused.code(), denied, "{refused:?}");
    assert_eq!(mac.guard.vaults().unwrap().len(), 1);
    net.shutdown().await.unwrap();
}

/// The app is started where what it keeps can't be read yet, as on an iPhone
/// that was started again and is still locked. Its device goes on being known
/// to open what it did, and it makes no other vault to save to.
#[tokio::test(flavor = "multi_thread")]
async fn an_app_that_cannot_read_its_vaults_yet_is_not_taken_to_have_none() {
    let net = start(&["mac", "phone"]).await;
    yours(&net, "mac", "phone");
    let mac = App::open(&net, "mac", &Pretend::new()).await;
    let guard = Pretend::new();
    let mut phone = App::open(&net, "phone", &guard).await;
    let vault = phone.save("Stripe", PLANTED).await;
    mac.until_reads(&phone, &[vault], true).await;

    guard.goes(Goes::CannotTell);
    let guarding = phone.guarding.take().unwrap();
    guarding.vault_to_save_to().await.unwrap_err();
    drop(guarding);
    mac.until_reads(&phone, &[vault], false).await;
    let secrets = phone.client.secrets();
    let refused = secrets.guard(phone.host, guard.clone()).await;
    assert!(matches!(refused, Err(NotDone::Guard(_))));
    // What the phone says next comes after anything it said of its vaults.
    let key = Key::new("typed".to_owned());
    secrets.save(vault, said("Resend"), key).await.unwrap();
    mac.until_has("Resend").await;
    mac.until_reads(&phone, &[vault], false).await;

    guard.goes(Goes::Well);
    let phone = App::open(&net, "phone", &guard).await;
    assert_eq!(phone.opens("Stripe").await.as_deref(), Some(PLANTED));
    mac.until_reads(&phone, &[vault], true).await;
    net.shutdown().await.unwrap();
}

/// Two devices change a secret while apart: both changes are there when they
/// meet, and what they were in place of is gone. A new description keeps when its
/// key was typed in.
#[tokio::test(flavor = "multi_thread")]
async fn a_secret_changed_on_two_devices_at_once_is_kept_twice() {
    let mut net = start(&["mac", "phone"]).await;
    yours(&net, "mac", "phone");
    let mac_guard = Pretend::new();
    let mac = App::open(&net, "mac", &mac_guard).await;
    mac.save("Stripe", "old").await;
    let guard = Pretend::new();
    let phone = App::open(&net, "phone", &guard).await;
    mac.until_reads(&phone, &[], true).await;
    mac.lets_in(&phone).await.unwrap();
    phone.until_has("Stripe").await;
    let old = named(&phone.now().await, "Stripe").unwrap();

    net.stop_daemon("phone").await.unwrap();
    let secrets = mac.client.secrets();
    let noted = Said {
        description: "live".to_owned(),
        ..said("Stripe, noted")
    };
    secrets
        .change(&*mac.guard, &old, noted, None, WHY)
        .await
        .unwrap();
    net.stop_daemon("mac").await.unwrap();
    net.restart_daemon("phone").await.unwrap();
    let phone = App::open(&net, "phone", &guard).await;
    let key = Some(Key::new("new".to_owned()));
    let secrets = phone.client.secrets();
    let changed = secrets.change(&*phone.guard, &old, said("Stripe, new"), key, WHY);
    changed.await.unwrap();
    net.restart_daemon("mac").await.unwrap();

    let mac = App::open(&net, "mac", &mac_guard).await;
    for app in [&mac, &phone] {
        app.until_has("Stripe, noted").await;
        app.until_has("Stripe, new").await;
        let now = app.now().await;
        assert_eq!(now.secrets.len(), 2, "{now:?}");
        assert_eq!(app.opens("Stripe, noted").await.as_deref(), Some("old"));
        assert_eq!(app.opens("Stripe, new").await.as_deref(), Some("new"));
        let saved_at = |name| about(&named(&now, name).unwrap()).key_saved_at_ms;
        assert_eq!(saved_at("Stripe, noted"), about(&old).key_saved_at_ms);
        assert!(saved_at("Stripe, new") > about(&old).key_saved_at_ms);
    }
    net.shutdown().await.unwrap();
}

/// A request may take two keys, or be to a site one of them is saved for from
/// now on.
#[tokio::test(flavor = "multi_thread")]
async fn several_secrets_open_with_one_yes_and_one_is_given_a_website_with_it() {
    let net = start(&["mac"]).await;
    let mac = App::open(&net, "mac", &Pretend::new()).await;
    mac.save("Datadog API", PLANTED).await;
    mac.save("Datadog application", "another").await;
    let now = mac.now().await;
    let saved = ["Datadog API", "Datadog application"].map(|name| named(&now, name).unwrap());
    let both = [&saved[0], &saved[1]];

    mac.guard.goes(Goes::Refused);
    let refused = client::secrets::open(&*mac.guard, &both, WHY).await;
    assert!(matches!(refused, Err(NotDone::Guard(GuardFailed::SaidNo))));
    mac.guard.goes(Goes::Well);
    let before = mac.guard.asked.load(Ordering::SeqCst);
    let opened = client::secrets::open(&*mac.guard, &both, WHY).await;
    let opened = opened.unwrap();
    let keys: Vec<_> = opened.iter().map(|one| one.key.as_bytes()).collect();
    assert_eq!(keys, [PLANTED.as_bytes(), b"another"]);
    let there = Said {
        websites: vec!["api.datadoghq.eu".to_owned()],
        ..said("Datadog API")
    };
    let secrets = mac.client.secrets();
    secrets.say(&opened[0], there).await.unwrap();
    assert_eq!(mac.guard.asked.load(Ordering::SeqCst), before + 1);

    let now = mac.now().await;
    assert_eq!(now.secrets.len(), 2, "it took the place of the old one");
    let changed = named(&now, "Datadog API").unwrap();
    assert_eq!(about(&changed).websites, ["api.datadoghq.eu"]);
    assert_eq!(
        about(&changed).key_saved_at_ms,
        about(&saved[0]).key_saved_at_ms
    );
    assert_eq!(mac.opened(&changed).await.as_deref(), Some(PLANTED));
    net.shutdown().await.unwrap();
}

/// The Mac alone opened its secrets, and is lost. The phone reads that nothing
/// opens them, and which keys the Mac may give away; another description takes none
/// off that list, and a new key or deleting one does.
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_device_leaves_its_keys_to_be_replaced() {
    let net = start(&["mac", "phone"]).await;
    yours(&net, "mac", "phone");
    let mac = App::open(&net, "mac", &Pretend::new()).await;
    let phone = App::open(&net, "phone", &Pretend::new()).await;
    let lost_with_it = mac.save("Stripe", "sk_1").await;
    let own = Vault::new();
    phone.guard.keep(vec![own]).await.unwrap();
    let guarding = phone.guarding.as_ref().unwrap();
    guarding.say_what_it_guards().unwrap();
    phone.save("Resend", "re_1").await;
    phone.save("Linear", "lin_1").await;
    phone.until_has("Stripe").await;
    mac.until_has("Linear").await;

    let mut phones = admin(&net, "phone").await;
    let removed = phones.unpair(UnpairRequest {
        host_id: mac.host.to_vec(),
        others_too: true,
    });
    let removed = removed.await.unwrap().into_inner();
    assert_eq!(removed.to_replace.len(), 3);
    let now = phone.now().await;
    let opens = |device: &wire::SecretDevice| {
        let vault = lost_with_it.as_bytes().to_vec();
        device.opens_vaults.contains(&vault)
    };
    assert!(!now.devices.iter().any(opens), "{now:?}");
    let lost = |now: &SubscribeSecretsResponse| {
        let lost = now.lost.first().map(|lost| {
            assert_eq!(lost.name, "mac");
            let of = |id: &Vec<u8>| now.secrets.iter().find(|one| one.id == *id).unwrap();
            let names = lost.secret_ids.iter().map(|id| about(of(id)).name);
            names.collect::<BTreeSet<_>>()
        });
        lost.unwrap_or_default()
    };
    let names = |names: &[&str]| -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    };
    assert_eq!(lost(&now), names(&["Linear", "Resend", "Stripe"]));

    let secrets = phone.client.secrets();
    let resend = named(&now, "Resend").unwrap();
    let noted = secrets.change(&*phone.guard, &resend, said("Resend, noted"), None, WHY);
    noted.await.unwrap();
    let still = names(&["Linear", "Resend, noted", "Stripe"]);
    assert_eq!(lost(&phone.now().await), still);
    let linear = named(&now, "Linear").unwrap();
    let key = Some(Key::new("lin_2".to_owned()));
    let replaced = secrets.change(&*phone.guard, &linear, said("Linear"), key, WHY);
    replaced.await.unwrap();
    let stripe = named(&now, "Stripe").unwrap();
    secrets.delete(&stripe.id).await.unwrap();
    assert_eq!(lost(&phone.now().await), names(&["Resend, noted"]));
    net.shutdown().await.unwrap();
}

/// A deleted secret's name is never written again, so it can't come back.
#[tokio::test(flavor = "multi_thread")]
async fn the_id_of_a_deleted_secret_is_not_used_again() {
    let net = start(&["mac"]).await;
    let mac = App::open(&net, "mac", &Pretend::new()).await;
    mac.save("Stripe", "sk_1").await;
    let saved = named(&mac.now().await, "Stripe").unwrap();
    let to = mac.client.carried_to(&mac.host).unwrap();
    let origin = to.origin();
    let mut calls = SecretServiceClient::with_origin(to, origin);
    let again = |secret: Option<SharedSecret>| wire::SaveSecretRequest {
        secret_id: saved.id.clone(),
        secret,
        replaces: None,
    };
    // Asked twice, as when the answer was lost.
    calls
        .save_secret(again(saved.secret.clone()))
        .await
        .unwrap();
    mac.client.secrets().delete(&saved.id).await.unwrap();
    let refused = calls.save_secret(again(saved.secret.clone())).await;
    assert_eq!(refused.unwrap_err().code(), tonic::Code::AlreadyExists);
    net.shutdown().await.unwrap();
}
