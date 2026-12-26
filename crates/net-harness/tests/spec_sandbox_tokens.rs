//! A sandbox on the relay with the token of its own that a signed-in device
//! got it: never signed in, and holding nothing that would sign it in.

use net_harness::observe::inventory_hosts;
use net_harness::{HostDecl, Net, PATIENCE, Topology, until};
use node::account_service::SandboxTokenError;
use node::harness::LiveRoute;
use node::{Cloud, Relay};
use support::*;

use crate::support;

/// A host on a network of its own, which only the relay reaches, signed in
/// to `account` if there is one.
fn apart(name: &str, account: Option<&str>) -> HostDecl {
    HostDecl {
        name: name.to_owned(),
        account: account.map(str::to_owned),
        router: Some(net_harness::RouterKind::Strict),
        ..HostDecl::default()
    }
}

async fn relay_reads(net: &Net, host: &str, what: &str, reads: impl Fn(&Relay) -> bool) {
    until(&format!("{host}'s relay link to read {what}"), || async {
        match edge(net, host).cloud() {
            Cloud::SignedIn(relay) if reads(&relay) => Ok(()),
            cloud => Err(format!("{cloud:?}")),
        }
    })
    .await
    .unwrap();
}

async fn connected(net: &Net, host: &str) {
    relay_reads(net, host, "connected", |relay| {
        matches!(relay, Relay::Connected { .. })
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_reaches_its_device_through_the_relay_and_no_other_device_lists_it() {
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(apart("desk", Some("ada")))
        .host_decl(apart("phone", Some("ada")))
        .host_decl(apart("sandbox", None));
    let mut net = Net::start(topology).await.unwrap();
    net.trust("desk", "sandbox").await.unwrap();
    net.trust("sandbox", "desk").await.unwrap();
    let sandbox = host_id(&net, "sandbox");

    let token = edge(&net, "desk").new_sandbox_token(sandbox).await.unwrap();
    edge(&net, "sandbox").use_cloud_token(&token).await.unwrap();

    until_via(&net, "desk", "sandbox", LiveRoute::Relay).await;
    until_via(&net, "sandbox", "desk", LiveRoute::Relay).await;
    // The phone hears of both over the relay, and could pair with the desk.
    let desk = host_id(&net, "desk");
    let lists = |events: &[wire::InventoryEvent], id: uuid::Uuid| {
        inventory_hosts(events)
            .iter()
            .any(|host| host.host_id() == id.as_bytes())
    };
    let mut phone = net.observe_inventory("phone").await.unwrap();
    phone
        .observe_until(|events| lists(events, desk), PATIENCE)
        .await
        .unwrap();
    assert!(!lists(phone.events(), sandbox));
    net.shutdown().await.unwrap();
}

/// Signing out everywhere ends a sandbox's token with the sessions. The
/// device that finds it gone gets it another, which its daemon, still
/// running, takes in place of the refused one.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_whose_token_ended_links_again_with_a_new_one() {
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(apart("desk", Some("ada")))
        .host_decl(apart("sandbox", None));
    let net = Net::start(topology).await.unwrap();
    let (desk, sandbox) = (edge(&net, "desk"), edge(&net, "sandbox"));
    let id = host_id(&net, "sandbox");
    let ended = desk.new_sandbox_token(id).await.unwrap();
    desk.end_sandbox_tokens(id).await.unwrap();
    sandbox.use_cloud_token(&ended).await.unwrap();
    relay_reads(&net, "sandbox", "refused", |relay| {
        matches!(relay, Relay::SignInAgain)
    })
    .await;

    let token = desk.new_sandbox_token(id).await.unwrap();
    sandbox.use_cloud_token(&token).await.unwrap();
    connected(&net, "sandbox").await;

    // Told again after a wake, it keeps the link it has.
    let links = net.relay().unwrap().connects().len();
    sandbox.use_cloud_token(&token).await.unwrap();
    connected(&net, "sandbox").await;
    assert_eq!(net.relay().unwrap().connects().len(), links);
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_cannot_get_a_token_is_told_which_thing_to_do() {
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(apart("desk", Some("ada")))
        .host_decl(apart("signed-out", None));
    let net = Net::start(topology).await.unwrap();
    let sandbox = uuid::Uuid::new_v4();
    net.relay()
        .unwrap()
        .set_tier("ada", node::harness::Tier::Free);

    let desk = edge(&net, "desk");
    assert_eq!(
        desk.new_sandbox_token(sandbox).await,
        Err(SandboxTokenError::NeedsPro)
    );
    assert_eq!(desk.end_sandbox_tokens(sandbox).await, Ok(()));
    assert_eq!(
        edge(&net, "signed-out").new_sandbox_token(sandbox).await,
        Err(SandboxTokenError::SignedOut)
    );
    net.shutdown().await.unwrap();
}
