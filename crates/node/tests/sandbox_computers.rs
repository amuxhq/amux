//! A person's own computer as a place for their sandboxes, seen from another
//! device of theirs.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use node::held_here::{Account, Own, Paths};
use node::shared::devices::Sharing;
use node::shared::providers::connected;
use node::shared::sandboxes::{is_deleted, sandboxes};
use node::{Launch, ProfileRuntime};
use sandbox_core::provider::{CopyName, From, MachineName, MachineRef, Power, ProviderError, Size};
use sandbox_fakes::pretend_computer::{PretendComputer, Sudo};
use sandbox_providers::SandboxProvider;
use support::synthetic::quiet_launch;
use support::*;
use vm_core::Amounts;
use wire::sandboxes_on_host::Standing;
use wire::{MachinesPreparing, RootAccess, RootAnswer, SandboxesOnHost, SharedSandboxProvider};

use crate::peer_server::Pair;
use crate::support;

const AMOUNTS: Amounts = Amounts {
    memory_gb: 40,
    disk_gb: 150,
};

/// `computer` as a daemon finds the one it runs on.
fn paths(computer: &PretendComputer) -> Paths {
    let account = computer.account();
    let facts = computer.clone();
    Paths {
        root: computer.root(),
        socket: computer.socket(),
        sudo: computer.sudo_program().to_str().unwrap().to_owned(),
        channel: "stable".to_owned(),
        look_every: Duration::from_millis(100),
        account: Account {
            uid: account.uid,
            name: account.name.clone(),
            groups: account.groups.clone(),
        },
        facts: Arc::new(move || facts.facts()),
        own: None,
    }
}

async fn seen(pair: &Pair, what: &str, is: impl Fn(&SandboxesOnHost) -> bool) -> SandboxesOnHost {
    let (laptop, desk) = (&pair.laptop_runtime, pair.desk_runtime.host());
    until(what, || async {
        let said = laptop.host_entry_of(desk).and_then(|entry| entry.sandboxes);
        said.clone()
            .filter(|said| is(said))
            .ok_or_else(|| format!("{said:?}"))
    })
    .await
    .unwrap()
}

/// What a computer can offer, how far getting it ready is, and what it has
/// then, are on every device as they are on it.
#[tokio::test(flavor = "multi_thread")]
async fn a_computer_says_how_it_stands_to_every_device() {
    let computer = PretendComputer::new();
    let pair = Pair::with(Launch {
        held_here: Some(paths(&computer)),
        ..quiet_launch()
    })
    .await;
    let told = seen(&pair, "what it offers", |_| true).await;
    let Some(Standing::Offered(offered)) = &told.standing else {
        panic!("{told:?}");
    };
    assert_eq!(
        (offered.root(), offered.memory_gb, offered.disk_gb),
        (RootAccess::Password, 32, 150)
    );
    assert_eq!((told.account.as_str(), told.free_disk_gb), ("ada", 310));
    let laptop = pair.laptop_runtime.host_entry();
    assert_eq!(laptop.sandboxes, None, "the laptop is no computer");

    let held = |said: &SandboxesOnHost| match &said.standing {
        Some(Standing::Held(held)) => Some(held.clone()),
        _ => None,
    };
    computer.host().prepares(Some(MachinesPreparing {
        downloaded_percent: Some(40),
        problem: String::new(),
    }));
    computer.turn_on(AMOUNTS);
    let told = seen(&pair, "how much is downloaded", |said| {
        held(said).is_some_and(|held| held.downloaded_percent.is_some())
    })
    .await;
    let told = held(&told).unwrap();
    assert!(told.getting_ready);
    assert_eq!((told.memory_gb, told.downloaded_percent), (40, Some(40)));

    computer.host().prepares(None);
    let ready = |said: &SandboxesOnHost| held(said).is_some_and(|held| !held.getting_ready);
    seen(&pair, "it ready", ready).await;
    let (name, size) = (
        MachineName::new("test-0", &[7; 16], 1),
        Size {
            cpus: 2,
            memory_gb: 8,
        },
    );
    let machines = computer.machines();
    machines.create(&name, &From::Base, size, "").await.unwrap();
    computer.host().has_memory(&name.0, 3 << 10, 0);
    computer.host().has_disk(&name.0, 23 << 30);
    seen(&pair, "what its sandbox really uses", |said| {
        held(said)
            .is_some_and(|held| (held.awake, held.used_memory_gb, held.used_disk_gb) == (1, 3, 23))
    })
    .await;

    computer.turn_off();
    seen(&pair, "it off again", |said| {
        matches!(said.standing, Some(Standing::Offered(_)))
    })
    .await;
}

/// Turned off, it goes on standing as it did while root clears up, and is
/// offered again once the disk they had is back, however long that takes.
#[tokio::test(flavor = "multi_thread")]
async fn a_computer_turned_off_is_offered_again_once_its_disk_is_back() {
    let computer = PretendComputer::new();
    computer.has_free(27);
    computer.turn_on(AMOUNTS);
    let pair = Pair::with(Launch {
        held_here: Some(paths(&computer)),
        ..quiet_launch()
    })
    .await;
    let on = |said: &SandboxesOnHost| matches!(said.standing, Some(Standing::Held(_)));
    seen(&pair, "it on", on).await;

    let at_work = computer.at_work();
    computer.turn_off();
    // Longer than it goes between two looks.
    for _ in 0..5 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        seen(&pair, "it as it was", on).await;
    }
    drop(at_work);
    seen(
        &pair,
        "too little disk",
        |said| matches!(&said.standing, Some(Standing::Cannot(why)) if why.contains("27 GB")),
    )
    .await;
    computer.has_free(310);
    seen(&pair, "it offered", |said| {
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

/// A computer with sandboxes on is a place to run them on every device of its
/// person's, once and with nothing to connect, for as long as they are on. On
/// a device whose person hasn't said the computer is theirs, it is none.
#[tokio::test(flavor = "multi_thread")]
async fn a_computer_is_a_provider_for_as_long_as_sandboxes_are_on() {
    let computer = PretendComputer::new();
    computer.turn_on(AMOUNTS);
    let pair = Pair::with(Launch {
        held_here: Some(paths(&computer)),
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
    let open = laptop
        .open_account(there[0].0, &there[0].1)
        .expect("a computer");
    assert_eq!(open.list().await.unwrap().machines, []);
    seen(&pair, "it on", |said| {
        matches!(said.standing, Some(Standing::Held(_)))
    })
    .await;
    let facts = laptop
        .open_account(there[0].0, &there[0].1)
        .unwrap()
        .facts();
    let sizes: Vec<u32> = facts.sizes.iter().map(|size| size.memory_gb).collect();
    assert_eq!(sizes, [2, 4, 8, 16, 32, 40], "one may have all there is");
    assert_eq!(facts.default_size.memory_gb, 8);

    // Not theirs after all: it still has what is on it, under the same mark.
    laptop.say_yours(id, false).unwrap();
    providers_are(laptop, "it gone from here", &[]).await;
    laptop.say_yours(id, true).unwrap();
    assert_eq!(providers_are(laptop, "it here again", &[id]).await, there);

    computer.turn_off();
    providers_are(laptop, "it off everywhere", &[]).await;
}

/// Turning it on from another device: root is let in once by the account's
/// password, which is in nothing but `sudo`'s input; the computer follows by
/// itself. Asked again, it changes nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_computer_is_set_up_from_another_device() {
    let computer = PretendComputer::new();
    let pair = Pair::with(Launch {
        held_here: Some(paths(&computer)),
        ..quiet_launch()
    })
    .await;
    seen(&pair, "what it offers", |_| true).await;
    let desk = pair.desk_runtime.host();
    let to_desk = addressed(&pair.laptop_runtime, &desk.to_string()).await;
    let set_up = async |memory_gb, password: Option<&str>| {
        let asked = wire::SetUpSandboxesRequest {
            memory_gb,
            disk_gb: 150,
            password: password.map(str::to_owned),
        };
        assert!(!format!("{asked:?}").contains("sesame"));
        let mut there = wire::host_service_client(to_desk.clone());
        let answer = there.set_up_sandboxes(asked).await;
        answer.map(|answer| answer.into_inner().outcome())
    };

    let too_much = set_up(63, Some("open sesame")).await.unwrap_err();
    assert_eq!(too_much.message(), "This computer has 62 GB of memory.");
    let nothing_typed = set_up(40, None).await.unwrap_err();
    assert_eq!(nothing_typed.code(), tonic::Code::FailedPrecondition);
    assert_eq!(computer.asked(), "-k -n true\n", "found out as it started");
    let wrong = set_up(40, Some("sesame")).await.unwrap();
    assert_eq!(wrong, RootAnswer::WrongPassword);
    let laptop = pair.laptop_runtime.host();
    let sharing = || pair.desk_runtime.sharing_with(laptop);
    assert_eq!(sharing(), Sharing::Ask);
    let right = set_up(40, Some("open sesame")).await.unwrap();
    assert_eq!(right, RootAnswer::Started);
    assert_eq!(
        sharing(),
        Sharing::Shared,
        "who has root there is its person"
    );
    let told = seen(&pair, "it on", |said| {
        matches!(said.standing, Some(Standing::Held(_)))
    })
    .await;
    let Some(Standing::Held(held)) = told.standing else {
        unreachable!()
    };
    assert_eq!((held.memory_gb, held.disk_gb), (40, 150));

    let asked = computer.asked();
    assert_eq!(set_up(24, None).await.unwrap(), RootAnswer::Started);
    assert_eq!(computer.asked(), asked, "root isn't asked for what is done");
    assert_eq!(asked.lines().count(), 3);
    assert!(asked.lines().all(|line| line.starts_with("-k ")), "{asked}");
    assert!(!asked.contains("sesame"), "{asked}");
}

/// A computer whose `sudo` won't have the account, or that has none, says that
/// an administrator is needed, on every device and from then on.
#[tokio::test(flavor = "multi_thread")]
async fn a_computer_that_lets_nobody_in_asks_for_its_administrator() {
    for sudo in [Sudo::DoesNotKnow, Sudo::Missing] {
        let computer = PretendComputer::new();
        let pair = Pair::with(Launch {
            held_here: Some(paths(&computer)),
            ..quiet_launch()
        })
        .await;
        seen(&pair, "what it offers", |_| true).await;
        computer.sudo(sudo);
        let desk = pair.desk_runtime.host();
        let to_desk = addressed(&pair.laptop_runtime, &desk.to_string()).await;
        let asked = wire::SetUpSandboxesRequest {
            memory_gb: 40,
            disk_gb: 150,
            password: Some("open sesame".to_owned()),
        };
        let mut there = wire::host_service_client(to_desk);
        let answer = there.set_up_sandboxes(asked).await.unwrap();
        let outcome = answer.into_inner().outcome();
        assert_eq!(outcome, RootAnswer::NotAllowed, "{sudo:?}");
        seen(&pair, "that an administrator is needed", |said| {
            matches!(&said.standing, Some(Standing::Offered(offered))
                if offered.root() == RootAccess::Administrator)
        })
        .await;
    }
}

/// Where `sudo` asks for nothing, nothing is typed.
#[tokio::test(flavor = "multi_thread")]
async fn a_computer_whose_sudo_is_free_is_set_up_without_a_password() {
    let computer = PretendComputer::new();
    computer.sudo(Sudo::Free);
    let pair = Pair::with(Launch {
        held_here: Some(paths(&computer)),
        ..quiet_launch()
    })
    .await;
    seen(&pair, "that sudo is free", |said| {
        matches!(&said.standing, Some(Standing::Offered(offered))
            if offered.root() == RootAccess::Free)
    })
    .await;
    let mut here = wire::host_service_client(addressed(&pair.desk_runtime, "amux.local").await);
    let asked = wire::SetUpSandboxesRequest {
        memory_gb: 8,
        disk_gb: 20,
        password: None,
    };
    let answer = here.set_up_sandboxes(asked).await.unwrap();
    assert_eq!(answer.into_inner().outcome(), RootAnswer::Started);
    // What isn't a computer has nobody to ask.
    let mut laptop = wire::host_service_client(addressed(&pair.laptop_runtime, "amux.local").await);
    let refused = laptop
        .set_up_sandboxes(wire::SetUpSandboxesRequest::default())
        .await;
    assert_eq!(refused.unwrap_err().code(), tonic::Code::FailedPrecondition);
}

/// Neither changing the amounts nor turning it off asks for a password. When
/// it is off, its sandboxes are deleted on every device; those elsewhere stay.
#[tokio::test(flavor = "multi_thread")]
async fn a_computer_is_changed_and_turned_off_from_another_device() {
    let computer = PretendComputer::new();
    computer.turn_on(AMOUNTS);
    let pair = Pair::with(Launch {
        held_here: Some(paths(&computer)),
        ..quiet_launch()
    })
    .await;
    let (laptop, desk) = (&pair.laptop_runtime, pair.desk_runtime.host());
    laptop.say_yours(desk, true).unwrap();
    providers_are(laptop, "the computer here", &[desk]).await;
    let to_desk = addressed(laptop, &desk.to_string()).await;
    let there = || wire::host_service_client(to_desk.clone());
    let change = async |memory_gb, disk_gb| {
        let to = wire::ChangeSandboxesRequest { memory_gb, disk_gb };
        let answer = there().change_sandboxes(to).await;
        answer
            .map(drop)
            .map_err(|status| status.message().to_owned())
    };
    change(32, 100).await.unwrap();
    assert!(
        change(80, 150)
            .await
            .unwrap_err()
            .contains("62 GB of memory")
    );
    change(48, 200).await.unwrap();
    seen(&pair, "the new amounts", |said| {
        matches!(&said.standing, Some(Standing::Held(held))
            if (held.memory_gb, held.disk_gb) == (48, 200))
    })
    .await;

    let (here, elsewhere) = (node::HostId::from_u128(5), node::HostId::from_u128(6));
    for (id, on) in [(here, desk), (elsewhere, node::HostId::from_u128(9))] {
        let sandbox = wire::SharedSandbox {
            sandbox_provider_id: on.as_bytes().to_vec(),
            purpose: wire::SandboxPurpose::Chat as i32,
            ..Default::default()
        };
        let sandbox = prost::Message::encode_to_vec(&sandbox);
        laptop
            .shared()
            .set(&format!("sandbox/{id}"), sandbox)
            .unwrap();
    }
    until("the computer to know its sandbox", || async {
        let known = pair.desk_runtime.shared();
        let known = known.read(|list| sandboxes(list).count());
        (known == 2).then_some(()).ok_or(known)
    })
    .await
    .unwrap();
    computer.is_by_administrator(true);
    let off = wire::TurnOffSandboxesRequest {};
    let refused = there().turn_off_sandboxes(off).await.unwrap_err();
    assert!(refused.message().contains("administrator"), "{refused}");
    assert!(change(40, 150).await.unwrap_err().contains("administrator"));
    computer.is_by_administrator(false);

    there().turn_off_sandboxes(off).await.unwrap();
    providers_are(laptop, "it off here", &[]).await;
    let left = laptop
        .shared()
        .read(|list| sandboxes(list).map(|(id, _)| id).collect::<Vec<_>>());
    assert_eq!(left, [elsewhere]);
    assert!(laptop.shared().read(|list| is_deleted(list, here)));
    assert_eq!(
        computer.asked(),
        "-k -n true\n",
        "nobody was asked for root"
    );
}

/// What is asked for while a computer still gets ready waits for that, and says
/// so; its machine is made once the computer is ready.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_waits_for_its_computer_to_be_ready() {
    let computer = PretendComputer::new();
    computer.host().prepares(Some(MachinesPreparing::default()));
    computer.turn_on(AMOUNTS);
    let pair = Pair::with(Launch {
        held_here: Some(paths(&computer)),
        ..quiet_launch()
    })
    .await;
    let (laptop, desk) = (&pair.laptop_runtime, pair.desk_runtime.host());
    laptop.say_yours(desk, true).unwrap();
    let there = providers_are(laptop, "the computer here", &[desk]).await;
    let machines = laptop
        .open_account(there[0].0, &there[0].1)
        .expect("a computer");
    let id = node::HostId::from_u128(7);
    // Its machine is any device's to make.
    let machine = wire::SharedSandboxMachine {
        told: true,
        ..Default::default()
    };
    let machine = prost::Message::encode_to_vec(&machine);
    let started = wire::SharedSandbox {
        sandbox_provider_id: desk.as_bytes().to_vec(),
        purpose: wire::SandboxPurpose::Chat as i32,
        ..Default::default()
    };
    let started = prost::Message::encode_to_vec(&started);
    for (of, value) in [("sandbox-machine", machine), ("sandbox", started)] {
        laptop.shared().set(&format!("{of}/{id}"), value).unwrap();
    }
    let service = addressed(laptop, "amux.local").await;
    let wanted = wire::WantAwakeRequest {
        sandbox_id: id.as_bytes().to_vec(),
    };
    let mut says = until("it looked after", || async {
        let mut service = wire::sandbox_service_client(service.clone());
        service.want_awake(wanted.clone()).await
    })
    .await
    .unwrap()
    .into_inner();
    let waits = async {
        while let Some(said) = says.message().await.unwrap() {
            if said.trouble() == wire::SandboxTrouble::DeviceGettingReady {
                return;
            }
        }
        panic!("the wait ended");
    };
    let within = Duration::from_secs(10);
    tokio::time::timeout(within, waits).await.expect("it waits");
    computer.host().prepares(None);
    until("its machine", || async {
        let made = machines.list().await.unwrap().machines;
        (made.len() == 1).then_some(()).ok_or(made.len())
    })
    .await
    .unwrap();
}

/// Has the computer looked at anew, until all that the look before that came
/// to is done: each says how it stands before it does anything about it.
async fn is_looked_at_again(pair: &Pair, computer: &PretendComputer) {
    for memory_gb in [48, 40] {
        computer.turn_on(Amounts {
            memory_gb,
            ..AMOUNTS
        });
        seen(pair, "the new amount", |said| {
            matches!(&said.standing, Some(Standing::Held(held))
                if held.memory_gb == memory_gb && !held.getting_ready)
        })
        .await;
    }
}

/// Root's part is handed the amux the computer runs once that is newer, with the
/// manifest that names it, and nothing the manifest doesn't.
#[tokio::test(flavor = "multi_thread")]
async fn a_newer_amux_is_handed_to_roots_part() {
    let release = |version: &str| {
        let build = release::Release {
            version: version.to_owned(),
            url: String::new(),
            sha256: String::new(),
            size: 0,
        };
        let manifest = release::Manifest {
            targets: [(release::TARGET.to_owned(), build)].into(),
            ..Default::default()
        };
        serde_json::to_vec(&manifest).unwrap()
    };
    let program = vec![7; 3 << 20];
    for (runs, named, is_handed) in [
        ("0.0.1", node::version(), true),
        (node::version(), node::version(), false),
        ("999.0.0", node::version(), false),
        // Back on the one before a release that failed.
        ("0.0.1", "999.0.0", false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let computer = PretendComputer::new();
        computer.runs(runs);
        computer.turn_on(AMOUNTS);
        let amux = dir.path().join("amux");
        std::fs::write(&amux, &program).unwrap();
        std::fs::write(dir.path().join("amux.manifest"), release(named)).unwrap();
        let pair = Pair::with(Launch {
            held_here: Some(paths(&computer)),
            install_path: amux,
            ..quiet_launch()
        })
        .await;
        seen(&pair, "it on", |said| {
            matches!(said.standing, Some(Standing::Held(_)))
        })
        .await;
        if !is_handed {
            is_looked_at_again(&pair, &computer).await;
            assert_eq!(computer.host().handed(), None, "{runs} with {named}");
            continue;
        }
        let handed = until("it handed over", || async {
            computer.host().handed().ok_or("nothing")
        });
        assert!(handed.await.unwrap() == (release(named), program.clone()));
        is_looked_at_again(&pair, &computer).await;
        assert_eq!(computer.host().handed(), None, "once is enough");
    }
}

/// Nothing puts them to sleep in time. An amux that stops for good ends those
/// that nobody else would hold after it, and one that is updated leaves them.
#[tokio::test(flavor = "multi_thread")]
async fn sandboxes_only_amux_holds_do_not_outlive_its_stop() {
    let computer = PretendComputer::new();
    computer.turn_on(AMOUNTS);
    // It is on, and nothing answers for it.
    computer.end();
    let ended = Arc::new(AtomicU32::new(0));
    let count = ended.clone();
    let paths = Paths {
        own: Some(Own {
            turn_on: Arc::new(|_| Ok(())),
            end: Arc::new(move || {
                count.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }),
        }),
        ..paths(&computer)
    };
    let launch = Launch {
        held_here: Some(paths),
        ..quiet_launch()
    };
    let install = Install::new();
    let daemon = install.start("boot-1", launch.clone()).await;
    daemon.shutdown().await.unwrap();
    assert_eq!(ended.load(Ordering::SeqCst), 0, "it is updated");
    let daemon = install.start("boot-1", launch).await;
    daemon.stop_for_good().await.unwrap();
    assert_eq!(ended.load(Ordering::SeqCst), 1);
}

/// A machine used the whole way a device uses one: over the link to the
/// computer, through its daemon, to the root service there.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "run alone on a computer with sandboxes turned on: docs/SANDBOX_COMPUTERS.md"]
async fn a_computers_machines_are_used_over_the_link_to_it() {
    let on_a_mac = std::env::var_os("AMUX_TEST_MAC_SANDBOXES").map(|root| {
        let root = std::path::PathBuf::from(root);
        let own = Own {
            turn_on: Arc::new(|_| Ok(())),
            end: Arc::new(|| Ok(())),
        };
        Paths::own(root.clone(), root.join("service.sock"), own).unwrap()
    });
    let pair = Pair::with(Launch {
        held_here: on_a_mac.or_else(|| Paths::here("stable")),
        ..quiet_launch()
    })
    .await;
    let (laptop, desk) = (&pair.laptop_runtime, pair.desk_runtime.host());
    laptop.say_yours(desk, true).unwrap();
    let there = providers_are(laptop, "the computer here", &[desk]).await;
    let (id, account) = &there[0];
    let computer = laptop.open_account(*id, account).expect("a computer");

    let name = MachineName::new(&account.mark, &[7; 16], 1);
    let size = Size {
        cpus: 2,
        memory_gb: 2,
    };
    let made = computer.create(&name, &From::Base, size, "").await.unwrap();
    let used = use_it(&*computer, &made.id, &name, size).await;
    let gone = computer.delete(&made.id).await;
    used.unwrap();
    gone.unwrap();
    assert_eq!(computer.list().await.unwrap().machine(&name), None);
}

async fn use_it(
    computer: &dyn SandboxProvider,
    id: &MachineRef,
    name: &MachineName,
    size: Size,
) -> Result<(), ProviderError> {
    let became = async |wanted| {
        for _ in 0..600 {
            let all = computer.list().await?;
            if all.machine(name).is_some_and(|found| found.power == wanted) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("it never became {wanted:?}");
    };
    became(Power::Running).await?;
    computer.run(id, "cat > /run/note", b"kept").await?;
    computer.stop(id).await?;
    became(Power::Asleep).await?;
    computer.start(id, size).await?;
    became(Power::Running).await?;
    // In memory only, so still there means it woke with its programs.
    let note = computer.run(id, "cat /run/note; exit 3", b"").await?;
    assert_eq!((note.stdout.as_slice(), note.exit_code), (&b"kept"[..], 3));
    let copy = CopyName(format!("{name}-copy"));
    let copy = computer.save_copy(id, &copy).await?;
    assert!(computer.list().await?.copies.contains(&copy));
    computer.delete_copy(&copy.id).await
}
