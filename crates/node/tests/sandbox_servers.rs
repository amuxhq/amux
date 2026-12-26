//! A person's own server as a place for their sandboxes, seen from another
//! device of theirs.

use std::time::Duration;

use node::own_server::Places;
use node::own_server::pretend::PretendServer;
use node::shared::providers::connected;
use node::{Launch, ProfileRuntime};
use sandbox_core::provider::{CopyName, From, MachineName, MachineRef, Power, ProviderError, Size};
use sandbox_providers::SandboxProvider;
use support::synthetic::quiet_launch;
use support::*;
use vm_core::{Amounts, Stage};
use wire::sandbox_server::Standing;
use wire::{MachinesPreparing, RootAccess, SandboxServer, SharedSandboxProvider};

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

/// What a device's sandboxes can run on, by id.
fn providers(runtime: &ProfileRuntime) -> Vec<(uuid::Uuid, SharedSandboxProvider)> {
    runtime.shared().read(|list| connected(list).collect())
}

async fn providers_are(
    runtime: &ProfileRuntime,
    what: &str,
    ids: &[uuid::Uuid],
) -> Vec<(uuid::Uuid, SharedSandboxProvider)> {
    until(what, || async {
        let now = providers(runtime);
        let at: Vec<_> = now.iter().map(|(id, _)| *id).collect();
        (at == ids).then_some(now).ok_or_else(|| format!("{at:?}"))
    })
    .await
    .unwrap()
}

/// A server with sandboxes on is a place to run them on every device of its
/// person's, once and with nothing to connect, for as long as they are on. On
/// a device whose person hasn't said the server is theirs, it is none.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_is_a_provider_for_as_long_as_sandboxes_are_on() {
    let dir = tempfile::tempdir().unwrap();
    let server = PretendServer::new(dir.path().join("server"));
    server.says(AMOUNTS, Stage::On);
    let serving = server.serve();
    let pair = Pair::with(Launch {
        own_server: Some(server.places()),
        ..quiet_launch()
    })
    .await;
    let (laptop, desk) = (&pair.laptop_runtime, &pair.desk_runtime);
    let id = desk.host();
    let there = providers_are(desk, "it on its own list", &[id]).await;
    assert_eq!(there[0].1.mark.len(), 6);
    assert!(providers(laptop).is_empty(), "nobody said it is theirs");

    laptop.say_yours(id, true).unwrap();
    assert_eq!(providers_are(laptop, "it here", &[id]).await, there);
    let open = laptop.open_account(&there[0].1).expect("a server");
    assert_eq!(open.list().await.unwrap().machines, []);

    // Not theirs after all: it still has what is on it, under the same mark.
    laptop.say_yours(id, false).unwrap();
    providers_are(laptop, "it gone from here", &[]).await;
    laptop.say_yours(id, true).unwrap();
    assert_eq!(providers_are(laptop, "it here again", &[id]).await, there);

    serving.abort();
    server.goes();
    providers_are(laptop, "it off everywhere", &[]).await;
}

/// A machine used the whole way a device uses one: over the link to the
/// server, through its daemon, to the root service there.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "run alone on a server with sandboxes turned on: docs/SANDBOX_SERVERS.md"]
async fn a_servers_machines_are_used_over_the_link_to_it() {
    let pair = Pair::with(Launch {
        own_server: Places::here(),
        ..quiet_launch()
    })
    .await;
    let (laptop, desk) = (&pair.laptop_runtime, pair.desk_runtime.host());
    laptop.say_yours(desk, true).unwrap();
    let there = providers_are(laptop, "the server here", &[desk]).await;
    let (_, account) = &there[0];
    let server = laptop.open_account(account).expect("a server");

    let name = MachineName::new(&account.mark, &[7; 16], 1);
    let size = Size {
        cpus: 2,
        memory_gb: 2,
    };
    let made = server.create(&name, &From::Base, size).await.unwrap();
    let used = use_it(&*server, &made.id, &name, size).await;
    let gone = server.delete(&made.id).await;
    used.unwrap();
    gone.unwrap();
    assert_eq!(server.list().await.unwrap().machine(&name), None);
}

async fn use_it(
    server: &dyn SandboxProvider,
    id: &MachineRef,
    name: &MachineName,
    size: Size,
) -> Result<(), ProviderError> {
    let became = async |wanted| {
        for _ in 0..600 {
            let all = server.list().await?;
            if all.machine(name).is_some_and(|found| found.power == wanted) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("it never became {wanted:?}");
    };
    became(Power::Running).await?;
    server.run(id, "cat > /run/note", b"kept").await?;
    server.stop(id).await?;
    became(Power::Asleep).await?;
    server.start(id, size).await?;
    became(Power::Running).await?;
    // In memory only, so still there means it woke with its programs.
    let note = server.run(id, "cat /run/note; exit 3", b"").await?;
    assert_eq!((note.stdout.as_slice(), note.exit_code), (&b"kept"[..], 3));
    let copy = CopyName(format!("{name}-copy"));
    let copy = server.save_copy(id, &copy).await?;
    assert!(server.list().await?.copies.contains(&copy));
    server.delete_copy(&copy.id).await
}
