//! A person's own server as a place for their sandboxes, seen from another
//! device of theirs.

use node::Launch;
use node::own_server::pretend::PretendServer;
use support::synthetic::quiet_launch;
use support::*;
use vm_core::{Amounts, Stage};
use wire::sandbox_server::Standing;
use wire::{MachinesPreparing, RootAccess, SandboxServer};

use crate::peer_server::Pair;
use crate::support;

const AMOUNTS: Amounts = Amounts {
    memory_gb: 40,
    disk_gb: 150,
};

async fn seen(pair: &Pair, what: &str, is: impl Fn(&SandboxServer) -> bool) -> SandboxServer {
    let (laptop, desk) = (&pair.laptop_runtime, pair.desk_runtime.host());
    until(what, || async {
        let said = laptop
            .host_entry_of(desk)
            .and_then(|entry| entry.sandbox_server);
        said.clone()
            .filter(|said| is(said))
            .ok_or_else(|| format!("{said:?}"))
    })
    .await
    .unwrap()
}

/// What a server can offer, how far getting it ready is, and what it has
/// then, are on every device as they are on it.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_says_how_it_stands_to_every_device() {
    let dir = tempfile::tempdir().unwrap();
    let server = PretendServer::new(dir.path().join("server"));
    let pair = Pair::with(Launch {
        own_server: Some(server.places()),
        ..quiet_launch()
    })
    .await;
    let told = seen(&pair, "what it offers", |_| true).await;
    let Some(Standing::Offered(offered)) = &told.standing else {
        panic!("{told:?}");
    };
    assert_eq!(
        (offered.root(), offered.memory_gb, offered.disk_gb),
        (RootAccess::Password, 40, 150)
    );
    assert_eq!((told.account.as_str(), told.free_disk_gb), ("ada", 310));
    let laptop = pair.laptop_runtime.host_entry();
    assert_eq!(laptop.sandbox_server, None, "the laptop is no server");

    let held = |said: &SandboxServer| match &said.standing {
        Some(Standing::Held(held)) => Some(held.clone()),
        _ => None,
    };
    server.prepares(Some(MachinesPreparing {
        downloaded_percent: Some(40),
        problem: String::new(),
    }));
    server.says(AMOUNTS, Stage::On);
    let serving = server.serve();
    let told = seen(&pair, "how much is downloaded", |said| {
        held(said).is_some_and(|held| held.downloaded_percent.is_some())
    })
    .await;
    let told = held(&told).unwrap();
    assert!(told.getting_ready);
    assert_eq!((told.memory_gb, told.downloaded_percent), (40, Some(40)));

    server.prepares(None);
    let told = seen(&pair, "it ready", |said| {
        held(said).is_some_and(|held| !held.getting_ready)
    })
    .await;
    assert_eq!(held(&told).unwrap().used_disk_gb, 23);

    serving.abort();
    server.goes();
    seen(&pair, "it off again", |said| {
        matches!(said.standing, Some(Standing::Offered(_)))
    })
    .await;
}
