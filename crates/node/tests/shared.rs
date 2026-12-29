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
    install: Install,
    daemon: Daemon,
    runtime: Arc<ProfileRuntime>,
    edge: Arc<Edge>,
}

impl Device {
    async fn start(server: bool) -> Device {
        Device::on(server, None).await
    }

    /// One whose policy time stands still.
    async fn stopped_clock(server: bool) -> Device {
        Device::on(server, Some(agent_dir::ManualClock::new(1_000_000))).await
    }

    async fn on(server: bool, clock: Option<agent_dir::ManualClock>) -> Device {
        let install = Install::new();
        let mut options = install.options("boot-1", quiet_launch());
        options.edge.server = server;
        if let Some(clock) = clock {
            options.clock = Arc::new(clock);
        }
        let daemon = node::start(options, None).await.unwrap();
        let runtime = runtime(&daemon, &install);
        let edge = runtime.edge().unwrap();
        Device {
            install,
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

    /// How many links have come up here since it started.
    fn links_up(&self) -> usize {
        let ring = self.install.profile_dir().join(node::CORE_RING);
        let saved = core_ring::saved::<daemon_core::Recorded>(&ring).ok();
        let inputs = saved.flatten().map(|saved| saved.inputs);
        let up = |line: &daemon_core::Recorded| {
            matches!(line, daemon_core::Recorded::Input(input)
                if matches!(**input, daemon_core::Input::LinkUp { .. }))
        };
        inputs
            .unwrap_or_default()
            .iter()
            .filter(|line| up(line))
            .count()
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
            install: _install,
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

/// Two devices that dial each other at once keep one of the two links, and
/// the other takes the stream of changes with it. The one kept is followed
/// at once, though the device read online throughout and no time passes.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_is_followed_again_at_once_over_the_link_that_took_the_others_place() {
    let mac = Device::stopped_clock(false).await;
    let server = Device::stopped_clock(true).await;
    mac.edge.trust(&server.edge).await.unwrap();
    server.edge.trust(&mac.edge).await.unwrap();
    // The one kept is the lower's.
    let (lower, higher) = match mac.runtime.host() < server.runtime.host() {
        true => (&mac, &server),
        false => (&server, &mac),
    };
    let first = higher.link(lower).await;
    mac.runtime.say_yours(server.runtime.host(), true).unwrap();
    let reaches_the_mac = async |change: &str| {
        (server.runtime.shared().set(change, b"token".into())).unwrap();
        until("the change to reach the Mac", || async {
            let there = (mac.runtime.shared()).read(|list| list.get(change).is_some());
            there.then_some(()).ok_or("not yet")
        })
        .await
        .unwrap();
    };
    reaches_the_mac("sign-in/first").await;
    let second = lower.link(higher).await;
    until("the second link to be up", || async {
        let up = mac.links_up();
        (up == 2).then_some(()).ok_or(up)
    })
    .await
    .unwrap();
    reaches_the_mac("sign-in/second").await;
    drop((first, second));
    for device in [mac, server] {
        device.stop().await;
    }
}
