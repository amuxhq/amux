//! Who is given the list a person's devices share, over real links: a
//! device that asks for it is believed only where nobody could be asked.

use std::sync::Arc;
use std::time::Duration;

use node::shared::devices::{Sharing, devices};
use node::{Daemon, Edge, LoopbackLink, ProfileRuntime, Role};
use support::synthetic::*;
use support::*;
use wire::SyncSharedRequest;
use wire::sync_shared_response::News;

use crate::support;

/// A device signed in to no account, with what it shares.
struct Device {
    _install: Install,
    daemon: Daemon,
    runtime: Arc<ProfileRuntime>,
    edge: Arc<Edge>,
}

impl Device {
    async fn start(server: bool) -> Device {
        let install = Install::new();
        let mut options = install.options("boot-1", quiet_launch());
        options.edge.server = server;
        let daemon = node::start(options, None).await.unwrap();
        let runtime = runtime(&daemon, &install);
        let edge = runtime.edge().unwrap();
        Device {
            _install: install,
            daemon,
            runtime,
            edge,
        }
    }

    async fn link(&self, other: &Device) -> LoopbackLink {
        let link = self.edge.link_in_process(&other.edge).unwrap();
        assert!(wait_for_route(&self.edge, other.runtime.host(), PATIENCE).await);
        link
    }

    /// The first it hears when it follows `other`'s list, `None` for
    /// nothing: a call refused, or left silent.
    async fn hears(&self, other: &Device) -> Option<wire::SharedValue> {
        let mut client = self.edge.peer(other.runtime.host()).await.unwrap();
        let following = client.peer.sync_shared(SyncSharedRequest::default()).await;
        let mut following = following.ok()?.into_inner();
        let heard = tokio::time::timeout(Duration::from_millis(300), following.message());
        match heard.await.ok()?.ok()??.news? {
            News::Value(value) => Some(value),
            News::CanBeLetIn(_) => None,
        }
    }

    async fn stop(self) {
        let Device {
            daemon,
            runtime,
            edge,
            _install,
        } = self;
        drop((runtime, edge));
        daemon.shutdown().await.unwrap();
    }
}

/// A Mac signed in to no account gives nothing to somebody else's computer
/// it is paired with, or to a sandbox it controls, though each follows its
/// list, and even were its person to call the sandbox theirs.
#[tokio::test(flavor = "multi_thread")]
async fn a_signed_out_mac_gives_a_stranger_and_a_sandbox_nothing() {
    let (mac, stranger, sandbox) = (
        Device::start(false).await,
        Device::start(false).await,
        Device::start(true).await,
    );
    let token = b"token".to_vec();
    mac.runtime.shared().set("sign-in/claude", token).unwrap();
    mac.edge.trust(&stranger.edge).await.unwrap();
    stranger.edge.trust(&mac.edge).await.unwrap();
    let said = wire::SharedDevice {
        name: "sandbox".into(),
        pubkey: sandbox.edge.public_key().to_vec(),
        ..wire::SharedDevice::default()
    };
    let role = Role::Sandbox { started_for: None };
    mac.edge
        .assign(sandbox.runtime.host(), said, role)
        .await
        .unwrap();
    sandbox.edge.trust(&mac.edge).await.unwrap();
    let links = [stranger.link(&mac).await, sandbox.link(&mac).await];

    assert_eq!(stranger.hears(&mac).await, None);
    let asked = mac.runtime.sharing_with(stranger.runtime.host());
    assert_eq!(asked, Sharing::Ask, "the asking was taken for an answer");
    until("only the stranger to be asked about", || async {
        let asks = |of: &Device| {
            let entry = mac.runtime.host_entry_of(of.runtime.host());
            entry.is_some_and(|entry| entry.asks_whose())
        };
        (asks(&stranger) && !asks(&sandbox))
            .then_some(())
            .ok_or("not yet")
    })
    .await
    .unwrap();
    assert_eq!(sandbox.hears(&mac).await, None);
    mac.runtime.say_yours(sandbox.runtime.host(), true).unwrap();
    assert_eq!(sandbox.hears(&mac).await, None);
    let known = mac.runtime.shared().read(devices);
    let known: Vec<_> = known.into_iter().map(|(host, _)| host).collect();
    assert_eq!(known, [mac.runtime.host()], "neither is one of its devices");

    drop(links);
    for device in [mac, stranger, sandbox] {
        device.stop().await;
    }
}

/// A server nobody is signed in on is theirs once their Mac says so: it
/// has nobody to ask, and both then hold what either had.
#[tokio::test(flavor = "multi_thread")]
async fn a_signed_out_server_believes_the_device_that_calls_it_theirs() {
    let (mac, server) = (Device::start(false).await, Device::start(true).await);
    let token = b"token".to_vec();
    mac.runtime.shared().set("sign-in/claude", token).unwrap();
    mac.edge.trust(&server.edge).await.unwrap();
    server.edge.trust(&mac.edge).await.unwrap();
    let link = mac.link(&server).await;
    mac.runtime.say_yours(server.runtime.host(), true).unwrap();
    until("both to hold the same list", || async {
        let [mac, server] =
            [&mac, &server].map(|device| device.runtime.shared().read(Clone::clone));
        let same = mac == server && server.get("sign-in/claude").is_some();
        same.then_some(()).ok_or("not yet")
    })
    .await
    .unwrap();
    drop(link);
    for device in [mac, server] {
        device.stop().await;
    }
}
